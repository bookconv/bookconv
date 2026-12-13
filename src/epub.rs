//! EPUB reading: container, package document, spine, and Markdown export.

pub(crate) mod cfi;
mod fonts;

use crate::mdexport::{visibility, writing};
use crate::mdexport::{converter, strip_non_content, yaml_string, Backgrounds, Prep, Styles};
use crate::util::{page_progression, resolve, text_direction};
use anyhow::{anyhow, bail, Context, Result};
use html5ever::{parse_document, tendril::TendrilSink, ParseOpts};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use percent_encoding::percent_decode_str;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, LazyLock};
use zip::ZipArchive;

#[derive(Debug, Eq, Hash, PartialEq)]
pub(crate) struct Destination {
    pub path: String,
    pub fragment: String,
}

pub(crate) fn destination(base: &str, href: &str) -> Option<Destination> {
    let href = href.trim();
    let (file, fragment) = href.split_once('#').unwrap_or((href, ""));
    let file = file.split('?').next().unwrap_or_default();
    if file.starts_with("//") || file.contains([':', '\\']) || file.chars().any(char::is_control) {
        return None;
    }
    Some(Destination {
        path: if file.is_empty() {
            base.to_owned()
        } else {
            resolve(base, file)
        },
        fragment: percent_decode_str(fragment)
            .decode_utf8_lossy()
            .into_owned(),
    })
}

const OPS_NS: &str = "http://www.idpf.org/2007/ops";

const ENTRY_LIMIT: usize = 256 << 20;
const MARKUP_LIMIT: usize = 64 << 20;
const METADATA_LIMIT: usize = 16 << 20;
const TOTAL_LIMIT: u64 = 2 << 30;
const MAX_NESTING: usize = 256;
const MAX_TABLE_NESTING: usize = 8;
const UNBALANCED_LIMIT: usize = 16 << 20;

pub(crate) struct PageLink {
    pub target: Destination,
    pub label: String,
}

fn page_links(path: &str, xml: &str, is_ncx: bool) -> Vec<PageLink> {
    let Ok(doc) = parse_xml(xml) else {
        return Vec::new();
    };
    fn child<'a, 'i>(node: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
        node.children().find(|n| n.has_tag_name(name))
    }
    let label = |node: roxmltree::Node| {
        node.descendants().filter(roxmltree::Node::is_text)
            .filter_map(|n| n.text()).collect::<String>()
            .split_whitespace().collect::<Vec<_>>().join(" ")
    };
    doc.descendants().filter_map(|node| {
        let (href, label) = if is_ncx {
            if !node.has_tag_name("pageTarget") || !node.parent().is_some_and(|n| n.has_tag_name("pageList")) {
                return None;
            }
            (child(node, "content")?.attribute("src")?, label(child(node, "navLabel")?))
        } else {
            if !node.has_tag_name("a") || !node.ancestors().any(|n| {
                n.has_tag_name("nav") && n.attribute((OPS_NS, "type")).is_some_and(|value| {
                    value.split_ascii_whitespace().any(|token| token == "page-list")
                })
            }) {
                return None;
            }
            (node.attribute("href")?, label(node))
        };
        let target = destination(path, href)?;
        (!label.is_empty()).then_some(PageLink { target, label })
    }).collect()
}

pub struct ManifestItem {
    pub id: String,
    pub path: String,
    pub media_type: String,
}

pub struct Book {
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub translators: Vec<String>,
    pub editors: Vec<String>,
    pub language: Option<String>,
    pub identifier: Option<String>,
    pub version: Option<String>,
    pub manifest: Vec<ManifestItem>,
    /// Indices into `manifest`, in reading order.
    pub spine: Vec<usize>,
    pub(crate) page_progression: Option<&'static str>,
    navigation: Option<String>,
    ncx: Option<String>,
    pub(crate) package_path: String,
    pub(crate) archive: ZipArchive<File>,
    font_obfuscation: fonts::Obfuscation,
    /// Bytes `read_bytes` and `copy_member` may still take out of the archive.
    unread: u64,
}

pub struct MarkdownExport {
    pub markdown: String,
    /// (file name, bytes) for every image the text refers to.
    pub images: Vec<(String, Vec<u8>)>,
}

pub(crate) fn parse_xml(text: &str) -> std::result::Result<roxmltree::Document<'_>, roxmltree::Error> {
    let opts = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    roxmltree::Document::parse_with_options(text.trim_start_matches('\u{feff}'), opts)
}

#[derive(Default)]
struct Credits {
    authors: Vec<String>,
    translators: Vec<String>,
    editors: Vec<String>,
}

