//! Markdown to EPUB 3 writer.

use crate::mdexport::writing;
use crate::mobi::xhtml::{legacy_html_tag, markdown_body_xhtml};
use crate::util::{content_uuid, page_progression, text_direction, utc_now_iso, xml_escape};
use anyhow::{Context, Result};
use percent_encoding::percent_decode_str;
use pulldown_cmark::{
    html, CowStr, Event, HeadingLevel, Options as MdOptions, Parser, Tag, TagEnd,
};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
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
table{border-collapse:collapse}td,th{border:1px solid #999;padding:var(--bookconv-cell-padding,.3em .6em)}";

struct Chapter {
    title: String,
}

/// Deepest element nesting accepted in one chapter. The XML and HTML parsers
/// that check a chapter recurse once per open element.
const MAX_NESTING: usize = 256;

const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_IMAGES_BYTES: u64 = 512 * 1024 * 1024;
const IMAGE_HEAD_BYTES: u64 = 64 * 1024;

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

fn scalar(value: &str) -> String {
    let value = value.trim();
    if let Some(inner) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        return inner.replace("\\\"", "\"").replace("\\\\", "\\");
    }
    match value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        Some(inner) => inner.replace("''", "'"),
        None => value.to_string(),
    }
}

fn values(value: String) -> Vec<String> {
    if value.trim().is_empty() {
        Vec::new()
    } else {
        vec![value]
    }
}

/// A front matter line that is neither a key nor a list item: blank,
/// a comment, or the indented continuation of the value above it.
fn front_matter_filler(line: &str, first: bool) -> bool {
    if line.trim().is_empty() {
        return !first;
    }
    line.starts_with([' ', '\t', '#'])
}

/// Read the scalars and block sequences used in bookconv front matter.
fn front_matter(md: &str) -> (HashMap<String, Vec<String>>, &str) {
    let mut map = HashMap::new();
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
            return (map, &rest[offset + line.len()..]);
        }
        if let Some(item) = line.trim_start().strip_prefix("- ") {
            if let Some(found) = sequence.as_ref().and_then(|key| map.get_mut(key)) {
                Vec::extend(found, values(scalar(item)));
            }
        } else if let Some((k, v)) = line
            .split_once(':')
            .filter(|(k, _)| !k.trim().is_empty() && !k.trim().contains(char::is_whitespace))
        {
            let key = k.trim().to_lowercase();
            sequence = v.trim().is_empty().then(|| key.clone());
            map.insert(
                key,
                if sequence.is_some() {
                    Vec::new()
                } else {
                    values(scalar(v))
                },
            );
        } else if !front_matter_filler(line, offset == 0) {
            break; // prose between two thematic breaks
        }
        offset += line.len();
    }
    (HashMap::new(), md) // unterminated or not metadata: treat as ordinary text
}

enum LayoutChange {
    Direction(Option<&'static str>),
    Writing(writing::Layout),
}

#[derive(Default)]
struct LayoutScope {
    direction: Option<&'static str>,
    writing: writing::Layout,
}

impl LayoutScope {
    fn change(&mut self, change: LayoutChange) {
        match change {
            LayoutChange::Direction(value) => self.direction = value,
            LayoutChange::Writing(value) => self.writing = value,
        }
    }

