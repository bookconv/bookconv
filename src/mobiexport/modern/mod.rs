//! Preserve EPUB documents and local resource relationships in standalone KF8.

mod css;
mod font_sources;
mod narration;
mod woff;

use super::{container::Metadata, destination, index::Heading, kf8, metadata, reading_order, Destination};
use crate::epub::{insert_page_anchors, parse_xml, Book};
use crate::epubwrite::pages::marker_label;
use crate::htmlz::{cover_id, navigation};
use crate::util::{raster_type, xml_escape};
use anyhow::{ensure, Context, Result};
use flate2::{write::ZlibEncoder, Compression};
use roxmltree::{Document, Node};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::ops::Range;
use std::path::Path;
use url::Url;

const MEMBER_LIMIT: usize = 32 << 20;
const TOTAL_LIMIT: usize = 128 << 20;
const SVG: &str = "http://www.w3.org/2000/svg";
const XHTML: &str = "http://www.w3.org/1999/xhtml";

#[derive(Default)]
struct Assets {
    flows: Vec<(String, String, Vec<u8>)>,
    resources: Vec<Vec<u8>>,
    urls: HashMap<String, String>,
    font_formats: HashMap<String, &'static str>,
    unavailable_fonts: HashSet<String>,
    cover: Option<u32>,
}

fn font_record(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut font = b"FONT".to_vec();
    for value in [bytes.len() as u32, 1, 24, 0, 0] {
        font.extend_from_slice(&value.to_be_bytes());
    }
    let mut compressor = ZlibEncoder::new(font, Compression::fast());
    compressor.write_all(bytes)?;
    Ok(compressor.finish()?)
}

fn media_record(payload: Vec<u8>, mime: &str) -> Option<(Vec<u8>, &'static str)> {
    let video = mime.starts_with("video/");
    let (_, detected) = crate::mobi::embedded_media_type(video, &payload)?;
    if detected != mime {
        return None;
    }
    let mut record = Vec::with_capacity(payload.len() + 12);
    record.extend_from_slice(if video { b"VIDE" } else { b"AUDI" });
    record.extend_from_slice(&12u32.to_be_bytes());
    record.extend_from_slice(&[0; 4]);
    record.extend(payload);
    Some((record, detected))
}