fn credits(doc: &roxmltree::Document<'_>) -> Credits {
    const OPF: &str = "http://www.idpf.org/2007/opf";
    const DC: &str = "http://purl.org/dc/elements/1.1/";
    let mut credits = Credits::default();
    let Some(metadata) = doc.root_element().children().find(|n| n.has_tag_name((OPF, "metadata"))) else {
        return credits;
    };
    let mut refined_roles: HashMap<&str, Vec<&str>> = HashMap::new();
    for node in metadata.children().filter(|n| n.has_tag_name((OPF, "meta"))) {
        if node.attribute("property") == Some("role") {
            if let (Some(id), Some(role)) = (
                node.attribute("refines").and_then(|s| s.strip_prefix('#')),
                node.text(),
            ) {
                refined_roles.entry(id).or_default().push(role.trim());
            }
        }
    }
    for node in metadata.children().filter(|n| {
        n.has_tag_name((DC, "creator")) || n.has_tag_name((DC, "contributor"))
    }) {
        let Some(name) = node.text().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let roles = node.attribute("id").and_then(|id| refined_roles.get(id));
        let legacy = node.attribute((OPF, "role")).or_else(|| node.attribute("role"));
        let has_role = |code| {
            legacy == Some(code) || roles.is_some_and(|roles| roles.contains(&code))
        };
        if has_role("aut") || (legacy.is_none() && roles.is_none() && node.has_tag_name((DC, "creator"))) {
            credits.authors.push(name.to_owned());
        }
        if has_role("trl") {
            credits.translators.push(name.to_owned());
        }
        if has_role("edt") {
            credits.editors.push(name.to_owned());
        }
    }
    credits
}

fn write_credits(out: &mut String, key: &str, names: &[String]) {
    match names {
        [] => {}
        [name] => out.push_str(&format!("{key}: {}\n", yaml_string(name))),
        _ => {
            out.push_str(&format!("{key}:\n"));
            for name in names {
                out.push_str(&format!("  - {}\n", yaml_string(name)));
            }
        }
    }
}

impl Book {
    pub fn open(path: &Path) -> Result<Book> {
        let file =
            File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        let mut archive = ZipArchive::new(file).map_err(|_| {
            anyhow!(
                "{} is not a valid EPUB (it is not a zip archive)",
                path.display()
            )
        })?;

        let encryption = read_text(&mut archive, "META-INF/encryption.xml").ok();
        if encryption.as_deref().is_some_and(|xml| xml.contains("xmlenc#aes")) {
            bail!(
                "{} is DRM-protected; bookconv does not remove DRM",
                path.display()
            );
        }

        let container = read_text(&mut archive, "META-INF/container.xml")
            .context("not a valid EPUB: META-INF/container.xml is missing")?;
        let doc = parse_xml(&container).context("META-INF/container.xml is not valid XML")?;
        let opf_path = doc
            .descendants()
            .find(|n| n.tag_name().name() == "rootfile")
            .and_then(|n| n.attribute("full-path"))
            .ok_or_else(|| anyhow!("container.xml does not name a package document"))?
            .to_string();

        let opf = read_text(&mut archive, &opf_path)
            .with_context(|| format!("package document {opf_path} is missing"))?;
        let doc = parse_xml(&opf)
            .with_context(|| format!("package document {opf_path} is not valid XML"))?;

        let meta = |name: &str| -> Vec<String> {
            doc.descendants()
                .filter(|n| {
                    n.tag_name().name() == name
                        && n.parent().map(|p| p.tag_name().name()) == Some("metadata")
                })
                .filter_map(|n| n.text())
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect()
        };

        let mut manifest = Vec::new();
        let mut by_id = HashMap::new();
        let mut navigation = None;
        for n in doc.descendants().filter(|n| {
            n.tag_name().name() == "item"
                && n.parent().map(|p| p.tag_name().name()) == Some("manifest")
        }) {
            if let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) {
                by_id.insert(id.to_string(), manifest.len());
                let path = resolve(&opf_path, href);
                if n.attribute("properties").is_some_and(|value| {
                    value.split_ascii_whitespace().any(|token| token == "nav")
                }) {
                    navigation = Some(path.clone());
                }
                manifest.push(ManifestItem {
                    id: id.to_string(),
                    path,
                    media_type: n.attribute("media-type").unwrap_or("").to_string(),
                });
            }
        }
        let spine: Vec<usize> = doc
            .descendants()
            .filter(|n| n.tag_name().name() == "itemref")
            .filter_map(|n| n.attribute("idref"))
            .filter_map(|id| by_id.get(id).copied())
            .collect();
        if spine.is_empty() {
            bail!("{} has an empty reading order (spine)", path.display());
        }

