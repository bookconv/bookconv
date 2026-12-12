//! FictionBook 2 files and single-book FB2 ZIP archives.

use crate::md2epub::Options;
use crate::publication::{Part, Publication, PublicationMetadata, Resource, Style, TocEntry};
use crate::util::xml_escape;
use anyhow::{ensure, Context, Result};
use base64::prelude::{Engine, BASE64_STANDARD};
use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, UTF_8};
use percent_encoding::percent_decode_str;
use roxmltree::{Document, Node, NodeId, ParsingOptions};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;
use zip::ZipArchive;

const NS: &str = "http://www.gribuser.ru/xml/fictionbook/2.0";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const MAX_SOURCE: u64 = 96 * 1024 * 1024;
const MAX_DEPTH: usize = 100;
const CSS: &str = "img { max-width: 100%; height: auto; }\n.cover { text-align: center; }\n.block-image, .stanza { margin: 1em 0; }\n.verse { margin: 0; padding-left: 1.5em; text-indent: -1.5em; }\n.attribution { text-align: end; }\ntable { border-collapse: collapse; }\nth, td { border: 1px solid; padding: 0.25em; }\n";

type Element<'a, 'input> = Node<'a, 'input>;

fn elements<'a, 'input>(node: Element<'a, 'input>) -> impl Iterator<Item = Element<'a, 'input>> {
    node.children().filter(|child| child.is_element())
}

fn child<'a, 'input>(node: Element<'a, 'input>, name: &str) -> Option<Element<'a, 'input>> {
    elements(node).find(|child| child.has_tag_name(name))
}

fn label(node: Element<'_, '_>) -> String {
    fn append(node: Element<'_, '_>, text: &mut String) {
        for fragment in node.children() {
            if fragment.is_text() {
                text.push_str(fragment.text().unwrap_or_default());
            } else if fragment.is_element() {
                if fragment.has_tag_name("p") && !text.is_empty() {
                    text.push(' ');
                }
                append(fragment, text);
            }
        }
    }
    let mut text = String::new();
    append(node, &mut text);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn check_depth(node: Element<'_, '_>, depth: usize) -> Result<()> {
    ensure!(
        depth <= MAX_DEPTH,
        "FB2 XML nesting exceeds {MAX_DEPTH} levels"
    );
    for child in elements(node) {
        check_depth(child, depth + 1)?;
    }
    Ok(())
}

fn field(node: Option<Element<'_, '_>>, name: &str) -> Option<String> {
    child(node?, name)
        .map(label)
        .filter(|text| !text.is_empty())
}

fn person(node: Element<'_, '_>) -> Option<String> {
    let name = ["first-name", "middle-name", "last-name"]
        .into_iter()
        .filter_map(|name| field(Some(node), name))
        .collect::<Vec<_>>()
        .join(" ");
    if name.is_empty() {
        field(Some(node), "nickname")
    } else {
        Some(name)
    }
}

fn href<'a>(node: Element<'a, '_>) -> Option<&'a str> {
    node.attribute((XLINK, "href"))
        .or_else(|| node.attribute("href"))
}

fn reference(url: &str) -> Option<std::borrow::Cow<'_, str>> {
    percent_decode_str(url.strip_prefix('#')?)
        .decode_utf8()
        .ok()
}

fn read_limited(reader: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(MAX_SOURCE + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_SOURCE,
        "FB2 source exceeds 96 MiB"
    );
    Ok(bytes)
}

fn read_archive(file: impl Read + Seek) -> Result<Vec<u8>> {
    let mut archive = ZipArchive::new(file).context("invalid FB2 ZIP archive")?;
    let name = {
        let mut entries = archive.file_names().filter(|name| {
            !name.starts_with("__MACOSX/")
                && Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("fb2"))
        });
        let name = entries
            .next()
            .context("FB2 ZIP archive contains no .fb2 file")?;
        ensure!(
            entries.next().is_none(),
            "FB2 ZIP archive contains more than one .fb2 file"
        );
        name.to_owned()
    };
    let member = archive.by_name(&name)?;
    read_limited(member)
}

