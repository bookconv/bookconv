//! Native, DRM-free legacy MOBI output from an EPUB reading order.

mod artwork;
mod container;
mod index;
mod kf8;
mod modern;
mod pages;
mod palmdoc;

use crate::epub::{destination, insert_page_anchors, parse_xml, Book, Destination};
use crate::htmlz::{cover_id, navigation};
use crate::mdexport::{Hint, Styles};
use crate::util::{raster_type, xml_escape};
use anyhow::{ensure, Context, Result};
use html5ever::tendril::TendrilSink;
use html5ever::{parse_document, ParseOpts};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use percent_encoding::percent_decode_str;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;

const XHTML: &str = "http://www.w3.org/1999/xhtml";
const SVG: &str = "http://www.w3.org/2000/svg";
const CHAPTER_LIMIT: usize = 16 << 20;
const TOTAL_LIMIT: usize = 128 << 20;
const IMAGE_LIMIT: usize = 32 << 20;

struct SpinePage {
    path: String,
    raster: bool,
}

fn reading_order(book: &Book) -> Vec<SpinePage> {
    book.spine
        .iter()
        .map(|&i| &book.manifest[i])
        .filter_map(|item| {
            let raster = match item.media_type.as_str() {
                "image/jpeg" | "image/png" | "image/gif" | "image/webp" => true,
                "application/xhtml+xml" | "text/html" | "image/svg+xml" | "" => false,
                _ => return None,
            };
            Some(SpinePage { path: item.path.clone(), raster })
        })
        .collect()
}

fn external(href: &str) -> bool {
    href.split_once(':').is_some_and(|(scheme, _)| {
        ["https", "http", "mailto"]
            .iter()
            .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
    }) && !href.chars().any(char::is_control)
}

fn attr(node: &Handle, key: &str) -> Option<String> {
    let NodeData::Element { attrs, .. } = &node.data else {
        return None;
    };
    attrs
        .borrow()
        .iter()
        .find(|a| a.name.local.as_ref() == key)
        .map(|a| a.value.to_string())
}

fn element(node: &Handle, namespace: &str, tag: &str) -> bool {
    matches!(&node.data, NodeData::Element { name, .. } if name.ns.as_ref() == namespace && name.local.as_ref() == tag)
}

fn display_tag(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "b" | "strong" => "b",
        "i" | "em" | "cite" | "var" => "i",
        "del" | "s" | "strike" => "s",
        "ins" | "u" => "u",
        "code" | "kbd" | "samp" | "tt" => "tt",
        "main" | "address" | "article" | "section" | "aside" | "figure" | "figcaption"
        | "header" | "footer" | "div" => "div",
        "p" => "p",
        "h1" => "h1",
        "h2" => "h2",
        "h3" => "h3",
        "h4" => "h4",
        "h5" => "h5",
        "h6" => "h6",
        "ul" => "ul",
        "ol" => "ol",
        "li" => "li",
        "dl" => "dl",
        "dt" => "dt",
        "dd" => "dd",
        "table" => "table",
        "tr" => "tr",
        "td" => "td",
        "th" => "th",
        "caption" => "caption",
        "blockquote" => "blockquote",
        "pre" => "pre",
        "a" => "a",
        "br" => "br",
        "hr" => "hr",
        "sub" => "sub",
        "sup" => "sup",
        "small" => "small",
        "big" => "big",
        "font" => "font",
        _ => return None,
    })
}

struct Renderer<'a> {
    book: &'a mut Book,
    text: String,
    anchors: HashMap<Destination, usize>,
    links: Vec<(usize, Destination)>,
    manifest_images: HashSet<String>,
    image_numbers: HashMap<String, Option<usize>>,
    images: Vec<Vec<u8>>,
    image_bytes: usize,
    artwork_budget: artwork::ArtworkBudget,
    stylesheets: HashMap<String, Styles>,
    manifest_css: HashSet<String>,
}

enum Step {
    Open(Handle),
    Close(&'static str),
}

impl Renderer<'_> {
    fn chapter_start(&mut self, path: &str) {
        self.anchors
            .entry(Destination {
                path: path.to_owned(),
                fragment: String::new(),
            })
            .or_insert(self.text.len());
    }