        let spine_node = doc.root_element().children().find(|node| node.has_tag_name("spine"));
        let ncx = spine_node.and_then(|node| node.attribute("toc"))
            .and_then(|id| by_id.get(id)).map(|&i| manifest[i].path.clone());
        let credits = credits(&doc);
        let book = Book {
            title: meta("title").into_iter().next(),
            authors: credits.authors,
            translators: credits.translators,
            editors: credits.editors,
            language: meta("language").into_iter().next(),
            identifier: meta("identifier").into_iter().next(),
            version: doc.root_element().attribute("version").map(String::from),
            manifest,
            spine,
            navigation,
            ncx,
            page_progression: spine_node
                .and_then(|node| node.attribute("page-progression-direction"))
                .and_then(page_progression),
            package_path: opf_path,
            archive,
            font_obfuscation: fonts::Obfuscation::read(encryption.as_deref(), &doc),
            unread: TOTAL_LIMIT,
        };
        Ok(book)
    }

    pub fn image_count(&self) -> usize {
        self.manifest
            .iter()
            .filter(|m| m.media_type.starts_with("image/"))
            .count()
    }

    pub(crate) fn read_bytes(&mut self, path: &str) -> Result<Vec<u8>> {
        self.read_within(path, ENTRY_LIMIT)
    }

    fn read_within(&mut self, path: &str, limit: usize) -> Result<Vec<u8>> {
        let mut f = self
            .archive
            .by_name(path)
            .with_context(|| format!("file {path} is listed in the book but missing"))?;
        let limit = (limit as u64).min(self.unread);
        anyhow::ensure!(f.size() <= limit, "file {path} is too large");
        let mut buf = Vec::with_capacity(f.size() as usize);
        f.by_ref()
            .take(limit + 1)
            .read_to_end(&mut buf)
            .with_context(|| format!("file {path} is corrupt"))?;
        anyhow::ensure!(buf.len() as u64 <= limit, "file {path} is too large");
        self.unread -= buf.len() as u64;
        Ok(buf)
    }

    fn read_chapter(&mut self, path: &str) -> Result<Vec<u8>> {
        let bytes = self.read_within(path, MARKUP_LIMIT)?;
        Ok(match utf16(&bytes) {
            Some(text) => text.into_bytes(),
            None => bytes,
        })
    }

    pub(crate) fn read_bytes_limited(&mut self, path: &str, limit: usize) -> Result<Vec<u8>> {
        let mut entry = self
            .archive
            .by_name(path)
            .with_context(|| format!("EPUB entry is missing: {path}"))?;
        read_member_limited(&mut entry, path, limit)
    }

    pub(crate) fn restore_font(&self, path: &str, bytes: &mut [u8]) -> bool {
        self.font_obfuscation.restore(path, bytes)
    }

    pub(crate) fn copy_member(&mut self, path: &str, mut output: impl Write) -> Result<()> {
        let mut entry = self
            .archive
            .by_name(path)
            .with_context(|| format!("file {path} is listed in the book but missing"))?;
        anyhow::ensure!(
            entry.is_file() && !entry.is_symlink() && entry.enclosed_name().is_some(),
            "invalid EPUB file entry {path}"
        );
        let limit = (ENTRY_LIMIT as u64).min(self.unread);
        let copied = std::io::copy(&mut entry.by_ref().take(limit + 1), &mut output)
            .with_context(|| format!("cannot copy EPUB file {path}"))?;
        anyhow::ensure!(copied <= limit, "file {path} is too large");
        self.unread -= copied;
        Ok(())
    }

    /// Write UTF-8 text in spine order. Read each chapter once.
    pub fn write_plain_text(&mut self, output: impl Write) -> Result<usize> {
        self.write_plain_text_with_descriptions(output, crate::plain::ImageDescriptions::Include)
    }

    pub(crate) fn write_plain_text_with_descriptions(
        &mut self,
        mut output: impl Write,
        descriptions: crate::plain::ImageDescriptions,
    ) -> Result<usize> {
        let chapters: Vec<_> = self
            .spine
            .iter()
            .map(|&i| &self.manifest[i])
            .filter(|item| {
                item.media_type.contains("html")
                    || item.media_type.is_empty()
                    || item.media_type == "image/svg+xml"
            })
            .map(|item| item.path.clone())
            .collect();
        let prep = Prep::new();
        let mut sheets = HashMap::new();
        let mut written = 0;
        for path in &chapters {
            let bytes = self.read_chapter(path)?;
            let html = crate::plain::decode(&bytes)
                .with_context(|| format!("cannot decode EPUB chapter {path}"))?;
            check_nesting(&html, path)?;
            let mut styles = Styles::default();
            for href in prep.linked_css(&html) {
                let css = sheets
                    .entry(resolve(path, &href))
                    .or_insert_with_key(|key| {
                        self.read_bytes(key)
                            .ok()
                            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                    });
                if let Some(css) = css {
                    styles.add_css(css);
                }
            }
            for css in prep.embedded_css(&html) {
                styles.add_css(css);
            }
            let text = crate::plain::render_html(&html, &styles, descriptions);
            if !text.trim().is_empty() {
                if written > 0 {
                    output.write_all(b"\n")?;
                }
                output.write_all(text.trim_end().as_bytes())?;
                output.write_all(b"\n")?;
                written += 1;
            }
        }
        anyhow::ensure!(written > 0, "EPUB has no readable text");
        Ok(written)
    }

    pub(crate) fn print_pages(&mut self) -> Vec<PageLink> {
        for (path, ncx) in [(self.navigation.as_deref(), false), (self.ncx.as_deref(), true)] {
            if let Some(path) = path {
                if let Ok(xml) = read_text(&mut self.archive, path) {
                    let pages = page_links(path, &xml, ncx);
                    if !pages.is_empty() {
                        return pages;
                    }
                }
            }
        }
        Vec::new()
    }

    pub(crate) fn page_text_points(&mut self, pages: &[PageLink]) -> HashMap<String, Vec<(usize, cfi::TextPoint)>> {
        let points = pages.iter().enumerate()
            .filter(|(_, page)| page.target.path == self.package_path)
            .filter_map(|(index, page)| Some((index, cfi::Location::parse(&page.target.fragment)?)))
            .collect::<Vec<_>>();
        if points.is_empty() {
            return HashMap::new();
        }
        let Ok(package) = read_text(&mut self.archive, &self.package_path) else {
            return HashMap::new();
        };
        let Ok(doc) = parse_xml(&package) else {
            return HashMap::new();
        };
        let mut by_path: HashMap<String, Vec<_>> = HashMap::new();
        for (index, location) in points {
            if let Some(id) = location.item_ref(doc.root_element()) {
                if let Some(item) = self.manifest.iter().find(|item| item.id == id) {
                    by_path.entry(item.path.clone()).or_default().push((index, location.point));
                }
            }
        }
        by_path
    }

    /// Convert the whole book to one Markdown document. Images are exported
    /// to `images_dir/<name>`, and links between chapters become links to
    /// anchors in the document.
    pub fn to_markdown(&mut self, images_dir: &str) -> Result<MarkdownExport> {
        let image_paths: HashSet<String> = self
            .manifest
            .iter()
            .filter(|m| m.media_type.starts_with("image/"))
            .map(|m| m.path.clone())
            .collect();
        let stylesheets: Vec<String> = self
            .manifest
            .iter()
            .filter(|m| m.media_type == "text/css")
            .map(|m| m.path.clone())
            .collect();

        let mut out = String::new();
        out.push_str("---\n");
        if let Some(t) = &self.title {
            out.push_str(&format!("title: {}\n", yaml_string(t)));
        }
        write_credits(&mut out, "author", &self.authors);
        write_credits(&mut out, "translator", &self.translators);
        write_credits(&mut out, "editor", &self.editors);
        if let Some(l) = &self.language {
            let plain = l.len() > 2
                || !matches!(l.to_ascii_lowercase().as_str(), "no" | "on" | "y" | "n");
            if plain && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                out.push_str(&format!("language: {l}\n"));
            } else {
                out.push_str(&format!("language: {}\n", yaml_string(l)));
            }
        }
        if let Some(direction) = self.page_progression {
            out.push_str(&format!("page-progression-direction: {direction}\n"));
        }
        let mut page_links = self.print_pages();
        let text_points = self.page_text_points(&page_links);

        // Reading order: XHTML chapters, plus pages that are a bare image.
        let reading_order: Vec<(String, bool)> = self
            .spine
            .iter()
            .map(|&i| &self.manifest[i])
            .filter_map(|m| {
                if m.media_type.contains("html") || m.media_type.is_empty() {
                    Some((m.path.clone(), true))
                } else if m.media_type.starts_with("image/") {
                    Some((m.path.clone(), false))
                } else {
                    None
                }
            })
            .collect();
        let chapters: Vec<String> = reading_order
            .iter()
            .filter(|(_, is_chapter)| *is_chapter)
            .map(|(path, _)| path.clone())
            .collect();

        let prep = Prep::new();
        let mut styles = Styles::default();
        let mut sheet_backgrounds = HashMap::new();
        let mut visibility_sheets = HashMap::new();
        for path in stylesheets {
            if let Ok(bytes) = self.read_bytes(&path) {
                let css = String::from_utf8_lossy(&bytes);
                styles.add_css(&css);
                visibility_sheets.insert(path.clone(), visibility::Sheet::parse(&css));
                let mut backgrounds = Backgrounds::default();
                backgrounds.add_css(&css, &path);
                sheet_backgrounds.insert(path, backgrounds);
            }
        }
        let mut texts: Vec<String> = Vec::with_capacity(chapters.len());
        for path in &chapters {
            let bytes = self.read_chapter(path)?;
            let html = String::from_utf8_lossy(&bytes);
            check_nesting(&html, path)?;
            let html = if let Some(points) = text_points.get(path) {
                insert_page_anchors(html.as_ref(), path, points, &mut page_links)
            } else {
                html
            };
            let html = crate::mdexport::unprefix_mathml(&html).into_owned();
            for css in prep.embedded_css(&html) {
                styles.add_css(css);
            }
            texts.push(html);
        }
        // What the HTML parser sees: the body without scripts, style sheets or markup inside code.
        let bodies: Vec<std::borrow::Cow<'_, str>> =
            texts.iter().map(|html| strip_non_content(body_of(html))).collect();
        let page_paths: HashSet<_> = page_links.iter().map(|page| page.target.path.as_str()).collect();
        let links_for = |bodies: &[std::borrow::Cow<'_, str>]| {
            let texts = chapters.iter().zip(bodies).map(|(path, body)| (path.as_str(), body.as_ref()));
            let image_targets = reading_order.iter()
                .filter(|(path, is_chapter)| !is_chapter && page_paths.contains(path.as_str()))
                .map(|(path, _)| (path.as_str(), ""));
            let targets = page_links.iter()
                .map(|page| (page.target.path.as_str(), page.target.fragment.as_str()));
            prep.links_with_targets(texts.chain(image_targets), targets)
        };
        let mut links = links_for(&bodies);
        let visible: Vec<_> = chapters.iter().zip(&texts).map(|(path, html)| {
            let relevant_sheet = prep.linked_css(html).any(|href| {
                visibility_sheets.get(&resolve(path, &href)).is_some_and(|sheet| sheet.hides_content() || sheet.sets_writing())
            });
            if !relevant_sheet && !visibility::might_hide(html) && !crate::mdexport::verse::might_contain(html)
                && !writing::might_contain(html)
            {
                return (std::borrow::Cow::Borrowed(html.as_str()), writing::Layout::default());
            }
            visibility::prepare(html, &visibility_sheets, |href| resolve(path, href),
                |id| links.slug(path, id).is_some())
        }).collect();
        let embedded_resources: HashSet<_> = self.manifest.iter().map(|item| item.path.clone()).collect();
        let mut reserved_names: HashSet<_> = image_paths.iter()
            .map(|path| file_name(path).to_lowercase())
            .collect();
        let mut inline_images = Vec::new();
        let mut next_svg = 0;
        let illustrated: Vec<_> = chapters.iter().zip(&visible).map(|(path, (html, _))| {
            crate::svg_bundle::extract_inline(html, path, |asset, limit| {
                if !embedded_resources.contains(asset) {
                    return None;
                }
                self.read_bytes_limited(asset, limit).ok()
            }, |bytes| {
                let name = loop {
                    next_svg += 1;
                    let name = format!("inline-figure-{next_svg:04}.svg");
                    if reserved_names.insert(name.clone()) {
                        break name;
                    }
                };
                let src = format!("{images_dir}/{name}");
                inline_images.push((name, bytes));
                src
            })
        }).collect();
        let changed = |chapter: &std::borrow::Cow<'_, str>| matches!(chapter, std::borrow::Cow::Owned(_));
        let bodies = if visible.iter().any(|(html, _)| changed(html)) || illustrated.iter().any(changed) {
            let bodies: Vec<_> = illustrated.iter().map(|html| strip_non_content(body_of(html))).collect();
            links = links_for(&bodies);
            bodies
        } else {
            bodies
        };
        let mut pages = page_links.iter().filter_map(|page| {
            let id = links.target_name(&page.target.path, &page.target.fragment)?;
            Some(format!("{id} {}", page.label))
        }).peekable();
        if pages.peek().is_some() {
            out.push_str("page-list:\n");
            for page in pages {
                out.push_str(&format!("  - {}\n", yaml_string(&page)));
            }
        }
        out.push_str("---\n\n");
        for (path, html) in chapters.iter().zip(&texts) {
            links.set_remote_base(path, html);
        }
        let converter = converter(Arc::new(styles));

        let mut names: HashMap<String, String> = HashMap::new(); // zip path -> file name
        let mut taken: HashSet<String> =
            inline_images.iter().map(|(name, _)| name.clone()).collect();
        let mut order: Vec<String> = Vec::new();

        let mut next_chapter = 0;
        let mut unbalanced = 0;
        let mut direction = None;
        let mut writing = writing::Layout::default();
        for (path, is_chapter) in &reading_order {
            if !*is_chapter {
                // A page that is only an image keeps its place in the book.
                let name = match names.get(path) {
                    Some(n) => n.clone(),
                    None => {
                        let n = unique_name(file_name(path), names.len(), &mut taken);
                        names.insert(path.clone(), n.clone());
                        order.push(path.clone());
                        n
                    }
                };
                write_direction_change(&mut out, &mut direction, None);
                write_writing_change(&mut out, &mut writing, writing::Layout::default());
                if let Some(anchor) = links.chapter_anchor(path) {
                    out.push_str(&anchor);
                    out.push_str("\n\n");
                }
                out.push_str(&format!(
                    "![]({})\n\n",
                    link_destination(&format!("{images_dir}/{name}"))
                ));
                continue;
            }
            let (html, body) = (&texts[next_chapter], &bodies[next_chapter]);
            let layout = visible[next_chapter].1;
            next_chapter += 1;
            let mut backgrounds = Backgrounds::default();
            for href in prep.linked_css(html) {
                if let Some(sheet) = sheet_backgrounds.get(&resolve(path, &href)) {
                    backgrounds.extend(sheet);
                }
            }
            for css in prep.embedded_css(html) {
                backgrounds.add_css(css, path);
            }
            let mut image = |target: &str| -> Option<String> {
                if !image_paths.contains(target) {
                    return None;
                }
                let name = match names.get(target) {
                    Some(n) => n.clone(),
                    None => {
                        let n = unique_name(file_name(target), names.len(), &mut taken);
                        names.insert(target.to_string(), n.clone());
                        order.push(target.to_string());
                        n
                    }
                };
                Some(format!("{images_dir}/{name}"))
            };
            let prepared = prep.rewrite(body, path, &links, &backgrounds, &mut image);
            check_converter_nesting(prepared.as_str(), path, &mut unbalanced)?;
            let md = converter
                .convert(prepared.as_str())
                .map_err(|e| anyhow!("could not convert chapter {path}: {e}"))?;
            let md = prep.finish(md.trim(), &links);

            let anchor = links.chapter_anchor(path);
            if md.is_empty() && anchor.is_none() {
                continue;
            }
            write_direction_change(&mut out, &mut direction, document_direction(html));
            write_writing_change(&mut out, &mut writing, layout);
            if let Some(a) = anchor {
                out.push_str(&a);
                out.push_str("\n\n");
            }
            if !md.is_empty() {
                out.push_str(&md);
                out.push_str("\n\n");
            }
        }

        let mut images = Vec::new();
        let svg_pages: HashSet<_> = self.manifest.iter()
            .filter(|item| item.media_type == "image/svg+xml")
            .map(|item| item.path.clone())
            .collect();
        for path in order {
            let bytes = self.read_bytes(&path)?;
            let bytes = if svg_pages.contains(&path) {
                crate::svg_bundle::embed(bytes, &path, |asset, limit| {
                    if !embedded_resources.contains(asset) {
                        return None;
                    }
                    self.read_bytes_limited(asset, limit).ok()
                })
            } else {
                bytes
            };
            images.push((names[&path].clone(), bytes));
        }
        images.extend(inline_images);
        Ok(MarkdownExport {
            markdown: out,
            images,
        })
    }
}

