//! Markdown to EPUB 3 writer.

mod fonts;

use crate::mdexport::{semantics::valid_language, writing};
use crate::mobi::xhtml::{legacy_html_tag, markdown_body_xhtml};
use crate::util::{content_uuid, page_progression, text_direction, utc_now_iso, xml_escape};
use anyhow::Result;
use percent_encoding::percent_decode_str;
use pulldown_cmark::{
    html, CowStr, Event, HeadingLevel, Options as MdOptions, Parser, Tag, TagEnd,
};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::LazyLock;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[derive(Default, Clone)]
pub struct Options {
    pub title: Option<String>,
    pub author: Option<String>,
    pub language: Option<String>,
}

pub struct Stats {
    pub chapters: usize,
    pub images: usize,
    pub missing_images: Vec<String>,
}

const EPUB_NS_DECL: &str = r#" xmlns:epub="http://www.idpf.org/2007/ops""#;

const CSS: &str = "body{line-height:1.5;margin:1em}h1,h2,h3{line-height:1.2}\
img{max-width:100%;height:auto}pre{white-space:pre-wrap;font-size:.9em}\
blockquote{margin-left:1em;padding-left:1em;border-left:2px solid #999}\
table{border-collapse:collapse}td,th{border:1px solid #999;padding:var(--pagemink-cell-padding,.3em .6em)}";

struct Chapter {
    title: String,
}

fn scalar(value: &str) -> String {
    let value = value.trim();
    if let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        inner.replace("\\\"", "\"").replace("\\\\", "\\")
    } else if let Some(inner) = value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        inner.replace("''", "'")
    } else {
        value.to_owned()
    }
}

/// `title:` or `date.created: today`, at the margin.
fn has_simple_key(line: &str) -> bool {
    line.split_once(':').is_some_and(|(key, value)| {
        let key = key.trim_end().trim_matches(['"', '\'']);
        (value.is_empty() || value.starts_with(char::is_whitespace))
            && !key.is_empty()
            && key.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
    })
}

/// Read the scalars and block sequences used in pagemink front matter.
fn front_matter(md: &str) -> (HashMap<String, Vec<String>>, &str) {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let Some(rest) = md
        .strip_prefix("---\n")
        .or_else(|| md.strip_prefix("---\r\n"))
    else {
        return (map, md);
    };
    let mut offset = 0;
    let mut sequence = None;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            let block = &rest[..offset];
            // Prose between two thematic breaks is not metadata. Real metadata
            // has at least one simple key, whatever its other lines look like.
            if !block.trim().is_empty() && !block.lines().any(has_simple_key) {
                break;
            }
            for values in map.values_mut() {
                values.retain(|value| !value.trim().is_empty());
            }
            return (map, &rest[offset + line.len()..]);
        }
        if let Some(item) = line.trim_start().strip_prefix("- ") {
            if let Some(values) = sequence.as_ref().and_then(|key| map.get_mut(key)) {
                Vec::push(values, scalar(item));
            }
        } else if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().trim_matches(['"', '\'']).to_lowercase();
            sequence = v.trim().is_empty().then(|| key.clone());
            map.insert(
                key,
                if sequence.is_some() {
                    Vec::new()
                } else {
                    vec![scalar(v)]
                },
            );
        }
        offset += line.len();
    }
    (HashMap::new(), md) // a thematic break or unterminated block is ordinary text
}

enum LayoutChange {
    Direction(Option<&'static str>),
    Language(Option<String>),
    Writing(writing::Layout),
    Family(usize),
}

#[derive(Default)]
struct LayoutScope {
    direction: Option<&'static str>,
    language: Option<String>,
    writing: writing::Layout,
    family: usize,
}

impl LayoutScope {
    fn change(&mut self, change: LayoutChange) {
        match change {
            LayoutChange::Direction(value) => self.direction = value,
            LayoutChange::Language(value) => self.language = value,
            LayoutChange::Writing(value) => self.writing = value,
            LayoutChange::Family(value) => self.family = value,
        }
    }