    fn open(&self) -> Option<Event<'static>> {
        let mut attributes = String::new();
        if let Some(direction) = self.direction {
            attributes.push_str(&format!(" dir=\"{direction}\""));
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
        .strip_prefix("<!-- bookconv:")?
        .strip_suffix(" -->")?
        .split_once('=')?;
    match key {
        "dir" if value == "default" => Some(LayoutChange::Direction(None)),
        "dir" => text_direction(value).map(|dir| LayoutChange::Direction(Some(dir))),
        "writing" => Some(LayoutChange::Writing(writing::inline(value))),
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

/// Deepest element nesting of `markup`, counted the way an XML parser descends
/// into it or, with `html`, the way the HTML tree builder does. Counting stops
/// just past `MAX_NESTING`.
fn nesting(markup: &str, html: bool) -> usize {
    let mut open: Vec<&str> = Vec::new();
    let mut deepest = 0;
    let mut rest = markup;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let skipped = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<!", ">"), ("<?", ">")]
            .into_iter()
            .find(|(start, _)| rest.starts_with(start));
        if let Some((start, end)) = skipped {
            let inner = &rest[start.len()..];
            rest = inner.find(end).map_or("", |at| &inner[at + end.len()..]);
            continue;
        }
        let closing = rest[1..].starts_with('/');
        let name = &rest[1 + usize::from(closing)..];
        let name = &name[..name
            .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .unwrap_or(name.len())];
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            rest = &rest[1..];
            continue;
        }
        let mut quote = None;
        let mut end = rest.len();
        for (at, byte) in rest.bytes().enumerate().skip(1) {
            match quote {
                Some(mark) if mark == byte => quote = None,
                Some(_) => {}
                None if byte == b'"' || byte == b'\'' => quote = Some(byte),
                None if byte == b'>' => {
                    end = at;
                    break;
                }
                None => {}
            }
        }
        let empty = rest[..end].ends_with('/');
        rest = rest.get(end + 1..).unwrap_or("");
        if closing {
            if !html {
                if open.pop() != Some(name) {
                    break; // not well formed: the XML parser stops here
                }
            } else if let Some(at) = open.iter().rposition(|tag| tag.eq_ignore_ascii_case(name)) {
                open.truncate(at);
            }
            continue;
        }
        let childless = if html {
            VOID.iter().any(|tag| tag.eq_ignore_ascii_case(name))
                || (empty
                    && open.iter().any(|tag| {
                        tag.eq_ignore_ascii_case("svg") || tag.eq_ignore_ascii_case("math")
                    }))
        } else {
            empty
        };
        if !childless {
            open.push(name);
            deepest = deepest.max(open.len());
            if deepest > MAX_NESTING {
                break;
            }
        }
    }
    deepest
}

fn ensure_nesting(chapter: usize, markup: &str, html: bool) -> Result<()> {
    anyhow::ensure!(
        nesting(markup, html) <= MAX_NESTING,
        "chapter {} nests elements more than {MAX_NESTING} levels deep",
        chapter + 1
    );
    Ok(())
}

/// Markdown fragments share a document. EPUB fragments are scoped to each XHTML file.
fn rewrite_chapters(
    bodies: &mut [String],
    mut package_image: impl FnMut(&str) -> Option<String>,
) -> Result<HashMap<String, usize>> {
    let prefix = format!("<body{EPUB_NS_DECL}>");
    let mut targets = HashMap::new();
    let mut own_ids = vec![HashSet::new(); bodies.len()];
    let mut links = Vec::new();
    let mut edits = vec![Vec::new(); bodies.len()];
    for (chapter, body) in bodies.iter_mut().enumerate() {
        let wrapped = format!("{prefix}{body}</body>");
        let repaired;
        let parsed = (nesting(body, false) <= MAX_NESTING)
            .then(|| roxmltree::Document::parse(&wrapped).ok())
            .flatten();
        let doc = match parsed {
            Some(doc) if !needs_html_repair(&doc) => doc,
            _ => {
                ensure_nesting(chapter, body, true)?;
                *body = markdown_body_xhtml(body);
                ensure_nesting(chapter, body, false)?;
                repaired = format!("{prefix}{body}</body>");
                let Ok(doc) = roxmltree::Document::parse(&repaired) else {
                    continue;
                };
                doc
            }
        };
        let mut local_ids = HashSet::new();
        for node in doc.descendants().filter(roxmltree::Node::is_element) {
            if let Some(attr) = node.attribute_node("id") {
                let id = attr.value();
                if local_ids.insert(id) {
                    own_ids[chapter].insert(id.to_owned());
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
    }
    for (chapter, offset, id) in links {
        if let Some(&target) = targets.get(&id) {
            if chapter != target && !own_ids[chapter].contains(&id) {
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
    Ok(targets)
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

/// Whether the markup opens an `svg` element, with or without a namespace prefix.
fn has_svg_element(markup: &[u8]) -> bool {
    markup.windows(3).enumerate().any(|(at, name)| {
        if name != b"svg" {
            return false;
        }
        let before = &markup[..at];
        match before.last() {
            Some(b'<') => true,
            Some(b':') => {
                let prefix = &before[..before.len() - 1];
                let start = prefix
                    .iter()
                    .rposition(|byte| !(byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')))
                    .map_or(0, |index| index + 1);
                start > 0 && start < prefix.len() && prefix[start - 1] == b'<'
            }
            _ => false,
        }
    })
}

/// Media type and extension of an image, judged from its first bytes.
fn sniff_image(head: &[u8]) -> Option<(&'static str, String)> {
    let markup = head
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(head)
        .trim_ascii_start();
    let found = if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("image/png", "png")
    } else if head.starts_with(b"\xff\xd8\xff") {
        ("image/jpeg", "jpg")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        ("image/gif", "gif")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        ("image/webp", "webp")
    } else if markup.starts_with(b"<") && has_svg_element(markup) {
        ("image/svg+xml", "svg")
    } else {
        return None;
    };
    Some((found.0, found.1.to_string()))
}

/// Read an image the document names. Only a regular file inside `root`
/// whose content is an image is read; anything else counts as not found.
fn read_image(
    root: Option<&Path>,
    path: &Path,
    budget: &mut u64,
) -> Result<Option<(&'static str, String, Vec<u8>)>> {
    let (Some(root), Ok(path)) = (root, path.canonicalize()) else {
        return Ok(None);
    };
    if !path.starts_with(root) || !std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file())
    {
        return Ok(None);
    }
    let Ok(file) = File::open(&path) else {
        return Ok(None);
    };
    let Some(size) = file.metadata().ok().filter(|meta| meta.is_file()).map(|meta| meta.len())
    else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    let mut file = file.take(MAX_IMAGE_BYTES + 1);
    if file.by_ref().take(IMAGE_HEAD_BYTES).read_to_end(&mut bytes).is_err() {
        return Ok(None);
    }
    let Some((media, ext)) = sniff_image(&bytes) else {
        return Ok(None);
    };
    anyhow::ensure!(
        size <= MAX_IMAGE_BYTES,
        "image {} is larger than {} MiB",
        path.display(),
        MAX_IMAGE_BYTES >> 20
    );
    file.read_to_end(&mut bytes)
        .with_context(|| format!("cannot read image {}", path.display()))?;
    let length = bytes.len() as u64;
    anyhow::ensure!(
        length <= MAX_IMAGE_BYTES,
        "image {} is larger than {} MiB",
        path.display(),
        MAX_IMAGE_BYTES >> 20
    );
    anyhow::ensure!(
        length <= *budget,
        "the images of this document are larger than {} MiB together",
        MAX_IMAGES_BYTES >> 20
    );
    *budget -= length;
    Ok(Some((media, ext, bytes)))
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
    let given = |option: &Option<String>| option.clone().filter(|text| !text.trim().is_empty());
    let md_opts = MdOptions::ENABLE_TABLES
        | MdOptions::ENABLE_STRIKETHROUGH
        | MdOptions::ENABLE_FOOTNOTES
        | MdOptions::ENABLE_HEADING_ATTRIBUTES;
    let events: Vec<_> = Parser::new_ext(text, md_opts).collect();
    anyhow::ensure!(!events.is_empty(), "the Markdown file has no content");
    let headings = headings(&events);
    let first_h1 = headings
        .iter()
        .find(|(_, level, title)| *level == HeadingLevel::H1 && !title.trim().is_empty())
        .map(|(_, _, title)| title.clone());
    let title = given(&opts.title)
        .or_else(|| value("title"))
        .or(first_h1)
        .unwrap_or_else(|| fallback_title.to_string());
    let authors = opts
        .author
        .as_ref()
        .filter(|author| !author.trim().is_empty())
        .map(std::slice::from_ref)
        .or_else(|| fm.get("author").map(Vec::as_slice))
        .unwrap_or_default();
    let lang = given(&opts.language)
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
            let title = if heading.trim().is_empty() {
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
    let mut marker = "<!--bookconv-chapter-break-->".to_owned();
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
    let has_layout = text.contains("<!-- bookconv:dir=") || text.contains("<!-- bookconv:writing=");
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
    let mut rendered: Vec<_> = rendered.split(&marker).map(str::to_owned).collect();
    debug_assert_eq!(rendered.len(), chapters.len());
    let base_dir = if base_dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        base_dir
    };
    let image_root = base_dir.canonicalize().ok();
    let mut image_budget = MAX_IMAGES_BYTES;
    let mut image_failure = None;
    let targets = rewrite_chapters(&mut rendered, |src| {
        if src.contains("://") || src.starts_with("//") || src.starts_with("data:") {
            return None;
        }
        if let Some(name) = image_names.get(src) {
            return Some(name.clone());
        }
        let decoded = percent_decode_str(src).decode_utf8_lossy();
        let path = base_dir.join(decoded.as_ref());
        let found = read_image(image_root.as_deref(), &path, &mut image_budget)
            .unwrap_or_else(|error| {
                image_failure.get_or_insert(error);
                None
            });
        let Some((media, ext, bytes)) = found else {
            missing.push(src.to_owned());
            return None;
        };
        let name = format!("images/img{:04}.{ext}", images.len() + 1);
        image_names.insert(src.to_owned(), name.clone());
        images.push((name.clone(), media, bytes));
        Some(name)
    })?;
    if let Some(error) = image_failure {
        return Err(error);
    }

    let file = File::create(out).with_context(|| format!("cannot create {}", out.display()))?;
    let mut zip = ZipWriter::new(file);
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
    for (i, ch) in chapters.iter().enumerate() {
        let t = xml_escape(&ch.title);
        nav.push_str(&format!(
            "<li><a href=\"ch{:04}.xhtml\">{}</a></li>\n",
            i + 1,
            t
        ));
        ncx.push_str(&format!(
            "<navPoint id=\"n{0}\" playOrder=\"{0}\"><navLabel><text>{1}</text></navLabel>\
<content src=\"ch{0:04}.xhtml\"/></navPoint>\n",
            i + 1,
            t
        ));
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
    zip.finish()?;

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
        assert_eq!(sniff_image(b"<s:svg xmlns:s=\"x\"/>").unwrap().0, "image/svg+xml");
        assert!(sniff_image(b"<p>not:svg</p>").is_none());
        assert!(sniff_image(b"plain text").is_none() && sniff_image(b"").is_none());
    }
}