pub(crate) fn read_member_limited<R: Read>(
    entry: &mut zip::read::ZipFile<R>,
    path: &str,
    limit: usize,
) -> Result<Vec<u8>> {
    anyhow::ensure!(
        entry.is_file()
            && !entry.is_symlink()
            && entry.enclosed_name().is_some()
            && entry.size() <= limit as u64,
        "invalid or oversized EPUB entry: {path}"
    );
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry
        .by_ref()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() <= limit, "oversized EPUB entry: {path}");
    Ok(bytes)
}

fn read_text(archive: &mut ZipArchive<File>, name: &str) -> Result<String> {
    let mut f = archive.by_name(name)?;
    let mut buf = Vec::new();
    f.by_ref()
        .take(METADATA_LIMIT as u64 + 1)
        .read_to_end(&mut buf)?;
    anyhow::ensure!(buf.len() <= METADATA_LIMIT, "file {name} is too large");
    Ok(utf16(&buf).unwrap_or_else(|| String::from_utf8_lossy(&buf).into_owned()))
}

/// The text of a UTF-16 document, recognised by its byte order mark or by the
/// first characters of an XML declaration.
fn utf16(bytes: &[u8]) -> Option<String> {
    let (encoding, skip) = match bytes {
        [0xFF, 0xFE, ..] => (encoding_rs::UTF_16LE, 2),
        [0xFE, 0xFF, ..] => (encoding_rs::UTF_16BE, 2),
        [b'<', 0, b'?', 0, ..] => (encoding_rs::UTF_16LE, 0),
        [0, b'<', 0, b'?', ..] => (encoding_rs::UTF_16BE, 0),
        _ => return None,
    };
    Some(encoding.decode_without_bom_handling(&bytes[skip..]).0.into_owned())
}