    fn image(&mut self, base: &str, src: &str) -> Result<Option<usize>> {
        let Some(target) = destination(base, src) else {
            return Ok(None);
        };
        if !self.manifest_images.contains(&target.path) {
            return Ok(None);
        }
        if let Some(number) = self.image_numbers.get(&target.path) {
            return Ok(*number);
        }
        let bytes = self.book.read_bytes_limited(&target.path, IMAGE_LIMIT)?;
        let record = match raster_type(&bytes) {
            Some(("webp", _)) => self.artwork_budget.webp_png(
                &bytes, IMAGE_LIMIT.min(TOTAL_LIMIT - self.image_bytes),
            ),
            Some(_) => Some(bytes),
            None => None,
        };
        let number = record.as_ref().map(|_| self.images.len() + 1);
        if let Some(bytes) = record {
            self.image_bytes += bytes.len();
            ensure!(
                self.image_bytes <= TOTAL_LIMIT,
                "MOBI artwork exceeds the size limit"
            );
            self.images.push(bytes);
        }
        self.image_numbers.insert(target.path, number);
        Ok(number)
    }

    fn image_tag(&mut self, base: &str, node: &Handle, src: &str, alt: &str) -> Result<bool> {
        let Some(number) = self.image(base, src)? else {
            return Ok(false);
        };
        write!(
            self.text,
            "<img recindex=\"{number:05}\" alt=\"{}\"",
            xml_escape(alt)
        )
        .unwrap();
        for key in ["width", "height", "align"] {
            if let Some(value) = attr(node, key) {
                write!(self.text, " {key}=\"{}\"", xml_escape(&value)).unwrap();
            }
        }
        self.text.push_str("/>");
        Ok(true)
    }

    fn vector(&mut self, base: &str, root: &Handle) -> Result<()> {
        let mut stack = vec![root.clone()];
        let mut images = Vec::new();
        let mut title = String::new();
        while let Some(node) = stack.pop() {
            if element(&node, SVG, "image") {
                if let Some(src) = attr(&node, "href") {
                    images.push((node, src));
                }
            } else if title.is_empty() && element(&node, SVG, "title") {
                for child in node.children.borrow().iter() {
                    if let NodeData::Text { contents } = &child.data {
                        title.push_str(&contents.borrow());
                    }
                }
            } else if !element(&node, SVG, "foreignObject") {
                stack.extend(node.children.borrow().iter().rev().cloned());
            }
        }
        let label = attr(root, "aria-label").unwrap_or(title);
        let mut packaged = false;
        for (node, src) in images {
            packaged |= self.image_tag(base, &node, &src, &label)?;
        }
        if !packaged {
            self.text.push_str(&xml_escape(&label));
        }
        Ok(())
    }

    fn styles(&mut self, path: &str, html: &Handle) -> Result<(Styles, Vec<String>)> {
        let mut embedded = Styles::default();
        let mut linked = Vec::new();
        let Some(head) = html
            .children
            .borrow()
            .iter()
            .find(|node| element(node, XHTML, "head"))
            .cloned()
        else {
            return Ok((embedded, linked));
        };
        for node in head.children.borrow().iter() {
            if element(node, XHTML, "style") {
                for child in node.children.borrow().iter() {
                    if let NodeData::Text { contents } = &child.data {
                        embedded.add_css(&contents.borrow());
                    }
                }
            } else if element(node, XHTML, "link")
                && attr(node, "rel").is_some_and(|rel| {
                    rel.split_ascii_whitespace()
                        .any(|word| word.eq_ignore_ascii_case("stylesheet"))
                })
            {
                let Some(target) = attr(node, "href")
                    .and_then(|href| destination(path, &href))
                    .filter(|target| self.manifest_css.contains(&target.path))
                else {
                    continue;
                };
                if !self.stylesheets.contains_key(&target.path) {
                    let mut sheet = Styles::default();
                    if let Ok(bytes) = self.book.read_bytes_limited(&target.path, 1 << 20) {
                        if let Ok(css) = crate::plain::decode(&bytes) {
                            sheet.add_css(&css);
                        }
                    }
                    self.stylesheets.insert(target.path.clone(), sheet);
                }
                linked.push(target.path);
            }
        }
        Ok((embedded, linked))
    }

