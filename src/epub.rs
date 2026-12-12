//! EPUB reading: container, package document, spine, and Markdown export.

use crate::util::resolve;
use anyhow::{anyhow, bail, Context, Result};
use regex::Regex;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

pub struct ManifestItem {
    pub id: String,
    pub path: String,
    pub media_type: String,
}

pub struct Book {
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub language: Option<String>,
    pub identifier: Option<String>,
    pub version: Option<String>,
    pub manifest: Vec<ManifestItem>,
    /// Indices into `manifest`, in reading order.
    pub spine: Vec<usize>,
    archive: ZipArchive<File>,
}

pub struct MarkdownExport {
    pub markdown: String,
    /// (file name, bytes) for every image the text refers to.
    pub images: Vec<(String, Vec<u8>)>,
}

fn parse_xml(text: &str) -> std::result::Result<roxmltree::Document<'_>, roxmltree::Error> {
    let opts = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    roxmltree::Document::parse_with_options(text.trim_start_matches('\u{feff}'), opts)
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

        if let Ok(enc) = read_text(&mut archive, "META-INF/encryption.xml") {
            if enc.contains("xmlenc#aes") {
                bail!(
                    "{} is DRM-protected; bookconv does not remove DRM",
                    path.display()
                );
            }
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
        for n in doc.descendants().filter(|n| {
            n.tag_name().name() == "item"
                && n.parent().map(|p| p.tag_name().name()) == Some("manifest")
        }) {
            if let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) {
                by_id.insert(id.to_string(), manifest.len());
                manifest.push(ManifestItem {
                    id: id.to_string(),
                    path: resolve(&opf_path, href),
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

        let book = Book {
            title: meta("title").into_iter().next(),
            authors: meta("creator"),
            language: meta("language").into_iter().next(),
            identifier: meta("identifier").into_iter().next(),
            version: doc.root_element().attribute("version").map(String::from),
            manifest,
            spine,
            archive,
        };
        Ok(book)
    }

    pub fn image_count(&self) -> usize {
        self.manifest
            .iter()
            .filter(|m| m.media_type.starts_with("image/"))
            .count()
    }

    fn read_bytes(&mut self, path: &str) -> Result<Vec<u8>> {
        let mut f = self
            .archive
            .by_name(path)
            .with_context(|| format!("file {path} is listed in the book but missing"))?;
        let mut buf = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut buf)
            .with_context(|| format!("file {path} is corrupt"))?;
        Ok(buf)
    }

    /// Convert the whole book to one Markdown document. Image links are
    /// rewritten to `images_dir/<name>`.
    pub fn to_markdown(&mut self, images_dir: &str) -> Result<MarkdownExport> {
        let img_re = Regex::new(r"!\[(.*?)\]\(([^)\s]+)[^)]*\)").unwrap();
        let known: HashMap<String, ()> = self
            .manifest
            .iter()
            .map(|m| (m.path.clone(), ()))
            .collect();

        let mut out = String::new();
        out.push_str("---\n");
        if let Some(t) = &self.title {
            out.push_str(&format!("title: \"{}\"\n", t.replace('"', "'")));
        }
        if !self.authors.is_empty() {
            out.push_str(&format!(
                "author: \"{}\"\n",
                self.authors.join(", ").replace('"', "'")
            ));
        }
        if let Some(l) = &self.language {
            out.push_str(&format!("language: {l}\n"));
        }
        out.push_str("---\n\n");

        let mut names: HashMap<String, String> = HashMap::new(); // zip path -> file name
        let mut order: Vec<String> = Vec::new();

        let chapters: Vec<String> = self
            .spine
            .iter()
            .map(|&i| &self.manifest[i])
            .filter(|m| m.media_type.contains("html") || m.media_type.is_empty())
            .map(|m| m.path.clone())
            .collect();

        for path in chapters {
            let bytes = self.read_bytes(&path)?;
            let html = String::from_utf8_lossy(&bytes);
            let body = body_of(&html);
            let md = htmd::convert(body)
                .map_err(|e| anyhow!("could not convert chapter {path}: {e}"))?;

            let mut rewritten = String::with_capacity(md.len());
            let mut last = 0;
            for cap in img_re.captures_iter(&md) {
                let whole = cap.get(0).unwrap();
                let target = resolve(&path, &cap[2]);
                rewritten.push_str(&md[last..whole.start()]);
                last = whole.end();
                if !known.contains_key(&target) {
                    rewritten.push_str(whole.as_str());
                    continue;
                }
                let name = match names.get(&target) {
                    Some(n) => n.clone(),
                    None => {
                        let base = target.rsplit('/').next().unwrap_or("image").to_string();
                        let taken = names.values().any(|v| v == &base);
                        let n = if taken {
                            format!("{}-{}", names.len(), base)
                        } else {
                            base
                        };
                        names.insert(target.clone(), n.clone());
                        order.push(target.clone());
                        n
                    }
                };
                rewritten.push_str(&format!("![{}]({}/{})", &cap[1], images_dir, name));
            }
            rewritten.push_str(&md[last..]);

            let trimmed = rewritten.trim();
            if !trimmed.is_empty() {
                out.push_str(trimmed);
                out.push_str("\n\n");
            }
        }

        let mut images = Vec::new();
        for path in order {
            let bytes = self.read_bytes(&path)?;
            images.push((names[&path].clone(), bytes));
        }
        Ok(MarkdownExport {
            markdown: out,
            images,
        })
    }
}

fn read_text(archive: &mut ZipArchive<File>, name: &str) -> Result<String> {
    let mut f = archive.by_name(name)?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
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