/// The last segment of a zip path, safe to use as a file name on any system.
fn file_name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or_default();
    let name: String = name
        .chars()
        .map(|c| if c.is_control() || matches!(c, '\\' | ':') { '_' } else { c })
        .collect();
    if name.is_empty() || name.chars().all(|c| c == '.') {
        "image".to_owned()
    } else {
        name
    }
}

/// A name no earlier image has, comparing without regard to case.
fn unique_name(base: String, count: usize, taken: &mut HashSet<String>) -> String {
    let mut name = base.clone();
    let mut number = count;
    while !taken.insert(name.to_lowercase()) {
        name = format!("{number}-{base}");
        number += 1;
    }
    name
}

/// A Markdown link destination, escaped the way the HTML converter writes one.
fn link_destination(destination: &str) -> String {
    let brackets = destination.starts_with('<')
        || destination
            .chars()
            .any(|c| c == ' ' || (c.is_ascii_control() && c != '\r' && c != '\n'));
    let mut out = String::with_capacity(destination.len() + 4);
    if brackets {
        out.push('<');
    }
    for c in destination.chars() {
        match c {
            '\\' | '&' | '(' | ')' => out.extend(['\\', c]),
            '<' | '>' if brackets => out.extend(['\\', c]),
            '\r' => out.push_str("&#13;"),
            '\n' => out.push_str("&#10;"),
            _ => out.push(c),
        }
    }
    if brackets {
        out.push('>');
    }
    out
}

