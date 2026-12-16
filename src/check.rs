//! Find broken pictures, missing files, dead links, and package errors in an EPUB.
//!
//! This reads the archive directly, so a book that cannot be converted can still
//! be examined. It covers what readers and stores most often trip over; EPUBCheck
//! remains the complete conformance test.

use crate::util::{raster_type, readable_xhtml, resolve, Xhtml};
use anyhow::{Context, Result};
use percent_encoding::percent_decode_str;
use roxmltree::{Document, Node};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::Path;
use zip::ZipArchive;

const MEMBER_LIMIT: usize = 64 << 20;
const OPS: &str = "http://www.idpf.org/2007/ops";
const DC: &str = "http://purl.org/dc/elements/1.1/";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Content is missing or unreadable, or readers may refuse the book.
    Error,
    /// The book opens, but something is incomplete or fragile.
    Warning,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Problem {
    pub severity: Severity,
    /// A short stable name, such as `missing-image`.
    pub code: &'static str,
    /// The file inside the book that has the problem. Empty for the whole book.
    pub file: String,
    pub message: String,
}

struct Checker {
    archive: ZipArchive<File>,
    names: HashSet<String>,
    problems: Vec<Problem>,
}

struct Item {
    path: String,
    media_type: String,
    properties: String,
}

/// A reference from one file to another inside the book.
struct Reference {
    kind: &'static str,
    path: String,
    fragment: String,
}

/// Where `href` points inside the book, or `None` for another site or scheme.
fn local(base: &str, href: &str) -> Option<(String, String)> {
    let href = href.trim();
    let (file, fragment) = href.split_once('#').unwrap_or((href, ""));
    let file = file.split('?').next().unwrap_or_default();
    if file.starts_with("//") || has_scheme(file) {
        return None;
    }
    let path = if file.is_empty() { base.to_owned() } else { resolve(base, file) };
    Some((path, percent_decode_str(fragment).decode_utf8_lossy().into_owned()))
}