impl Assets {
    fn read(book: &mut Book, cover: Option<&str>) -> Result<Self> {
        let mut out = Self::default();
        let mut total = 0;
        let mut artwork = super::artwork::ArtworkBudget::default();
        for item in 0..book.manifest.len() {
            let path = book.manifest[item].path.clone();
            let media_type = book.manifest[item].media_type.clone();
            let mime = media_type.as_str();
            if path.contains(':') {
                continue;
            }
            let caption = matches!(mime, "text/vtt" | "application/ttml+xml");
            let flow = caption || matches!(mime, "text/css" | "image/svg+xml");
            let audiovisual = matches!(mime, "audio/mpeg" | "audio/mp4" | "video/mp4" | "video/webm");
            let font = mime.starts_with("font/")
                || matches!(
                    mime,
                    "application/vnd.ms-opentype"
                        | "application/x-font-ttf"
                        | "application/font-sfnt"
                        | "application/font-woff"
                        | "application/font-woff2"
                );
            if !(flow || font || audiovisual || mime.starts_with("image/")) || out.urls.contains_key(&path) {
                continue;
            }
            let mut bytes = book.read_bytes_limited(&path, MEMBER_LIMIT)?;
            total += bytes.len();
            ensure!(total <= TOTAL_LIMIT, "AZW3 resources exceed the size limit");
            if flow {
                if caption && std::str::from_utf8(&bytes).is_err() {
                    continue;
                }
                let number = kf8::base32(out.flows.len() + 1, 4);
                out.urls
                    .insert(path.clone(), format!("kindle:flow:{number}?mime={mime}"));
                out.flows.push((path, media_type, bytes));
                continue;
            }
            let mut rewritten_font = false;
            let (record, media) = if font {
                out.unavailable_fonts.insert(path.clone());
                if !book.restore_font(&path, &mut bytes) {
                    continue;
                }
                if matches!(bytes.get(..4), Some(b"wOFF" | b"wOF2")) {
                    let limit = MEMBER_LIMIT.min(TOTAL_LIMIT - total + bytes.len());
                    let Some(sfnt) = woff::unpack(&bytes, limit) else {
                        continue;
                    };
                    total += sfnt.len().saturating_sub(bytes.len());
                    bytes = sfnt;
                    rewritten_font = true;
                }
                match bytes.get(..4) {
                    Some(b"OTTO") => (font_record(&bytes)?, "application/x-font-otf"),
                    Some(b"\0\x01\0\0" | b"true") => {
                        (font_record(&bytes)?, "application/x-font-ttf")
                    }
                    _ => continue,
                }
            } else if audiovisual {
                let Some(record) = media_record(bytes, mime) else {
                    continue;
                };
                record
            } else if let Some((ext, media)) = raster_type(&bytes) {
                if ext == "webp" {
                    let limit = MEMBER_LIMIT.min(TOTAL_LIMIT - total + bytes.len());
                    let Some(png) = artwork.webp_png(&bytes, limit) else { continue };
                    total += png.len().saturating_sub(bytes.len());
                    (png, "image/png")
                } else {
                    (bytes, media)
                }
            } else {
                continue;
            };
            if cover == Some(path.as_str()) && !font && !audiovisual {
                out.cover = Some(out.resources.len() as u32);
            }
            let number = kf8::base32(out.resources.len() + 1, 4);
            let url = format!("kindle:embed:{number}?mime={media}");
            if rewritten_font {
                let format = if media == "application/x-font-otf" { "opentype" } else { "truetype" };
                out.font_formats.insert(url.clone(), format);
            }
            out.urls.insert(path, url);
            out.resources.push(record);
        }
        out.unavailable_fonts.retain(|path| !out.urls.contains_key(path));
        Ok(out)
    }

    fn url(&self, base: &str, href: &str) -> Option<String> {
        if href.starts_with('#') || href.is_empty() {
            return None;
        }
        let target = destination(base, href)?;
        self.urls.get(&target.path).cloned()
    }

    fn css_url(&self, base: &str, href: &str) -> Option<(String, Option<&'static str>)> {
        let url = self.url(base, href)?;
        let format = self.font_formats.get(&url).copied();
        Some((url, format))
    }

    fn stylesheet(&self, path: &str, source: &str) -> String {
        if self.unavailable_fonts.is_empty() {
            return css::rewrite(source, &|href| self.css_url(path, href));
        }
        let available = font_sources::prune(source, &|href| {
            destination(path, href).is_some_and(|target| self.unavailable_fonts.contains(&target.path))
        });
        css::rewrite(&available, &|href| self.css_url(path, href))
    }
}

struct Patch {
    range: Range<usize>,
    value: String,
    link: Option<Destination>,
}

impl Patch {
    fn text(range: Range<usize>, value: String) -> Self {
        Self {
            range,
            value,
            link: None,
        }
    }
}

struct SvgStylesheet {
    instruction: Patch,
    link: String,
}