fn document_direction(html: &str) -> Option<&'static str> {
    static HAS_DIRECTION: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)<(?:[\w.-]+:)?(?:html|body)\s[^<>]*\bdir\s*=").unwrap()
    });
    if !HAS_DIRECTION.is_match(html) {
        return None;
    }
    let doc = parse_xml(html).ok()?;
    let root = doc.root_element();
    root.children()
        .find(|node| node.has_tag_name("body"))
        .and_then(|node| node.attribute("dir"))
        .and_then(text_direction)
        .or_else(|| root.attribute("dir").and_then(text_direction))
}

fn write_direction_change(out: &mut String, active: &mut Option<&str>, next: Option<&'static str>) {
    if *active != next {
        *active = next;
        out.push_str(&format!("<!-- bookconv:dir={} -->\n\n", next.unwrap_or("default")));
    }
}

fn write_writing_change(out: &mut String, active: &mut writing::Layout, next: writing::Layout) {
    if *active != next {
        *active = next;
        out.push_str(&format!("<!-- bookconv:writing={} -->\n\n", next.css()));
    }
}

pub(crate) fn insert_page_anchors<'a>(
    html: &'a str,
    path: &str,
    points: &[(usize, cfi::TextPoint)],
    pages: &mut [PageLink],
) -> std::borrow::Cow<'a, str> {
    // XML node positions are relative to the input after stripping its BOM.
    let xml = html.trim_start_matches('\u{feff}');
    let Ok(doc) = parse_xml(xml) else {
        return std::borrow::Cow::Borrowed(html);
    };
    let used: HashSet<_> = doc.descendants().flat_map(|node| {
        [
            node.attribute("id"),
            node.attribute(("http://www.w3.org/XML/1998/namespace", "id")),
            node.attribute("name").filter(|_| node.has_tag_name("a")),
        ].into_iter().flatten()
    }).collect();
    let mut edits = Vec::new();
    for (index, point) in points {
        if let Some(offset) = point.xml_offset(xml, doc.root_element()) {
            let mut id = format!("bookconv-page-{}", index + 1);
            while used.contains(id.as_str()) {
                id.push('-');
            }
            let page = &mut pages[*index];
            let marker = format!(
                r#"<span role="doc-pagebreak" id="{id}" aria-label="{}"></span>"#,
                crate::util::xml_escape(&page.label)
            );
            edits.push((offset + html.len() - xml.len(), marker));
            page.target = Destination { path: path.to_owned(), fragment: id };
        }
    }
    if edits.is_empty() {
        return std::borrow::Cow::Borrowed(html);
    }
    let mut html = html.to_owned();
    edits.sort_by_key(|(offset, _)| *offset);
    for (offset, marker) in edits.into_iter().rev() {
        html.insert_str(offset, &marker);
    }
    std::borrow::Cow::Owned(html)
}

