//! EPUB reading: container, package document, spine, and Markdown export.

pub(crate) mod cfi;
mod fonts;
mod markdown_fonts;

use crate::mdexport::{visibility, writing};
use crate::mdexport::{converter, strip_non_content, yaml_string, Backgrounds, Prep, Styles};
use crate::util::{page_progression, resolve, text_direction};
use anyhow::{anyhow, bail, Context, Result};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, LazyLock};
use zip::ZipArchive;

const IMAGE_PATH_ESCAPE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-').remove(b'_').remove(b'.').remove(b'~');

fn markdown_image_path(directory: &str, name: &str) -> String {
    format!(
        "{}/{}",
        directory.split('/').map(|part| utf8_percent_encode(part, IMAGE_PATH_ESCAPE).to_string())
            .collect::<Vec<_>>().join("/"),
        utf8_percent_encode(name, IMAGE_PATH_ESCAPE)
    )
}

fn reserve_image_name(base: &str, start: usize, taken: &mut HashSet<String>) -> String {
    if taken.insert(base.to_lowercase()) {
        return base.to_owned();
    }
    for suffix in start.. {
        let name = format!("{suffix}-{base}");
        if taken.insert(name.to_lowercase()) {
            return name;
        }
    }
    unreachable!()
}

const BOOK_ENTRY_LIMIT: usize = 64 * 1024 * 1024;
const XML_ENTRY_LIMIT: usize = 16 * 1024 * 1024;
const BOOK_READ_LIMIT: usize = 512 * 1024 * 1024;
const BOOK_MAX_ENTRIES: usize = 100_000;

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
    remaining_read_bytes: usize,
}

pub struct MarkdownExport {
    pub markdown: String,
    /// (file name, bytes) for every image the text refers to.
    pub images: Vec<(String, Vec<u8>)>,
    pub fonts: Vec<(String, Vec<u8>)>,
}

pub(crate) fn parse_xml(text: &str) -> Result<roxmltree::Document<'_>> {
    use xmlparser::{ElementEnd, Token, Tokenizer};

    let text = text.trim_start_matches('\u{feff}');
    // The tree parser uses a recursive tokenizer. Check depth with a streaming
    // tokenizer before parsing and disallow internal entity definitions.
    let mut depth: usize = 0;
    for (index, token) in Tokenizer::from(text).enumerate() {
        anyhow::ensure!(index < 2_000_000, "XML token limit exceeded");
        match token? {
            Token::DtdStart { .. } => bail!("XML internal DTD subsets are unsupported"),
            Token::ElementEnd { end: ElementEnd::Open, .. } => {
                depth += 1;
                anyhow::ensure!(depth <= 256, "XML nesting limit exceeded");
            }
            Token::ElementEnd { end: ElementEnd::Close(..), .. } => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    let opts = roxmltree::ParsingOptions {
        allow_dtd: true,
        nodes_limit: 1_000_000,
    };
    Ok(roxmltree::Document::parse_with_options(text, opts)?)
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

        anyhow::ensure!(archive.len() <= BOOK_MAX_ENTRIES, "EPUB has too many archive entries");
        anyhow::ensure!(
            archive.decompressed_size().is_none_or(|size| size <= BOOK_READ_LIMIT as u128),
            "EPUB exceeds the total archive size limit"
        );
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
            remaining_read_bytes: BOOK_READ_LIMIT,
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
        self.read_bytes_limited(path, BOOK_ENTRY_LIMIT)
    }

    pub(crate) fn read_bytes_limited(&mut self, path: &str, limit: usize) -> Result<Vec<u8>> {
        let mut entry = self
            .archive
            .by_name(path)
            .with_context(|| format!("EPUB entry is missing: {path}"))?;
        let data = read_member_limited(&mut entry, path, limit.min(self.remaining_read_bytes))?;
        self.remaining_read_bytes -= data.len();
        Ok(data)
    }

    pub(crate) fn restore_font(&self, path: &str, bytes: &mut [u8]) -> bool {
        self.font_obfuscation.restore(path, bytes)
    }

    pub(crate) fn copy_member(&mut self, path: &str, mut output: impl Write) -> Result<()> {
        let entry = self.archive.by_name(path)
            .with_context(|| format!("file {path} is listed in the book but missing"))?;
        let limit = BOOK_ENTRY_LIMIT.min(self.remaining_read_bytes) as u64;
        anyhow::ensure!(
            entry.is_file() && !entry.is_symlink() && entry.enclosed_name().is_some() && entry.size() <= limit,
            "invalid or oversized EPUB entry: {path}"
        );
        let written = std::io::copy(&mut entry.take(limit + 1), &mut output)
            .with_context(|| format!("cannot copy EPUB file {path}"))?;
        anyhow::ensure!(written <= limit, "oversized EPUB entry: {path}");
        self.remaining_read_bytes -= written as usize;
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
            let bytes = self.read_bytes(path)?;
            let html = crate::plain::decode(&bytes)
                .with_context(|| format!("cannot decode EPUB chapter {path}"))?;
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
            let bytes = self.read_bytes(path)?;
            let html = String::from_utf8_lossy(&bytes);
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
        let embedded_resources: HashSet<_> = self.manifest.iter().map(|item| item.path.clone()).collect();
        let mut reserved_names: HashSet<_> = image_paths.iter()
            .filter_map(|path| path.rsplit('/').next().map(str::to_lowercase))
            .collect();
        let fonts = markdown_fonts::MarkdownFonts::collect(
            self, &chapters, &mut texts, images_dir, &mut reserved_names,
        );
        for (key, values) in [
            ("font-families", &fonts.families),
            ("font-print-families", &fonts.print_families),
            ("font-faces", &fonts.faces),
        ] {
            if !values.is_empty() {
                out.push_str(&format!("{key}:\n"));
                for value in values {
                    out.push_str(&format!("  - {}\n", yaml_string(value)));
                }
            }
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
                    if reserved_names.insert(name.to_lowercase()) {
                        break name;
                    }
                };
                let src = markdown_image_path(images_dir, &name);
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
        let mut taken: HashSet<String> = inline_images.iter().map(|(name, _)| name.to_lowercase()).collect();
        let mut order: Vec<String> = Vec::new();

        let mut next_chapter = 0;
        let mut family = None;
        let mut direction = None;
        let mut writing = writing::Layout::default();
        for (path, is_chapter) in &reading_order {
            if !*is_chapter {
                // A page that is only an image keeps its place in the book.
                let base = path.rsplit('/').next().unwrap_or("image").to_string();
                let name = match names.get(path) {
                    Some(n) => n.clone(),
                    None => {
                        let n = reserve_image_name(&base, names.len(), &mut taken);
                        names.insert(path.clone(), n.clone());
                        order.push(path.clone());
                        n
                    }
                };
                write_font_change(&mut out, &mut family, None);
                write_direction_change(&mut out, &mut direction, None);
                write_writing_change(&mut out, &mut writing, writing::Layout::default());
                if let Some(anchor) = links.chapter_anchor(path) {
                    out.push_str(&anchor);
                    out.push_str("\n\n");
                }
                out.push_str(&format!("![]({})\n\n", markdown_image_path(images_dir, &name)));
                continue;
            }
            let (html, body) = (&texts[next_chapter], &bodies[next_chapter]);
            let layout = visible[next_chapter].1;
            let chapter_font = fonts.chapters.get(next_chapter).copied().flatten();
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
                        let base = target.rsplit('/').next().unwrap_or("image").to_string();
                        let n = reserve_image_name(&base, names.len(), &mut taken);
                        names.insert(target.to_string(), n.clone());
                        order.push(target.to_string());
                        n
                    }
                };
                Some(markdown_image_path(images_dir, &name))
            };
            let prepared = prep.rewrite(body, path, &links, &backgrounds, &mut image);
            let md = converter
                .convert(prepared.as_str())
                .map_err(|e| anyhow!("could not convert chapter {path}: {e}"))?;
            let md = prep.finish(md.trim(), &links);

            let anchor = links.chapter_anchor(path);
            if md.is_empty() && anchor.is_none() {
                continue;
            }
            write_font_change(&mut out, &mut family, chapter_font);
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
            fonts: fonts.files,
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
    let mut bytes = Vec::new();
    entry
        .by_ref()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    anyhow::ensure!(bytes.len() <= limit, "oversized EPUB entry: {path}");
    Ok(bytes)
}

