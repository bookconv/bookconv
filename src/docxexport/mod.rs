//! Native WordprocessingML output from the EPUB reading order.

mod math;
pub(crate) mod notes;
mod package;
mod render;
mod styles;
mod vector;

pub(crate) use vector::OFFICE_SVG;

use crate::epub::{parse_xml, Book, Destination};
use crate::util::{raster_type, readable_xhtml, xml_escape};
use anyhow::{ensure, Context, Result};
use roxmltree::{Document, Node};
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::path::Path;

const CHAPTER_LIMIT: usize = 16 << 20;
const IMAGE_LIMIT: usize = 32 << 20;
const TOTAL_LIMIT: usize = 128 << 20;
const SVG: &str = "http://www.w3.org/2000/svg";

struct Page {
    path: String,
    content: Content,
}

enum Content {
    Markup(String),
    Raster,
}

struct Image {
    extension: &'static str,
    bytes: Vec<u8>,
    svg: Option<Vec<u8>>,
    width: usize,
    height: usize,
}

struct Export<'a> {
    book: &'a mut Book,
    bookmarks: HashMap<Destination, usize>,
    notes: HashMap<Destination, notes::Kind>,
    images: Vec<Image>,
    image_paths: HashMap<String, Option<usize>>,
    vector_paths: HashMap<String, usize>,
    image_bytes: usize,
    links: Vec<String>,
    link_ids: HashMap<String, usize>,
    drawings: usize,
    lists: Vec<render::List>,
}