/// Each tag in `html` as (offset of its `<`, closing?, name, text after the name),
/// skipping comments and CDATA sections.
fn tags(html: &str) -> impl Iterator<Item = (usize, bool, &str, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || loop {
        let start = at + html[at..].find('<')?;
        let rest = &html[start + 1..];
        at = start + 1;
        for (open, close) in [("!--", "-->"), ("![CDATA[", "]]>")] {
            if let Some(inner) = rest.strip_prefix(open) {
                at = inner.find(close).map_or(html.len(), |end| html.len() - inner.len() + end + close.len());
            }
        }
        let closing = rest.starts_with('/');
        let tag = &rest[closing as usize..];
        let len = tag
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_' | '.')))
            .unwrap_or(tag.len());
        if tag.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Some((start, closing, &tag[..len], &tag[len..]));
        }
    })
}

fn named(name: &str, names: &[&str]) -> bool {
    names.iter().any(|other| name.eq_ignore_ascii_case(other))
}

/// Refuse a chapter whose elements nest too deeply, counting the way an XML
/// parser nests them.
fn check_nesting(html: &str, path: &str) -> Result<()> {
    const VOID: [&str; 14] = [
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
        "source", "track", "wbr",
    ];
    // HTML lets these end tags be left out: a start tag ends an open element of
    // the first kind unless one of the second kind was opened after it.
    const IMPLIED_END: [(&[&str], &[&str]); 6] = [
        (&["p"], &["table", "td", "th"]),
        (&["a"], &["table", "td", "th"]),
        (&["li"], &["ul", "ol", "table"]),
        (&["dt", "dd"], &["dl", "table"]),
        (&["tr"], &["table"]),
        (&["td", "th"], &["tr", "table"]),
    ];
    let mut open: Vec<&str> = Vec::new();
    for (_, closing, name, rest) in tags(html) {
        if closing {
            if let Some(depth) = open.iter().rposition(|other| name.eq_ignore_ascii_case(other)) {
                open.truncate(depth);
            }
            continue;
        }
        let end = rest.find('>').unwrap_or(rest.len());
        if rest[..end].ends_with('/') || named(name, &VOID) {
            continue;
        }
        if let Some((same, scope)) = IMPLIED_END.iter().find(|(same, _)| named(name, same)) {
            let ended = open
                .iter()
                .rposition(|other| named(other, same) || named(other, scope))
                .filter(|&depth| named(open[depth], same));
            if let Some(depth) = ended {
                open.truncate(depth);
            }
        }
        open.push(name);
        anyhow::ensure!(open.len() <= MAX_NESTING, "chapter {path} nests its markup too deeply to convert");
    }
    Ok(())
}

/// Refuse markup the Markdown converter cannot follow: it recurses once per
/// nested element and renders the content of nested tables again at each level.
fn check_converter_nesting(html: &str, path: &str, unbalanced: &mut usize) -> Result<()> {
    let (depth, tables) = match balanced_nesting(html) {
        Some(nesting) => nesting,
        None => {
            *unbalanced += html.len();
            anyhow::ensure!(
                *unbalanced <= UNBALANCED_LIMIT,
                "chapter {path} is not well-formed XHTML and too large to convert"
            );
            parsed_nesting(html)
        }
    };
    anyhow::ensure!(
        depth <= MAX_NESTING && tables <= MAX_TABLE_NESTING,
        "chapter {path} nests its markup too deeply to convert"
    );
    Ok(())
}