fn svg_stylesheets(document: &Document<'_>, path: &str, assets: &Assets) -> Vec<SvgStylesheet> {
    let mut sheets = Vec::new();
    let root = document.root_element();
    if !root.has_tag_name((SVG, "svg")) {
        return sheets;
    }
    for node in root.prev_siblings() {
        let Some(attributes) = node
            .pi()
            .filter(|pi| pi.target == "xml-stylesheet")
            .and_then(|pi| pi.value)
        else {
            continue;
        };
        const PREFIX: &str = "<sheet ";
        let xml = format!("{PREFIX}{attributes}/>");
        let Ok(record) = Document::parse(&xml) else {
            continue;
        };
        let sheet = record.root_element();
        if sheet.attribute("type").is_some_and(|mime| !mime.eq_ignore_ascii_case("text/css")) {
            continue;
        }
        let Some(href) = sheet.attribute_node("href") else {
            continue;
        };
        let Some(url) = assets.url(path, href.value()).filter(|url| url.ends_with("?mime=text/css")) else {
            continue;
        };

        // Preserve the processing instruction when the SVG is used as a standalone flow.
        let range = href.range_value();
        let before = &attributes[..range.start - PREFIX.len()];
        let after = &attributes[range.end - PREFIX.len()..];
        let instruction = Patch::text(node.range(), format!("<?xml-stylesheet {before}{url}{after}?>"));

        // The spine SVG is embedded in XHTML, where its original prolog is unavailable.
        let relation = if sheet.attribute("alternate") == Some("yes") {
            "alternate stylesheet"
        } else {
            "stylesheet"
        };
        let mut link = format!("<link rel=\"{relation}\" type=\"text/css\" href=\"{url}\"");
        for name in ["media", "title"] {
            if let Some(value) = sheet.attribute(name) {
                link.push_str(&format!(" {name}=\"{}\"", xml_escape(value)));
            }
        }
        link.push_str("/>");
        sheets.push(SvgStylesheet { instruction, link });
    }
    sheets.reverse();
    sheets
}

struct Rewritten {
    text: String,
    checkpoints: Vec<(usize, usize)>,
    links: Vec<(usize, Destination)>,
}

impl Rewritten {
    fn apply(source: &str, mut patches: Vec<Patch>) -> Self {
        patches.sort_by_key(|patch| patch.range.start);
        let mut out = Self {
            text: String::with_capacity(source.len()),
            checkpoints: vec![(0, 0)],
            links: Vec::new(),
        };
        let mut from = 0;
        for patch in patches {
            debug_assert!(patch.range.start >= from);
            out.text.push_str(&source[from..patch.range.start]);
            if let Some(target) = patch.link {
                out.links.push((out.text.len(), target));
            }
            out.text.push_str(&patch.value);
            from = patch.range.end;
            out.checkpoints.push((from, out.text.len()));
        }
        out.text.push_str(&source[from..]);
        out
    }

    fn offset(&self, original: usize) -> usize {
        let i = self.checkpoints.partition_point(|&(at, _)| at <= original) - 1;
        let (before, after) = self.checkpoints[i];
        after + original - before
    }
}

fn inner(source: &str, node: Node<'_, '_>) -> Option<Range<usize>> {
    let range = node.range();
    let from = node
        .attributes()
        .next_back()
        .map_or(range.start, |attr| attr.range().end);
    let open = source[from..range.end].find('>')? + from + 1;
    let close = source[open..range.end].rfind("</")? + open;
    Some(open..close)
}