    fn chapter(&mut self, path: &str, source: &str) -> Result<()> {
        ensure!(
            !crate::mobi::xhtml::is_hostile(source),
            "chapter {path} is damaged (its markup is nested too deeply)"
        );
        let dom = parse_document(RcDom::default(), ParseOpts::default()).one(source);
        let html = dom
            .document
            .children
            .borrow()
            .iter()
            .find(|node| element(node, XHTML, "html"))
            .cloned()
            .context("EPUB chapter has no HTML element")?;
        let body = html
            .children
            .borrow()
            .iter()
            .find(|node| element(node, XHTML, "body"))
            .cloned()
            .context("EPUB chapter has no body")?;
        self.chapter_start(path);
        let (embedded, linked) = self.styles(path, &html)?;
        let mut stack: Vec<_> = body
            .children
            .borrow()
            .iter()
            .rev()
            .cloned()
            .map(Step::Open)
            .collect();
        while let Some(step) = stack.pop() {
            ensure!(
                self.text.len() < TOTAL_LIMIT,
                "MOBI text exceeds the size limit"
            );
            let node = match step {
                Step::Open(node) => node,
                Step::Close(tag) => {
                    write!(self.text, "</{tag}>").unwrap();
                    continue;
                }
            };
            match &node.data {
                NodeData::Text { contents } => self.text.push_str(&xml_escape(&contents.borrow())),
                NodeData::Element { name, .. } => {
                    let local = name.local.as_ref();
                    if matches!(
                        local,
                        "script" | "style" | "template" | "head" | "iframe" | "object" | "noscript"
                    ) || attr(&node, "hidden").is_some()
                    {
                        continue;
                    }
                    let class = attr(&node, "class");
                    let style = attr(&node, "style");
                    let mut hint = embedded.lookup(local, class.as_deref(), style.as_deref());
                    if class.is_some() {
                        for sheet in &linked {
                            let Hint {
                                bold,
                                italic,
                                block,
                                ..
                            } = self.stylesheets[sheet].lookup(local, class.as_deref(), None);
                            hint.bold |= bold;
                            hint.italic |= italic;
                            hint.block |= block;
                        }
                    }
                    if let Some(id) = attr(&node, "id")
                        .or_else(|| (local == "a").then(|| attr(&node, "name")).flatten())
                    {
                        self.anchors
                            .entry(Destination {
                                path: path.to_owned(),
                                fragment: id,
                            })
                            .or_insert(self.text.len());
                    }
                    if element(&node, SVG, "svg") {
                        self.vector(path, &node)?;
                        continue;
                    }
                    if name.ns.as_ref() == XHTML && local == "img" {
                        let alt = attr(&node, "alt").unwrap_or_default();
                        if let Some(src) = attr(&node, "src") {
                            if self.image_tag(path, &node, &src, &alt)? {
                                continue;
                            }
                        }
                        // An image with no supported rendition still has its accessible label.
                        self.text.push_str(&xml_escape(&alt));
                        continue;
                    }
                    if let Some(tag) = display_tag(local)
                        .or_else(|| hint.block.then_some("div"))
                        .filter(|_| name.ns.as_ref() == XHTML)
                    {
                        write!(self.text, "<{tag}").unwrap();
                        if tag == "a" {
                            if let Some(href) = attr(&node, "href") {
                                if external(&href) {
                                    write!(self.text, " href=\"{}\"", xml_escape(&href)).unwrap();
                                } else if let Some(target) = destination(path, &href) {
                                    self.text.push_str(" filepos=\"");
                                    self.links.push((self.text.len(), target));
                                    self.text.push_str("0000000000\"");
                                }
                            }
                        }
                        for key in [
                            "align", "valign", "rowspan", "colspan", "width", "height", "start",
                            "value", "dir", "lang",
                        ] {
                            if let Some(value) = attr(&node, key) {
                                write!(self.text, " {key}=\"{}\"", xml_escape(&value)).unwrap();
                            }
                        }
                        if matches!(tag, "br" | "hr") {
                            self.text.push_str("/>");
                            continue;
                        }
                        self.text.push('>');
                        stack.push(Step::Close(tag));
                    }
                    let may_wrap_text = !matches!(
                        local,
                        "table"
                            | "thead"
                            | "tbody"
                            | "tfoot"
                            | "tr"
                            | "ul"
                            | "ol"
                            | "dl"
                            | "colgroup"
                            | "col"
                    );
                    if may_wrap_text && hint.bold && !matches!(local, "b" | "strong" | "th") {
                        self.text.push_str("<b>");
                        stack.push(Step::Close("b"));
                    }
                    if may_wrap_text && hint.italic && !matches!(local, "i" | "em" | "cite" | "var")
                    {
                        self.text.push_str("<i>");
                        stack.push(Step::Close("i"));
                    }
                    stack.extend(node.children.borrow().iter().rev().cloned().map(Step::Open));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn position(&self, target: &Destination) -> Option<usize> {
        self.anchors.get(target).copied().or_else(|| {
            self.anchors
                .get(&Destination {
                    path: target.path.clone(),
                    fragment: String::new(),
                })
                .copied()
        })
    }

    fn patch_links(&mut self) {
        // Keep every byte offset stable, even when a link has no local destination.
        let mut text = std::mem::take(&mut self.text).into_bytes();
        for (site, target) in &self.links {
            if let Some(position) = self.position(target) {
                text[*site..*site + 10].copy_from_slice(format!("{position:010}").as_bytes());
            } else {
                text[*site - 9..*site + 11].fill(b' ');
            }
        }
        self.text = String::from_utf8(text).expect("patches contain only ASCII");
    }
}

fn metadata(
    book: &Book,
    package: &roxmltree::Document<'_>,
    title: &str,
    language: &str,
) -> Vec<(usize, Vec<u8>)> {
    let mut metadata = vec![
        (503, title.as_bytes().to_vec()),
        (524, language.as_bytes().to_vec()),
        (501, b"EBOK".to_vec()),
    ];
    metadata.extend(book.authors.iter().map(|a| (100, a.as_bytes().to_vec())));
    if let Some(id) = &book.identifier {
        metadata.push((113, id.as_bytes().to_vec()));
    }
    if let Some(direction) = book.page_progression {
        metadata.push((crate::mobi::EXTH_PAGE_PROGRESSION as usize, direction.as_bytes().to_vec()));
    }
    for (kind, local) in [
        (101, "publisher"),
        (103, "description"),
        (105, "subject"),
        (106, "date"),
        (109, "rights"),
    ] {
        for node in package
            .descendants()
            .filter(|node| node.has_tag_name(("http://purl.org/dc/elements/1.1/", local)))
        {
            if let Some(value) = node.text() {
                metadata.push((kind, value.as_bytes().to_vec()));
            }
        }
    }

    metadata
}

pub(crate) fn export_azw3(input: &Path, output: &Path) -> Result<String> {
    modern::export(input, output)
}

pub(crate) fn export(input: &Path, output: &Path) -> Result<String> {
    let mut book = Book::open(input)?;
    let package_path = book.package_path.clone();
    let raw_package = book.read_bytes_limited(&package_path, CHAPTER_LIMIT)?;
    let package_text = crate::plain::decode(&raw_package)?;
    let package = parse_xml(&package_text).context("cannot read EPUB package for MOBI export")?;
    let title = book
        .title
        .clone()
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| {
            input
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("Untitled")
                .to_owned()
        });
    let language = book.language.clone().unwrap_or_else(|| "und".into());
    let pages = reading_order(&book);
    ensure!(
        !pages.is_empty(),
        "EPUB has no readable documents for MOBI export"
    );
    let cover = cover_id(&package)
        .and_then(|id| book.manifest.iter().find(|item| item.id == id))
        .map(|item| item.path.clone());
    let toc = navigation(&mut book, &package, destination);
    let mut print_pages = book.print_pages();
    let marker_pages = print_pages.is_empty();
    let text_points = book.page_text_points(&print_pages);
    let manifest_images = book
        .manifest
        .iter()
        .filter(|item| item.media_type.starts_with("image/"))
        .map(|item| item.path.clone())
        .collect();
    let manifest_css = book
        .manifest
        .iter()
        .filter(|item| item.media_type == "text/css")
        .map(|item| item.path.clone())
        .collect();
    let mut metadata = metadata(&book, &package, &title, &language);

    let mut renderer = Renderer {
        book: &mut book,
        text: "<html><head></head><body>".into(),
        anchors: HashMap::new(),
        links: Vec::new(),
        manifest_images,
        image_numbers: HashMap::new(),
        images: Vec::new(),
        image_bytes: 0,
        artwork_budget: artwork::ArtworkBudget::default(),
        stylesheets: HashMap::new(),
        manifest_css,
    };
    let cover_number = cover
        .as_deref()
        .map(|path| renderer.image(path, ""))
        .transpose()?
        .flatten();
    for (i, page) in pages.iter().enumerate() {
        let path = &page.path;
        if i > 0 {
            renderer.text.push_str("<mbp:pagebreak/>");
        }
        if page.raster {
            let number = renderer.image(path, "")?
                .with_context(|| format!("unsupported MOBI spine image {path}"))?;
            renderer.chapter_start(path);
            write!(
                renderer.text,
                "<p align=\"center\"><img recindex=\"{number:05}\" alt=\"Page {}\"/></p>",
                i + 1
            )
            .unwrap();
            continue;
        }
        let bytes = renderer.book.read_bytes_limited(path, CHAPTER_LIMIT)?;
        let content = crate::plain::decode(&bytes)?;
        let content = if let Some(points) = text_points.get(path) {
            insert_page_anchors(&content, path, points, &mut print_pages)
        } else if marker_pages {
            let marked = crate::epubwrite::pages::collect(path, &content);
            print_pages.extend(marked.links.into_iter().filter_map(|(label, href)| {
                let (_, fragment) = href.rsplit_once('#')?;
                let target = Destination {
                    path: path.clone(),
                    fragment: percent_decode_str(fragment)
                        .decode_utf8_lossy()
                        .into_owned(),
                };
                Some(crate::epub::PageLink { target, label })
            }));
            marked.xhtml
        } else {
            content
        };
        renderer
            .chapter(path, &content)
            .with_context(|| format!("cannot convert EPUB chapter {path}"))?;
    }
    renderer.text.push_str("</body></html>");
    let mut headings: Vec<_> = toc
        .into_iter()
        .filter_map(|(label, target, depth)| {
            let offset = renderer.position(&target)?;
            Some(index::Heading {
                label,
                offset,
                depth,
            })
        })
        .collect();
    if headings.is_empty() {
        for (i, page) in pages.iter().enumerate() {
            if let Some(offset) = renderer.position(&Destination {
                path: page.path.clone(),
                fragment: String::new(),
            }) {
                let label = if pages.len() == 1 {
                    title.clone()
                } else {
                    format!("Part {}", i + 1)
                };
                headings.push(index::Heading {
                    label,
                    offset,
                    depth: 0,
                });
            }
        }
    }
    let mut depth = 0;
    for heading in &mut headings {
        heading.depth = heading.depth.min(depth);
        depth = heading.depth + 1;
    }
    // Only resolved source destinations can participate in a print-page map.
    let mut print_pages: Vec<_> = print_pages
        .into_iter()
        .filter_map(|page| {
            let &offset = renderer.anchors.get(&page.target)?;
            Some((offset, page.label))
        })
        .collect();
    print_pages.sort_by_key(|(offset, _)| *offset);
    renderer.patch_links();
    if let Some(cover) = cover_number {
        metadata.push((201, (cover as u32 - 1).to_be_bytes().to_vec()));
        metadata.push((203, 0u32.to_be_bytes().to_vec()));
    }
    container::write(
        output,
        &renderer.text,
        &headings,
        &renderer.images,
        &print_pages,
        container::Metadata {
            title: &title,
            language: &language,
            entries: metadata,
        },
    )?;
    Ok(format!(
        "{} chapters, {} images",
        pages.len(),
        renderer.images.len()
    ))
}