fn decode_xml(bytes: &[u8]) -> Result<std::borrow::Cow<'_, str>> {
    let (encoding, offset) = if let Some(bom) = Encoding::for_bom(bytes) {
        bom
    } else if bytes.starts_with(&[0, b'<']) {
        (UTF_16BE, 0)
    } else if bytes.starts_with(&[b'<', 0]) {
        (UTF_16LE, 0)
    } else {
        let declaration = bytes.get(..bytes.len().min(512)).unwrap_or_default();
        let declared = declaration.strip_prefix(b"<?xml").and_then(|header| {
            let end = header.windows(2).position(|pair| pair == b"?>")?;
            let header = std::str::from_utf8(&header[..end]).ok()?;
            let (_, assignment) = header.split_once("encoding")?;
            let value = assignment.trim_start().strip_prefix('=')?.trim_start();
            let quote = value.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
            value[1..].split_once(quote).map(|pair| pair.0)
        });
        let encoding = match declared {
            Some(name) => Encoding::for_label_no_replacement(name.as_bytes())
                .with_context(|| format!("unsupported FB2 XML encoding {name}"))?,
            None => UTF_8,
        };
        (encoding, 0)
    };
    encoding
        .decode_without_bom_handling_and_without_replacement(&bytes[offset..])
        .context("FB2 content does not match its XML encoding")
}

fn image_type(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(("jpg", "image/jpeg"))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(("gif", "image/gif"))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(("webp", "image/webp"))
    } else {
        None
    }
}

struct Chunk<'a, 'input> {
    roots: Vec<Element<'a, 'input>>,
    notes: bool,
}

fn chunks<'a, 'input>(root: Element<'a, 'input>) -> Vec<Chunk<'a, 'input>> {
    let mut chunks = Vec::new();
    for body in elements(root).filter(|body| body.has_tag_name("body")) {
        let notes = body.attribute("name").is_some_and(|name| {
            name.eq_ignore_ascii_case("notes") || name.eq_ignore_ascii_case("comments")
        });
        let mut roots = Vec::new();
        for element in elements(body) {
            if element.has_tag_name("section") {
                if !roots.is_empty() {
                    chunks.push(Chunk {
                        roots: std::mem::take(&mut roots),
                        notes,
                    });
                }
                chunks.push(Chunk {
                    roots: vec![element],
                    notes,
                });
            } else {
                roots.push(element);
            }
        }
        if !roots.is_empty() {
            chunks.push(Chunk { roots, notes });
        }
    }
    chunks
}

fn page(index: usize) -> String {
    format!("part-{}.xhtml", index + 1)
}

struct Target {
    node: NodeId,
    page: usize,
    note: bool,
}

fn target_href(target: &Target, current: usize) -> String {
    node_href(target.node, target.page, current)
}

fn node_href(node: NodeId, target_page: usize, current: usize) -> String {
    let anchor = format!("#fb2-{}", node.get());
    if target_page == current {
        anchor
    } else {
        format!("{}{anchor}", page(target_page))
    }
}

fn attributes(node: Element<'_, '_>, out: &mut String) {
    if node.attribute("id").is_some() || node.has_tag_name("section") {
        let _ = write!(out, " id=\"fb2-{}\"", node.id().get());
    }
    if let Some(lang) = node.attribute((XML, "lang")) {
        let lang = xml_escape(lang);
        let _ = write!(out, " lang=\"{lang}\" xml:lang=\"{lang}\"");
    }
}

fn allowed_link(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        ["https", "http", "mailto"]
            .iter()
            .any(|it| scheme.eq_ignore_ascii_case(it))
    })
}

struct Renderer<'a> {
    targets: HashMap<&'a str, Target>,
    images: HashMap<&'a str, usize>,
    resources: Vec<Resource>,
    backlinks: HashMap<NodeId, Vec<(usize, NodeId)>>,
    toc: Vec<TocEntry>,
}