    fn open(&self) -> Option<Event<'static>> {
        let mut attributes = String::new();
        if self.family != 0 {
            attributes.push_str(&format!(" class=\"pagemink-font-{}\"", self.family));
        }
        if let Some(direction) = self.direction {
            attributes.push_str(&format!(" dir=\"{direction}\""));
        }
        if let Some(language) = &self.language {
            attributes.push_str(&format!(" lang=\"{language}\""));
        }
        if self.writing != writing::Layout::default() {
            let mut css = self.writing.css();
            if self.writing.vertical() {
                css.push_str("max-height:calc(100vh - 2em);");
            }
            attributes.push_str(&format!(" style=\"{css}\""));
        }
        (!attributes.is_empty()).then(|| Event::Html(format!("<div{attributes}>\n").into()))
    }
}

fn layout_change(event: &Event<'_>) -> Option<LayoutChange> {
    let Event::Html(html) = event else {
        return None;
    };
    let (key, value) = html
        .trim()
        .strip_prefix("<!-- pagemink:")?
        .strip_suffix(" -->")?
        .split_once('=')?;
    match key {
        "dir" if value == "default" => Some(LayoutChange::Direction(None)),
        "dir" => text_direction(value).map(|dir| LayoutChange::Direction(Some(dir))),
        "lang" if value == "default" => Some(LayoutChange::Language(None)),
        "lang" => valid_language(value).then(|| LayoutChange::Language(Some(value.to_owned()))),
        "writing" => Some(LayoutChange::Writing(writing::inline(value))),
        "font-family" => value.parse().ok().map(LayoutChange::Family),
        _ => None,
    }
}

fn html_block_boundary(event: &Event<'_>) -> bool {
    matches!(event, Event::Start(Tag::HtmlBlock) | Event::End(TagEnd::HtmlBlock))
}

fn close_layout() -> Event<'static> {
    Event::Html("</div>\n".into())
}

/// Identify document-level headings using the same parse that renders the book.
fn headings(events: &[Event<'_>]) -> Vec<(usize, HeadingLevel, String)> {
    let mut headings = Vec::new();
    let mut depth = 0;
    for (index, event) in events.iter().enumerate() {
        match event {
            Event::Start(Tag::Heading { level, .. }) if depth == 0 => {
                let title = events[index + 1..]
                    .iter()
                    .take_while(|event| !matches!(event, Event::End(TagEnd::Heading(_))))
                    .filter_map(|event| match event {
                        Event::Text(text) | Event::Code(text) => Some(text.as_ref()),
                        Event::SoftBreak | Event::HardBreak => Some(" "),
                        _ => None,
                    })
                    .collect::<String>();
                headings.push((index, *level, title));
                depth += 1;
            }
            Event::Start(_) => depth += 1,
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    headings
}

fn chapter_file(index: usize) -> String {
    format!("ch{:04}.xhtml", index + 1)
}

fn needs_html_repair(doc: &roxmltree::Document<'_>) -> bool {
    doc.descendants()
        .filter(roxmltree::Node::is_element)
        .any(|node| {
            let tag = node.tag_name().name();
            let old_table_attributes = matches!(
                tag,
                "table" | "td" | "th" | "tr" | "col" | "colgroup" | "thead" | "tbody" | "tfoot"
            ) && node.attributes().any(|attr| {
                matches!(
                    attr.name(),
                    "summary" | "cellspacing" | "cellpadding" | "align" | "valign" | "border"
                )
            });
            let nested_anchor = tag == "a"
                && node
                    .ancestors()
                    .skip(1)
                    .any(|parent| parent.has_tag_name("a"));
            let unqualified_math = tag == "math"
                && !node.has_tag_name(("http://www.w3.org/1998/Math/MathML", "math"));
            legacy_html_tag(tag) || old_table_attributes || nested_anchor || unqualified_math
        })
}

/// Markdown fragments share a document. EPUB fragments are scoped to each XHTML file.
/// A heading inside a chapter, for the table of contents.
struct Section {
    level: u8,
    id: String,
    /// The text of the heading, already escaped.
    label: String,
}

/// The two levels of headings below a chapter. Headings without an id get one.
fn sections(chapter: &mut String, chapter_level: HeadingLevel) -> Vec<Section> {
    static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<h([2-6])((?:\s[^<>]*)?)>(.*?)</h[2-6]>").unwrap());
    static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\sid="([^"<>&\s]+)""#).unwrap());
    static NOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<sup class="footnote-reference">.*?</sup>|<rt\b.*?</rt>"#).unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^<>]*>").unwrap());
    let top = chapter_level as u8;
    let mut sections: Vec<Section> = Vec::new();
    let mut edits = Vec::new();
    let mut number = 0;
    for heading in HEADING.captures_iter(chapter) {
        let level = heading[1].parse().unwrap_or(u8::MAX);
        if level <= top || level > top + 2 {
            continue;
        }
        let label = TAG.replace_all(&NOTE.replace_all(&heading[3], ""), "").split_whitespace().collect::<Vec<_>>().join(" ");
        if label.is_empty() {
            continue;
        }
        let id = ID.captures(&heading[2]).map(|id| id[1].to_owned()).unwrap_or_else(|| loop {
            number += 1;
            let id = format!("section-{number}");
            if !chapter.contains(&format!("id=\"{id}\"")) {
                edits.push((heading.get(2).unwrap().start(), format!(" id=\"{id}\"")));
                break id;
            }
        });
        sections.push(Section { level, id, label });
    }
    for (offset, id) in edits.into_iter().rev() {
        chapter.insert_str(offset, &id);
    }
    sections
}