fn patches(
    source: &str,
    document: &Document<'_>,
    path: &str,
    assets: &Assets,
    pages: &HashMap<String, usize>,
) -> Vec<Patch> {
    let mut patches = Vec::new();
    let remote_base = document
        .root_element()
        .children()
        .find(|node| node.has_tag_name((XHTML, "head")))
        .and_then(|head| {
            head.children()
                .filter(|node| node.has_tag_name((XHTML, "base")))
                .find_map(|node| node.attribute("href"))
        })
        .and_then(|href| Url::parse(href.trim()).ok())
        .filter(|url| matches!(url.scheme(), "http" | "https"));
    let mut skip_until = 0;
    for node in document.descendants().filter(Node::is_element) {
        if node.range().start < skip_until {
            continue;
        }
        let tag = node.tag_name().name();
        if matches!(tag, "script" | "base") {
            skip_until = node.range().end;
            patches.push(Patch::text(node.range(), String::new()));
            continue;
        }
        if tag == "style" {
            if let Some(range) = inner(source, node) {
                let value = node
                    .children()
                    .filter(Node::is_text)
                    .filter_map(|node| node.text())
                    .collect::<String>();
                let rewritten = assets.stylesheet(path, &value);
                if rewritten != value {
                    patches.push(Patch::text(range, xml_escape(&rewritten)));
                }
            }
        }
        for attribute in node.attributes() {
            let value = attribute.value();
            let key = attribute.name();
            let range = attribute.range_value();
            if key.starts_with("on") && key != "once" {
                patches.push(Patch::text(attribute.range(), String::new()));
                continue;
            }
            if key == "href" && tag == "a" {
                if let Some(target) =
                    destination(path, value).filter(|target| pages.contains_key(&target.path))
                {
                    patches.push(Patch {
                        range,
                        value: kf8::position(0, 0),
                        link: Some(target),
                    });
                    continue;
                }
                // Local chapter and resource links still belong to the book.
                // Resolve the remaining relative anchors before dropping the HTML base.
                let href = value.trim();
                if let Some(base) = &remote_base {
                    if !href.is_empty()
                        && !href.starts_with('#')
                        && Url::parse(href).is_err()
                        && assets.url(path, href).is_none()
                    {
                        if let Ok(absolute) = base.join(href) {
                            let escaped = xml_escape(absolute.as_str()).replace('\'', "&apos;");
                            patches.push(Patch::text(range, escaped));
                            continue;
                        }
                    }
                }
            }
            let rewritten = match key {
                "href" | "src" | "poster" | "data" => assets.url(path, value),
                "style" | "fill" | "stroke" | "filter" | "clip-path" | "mask" | "marker-start"
                | "marker-mid" | "marker-end"
                    if value.contains('(') =>
                {
                    Some(css::rewrite(value, &|href| assets.css_url(path, href)))
                }
                _ => None,
            };
            if let Some(rewritten) = rewritten.filter(|new| new != value) {
                patches.push(Patch::text(
                    range,
                    xml_escape(&rewritten).replace('\'', "&apos;"),
                ));
            }
        }
    }
    patches
}

struct Packed {
    text: String,
    chapters: Vec<kf8::Chapter>,
    targets: HashMap<Destination, (usize, usize)>,
    links: Vec<(usize, Destination)>,
    page_markers: Option<Vec<(usize, String)>>,
}

impl Packed {
    fn new(collect_page_markers: bool) -> Self {
        Self {
            text: String::new(),
            chapters: Vec::new(),
            targets: HashMap::new(),
            links: Vec::new(),
            page_markers: collect_page_markers.then(Vec::new),
        }
    }