impl Renderer<'_> {
    fn image(&self, node: Element<'_, '_>, out: &mut String) {
        let alt = xml_escape(
            node.attribute("alt")
                .or_else(|| node.attribute("title"))
                .unwrap_or(""),
        );
        if let Some(resource) = href(node)
            .and_then(reference)
            .and_then(|reference| self.images.get(reference.as_ref()))
            .map(|index| &self.resources[*index])
        {
            let _ = write!(out, "<img src=\"{}\" alt=\"{alt}\"", resource.name);
            attributes(node, out);
            out.push_str("/>");
        } else if !alt.is_empty() || node.attribute("id").is_some() {
            out.push_str("<span");
            attributes(node, out);
            let _ = write!(out, ">{alt}</span>");
        }
    }

    fn children(
        &mut self,
        node: Element<'_, '_>,
        index: usize,
        nav_depth: usize,
        out: &mut String,
    ) {
        for item in node.children() {
            if let Some(text) = item.text().filter(|_| item.is_text()) {
                out.push_str(&xml_escape(text));
            } else if item.is_element() {
                self.render(item, index, nav_depth, out);
            }
        }
    }

    fn render(&mut self, node: Element<'_, '_>, index: usize, nav_depth: usize, out: &mut String) {
        let name = node.tag_name().name();
        let parent = node
            .parent_element()
            .map(|parent| parent.tag_name().name())
            .unwrap_or("");
        let mut child_depth = nav_depth;
        let tag = match name {
            "section" => {
                if let Some(title) = field(Some(node), "title") {
                    self.toc.push(TocEntry {
                        label: title,
                        href: format!("{}#fb2-{}", page(index), node.id().get()),
                        depth: nav_depth,
                    });
                    child_depth += 1;
                }
                if self.backlinks.contains_key(&node.id()) {
                    "aside"
                } else {
                    "section"
                }
            }
            "title" if parent == "body" => "header",
            "title" => "div",
            "p" | "th" | "td" | "tr" | "table" | "strong" | "sup" | "sub" | "code" => name,
            "emphasis" => "em",
            "strikethrough" => "del",
            "subtitle" => "h6",
            "epigraph" | "cite" => "blockquote",
            "poem" | "stanza" | "annotation" => "div",
            "v" | "text-author" => "p",
            "empty-line" => {
                out.push_str("<p");
                attributes(node, out);
                out.push_str("><br/></p>");
                return;
            }
            "image" => {
                let block = matches!(parent, "body" | "section");
                if block {
                    out.push_str("<div class=\"block-image\">");
                }
                self.image(node, out);
                if block {
                    out.push_str("</div>");
                }
                return;
            }
            "a" => {
                self.link(node, index, nav_depth, out);
                return;
            }
            _ => "span",
        };
        if name == "p" && parent == "title" {
            let level = nav_depth.clamp(1, 6);
            let _ = write!(out, "<h{level}");
            attributes(node, out);
            out.push('>');
            self.children(node, index, nav_depth, out);
            let _ = write!(out, "</h{level}>");
            return;
        }
        let _ = write!(out, "<{tag}");
        attributes(node, out);
        match name {
            "stanza" => out.push_str(" class=\"stanza\""),
            "v" => out.push_str(" class=\"verse\""),
            "text-author" => out.push_str(" class=\"attribution\""),
            _ => {}
        }
        if tag == "aside" {
            out.push_str(" epub:type=\"footnote\"");
        }
        if matches!(tag, "td" | "th") {
            for key in ["rowspan", "colspan"] {
                if let Some(span) = node
                    .attribute(key)
                    .and_then(|value| value.parse::<u16>().ok())
                    .filter(|value| *value > 1)
                {
                    let _ = write!(out, " {key}=\"{span}\"");
                }
            }
        }
        out.push('>');
        self.children(node, index, child_depth, out);
        if let Some(links) = self.backlinks.get(&node.id()) {
            out.push_str("<p>");
            for (number, (origin, anchor)) in links.iter().enumerate() {
                let location = node_href(*anchor, *origin, index);
                let _ = write!(
                    out,
                    "<a href=\"{location}\" aria-label=\"Back to reference {}\">↩</a> ",
                    number + 1
                );
            }
            out.push_str("</p>");
        }
        let _ = write!(out, "</{tag}>");
    }

    fn link(&mut self, node: Element<'_, '_>, index: usize, depth: usize, out: &mut String) {
        let link = href(node).unwrap_or("");
        let target = reference(link).and_then(|id| self.targets.get(id.as_ref()));
        let destination = target
            .map(|target| target_href(target, index))
            .or_else(|| allowed_link(link).then(|| xml_escape(link)));
        let Some(destination) = destination else {
            out.push_str("<span");
            attributes(node, out);
            out.push('>');
            self.children(node, index, depth, out);
            out.push_str("</span>");
            return;
        };
        let _ = write!(out, "<a href=\"{destination}\"");
        if target.is_some_and(|target| target.note) && node.attribute("type") == Some("note") {
            let _ = write!(out, " epub:type=\"noteref\" id=\"fb2-{}\"", node.id().get());
            if let Some(lang) = node.attribute((XML, "lang")) {
                let lang = xml_escape(lang);
                let _ = write!(out, " lang=\"{lang}\" xml:lang=\"{lang}\"");
            }
        } else {
            attributes(node, out);
        }
        out.push('>');
        self.children(node, index, depth, out);
        out.push_str("</a>");
    }
}