fn rewrite_chapters(
    bodies: &mut [String],
    mut package_image: impl FnMut(&str) -> Option<String>,
) -> HashMap<String, usize> {
    let prefix = format!("<body{EPUB_NS_DECL}>");
    let mut targets = HashMap::new();
    let mut links = Vec::new();
    let mut chapter_ids = Vec::with_capacity(bodies.len());
    let mut edits = vec![Vec::new(); bodies.len()];
    for (chapter, body) in bodies.iter_mut().enumerate() {
        let wrapped = format!("{prefix}{body}</body>");
        let repaired;
        let doc = match roxmltree::Document::parse(&wrapped) {
            Ok(doc) if !needs_html_repair(&doc) => doc,
            _ => {
                *body = markdown_body_xhtml(body);
                repaired = format!("{prefix}{body}</body>");
                let Ok(doc) = roxmltree::Document::parse(&repaired) else {
                    chapter_ids.push(HashSet::new());
                    continue;
                };
                doc
            }
        };
        let mut local_ids = HashSet::new();
        for node in doc.descendants().filter(roxmltree::Node::is_element) {
            crate::epubwrite::repair_publisher_markup(node, prefix.len(), &mut edits[chapter]);
            if let Some(attr) = node.attribute_node("id") {
                let id = attr.value();
                if local_ids.insert(id) {
                    targets.entry(id.to_owned()).or_insert(chapter);
                } else {
                    let range = attr.range();
                    edits[chapter].push((
                        range.start - prefix.len()..range.end - prefix.len(),
                        String::new(),
                    ));
                }
            }
            if node.has_tag_name("img") {
                if let Some(attr) = node.attribute_node("src") {
                    if let Some(name) = package_image(attr.value()) {
                        let range = attr.range_value();
                        edits[chapter].push((
                            range.start - prefix.len()..range.end - prefix.len(),
                            xml_escape(&name),
                        ));
                    }
                }
            }
            if let Some(attr) = node.attribute_node("href") {
                if let Some(fragment) = attr.value().strip_prefix('#').filter(|id| !id.is_empty()) {
                    let offset = attr.range_value().start - prefix.len();
                    let id = percent_decode_str(fragment)
                        .decode_utf8_lossy()
                        .into_owned();
                    links.push((chapter, offset, id));
                }
            }
        }
        chapter_ids.push(local_ids.into_iter().map(str::to_owned).collect::<HashSet<_>>());
    }
    for (chapter, offset, id) in links {
        if let Some(&target) = targets.get(&id) {
            // A repeated id in the link's own chapter is the one it means.
            if chapter != target && !chapter_ids[chapter].contains(&id) {
                // Inserting only the path keeps the fragment's original escaping.
                edits[chapter].push((offset..offset, chapter_file(target)));
            }
        }
    }
    for (body, mut edits) in bodies.iter_mut().zip(edits) {
        edits.sort_unstable_by_key(|(range, _)| std::cmp::Reverse(range.start));
        for (range, replacement) in edits {
            body.replace_range(range, &replacement);
        }
    }
    targets
}