    fn add(
        &mut self,
        source: &str,
        path: &str,
        assets: &Assets,
        pages: &HashMap<String, usize>,
    ) -> Result<()> {
        let document =
            parse_xml(source).context("reading-order document is not well-formed XML")?;
        let svg = document.root_element().has_tag_name((SVG, "svg"));
        let body = document
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "body");
        let bounds = if svg {
            document.root_element().range()
        } else {
            body.and_then(|body| inner(source, body))
                .context("EPUB chapter has no body")?
        };
        let number = self.chapters.len();
        let aid = kf8::base32(number, 4);
        let mut edits = patches(source, &document, path, assets, pages);
        if let Some(body) = body {
            if body.attribute("aid").is_none() {
                edits.push(Patch::text(
                    bounds.start - 1..bounds.start - 1,
                    format!(" aid=\"{aid}\""),
                ));
            }
        }
        let rewritten = Rewritten::apply(source, edits);
        let start = rewritten.offset(bounds.start);
        let end = rewritten.offset(bounds.end);
        let svg_head = svg.then(|| {
            let sheets: String = svg_stylesheets(&document, path, assets)
                .into_iter()
                .map(|sheet| sheet.link)
                .collect();
            format!("<html xmlns=\"{XHTML}\"><head><title>Illustration</title>{sheets}</head><body aid=\"{aid}\">")
        });
        let content_start = self.text.len() + svg_head.as_ref().map_or(start, String::len);
        let mut markers = self
            .page_markers
            .as_mut()
            .filter(|_| source.contains("pagebreak"));
        self.targets
            .entry(Destination {
                path: path.to_owned(),
                fragment: String::new(),
            })
            .or_insert((number, 0));
        for node in document.descendants().filter(Node::is_element) {
            let original = node.range().start;
            if bounds.contains(&original) {
                let offset = rewritten.offset(original).saturating_sub(start);
                if let Some(markers) = &mut markers {
                    if let Some(label) = marker_label(node) {
                        markers.push((content_start + offset, label));
                    }
                }
                if let Some(id) = node.attribute("id").or_else(|| node.attribute("name")) {
                    self.targets
                        .entry(Destination {
                            path: path.to_owned(),
                            fragment: id.to_owned(),
                        })
                        .or_insert((number, offset));
                }
            }
        }
        let chapter_start = self.text.len();
        if let Some(head) = svg_head {
            self.text.push_str(&head);
        } else {
            self.text.push_str(&rewritten.text[..start]);
        }
        let insert = self.text.len();
        if svg {
            self.text.push_str("</body></html>");
        } else {
            self.text.push_str(&rewritten.text[end..]);
        }
        let fragment_start = self.text.len();
        self.text.push_str(&rewritten.text[start..end]);
        for (at, target) in rewritten.links {
            if (start..end).contains(&at) {
                self.links.push((fragment_start + at - start, target));
            } else if !svg {
                let at = if at < start { at } else { at - (end - start) };
                self.links.push((chapter_start + at, target));
            }
        }
        self.chapters.push(kf8::Chapter {
            start: chapter_start,
            skeleton: fragment_start - chapter_start,
            insert,
            fragment: end - start,
        });
        ensure!(
            self.text.len() <= TOTAL_LIMIT,
            "AZW3 chapter content exceeds the size limit"
        );
        Ok(())
    }

    fn target(&self, target: &Destination) -> Option<(usize, usize)> {
        self.targets.get(target).copied().or_else(|| {
            self.targets
                .get(&Destination {
                    path: target.path.clone(),
                    fragment: String::new(),
                })
                .copied()
        })
    }

    fn finish_links(&mut self) {
        for (position, target) in &self.links {
            if let Some((fragment, offset)) = self.target(target) {
                let uri = kf8::position(fragment, offset);
                self.text
                    .replace_range(*position..*position + uri.len(), &uri);
            }
        }
    }
}