impl Export<'_> {
    fn image(&mut self, path: String) -> Result<Option<usize>> {
        match self.image_paths.entry(path) {
            Entry::Occupied(entry) => Ok(*entry.get()),
            Entry::Vacant(entry) => {
                let id = if self
                    .book
                    .manifest
                    .iter()
                    .any(|item| item.path == *entry.key())
                {
                    let bytes = self.book.read_bytes_limited(entry.key(), IMAGE_LIMIT)?;
                    match (raster_type(&bytes), imagesize::blob_size(&bytes)) {
                        (Some((extension @ ("jpg" | "png" | "gif"), _)), Ok(size))
                            if size.width > 0 && size.height > 0 =>
                        {
                            self.image_bytes += bytes.len();
                            ensure!(
                                self.image_bytes <= TOTAL_LIMIT,
                                "DOCX images exceed the size limit"
                            );
                            self.images.push(Image {
                                extension,
                                bytes,
                                svg: None,
                                width: size.width,
                                height: size.height,
                            });
                            Some(self.images.len())
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                entry.insert(id);
                Ok(id)
            }
        }
    }

    fn vector_image(
        &mut self,
        node: Node<'_, '_>,
        path: &str,
        allow_blank: bool,
    ) -> Result<Option<usize>> {
        let standalone = node == node.document().root_element();
        if standalone {
            if let Some(&id) = self.vector_paths.get(path) {
                return Ok(Some(id));
            }
        }
        let Some(svg) = crate::svg_bundle::embed_figure(node, path, |asset, limit| {
            let item = self.book.manifest.iter().find(|item| item.path == asset)?;
            let font = item.media_type.starts_with("font/")
                || asset.ends_with(".otf")
                || asset.ends_with(".ttf");
            let mut bytes = self.book.read_bytes_limited(asset, limit).ok()?;
            if font && !self.book.restore_font(asset, &mut bytes) {
                return None;
            }
            Some(bytes)
        }) else {
            return Ok(None);
        };
        let Some(image) = vector::normalize(&svg, allow_blank) else {
            return Ok(None);
        };
        self.image_bytes += image.bytes.len() + image.svg.as_ref().map_or(0, Vec::len);
        ensure!(
            self.image_bytes <= TOTAL_LIMIT,
            "DOCX images exceed the size limit"
        );
        self.images.push(image);
        let id = self.images.len();
        if standalone {
            self.vector_paths.insert(path.to_owned(), id);
        }
        Ok(Some(id))
    }

    fn external_link(&mut self, href: &str) -> Option<usize> {
        let (scheme, _) = href.split_once(':')?;
        if !["http", "https", "mailto"]
            .iter()
            .any(|name| scheme.eq_ignore_ascii_case(name))
            || href.chars().any(char::is_control)
        {
            return None;
        }
        Some(*self.link_ids.entry(href.to_owned()).or_insert_with(|| {
            self.links.push(href.to_owned());
            self.links.len()
        }))
    }
}

fn body<'a, 'input>(tree: &'a Document<'input>) -> Option<Node<'a, 'input>> {
    let root = tree.root_element();
    root.children()
        .find(|node| node.has_tag_name("body"))
        .or_else(|| (root.tag_name().namespace() == Some(SVG)).then_some(root))
}

fn anchor<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    node.attribute("id").or_else(|| {
        node.has_tag_name("a")
            .then(|| node.attribute("name"))
            .flatten()
    })
}

pub(crate) fn export(input: &Path, output: &Path) -> Result<String> {
    let mut book = Book::open(input)?;
    let mut bookmarks = HashMap::new();
    let mut pages = Vec::new();
    let mut note_index = notes::Index::default();
    let mut total = 0;
    for i in book.spine.clone() {
        let path = book.manifest[i].path.clone();
        let destination = Destination {
            path: path.clone(),
            fragment: String::new(),
        };
        let id = bookmarks.len() + 1;
        let first_occurrence = match bookmarks.entry(destination) {
            Entry::Vacant(entry) => {
                entry.insert(id);
                true
            }
            Entry::Occupied(_) => false,
        };
        if matches!(
            book.manifest[i].media_type.as_str(),
            "image/jpeg" | "image/png" | "image/gif"
        ) {
            pages.push(Page {
                path,
                content: Content::Raster,
            });
            continue;
        }
        let bytes = book.read_bytes_limited(&path, CHAPTER_LIMIT)?;
        total += bytes.len();
        ensure!(total <= TOTAL_LIMIT, "DOCX chapters exceed the size limit");
        let text = crate::plain::decode(&bytes).with_context(|| format!("cannot decode {path}"))?;
        let repaired;
        let page = match parse_xml(&text) {
            Ok(page) => {
                repaired = None;
                page
            }
            // Names such as `&nbsp;` and unclosed tags must not lose the whole book.
            Err(_) => {
                repaired = Some(readable_xhtml(&text).markup().to_owned());
                parse_xml(repaired.as_deref().unwrap_or_default())
                    .with_context(|| format!("cannot read XHTML chapter {path}"))?
            }
        };
        let root = body(&page).with_context(|| format!("missing body in {path}"))?;
        let mut parents = Vec::new();
        for node in root.descendants().filter(Node::is_element) {
            while parents.last().is_some_and(|end| *end <= node.range().start) {
                parents.pop();
            }
            parents.push(node.range().end);
            ensure!(parents.len() <= 128, "XHTML in {path} is nested too deeply");
        }
        if first_occurrence {
            note_index.scan(&path, root);
            for node in root
                .descendants()
                .filter(Node::is_element)
                .filter(|node| render::visible(*node))
            {
                if let Some(id) = anchor(node).filter(|value| !value.is_empty()) {
                    let ordinal = bookmarks.len() + 1;
                    bookmarks
                        .entry(Destination {
                            path: path.clone(),
                            fragment: id.to_owned(),
                        })
                        .or_insert(ordinal);
                }
            }
        }
        pages.push(Page {
            path,
            content: Content::Markup(repaired.unwrap_or_else(|| text.into_owned())),
        });
    }

    let mut export = Export {
        book: &mut book,
        bookmarks,
        notes: note_index.used(),
        images: Vec::new(),
        image_paths: HashMap::new(),
        vector_paths: HashMap::new(),
        image_bytes: 0,
        links: Vec::new(),
        link_ids: HashMap::new(),
        drawings: 0,
        lists: Vec::new(),
    };
    let document = render::document(&pages, &mut export)?;
    package::write(output, &document, &export)?;
    Ok(format!(
        "{} chapters, {} images",
        pages.len(),
        export.images.len()
    ))
}