/// How deeply elements and tables nest in markup that an HTML parser reads just
/// as it is written: every tag balanced, and nothing whose reading depends on
/// what came before it. `None` for any other markup.
fn balanced_nesting(html: &str) -> Option<(usize, usize)> {
    const VOID: [&str; 19] = [
        "area", "base", "basefont", "bgsound", "br", "col", "embed", "frame", "hr", "image",
        "img", "input", "keygen", "link", "meta", "param", "source", "track", "wbr",
    ];
    const RAW_TEXT: [&str; 10] = [
        "script", "style", "title", "textarea", "xmp", "iframe", "noembed", "noframes",
        "noscript", "plaintext",
    ];
    // Start tags that end SVG or MathML content, and elements of theirs whose
    // children are HTML again.
    const BREAKOUT: [&str; 45] = [
        "b", "big", "blockquote", "body", "br", "center", "code", "dd", "div", "dl", "dt", "em",
        "embed", "font", "h1", "h2", "h3", "h4", "h5", "h6", "head", "hr", "i", "img", "li",
        "listing", "menu", "meta", "nobr", "ol", "p", "pre", "ruby", "s", "small", "span",
        "strong", "strike", "sub", "sup", "table", "tt", "u", "ul", "var",
    ];
    const INTEGRATION: [&str; 9] = [
        "foreignobject", "desc", "title", "annotation-xml", "mi", "mo", "mn", "ms", "mtext",
    ];
    let after = |text: &str| html.len() - text.len();
    // Open elements, each with whether its children are SVG or MathML.
    let mut open: Vec<(&str, bool)> = Vec::new();
    let (mut deepest, mut tables, mut most_tables) = (0, 0, 0);
    let mut at = 0;
    while let Some(found) = html[at..].find('<') {
        let rest = &html[at + found + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            if comment.starts_with('>') || comment.starts_with("->") {
                return None;
            }
            let end = comment.find("-->")?;
            if comment[..end].contains("--!>") {
                return None;
            }
            at = after(comment) + end + 3;
            continue;
        }
        if rest.starts_with("![CDATA[") {
            return None;
        }
        let closing = rest.starts_with('/');
        let tag = &rest[usize::from(closing)..];
        if !tag.starts_with(|c: char| c.is_ascii_alphabetic()) {
            at = if closing || rest.starts_with(['!', '?']) {
                after(rest) + rest.find('>')? + 1
            } else {
                after(rest)
            };
            continue;
        }
        let len = tag.find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>'))?;
        let name = &tag[..len];
        let (attributes, self_closing) = tag_end(&tag[len..])?;
        at = after(tag) + len + attributes;
        if closing {
            let (top, _) = open.pop()?;
            if !top.eq_ignore_ascii_case(name) {
                return None;
            }
            tables -= usize::from(named(name, &["table"]));
            continue;
        }
        let inside_foreign = open.last().is_some_and(|(_, foreign)| *foreign);
        let foreign = inside_foreign || named(name, &["svg", "math"]);
        if inside_foreign && named(name, &BREAKOUT) || !inside_foreign && named(name, &RAW_TEXT) {
            return None;
        }
        if foreign && self_closing || !foreign && named(name, &VOID) {
            continue;
        }
        if self_closing {
            return None;
        }
        open.push((name, foreign && !named(name, &INTEGRATION)));
        tables += usize::from(named(name, &["table"]));
        deepest = deepest.max(open.len());
        most_tables = most_tables.max(tables);
        if deepest > MAX_NESTING {
            break;
        }
    }
    Some((deepest, most_tables))
}

/// The length of what follows a tag's name, through its `>`, and whether the
/// tag ends in `/>`, as the HTML tokenizer reads attributes.
fn tag_end(rest: &str) -> Option<(usize, bool)> {
    let bytes = rest.as_bytes();
    let mut i = 0;
    loop {
        while bytes.get(i)?.is_ascii_whitespace() {
            i += 1;
        }
        match bytes[i] {
            b'>' => return Some((i + 1, false)),
            b'/' if bytes.get(i + 1) == Some(&b'>') => return Some((i + 2, true)),
            b'/' => {
                i += 1;
                continue;
            }
            _ => i += 1,
        }
        while !matches!(*bytes.get(i)?, b'=' | b'>' | b'/') && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        while bytes.get(i)?.is_ascii_whitespace() {
            i += 1;
        }
        if bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while bytes.get(i)?.is_ascii_whitespace() {
            i += 1;
        }
        match bytes[i] {
            quote @ (b'"' | b'\'') => {
                i += 1;
                while *bytes.get(i)? != quote {
                    i += 1;
                }
                i += 1;
            }
            b'>' => return Some((i + 1, false)),
            _ => {
                while *bytes.get(i)? != b'>' && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
            }
        }
    }
}

/// How deeply elements and tables nest in the tree an HTML parser builds. The
/// tree is measured while it grows, because the parser slows down with depth.
fn parsed_nesting(html: &str) -> (usize, usize) {
    let mut parser = parse_document(RcDom::default(), ParseOpts::default());
    let mut unmeasured = 0;
    let mut rest = html;
    while !rest.is_empty() {
        let mut end = rest.len().min(4 << 10);
        while !rest.is_char_boundary(end) {
            end += 1;
        }
        let (chunk, tail) = rest.split_at(end);
        rest = tail;
        unmeasured += chunk.matches('<').count();
        parser.process(chunk.into());
        if unmeasured > 2048 {
            let nesting = tree_nesting(&parser.tokenizer.sink.sink.document);
            if nesting.0 > MAX_NESTING || nesting.1 > MAX_TABLE_NESTING {
                return nesting;
            }
            unmeasured = 0;
        }
    }
    tree_nesting(&parser.finish().document)
}

fn tree_nesting(root: &Handle) -> (usize, usize) {
    let mut deepest = (0, 0);
    let mut pending = vec![(root.clone(), 0, 0)];
    while let Some((node, mut depth, mut tables)) = pending.pop() {
        if let NodeData::Element { name, .. } = &node.data {
            depth += 1;
            tables += usize::from(&*name.local == "table");
            deepest = (deepest.0.max(depth), deepest.1.max(tables));
        }
        pending.extend(node.children.borrow().iter().map(|child| (child.clone(), depth, tables)));
    }
    deepest
}

/// The inside of `<body>`, or the whole text when there is no body tag.
fn body_of(html: &str) -> &str {
    let mut content_start = None;
    let mut end = html.len();
    for (start, closing, name, rest) in tags(html) {
        if !name.eq_ignore_ascii_case("body") {
            continue;
        }
        if closing {
            if content_start.is_some() {
                end = start;
            }
        } else if content_start.is_none() {
            let Some(open_end) = rest.find('>') else {
                return html;
            };
            content_start = Some(html.len() - rest.len() + open_end + 1);
        }
    }
    match content_start {
        Some(content_start) if content_start <= end => &html[content_start..end],
        _ => html,
    }
}