fn has_scheme(href: &str) -> bool {
    href.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

fn is_remote(href: &str) -> bool {
    let href = href.trim().to_ascii_lowercase();
    href.starts_with("http:") || href.starts_with("https:") || href.starts_with("//")
}

/// A picture that stops before its end marker was cut off while being copied.
fn is_truncated(bytes: &[u8]) -> bool {
    let tail = &bytes[bytes.len().saturating_sub(1024)..];
    match raster_type(bytes) {
        Some(("jpg", _)) => !tail.windows(2).any(|pair| pair == [0xff, 0xd9]),
        Some(("png", _)) => !tail.windows(4).any(|chunk| chunk == b"IEND"),
        Some(("gif", _)) => !tail.contains(&0x3b),
        Some(("webp", _)) => bytes
            .get(4..8)
            .is_some_and(|size| u32::from_le_bytes(size.try_into().unwrap()) as usize + 8 > bytes.len()),
        _ => false,
    }
}

impl Checker {
    fn report(&mut self, severity: Severity, code: &'static str, file: &str, message: impl Into<String>) {
        let problem = Problem { severity, code, file: file.to_owned(), message: message.into() };
        if !self.problems.iter().rev().take(64).any(|old| {
            old.code == code && old.file == problem.file && old.message == problem.message
        }) {
            self.problems.push(problem);
        }
    }

    fn error(&mut self, code: &'static str, file: &str, message: impl Into<String>) {
        self.report(Severity::Error, code, file, message);
    }

    fn warning(&mut self, code: &'static str, file: &str, message: impl Into<String>) {
        self.report(Severity::Warning, code, file, message);
    }

    /// Read a file, reporting it when its data is damaged.
    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        let read = self
            .archive
            .by_name(path)
            .map_err(anyhow::Error::from)
            .and_then(|mut entry| crate::epub::read_member_limited(&mut entry, path, MEMBER_LIMIT));
        match read {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                self.error("damaged-file", path, format!("cannot be read: {error:#}"));
                None
            }
        }
    }

    fn text(&mut self, path: &str) -> Option<String> {
        let bytes = self.read(path)?;
        match crate::plain::decode(&bytes) {
            Ok(text) => Some(text.into_owned()),
            Err(_) => {
                self.error("damaged-file", path, "is not readable text");
                None
            }
        }
    }

    fn missing(&mut self, from: &str, kind: &'static str, path: &str) {
        let code = match kind {
            "picture" => "missing-image",
            "stylesheet" => "missing-stylesheet",
            "font" => "missing-font",
            "link" => "broken-link",
            _ => "missing-file",
        };
        let other_case = self.names.iter().find(|name| name.eq_ignore_ascii_case(path)).cloned();
        let message = match other_case {
            Some(name) => format!("{kind} {path} is spelled {name} in the book; upper and lower case must match"),
            None => format!("{kind} {path} is not in the book"),
        };
        self.error(code, from, message);
    }

    fn picture(&mut self, path: &str, media_type: &str) {
        let Some(bytes) = self.read(path) else { return };
        let Some((_, actual)) = raster_type(&bytes) else {
            self.error("broken-image", path, format!("is not a readable {media_type} picture"));
            return;
        };
        if !imagesize::blob_size(&bytes).is_ok_and(|size| size.width > 0 && size.height > 0) {
            self.error("broken-image", path, "has no readable width and height");
        } else if is_truncated(&bytes) {
            self.error("broken-image", path, "ends early, so part of the picture is missing");
        }
        if actual != media_type && !(media_type == "image/jpg" && actual == "image/jpeg") {
            self.error("wrong-type", path, format!("is declared as {media_type} but is {actual}"));
        }
    }

    fn stylesheet(&mut self, from: &str, css: &str, references: &mut Vec<Reference>) {
        let mut urls = Vec::new();
        crate::htmlbook::css::rewrite(css, &mut |url| {
            urls.push(url.to_owned());
            Some(url.to_owned())
        });
        for url in urls {
            if is_remote(&url) {
                self.warning("remote-resource", from, format!("loads {url} from the internet"));
            } else if let Some((path, fragment)) = local(from, &url) {
                let extension = Path::new(&path).extension().and_then(|e| e.to_str()).unwrap_or("");
                let kind = match extension.to_ascii_lowercase().as_str() {
                    "css" => "stylesheet",
                    "ttf" | "otf" | "woff" | "woff2" | "ttc" => "font",
                    _ => "picture",
                };
                references.push(Reference { kind, path, fragment });
            }
        }
    }

    /// Collect a chapter's references, and return the ids it defines.
    fn chapter(&mut self, path: &str, references: &mut Vec<Reference>) -> HashSet<String> {
        let mut ids = HashSet::new();
        let Some(text) = self.text(path) else { return ids };
        if crate::mobi::xhtml::is_hostile(&text) {
            self.error("damaged-file", path, "has markup nested too deeply to read");
            return ids;
        }
        let markup = match readable_xhtml(&text) {
            Xhtml::Valid(text) => text,
            Xhtml::Entities(text, name) => {
                if !text.contains("//W3C//DTD XHTML") {
                    self.error("undeclared-entity", path, format!("uses &{name}; which EPUB does not define; write the character itself"));
                }
                text
            }
            Xhtml::Repaired(text, error) => {
                self.error("invalid-xhtml", path, format!("is not valid XHTML: {error}"));
                text.into()
            }
        };
        let Ok(document) = crate::epub::parse_xml(&markup) else { return ids };
        // A page can say that its links start from a website.
        let online = document
            .descendants()
            .find(|node| node.tag_name().name() == "base")
            .and_then(|node| node.attribute("href"))
            .is_some_and(is_remote);
        for node in document.descendants().filter(Node::is_element) {
            let tag = node.tag_name().name();
            for (id, strict) in [(node.attribute("id"), true), (node.attribute("name").filter(|_| tag == "a"), false)] {
                let Some(id) = id else { continue };
                if !ids.insert(id.to_owned()) && strict && node.attribute("name") != Some(id) {
                    self.error("duplicate-id", path, format!("uses the id \"{id}\" more than once"));
                }
            }
            if tag == "style" {
                let css: String = node.children().filter_map(|child| child.text()).collect();
                self.stylesheet(path, &css, references);
            }
            if let Some(style) = node.attribute("style").filter(|style| style.contains("url(")) {
                self.stylesheet(path, &format!("x{{{style}}}"), references);
            }
            if tag == "img" && node.attribute("alt").is_none() {
                self.warning("missing-alt", path, format!("picture {} has no description (alt)", node.attribute("src").unwrap_or("?")));
            }
            for attribute in node.attributes() {
                let kind = match (tag, attribute.name()) {
                    ("a" | "area", "href") => "link",
                    ("img" | "input", "src") | ("image", "href") | ("video", "poster") => "picture",
                    ("link", "href") => {
                        let rel = node.attribute("rel").unwrap_or("").to_ascii_lowercase();
                        if !rel.split_whitespace().any(|rel| rel == "stylesheet") { continue }
                        "stylesheet"
                    }
                    ("audio" | "video" | "source" | "track" | "script" | "iframe" | "embed", "src") | ("object", "data") => "file",
                    ("use", "href") => "file",
                    _ => continue,
                };
                let href = attribute.value();
                if is_remote(href) || (online && !has_scheme(href) && !href.starts_with('#')) {
                    if matches!(kind, "picture" | "stylesheet") || matches!(tag, "script" | "iframe") {
                        self.warning("remote-resource", path, format!("loads {href} from the internet"));
                    }
                } else if href.trim().is_empty() {
                    if kind == "picture" {
                        self.error("missing-image", path, "has a picture with no file name");
                    }
                } else if let Some((target, fragment)) = local(path, href) {
                    references.push(Reference { kind, path: target, fragment });
                }
            }
        }
        ids
    }

    fn package(&mut self) -> Option<(String, String)> {
        if self.names.contains("META-INF/encryption.xml") {
            let text = self.text("META-INF/encryption.xml")?;
            if text.contains("xmlenc#aes") {
                self.error("drm", "", "is DRM-protected, so its contents cannot be checked");
                return None;
            }
        }
        if !self.names.contains("META-INF/container.xml") {
            self.error("not-epub", "", "META-INF/container.xml is missing, so readers cannot open the book");
            return None;
        }
        let container = self.text("META-INF/container.xml")?;
        let path = crate::epub::parse_xml(&container).ok().and_then(|document| {
            let root = document.descendants().find(|node| node.tag_name().name() == "rootfile")?;
            Some(root.attribute("full-path")?.to_owned())
        });
        let Some(path) = path else {
            self.error("not-epub", "META-INF/container.xml", "does not name the package file");
            return None;
        };
        if !self.names.contains(&path) {
            self.error("not-epub", "META-INF/container.xml", format!("names {path}, which is not in the book"));
            return None;
        }
        let text = self.text(&path)?;
        Some((path, text))
    }

    fn metadata(&mut self, path: &str, package: &Document<'_>) {
        let filled = |name: &str| {
            package.descendants().any(|node| {
                node.has_tag_name((DC, name)) && node.text().is_some_and(|text| !text.trim().is_empty())
            })
        };
        for (name, label) in [("title", "title"), ("language", "language"), ("identifier", "identifier")] {
            if !filled(name) {
                self.error("missing-metadata", path, format!("has no {label}"));
            }
        }
        let root = package.root_element();
        let unique = root.attribute("unique-identifier");
        if !unique.is_some_and(|id| package.descendants().any(|node| node.has_tag_name((DC, "identifier")) && node.attribute("id") == Some(id))) {
            self.error("missing-metadata", path, "does not say which identifier is the book's own (unique-identifier)");
        }
    }

    fn items(&mut self, path: &str, package: &Document<'_>) -> Vec<Item> {
        let mut items: Vec<Item> = Vec::new();
        let (mut ids, mut paths) = (HashSet::new(), HashSet::new());
        for node in package.descendants().filter(|node| {
            node.tag_name().name() == "item" && node.parent().is_some_and(|parent| parent.tag_name().name() == "manifest")
        }) {
            let (Some(id), Some(href)) = (node.attribute("id"), node.attribute("href")) else {
                self.error("invalid-manifest", path, "has a manifest item without an id or a file name");
                continue;
            };
            if !ids.insert(id) {
                self.error("invalid-manifest", path, format!("uses the manifest id \"{id}\" more than once"));
            }
            if has_scheme(href) {
                continue;
            }
            let target = resolve(path, href);
            if !paths.insert(target.clone()) {
                self.error("invalid-manifest", path, format!("lists {target} more than once"));
                continue;
            }
            let media_type = node.attribute("media-type").unwrap_or("").trim().to_owned();
            if media_type.is_empty() {
                self.error("invalid-manifest", path, format!("does not give the type of {target}"));
            }
            if !self.names.contains(&target) {
                let kind = if media_type.starts_with("image/") { "picture" } else { "file" };
                self.missing(path, kind, &target);
                continue;
            }
            items.push(Item {
                path: target,
                media_type,
                properties: node.attribute("properties").unwrap_or("").to_owned(),
            });
        }
        items
    }

    fn navigation(&mut self, path: &str, package: &Document<'_>, items: &[Item], references: &mut Vec<(String, Reference)>) {
        let version = package.root_element().attribute("version").unwrap_or("");
        let nav = items.iter().find(|item| item.properties.split_whitespace().any(|property| property == "nav"));
        let ncx = items.iter().find(|item| item.media_type == "application/x-dtbncx+xml");
        if version.starts_with('3') {
            match nav {
                None => self.error("missing-contents", path, "has no navigation document, which EPUB 3 requires"),
                Some(nav) => {
                    let found = self.text(&nav.path).is_some_and(|text| {
                        let readable = readable_xhtml(&text);
                        let parsed = crate::epub::parse_xml(readable.markup());
                        parsed.is_ok_and(|document| document.descendants().any(|node| {
                            node.has_tag_name("nav") && node.attribute((OPS, "type")).is_some_and(|kind| kind.split_whitespace().any(|kind| kind == "toc"))
                        }))
                    });
                    if !found {
                        self.error("missing-contents", &nav.path, "has no table of contents (nav epub:type=\"toc\")");
                    }
                }
            }
        } else if ncx.is_none() {
            self.error("missing-contents", path, "has no table of contents (NCX)");
        }
        let Some(ncx) = ncx else { return };
        let Some(text) = self.text(&ncx.path) else { return };
        match crate::epub::parse_xml(&text) {
            Err(error) => self.error("invalid-contents", &ncx.path, format!("is not valid XML: {error}")),
            Ok(document) => {
                for node in document.descendants().filter(|node| node.has_tag_name("content")) {
                    if let Some((target, fragment)) = node.attribute("src").and_then(|src| local(&ncx.path, src)) {
                        references.push((ncx.path.clone(), Reference { kind: "link", path: target, fragment }));
                    }
                }
            }
        }
    }

    fn book(&mut self) {
        let marked = self.archive.by_index(0).is_ok_and(|first| {
            first.name() == "mimetype" && first.compression() == zip::CompressionMethod::Stored
        });
        if !marked {
            self.warning("mimetype", "mimetype", "must be the first file in the archive and not compressed");
        }
        let Some((package_path, text)) = self.package() else { return };
        let package = match crate::epub::parse_xml(&text) {
            Ok(package) => package,
            Err(error) => {
                self.error("invalid-package", &package_path, format!("is not valid XML: {error}"));
                return;
            }
        };
        self.metadata(&package_path, &package);
        let items = self.items(&package_path, &package);

        let mut spine = 0;
        let listed: HashSet<&str> = package
            .descendants()
            .filter(|node| node.tag_name().name() == "item")
            .filter_map(|node| node.attribute("id"))
            .collect();
        for node in package.descendants().filter(|node| node.tag_name().name() == "itemref") {
            spine += 1;
            let id = node.attribute("idref").unwrap_or("");
            if !listed.contains(id) {
                self.error("invalid-spine", &package_path, format!("the reading order names \"{id}\", which is not in the manifest"));
            }
        }
        if spine == 0 {
            self.error("invalid-spine", &package_path, "has an empty reading order");
        }

        let mut references: Vec<(String, Reference)> = Vec::new();
        self.navigation(&package_path, &package, &items, &mut references);
        let mut ids: HashMap<String, HashSet<String>> = HashMap::new();
        for item in &items {
            let mut found = Vec::new();
            match item.media_type.as_str() {
                "application/xhtml+xml" | "text/html" | "image/svg+xml" => {
                    ids.insert(item.path.clone(), self.chapter(&item.path, &mut found));
                }
                "text/css" => {
                    if let Some(css) = self.text(&item.path) {
                        self.stylesheet(&item.path, &css, &mut found);
                    }
                }
                kind if matches!(kind, "image/jpeg" | "image/jpg" | "image/png" | "image/gif" | "image/webp") => {
                    self.picture(&item.path, kind);
                }
                // Reading every file also finds damaged data in fonts, audio, and video.
                _ => drop(self.read(&item.path)),
            }
            references.extend(found.into_iter().map(|reference| (item.path.clone(), reference)));
        }

        let manifest: HashSet<&str> = items.iter().map(|item| item.path.as_str()).collect();
        for (from, reference) in &references {
            if !self.names.contains(&reference.path) {
                self.missing(from, reference.kind, &reference.path);
            } else if !manifest.contains(reference.path.as_str()) {
                if reference.path != package_path {
                    self.error("unlisted-file", &package_path, format!("does not list {}, which {from} uses", reference.path));
                }
            } else if reference.kind == "link"
                && !reference.fragment.is_empty()
                // `epubcfi(…)`, `svgView(…)` and `xywh=…` point without an id.
                && !reference.fragment.contains(['(', '='])
                && ids.get(&reference.path).is_some_and(|ids| !ids.contains(&reference.fragment))
            {
                self.error("broken-link", from, format!("links to {}#{}, but nothing there has that id", reference.path, reference.fragment));
            }
        }
    }
}

/// Check one EPUB or KEPUB. Problems are sorted with errors first.
pub fn check(path: &Path) -> Result<Vec<Problem>> {
    let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    let archive = match ZipArchive::new(file) {
        Ok(archive) => archive,
        Err(error) => {
            return Ok(vec![Problem {
                severity: Severity::Error,
                code: "not-epub",
                file: String::new(),
                message: format!("is not a readable EPUB archive: {error}"),
            }])
        }
    };
    let names = archive.file_names().map(str::to_owned).collect();
    let mut checker = Checker { archive, names, problems: Vec::new() };
    checker.book();
    let mut problems = checker.problems;
    problems.sort_by(|a, b| (a.severity, &a.file, a.code).cmp(&(b.severity, &b.file, b.code)));
    Ok(problems)
}