fn read_text(archive: &mut ZipArchive<File>, name: &str) -> Result<String> {
    let mut entry = archive.by_name(name)?;
    let bytes = read_member_limited(&mut entry, name, XML_ENTRY_LIMIT)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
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

fn write_font_change(out: &mut String, active: &mut Option<usize>, next: Option<usize>) {
    if *active != next {
        *active = next;
        out.push_str(&format!("<!-- bookconv:font-family={} -->\n\n", next.unwrap_or(0)));
    }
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

/// The inside of `<body>`, or the whole text when there is no body tag.
fn body_of(html: &str) -> &str {
    let lower_start = html.find("<body").or_else(|| html.find("<BODY"));
    let Some(start) = lower_start else { return html };
    let Some(open_end) = html[start..].find('>') else {
        return html;
    };
    let content_start = start + open_end + 1;
    let end = html
        .rfind("</body>")
        .or_else(|| html.rfind("</BODY>"))
        .unwrap_or(html.len());
    if end < content_start {
        return html;
    }
    &html[content_start..end]
}

#[cfg(test)]
mod limits_tests {
    use super::*;

    #[test]
    fn admits_ordinary_doctype_and_bounds_xml_nesting() {
        assert!(parse_xml("<!DOCTYPE html><html><body>Example</body></html>").is_ok());
        let too_deep = "<section>".repeat(257) + &"</section>".repeat(257);
        assert_eq!(parse_xml(&too_deep).unwrap_err().to_string(), "XML nesting limit exceeded");
    }

    #[test]
    fn image_name_reservation_checks_candidates_without_case_sensitivity() {
        let mut names = HashSet::new();
        for (base, seq, expected) in [
            ("Cover.png", 0, "Cover.png"),
            ("2-cover.png", 1, "2-cover.png"),
            ("cover.png", 2, "3-cover.png"),
        ] {
            assert_eq!(reserve_image_name(base, seq, &mut names), expected);
        }
    }

    #[test]
    fn normal_archive_members_obey_the_read_budget() {
        use std::io::Cursor;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("chapter.xhtml", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"chapter").unwrap();
        let mut zip = zip::ZipArchive::new(zip.finish().unwrap()).unwrap();
        let mut chapter = zip.by_name("chapter.xhtml").unwrap();
        assert!(read_member_limited(&mut chapter, "chapter.xhtml", 6).is_err());
        assert_eq!(read_member_limited(&mut chapter, "chapter.xhtml", 7).unwrap(), b"chapter");
    }
}