fn xhtml(title: &str, language: &str, body: &str) -> String {
    let title = xml_escape(title);
    let lang = xml_escape(language);
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\"><head><title>{title}</title><link rel=\"stylesheet\" href=\"fb2.css\"/></head><body>{body}</body></html>")
}

pub fn read(input: &Path, opts: &Options) -> Result<Publication> {
    let file = File::open(input).with_context(|| format!("cannot open {}", input.display()))?;
    let bytes = if input
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        read_archive(file)?
    } else {
        read_limited(file)?
    };
    let xml = decode_xml(&bytes)?;
    let document = Document::parse_with_options(
        &xml,
        ParsingOptions {
            nodes_limit: 2_000_000,
            ..ParsingOptions::default()
        },
    )
    .context("invalid FictionBook XML")?;
    let root = document.root_element();
    ensure!(
        root.has_tag_name("FictionBook") && matches!(root.tag_name().namespace(), Some(NS) | None),
        "input is not a FictionBook 2 document"
    );
    check_depth(root, 1)?;
    let description = child(root, "description");
    let title_info = description.and_then(|metadata| child(metadata, "title-info"));
    let document_info = description.and_then(|metadata| child(metadata, "document-info"));
    let publish_info = description.and_then(|metadata| child(metadata, "publish-info"));
    let cover = title_info
        .and_then(|info| child(info, "coverpage"))
        .and_then(|cover| child(cover, "image"))
        .and_then(href)
        .and_then(reference);
    let title = opts
        .title
        .clone()
        .or_else(|| field(title_info, "book-title"))
        .or_else(|| {
            input
                .file_stem()
                .and_then(|stem| stem.to_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "Untitled".to_owned());
    let language = opts
        .language
        .clone()
        .or_else(|| field(title_info, "lang"))
        .unwrap_or_else(|| "und".to_owned());
    let authors = opts
        .author
        .clone()
        .map(|author| vec![author])
        .unwrap_or_else(|| {
            title_info
                .into_iter()
                .flat_map(elements)
                .filter(|node| node.has_tag_name("author"))
                .filter_map(person)
                .collect()
        });
    let metadata = PublicationMetadata {
        translators: title_info
            .into_iter()
            .flat_map(elements)
            .filter(|node| node.has_tag_name("translator"))
            .filter_map(person)
            .collect(),
        publisher: field(publish_info, "publisher"),
        description: field(title_info, "annotation"),
        subjects: field(title_info, "keywords")
            .into_iter()
            .flat_map(|keywords| {
                keywords
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .collect(),
    };

    let mut renderer = Renderer {
        targets: HashMap::new(),
        images: HashMap::new(),
        resources: Vec::new(),
        backlinks: HashMap::new(),
        toc: Vec::new(),
    };
    for binary in elements(root).filter(|node| node.has_tag_name("binary")) {
        let Some(id) = binary.attribute("id") else {
            continue;
        };
        if renderer.images.contains_key(id) {
            continue;
        }
        let encoded: Vec<u8> = binary
            .children()
            .filter(Node::is_text)
            .filter_map(|text| text.text())
            .flat_map(str::bytes)
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect();
        let Ok(data) = BASE64_STANDARD.decode(encoded) else {
            continue;
        };
        let Some((extension, media_type)) = image_type(&data) else {
            continue;
        };
        let index = renderer.resources.len();
        renderer.images.insert(id, index);
        renderer.resources.push(Resource {
            name: format!("image-{}.{extension}", index + 1),
            data,
            media_type,
            cover: cover.as_ref().is_some_and(|cover| cover.as_ref() == id),
        });
    }

    let chunks = chunks(root);
    ensure!(
        chunks.iter().any(|chunk| !chunk.notes),
        "FB2 has no readable book body"
    );
    for (index, chunk) in chunks.iter().enumerate() {
        for node in chunk
            .roots
            .iter()
            .flat_map(|root| root.descendants())
            .filter(Node::is_element)
        {
            if let Some(id) = node.attribute("id") {
                renderer.targets.entry(id).or_insert(Target {
                    node: node.id(),
                    page: index,
                    note: chunk.notes && node.has_tag_name("section"),
                });
            }
        }
    }
    for (index, chunk) in chunks.iter().enumerate() {
        for node in chunk
            .roots
            .iter()
            .flat_map(|root| root.descendants())
            .filter(|node| node.has_tag_name("a") && node.attribute("type") == Some("note"))
        {
            if let Some(target) = href(node)
                .and_then(reference)
                .and_then(|id| renderer.targets.get(id.as_ref()))
                .filter(|target| target.note)
            {
                renderer
                    .backlinks
                    .entry(target.node)
                    .or_default()
                    .push((index, node.id()));
            }
        }
    }
    let mut parts = Vec::new();
    if let Some(resource) = renderer.resources.iter().find(|res| res.cover) {
        parts.push(Part {
            name: "cover.xhtml".to_owned(),
            xhtml: xhtml(
                &title,
                &language,
                &format!(
                    "<div class=\"cover\" epub:type=\"cover\"><img src=\"{}\" alt=\"{}\"/></div>",
                    resource.name,
                    xml_escape(&title)
                ),
            ),
        });
    }
    for (index, chunk) in chunks.into_iter().enumerate() {
        let mut body = String::new();
        let toc_before = renderer.toc.len();
        for node in chunk.roots {
            renderer.render(node, index, 0, &mut body);
        }
        if chunk.notes {
            renderer.toc.truncate(toc_before);
        }
        parts.push(Part {
            name: page(index),
            xhtml: xhtml(&title, &language, &body),
        });
    }
    if renderer.toc.is_empty() {
        renderer.toc.push(TocEntry {
            label: title.clone(),
            href: page(0),
            depth: 0,
        });
    }
    Ok(Publication {
        title,
        authors,
        language,
        metadata,
        identifier: field(document_info, "id"),
        parts,
        styles: vec![Style {
            name: "fb2.css".to_owned(),
            content: CSS.to_owned(),
            media_type: "text/css",
        }],
        resources: renderer.resources,
        toc: renderer.toc,
    })
}