pub(super) fn export(input: &Path, output: &Path) -> Result<String> {
    let mut book = Book::open(input)?;
    let package_path = book.package_path.clone();
    let raw_package = book.read_bytes_limited(&package_path, MEMBER_LIMIT)?;
    let package = crate::plain::decode(&raw_package)?;
    let package = parse_xml(&package).context("cannot read EPUB package for AZW3 export")?;
    let spine = reading_order(&book);
    ensure!(
        !spine.is_empty(),
        "EPUB has no readable documents for AZW3 export"
    );
    ensure!(spine.len() <= u16::MAX as usize, "too many AZW3 chapters");
    let pages = spine
        .iter()
        .enumerate()
        .rev()
        .map(|(i, page)| (page.path.clone(), i))
        .collect();
    let cover = cover_id(&package)
        .and_then(|id| book.manifest.iter().find(|item| item.id == id))
        .map(|item| item.path.clone());
    let assets = Assets::read(&mut book, cover.as_deref())?;
    let toc = navigation(&mut book, &package, destination);
    let title = book
        .title
        .as_deref()
        .filter(|title| !title.is_empty())
        .or_else(|| input.file_stem().and_then(|stem| stem.to_str()))
        .unwrap_or("Untitled")
        .to_owned();
    let language = book.language.clone().unwrap_or_else(|| "und".into());
    let mut metadata = metadata(&book, &package, &title, &language);
    if let Some(number) = assets.cover {
        metadata.push((201, number.to_be_bytes().to_vec()));
        metadata.push((203, 0u32.to_be_bytes().to_vec()));
    }
    let mut print_pages = book.print_pages();
    let text_points = book.page_text_points(&print_pages);
    let mut packed = Packed::new(print_pages.is_empty());
    for (i, page) in spine.iter().enumerate() {
        let path = &page.path;
        let bytes;
        let source = if page.raster {
            let number = i + 1;
            let url = assets.urls.get(path)
                .with_context(|| format!("unsupported AZW3 spine image {path}"))?;
            let url = xml_escape(url);
            Cow::Owned(format!(
                "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>Page {number}</title></head><body><p style=\"text-align:center;margin:0\"><img src=\"{url}\" alt=\"Page {number}\" style=\"max-width:100%;height:auto\"/></p></body></html>"
            ))
        } else {
            bytes = book.read_bytes_limited(path, MEMBER_LIMIT)?;
            crate::plain::decode(&bytes)?
        };
        let source = match text_points.get(path) {
            Some(points) => insert_page_anchors(&source, path, points, &mut print_pages),
            None => source,
        };
        packed
            .add(&source, path, &assets, &pages)
            .with_context(|| format!("cannot convert EPUB chapter {path}"))?;
    }
    packed.finish_links();

    let mut native_pages = packed.page_markers.take().unwrap_or_else(|| {
        print_pages
            .into_iter()
            .filter_map(|page| {
                // A missing fragment must not redirect a print page to the chapter start.
                let &(chapter, offset) = packed.targets.get(&page.target)?;
                Some((packed.chapters[chapter].insert + offset, page.label))
            })
            .collect()
    });
    native_pages.sort_by_key(|(offset, _)| *offset);

    let mut headings = Vec::new();
    let mut destinations = Vec::new();
    let mut maximum_depth = 0;
    for (label, target, depth) in toc {
        if let Some((fragment, offset)) = packed.target(&target) {
            let depth = depth.min(maximum_depth);
            maximum_depth = depth + 1;
            headings.push(Heading {
                label,
                offset: packed.chapters[fragment].insert + offset,
                depth,
            });
            destinations.push((fragment, offset));
        }
    }
    if headings.is_empty() {
        for (n, chapter) in packed.chapters.iter().enumerate() {
            let label = if spine.len() == 1 {
                title.clone()
            } else {
                format!("Part {}", n + 1)
            };
            headings.push(Heading {
                label,
                offset: chapter.insert,
                depth: 0,
            });
            destinations.push((n, 0));
        }
    }

    let mut starts = vec![0];
    for (path, media, bytes) in &assets.flows {
        starts.push(packed.text.len());
        if matches!(media.as_str(), "text/vtt" | "application/ttml+xml") {
            packed.text.push_str(std::str::from_utf8(bytes)?);
        } else if media == "text/css" {
            let source = crate::plain::decode(bytes)?;
            packed
                .text
                .push_str(&assets.stylesheet(path, &source));
        } else {
            let source = crate::plain::decode(bytes)?;
            let document =
                parse_xml(&source).with_context(|| format!("invalid EPUB SVG {path}"))?;
            let mut edits = patches(&source, &document, path, &assets, &HashMap::new());
            edits.extend(svg_stylesheets(&document, path, &assets).into_iter().map(|sheet| sheet.instruction));
            packed.text.push_str(&Rewritten::apply(&source, edits).text);
        }
        ensure!(
            packed.text.len() <= TOTAL_LIMIT,
            "AZW3 content exceeds the size limit"
        );
    }
    if let Some(flow) = narration::flow(&mut book, &package, &packed, &assets) {
        starts.push(packed.text.len());
        packed.text.push_str(&flow);
        ensure!(
            packed.text.len() <= TOTAL_LIMIT,
            "AZW3 content exceeds the size limit"
        );
    }
    kf8::write(
        output,
        kf8::Content {
            text: &packed.text,
            chapters: &packed.chapters,
            flow_starts: &starts,
            headings: &headings,
            destinations: &destinations,
            pages: &native_pages,
            resources: &assets.resources,
        },
        Metadata {
            title: &title,
            language: &language,
            entries: metadata,
        },
    )?;
    Ok(format!(
        "{} chapters, {} resources, {} styles or SVG flows",
        spine.len(),
        assets.resources.len(),
        assets.flows.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_off_book_anchors_before_removing_the_html_base() {
        let source = r##"<html xmlns="http://www.w3.org/1999/xhtml"><head>
            <base target="_blank"/><base href="https://example.org/wiki/title"/>
            <base href="https://ignored.example/"/></head><body id="main">
            <a href="/wiki/edit?a=1&amp;b=2">web</a>
            <a href="//other.example/path">protocol-relative</a>
            <a href="https://explicit.example/path">explicit</a>
            <a href="next.xhtml#target">next</a><a href="#main">local</a>
            </body></html>"##;
        let source_doc = parse_xml(source).unwrap();
        let pages = HashMap::from([("book/first.xhtml".into(), 0), ("book/next.xhtml".into(), 1)]);
        let edits = patches(source, &source_doc, "book/first.xhtml", &Assets::default(), &pages);
        let rewritten = Rewritten::apply(source, edits);
        assert!(!rewritten.text.contains("<base"));
        assert!(rewritten.text.contains("https://example.org/wiki/edit?a=1&amp;b=2"));
        assert!(rewritten.text.contains("https://other.example/path"));
        assert!(rewritten.text.contains("https://explicit.example/path"));
        assert_eq!(rewritten.links.len(), 2);
        assert_eq!(rewritten.links[0].1.path, "book/next.xhtml");
        assert_eq!(rewritten.links[0].1.fragment, "target");
        assert_eq!(rewritten.links[1].1.path, "book/first.xhtml");
        assert_eq!(rewritten.links[1].1.fragment, "main");
    }

    #[test]
    fn svg_stylesheets_keep_order_and_preferences_in_both_representations() {
        let source = r#"<?xml-stylesheet href="../css/a.css" type="text/css" media="screen"?>
            <?xml-stylesheet title="Dark &amp; blue" href='../css/b.css' alternate='yes'?>
            <?xml-stylesheet href="../css/missing.css"?>
            <?xml-stylesheet href="../css/a.css" type="text/xsl"?>
            <svg xmlns="http://www.w3.org/2000/svg"><title>Drawing</title></svg>
            <?xml-stylesheet href="../css/a.css"?>"#;
        let assets = Assets {
            urls: HashMap::from([
                ("css/a.css".into(), "kindle:flow:0001?mime=text/css".into()),
                ("css/b.css".into(), "kindle:flow:0002?mime=text/css".into()),
            ]),
            ..Assets::default()
        };
        let path = "svg/page.svg";
        let mut packed = Packed::new(false);
        packed.add(source, path, &assets, &HashMap::new()).unwrap();
        let head = packed.text.split_once("</head>").unwrap().0;
        assert!(head.ends_with(concat!(
            "<link rel=\"stylesheet\" type=\"text/css\" href=\"kindle:flow:0001?mime=text/css\" media=\"screen\"/>",
            "<link rel=\"alternate stylesheet\" type=\"text/css\" href=\"kindle:flow:0002?mime=text/css\" title=\"Dark &amp; blue\"/>"
        )));
        let document = parse_xml(source).unwrap();
        let edits = svg_stylesheets(&document, path, &assets)
            .into_iter()
            .map(|sheet| sheet.instruction)
            .collect();
        let standalone = Rewritten::apply(source, edits).text;
        assert!(standalone.contains("href=\"kindle:flow:0001?mime=text/css\" type=\"text/css\" media=\"screen\""));
        assert!(standalone.contains("title=\"Dark &amp; blue\" href='kindle:flow:0002?mime=text/css' alternate='yes'"));
        assert!(standalone.contains("href=\"../css/missing.css\""));
        assert!(standalone.contains("href=\"../css/a.css\" type=\"text/xsl\""));
        assert!(standalone.ends_with("<?xml-stylesheet href=\"../css/a.css\"?>"));
    }
}