pub(crate) fn media_type(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        _ => return None,
    })
}

/// Media type and extension of an image, judged from its first bytes.
fn sniff_image(bytes: &[u8]) -> Option<(&'static str, String)> {
    let head = &bytes[..bytes.len().min(512)];
    let found = if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("image/png", "png")
    } else if head.starts_with(b"\xff\xd8\xff") {
        ("image/jpeg", "jpg")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        ("image/gif", "gif")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        ("image/webp", "webp")
    } else if String::from_utf8_lossy(head).contains("<svg") {
        ("image/svg+xml", "svg")
    } else {
        return None;
    };
    Some((found.0, found.1.to_string()))
}

pub fn convert(
    md: &str,
    base_dir: &Path,
    fallback_title: &str,
    opts: &Options,
    out: &Path,
) -> Result<Stats> {
    let (fm, text) = front_matter(md);
    let value = |key| fm.get(key).and_then(|values| values.first()).cloned();
    let md_opts = MdOptions::ENABLE_TABLES
        | MdOptions::ENABLE_STRIKETHROUGH
        | MdOptions::ENABLE_FOOTNOTES
        | MdOptions::ENABLE_HEADING_ATTRIBUTES;
    let events: Vec<_> = Parser::new_ext(text, md_opts).collect();
    anyhow::ensure!(!events.is_empty(), "the Markdown file has no content");
    let headings = headings(&events);
    let first_h1 = headings
        .iter()
        .find(|(_, level, title)| *level == HeadingLevel::H1 && !title.is_empty())
        .map(|(_, _, title)| title.clone());
    let title = opts
        .title
        .clone()
        .or_else(|| value("title"))
        .or(first_h1)
        .unwrap_or_else(|| fallback_title.to_string());
    let authors = opts
        .author
        .as_ref()
        .map(std::slice::from_ref)
        .or_else(|| fm.get("author").map(Vec::as_slice))
        .unwrap_or_default();
    let lang = opts
        .language
        .clone()
        .or_else(|| value("language"))
        .or_else(|| value("lang"))
        .unwrap_or_else(|| "en".to_string());

    let count = |level| {
        headings
            .iter()
            .filter(|(_, found, _)| *found == level)
            .count()
    };
    let chapter_level = if count(HeadingLevel::H1) < 2 && count(HeadingLevel::H2) >= 2 {
        HeadingLevel::H2
    } else {
        HeadingLevel::H1
    };
    let mut starts = headings
        .into_iter()
        .filter(|(_, level, _)| *level == chapter_level)
        .map(|(index, _, heading)| {
            let title = if heading.is_empty() {
                title.clone()
            } else {
                heading
            };
            (index, Chapter { title })
        })
        .peekable();
    let mut chapters = Vec::new();
    if starts.peek().is_none_or(|(index, _)| {
        events[..*index]
            .iter()
            .any(|event| !html_block_boundary(event) && layout_change(event).is_none())
    }) {
        chapters.push(Chapter {
            title: title.clone(),
        });
    }

    // One renderer keeps footnote numbers and reference definitions global.
    // A marker outside all open blocks identifies each XHTML page break.
    let mut marker = "<!--pagemink-chapter-break-->".to_owned();
    while text.contains(&marker) {
        marker.insert(marker.len() - 3, '-');
    }

    // source path -> (name inside the book, media type, bytes)
    let mut images: Vec<(String, &'static str, Vec<u8>)> = Vec::new();
    let mut image_names: HashMap<String, String> = HashMap::new();
    let mut missing: Vec<String> = Vec::new();

    let mut rendered = String::new();
    let mut layout = LayoutScope::default();
    let mut layout_open = false;
    let mut depth = 0usize;
    let has_layout = ["dir", "lang", "writing", "font-family"]
        .iter().any(|key| text.contains(&format!("<!-- pagemink:{key}=")));
    let events = events.into_iter().enumerate().flat_map(|(index, event)| {
        if has_layout && !html_block_boundary(&event) {
            if depth == 0 {
                if let Some(next) = layout_change(&event) {
                    let closing = layout_open.then(close_layout);
                    layout_open = false;
                    layout.change(next);
                    return [closing, None, None, None].into_iter().flatten();
                }
            }
            match event {
                Event::Start(_) => depth += 1,
                Event::End(_) => depth -= 1,
                _ => {}
            }
        }
        let mut separator = None;
        if starts.peek().is_some_and(|(start, _)| *start == index) {
            if !chapters.is_empty() {
                separator = Some(Event::Html(CowStr::from(marker.as_str())));
            }
            chapters.push(starts.next().unwrap().1);
        }
        // The renderer divides its XHTML at the separator after all events
        // are processed. Close the scope before a split and resume it after.
        let closing = if separator.is_some() && layout_open {
            layout_open = false;
            Some(close_layout())
        } else {
            None
        };
        let opening = if !layout_open && !html_block_boundary(&event) {
            let event = layout.open();
            layout_open = event.is_some();
            event
        } else {
            None
        };
        [closing, separator, opening, Some(event)]
            .into_iter()
            .flatten()
    });
    html::push_html(&mut rendered, events);
    if layout_open {
        rendered.push_str("</div>\n");
    }
    // Name the notes and the links to them, so that a reader can show them in place.
    if text.contains("[^") {
        rendered = rendered
            .replace("<sup class=\"footnote-reference\"><a href=", "<sup class=\"footnote-reference\"><a epub:type=\"noteref\" role=\"doc-noteref\" href=")
            .replace("<div class=\"footnote-definition\" id=", "<div class=\"footnote-definition\" epub:type=\"footnote\" role=\"doc-footnote\" id=");
    }
    let mut rendered: Vec<_> = rendered.split(&marker).map(str::to_owned).collect();
    debug_assert_eq!(rendered.len(), chapters.len());
    let targets = rewrite_chapters(&mut rendered, |src| {
        if src.contains("://") || src.starts_with("//") || src.starts_with("data:") {
            return None;
        }
        if let Some(name) = image_names.get(src) {
            return Some(name.clone());
        }
        const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
        let decoded = percent_decode_str(src).decode_utf8_lossy();
        let path = base_dir.join(decoded.as_ref());
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        let found = std::fs::metadata(&path)
            .ok()
            .filter(|m| m.is_file() && m.len() <= MAX_IMAGE_BYTES)
            .and_then(|_| {
                let mut bytes = Vec::new();
                std::io::Read::take(File::open(&path).ok()?, MAX_IMAGE_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .ok()?;
                (bytes.len() as u64 <= MAX_IMAGE_BYTES).then_some(bytes)
            })
            .and_then(|bytes| {
                let (media, ext) = match media_type(&ext) {
                    Some(media) => (media, ext),
                    None => sniff_image(&bytes)?,
                };
                Some((media, ext, bytes))
            });
        let Some((media, ext, bytes)) = found else {
            missing.push(src.to_owned());
            return None;
        };
        let name = format!("images/img{:04}.{ext}", images.len() + 1);
        image_names.insert(src.to_owned(), name.clone());
        images.push((name.clone(), media, bytes));
        Some(name)
    });

    let sections: Vec<_> = rendered.iter_mut().map(|chapter| sections(chapter, chapter_level)).collect();

    let front_sequence = |key| fm.get(key).map(Vec::as_slice).unwrap_or_default();
    let (font_css, font_files) = fonts::restore(
        base_dir, front_sequence("font-faces"), front_sequence("font-families"),
        front_sequence("font-print-families"),
    );
    let mut file = crate::util::temporary_output(out)?;
    let mut zip = ZipWriter::new(file.as_file_mut());
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    // The mimetype entry must come first and be uncompressed.
    zip.start_file("mimetype", stored)?;
    zip.write_all(b"application/epub+zip")?;

    zip.start_file("META-INF/container.xml", deflated)?;
    zip.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>
"#,
    )?;

    let uid = format!("urn:uuid:{}", content_uuid(&[&title, md]));
    let (etitle, elang) = (xml_escape(&title), xml_escape(&lang));

    let mut opf = String::new();
    opf.push_str(&format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\" xml:lang=\"{elang}\">\n\
<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
<dc:identifier id=\"uid\">{uid}</dc:identifier>\n\
<dc:title>{etitle}</dc:title>\n\
<dc:language>{elang}</dc:language>\n"
    ));
    for a in authors {
        opf.push_str(&format!("<dc:creator>{}</dc:creator>\n", xml_escape(a)));
    }
    for (key, role) in [("translator", "trl"), ("editor", "edt")] {
        for (index, name) in fm.get(key).into_iter().flatten().enumerate() {
            let id = format!("{key}-{index}");
            opf.push_str(&format!(
                "<dc:contributor id=\"{id}\">{}</dc:contributor>\n\
                 <meta refines=\"#{id}\" property=\"role\" scheme=\"marc:relators\">{role}</meta>\n",
                xml_escape(name)
            ));
        }
    }
    opf.push_str(&format!(
        "<meta property=\"dcterms:modified\">{}</meta>\n</metadata>\n<manifest>\n\
<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n\
<item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>\n\
<item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>\n",
        utc_now_iso()
    ));
    for (i, body) in rendered.iter().enumerate() {
        let wrapped = format!("<body xmlns=\"http://www.w3.org/1999/xhtml\"{EPUB_NS_DECL}>{body}</body>");
        let properties = crate::epubwrite::content_properties(&wrapped);
        opf.push_str(&format!(
            "<item id=\"ch{0}\" href=\"ch{0:04}.xhtml\" media-type=\"application/xhtml+xml\"{1}/>\n",
            i + 1,
            if properties.is_empty() {
                String::new()
            } else {
                format!(" properties=\"{}\"", properties.join(" "))
            }
        ));
    }
    for (index, font) in font_files.iter().enumerate() {
        opf.push_str(&format!(
            "<item id=\"font-{}\" href=\"{}\" media-type=\"{}\"/>\n",
            index + 1, font.path, font.media_type,
        ));
    }
    for (i, (name, mt, _)) in images.iter().enumerate() {
        opf.push_str(&format!(
            "<item id=\"img{}\" href=\"{}\" media-type=\"{}\"/>\n",
            i + 1,
            name,
            mt
        ));
    }
    opf.push_str("</manifest>\n<spine toc=\"ncx\"");
    if let Some(direction) = value("page-progression-direction")
        .as_deref()
        .and_then(page_progression)
    {
        opf.push_str(&format!(" page-progression-direction=\"{direction}\""));
    }
    opf.push_str(">\n");
    for i in 0..chapters.len() {
        opf.push_str(&format!("<itemref idref=\"ch{}\"/>\n", i + 1));
    }
    opf.push_str("</spine>\n</package>\n");
    zip.start_file("OEBPS/content.opf", deflated)?;
    zip.write_all(opf.as_bytes())?;

    let mut nav = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{elang}\">\n\
<head><meta charset=\"utf-8\"/><title>{etitle}</title></head>\n<body>\n\
<nav epub:type=\"toc\" id=\"toc\"><h1>Contents</h1><ol>\n"
    );
    let mut ncx = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\">\n\
<head><meta name=\"dtb:uid\" content=\"{uid}\"/></head>\n\
<docTitle><text>{etitle}</text></docTitle>\n<navMap>\n"
    );
    let mut depth = 0;
    let mut points = 0;
    let mut add = |level: usize, href: &str, label: &str| {
        if level > depth {
            nav.push_str("\n<ol>\n");
        } else if points > 0 {
            nav.push_str("</li>\n");
            ncx.push_str("</navPoint>\n");
            for _ in level..depth {
                nav.push_str("</ol></li>\n");
                ncx.push_str("</navPoint>\n");
            }
        }
        depth = level;
        points += 1;
        nav.push_str(&format!("<li><a href=\"{href}\">{label}</a>"));
        ncx.push_str(&format!(
            "<navPoint id=\"n{points}\" playOrder=\"{points}\"><navLabel><text>{label}</text></navLabel><content src=\"{href}\"/>"
        ));
    };
    for (i, (chapter, sections)) in chapters.iter().zip(&sections).enumerate() {
        let file = chapter_file(i);
        add(0, &file, &xml_escape(&chapter.title));
        let mut parents: Vec<u8> = Vec::new();
        for section in sections {
            parents.retain(|level| *level < section.level);
            parents.push(section.level);
            add(parents.len(), &format!("{file}#{}", section.id), &section.label);
        }
    }
    nav.push_str("</li>\n");
    ncx.push_str("</navPoint>\n");
    for _ in 0..depth {
        nav.push_str("</ol></li>\n");
        ncx.push_str("</navPoint>\n");
    }
    nav.push_str("</ol></nav>\n");
    let mut pages = fm.get("page-list").into_iter().flatten().filter_map(|page| {
        let (id, label) = page.split_once(' ')?;
        let chapter = *targets.get(id)?;
        Some((chapter, id, label))
    }).peekable();
    if pages.peek().is_some() {
        nav.push_str("<nav epub:type=\"page-list\" hidden=\"\"><h2>Pages</h2><ol>\n");
        for (chapter, id, label) in pages {
            nav.push_str(&format!(
                "<li><a href=\"{}#{}\">{}</a></li>\n",
                chapter_file(chapter),
                xml_escape(id),
                xml_escape(label)
            ));
        }
        nav.push_str("</ol></nav>\n");
    }
    nav.push_str("</body>\n</html>\n");
    ncx.push_str("</navMap>\n</ncx>\n");
    zip.start_file("OEBPS/nav.xhtml", deflated)?;
    zip.write_all(nav.as_bytes())?;
    zip.start_file("OEBPS/toc.ncx", deflated)?;
    zip.write_all(ncx.as_bytes())?;
    zip.start_file("OEBPS/style.css", deflated)?;
    zip.write_all(CSS.as_bytes())?;
    zip.write_all(font_css.as_bytes())?;

    for (i, (ch, body)) in chapters.iter().zip(&rendered).enumerate() {
        let epub_namespace = if body.contains("epub:") {
            EPUB_NS_DECL
        } else {
            ""
        };
        let page = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\"{epub_namespace} lang=\"{elang}\">\n\
<head><meta charset=\"utf-8\"/><title>{}</title>\
<link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/></head>\n<body>\n{}</body>\n</html>\n",
            xml_escape(&ch.title),
            body
        );
        zip.start_file(format!("OEBPS/ch{:04}.xhtml", i + 1), deflated)?;
        zip.write_all(page.as_bytes())?;
    }
    for (name, media, bytes) in &images {
        // SVG is text and often contains long, compressible data URIs.
        let compression = if *media == "image/svg+xml" { deflated } else { stored };
        zip.start_file(format!("OEBPS/{name}"), compression)?;
        zip.write_all(bytes)?;
    }
    for font in font_files {
        zip.start_file(format!("OEBPS/{}", font.path), deflated)?;
        zip.write_all(&font.bytes)?;
    }
    zip.finish()?;
    file.publish()?;

    missing.sort();
    missing.dedup();
    Ok(Stats {
        chapters: chapters.len(),
        images: images.len(),
        missing_images: missing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_recognised_by_content() {
        assert_eq!(sniff_image(b"\x89PNG\r\n\x1a\n....").unwrap().0, "image/png");
        assert_eq!(sniff_image(b"\xff\xd8\xff\xe0").unwrap().0, "image/jpeg");
        assert_eq!(sniff_image(b"GIF89a").unwrap().0, "image/gif");
        assert_eq!(sniff_image(b"RIFF\0\0\0\0WEBPVP8 ").unwrap().0, "image/webp");
        assert_eq!(sniff_image(b"<?xml version=\"1.0\"?><svg xmlns=\"x\"/>").unwrap().0, "image/svg+xml");
        assert!(sniff_image(b"plain text").is_none() && sniff_image(b"").is_none());
    }
}
