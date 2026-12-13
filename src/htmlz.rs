//! Export EPUB content files as a linked HTMLZ archive.

use crate::epub::{parse_xml, Book, ManifestItem};
use crate::publication::TocEntry;
use crate::util::{resolve, xml_escape};
use anyhow::{ensure, Context, Result};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use roxmltree::{Document, Node};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Write;
use std::path::Path;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

const EPUB_NS: &str = "http://www.idpf.org/2007/ops";
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const URL_SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

fn name(node: Node<'_, '_>, local: &str) -> bool {
    node.is_element() && node.tag_name().name() == local
}

fn shallow(xml: &str) -> bool {
    crate::plain::xml_nesting(xml).is_some_and(|depth| depth <= crate::htmlbook::XML_NESTING)
}

fn portable_path(path: &str) -> bool {
    !path.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
        && !path.chars().any(char::is_control)
        && path.split('/').all(|component| {
            !matches!(component, "" | "." | "..")
                && !component.ends_with(['.', ' '])
                && !matches!(
                    component
                        .split('.')
                        .next()
                        .unwrap_or("")
                        .to_ascii_uppercase()
                        .as_str(),
                    "CON"
                        | "PRN"
                        | "AUX"
                        | "NUL"
                        | "COM1"
                        | "COM2"
                        | "COM3"
                        | "COM4"
                        | "COM5"
                        | "COM6"
                        | "COM7"
                        | "COM8"
                        | "COM9"
                        | "LPT1"
                        | "LPT2"
                        | "LPT3"
                        | "LPT4"
                        | "LPT5"
                        | "LPT6"
                        | "LPT7"
                        | "LPT8"
                        | "LPT9"
                )
        })
}

fn archive_href(path: &str) -> String {
    let mut href = String::from("book");
    for segment in path.split('/') {
        write!(href, "/{}", utf8_percent_encode(segment, URL_SEGMENT)).unwrap();
    }
    href
}

fn page(item: &ManifestItem) -> bool {
    matches!(
        item.media_type.as_str(),
        "application/xhtml+xml" | "text/html" | "image/svg+xml"
    ) || item.media_type.is_empty()
        && Path::new(&item.path)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                ["html", "htm", "xhtml", "svg"]
                    .iter()
                    .any(|kind| ext.eq_ignore_ascii_case(kind))
            })
}

fn toc_link(base: &str, href: &str, pages: &HashSet<String>) -> Option<String> {
    let (path, fragment) = href.split_once('#').unwrap_or((href, ""));
    let path = path.split('?').next().unwrap_or_default();
    if path.starts_with("//") || path.contains(':') {
        return None;
    }
    let path = if path.is_empty() {
        base.to_owned()
    } else {
        resolve(base, path)
    };
    if !pages.contains(&path) {
        return None;
    }
    let mut href = archive_href(&path);
    if !fragment.is_empty() {
        let decoded = percent_decode_str(fragment).decode_utf8_lossy();
        write!(href, "#{}", utf8_percent_encode(&decoded, URL_SEGMENT)).unwrap();
    }
    Some(href)
}

pub(crate) fn navigation<T>(
    book: &mut Book,
    package: &Document<'_>,
    link: impl Fn(&str, &str) -> Option<T>,
) -> Vec<(String, T, usize)> {
    let nav_id = package
        .descendants()
        .filter(|node| name(*node, "item"))
        .find(|node| {
            node.attribute("properties")
                .is_some_and(|value| value.split_whitespace().any(|p| p == "nav"))
        })
        .and_then(|node| node.attribute("id"));
    let ncx_id = package
        .descendants()
        .find(|node| name(*node, "spine"))
        .and_then(|node| node.attribute("toc"));
    let nav = book
        .manifest
        .iter()
        .find(|item| nav_id == Some(item.id.as_str()))
        .map(|item| item.path.clone());
    let ncx = book
        .manifest
        .iter()
        .find(|item| ncx_id == Some(item.id.as_str()))
        .or_else(|| {
            book.manifest
                .iter()
                .find(|item| item.media_type == "application/x-dtbncx+xml")
        })
        .map(|item| item.path.clone());

    for (path, epub3) in [(nav, true), (ncx, false)] {
        let Some(path) = path else {
            continue;
        };
        let Ok(bytes) = book.read_bytes(&path) else {
            continue;
        };
        let Ok(text) = crate::plain::decode(&bytes) else {
            continue;
        };
        if !shallow(&text) {
            continue;
        }
        let Ok(doc) = parse_xml(&text) else {
            continue;
        };
        let root = doc.descendants().find(|node| {
            if epub3 {
                name(*node, "nav")
                    && (node
                        .attribute((EPUB_NS, "type"))
                        .is_some_and(|value| value.split_whitespace().any(|kind| kind == "toc"))
                        || node.attribute("role") == Some("doc-toc"))
            } else {
                name(*node, "navMap")
            }
        });
        let Some(root) = root else {
            continue;
        };
        let entries: Vec<_> = root
            .descendants()
            .filter_map(|node| {
                let (label, href, depth) = if epub3 && name(node, "a") {
                    let depth = node
                        .ancestors()
                        .take_while(|node| *node != root)
                        .filter(|node| name(*node, "li"))
                        .count()
                        .saturating_sub(1);
                    (node, node.attribute("href")?, depth)
                } else if !epub3 && name(node, "navPoint") {
                    let label = node.children().find(|node| name(*node, "navLabel"))?;
                    let content = node.children().find(|node| name(*node, "content"))?;
                    let depth = node
                        .ancestors()
                        .skip(1)
                        .filter(|node| name(*node, "navPoint"))
                        .count();
                    (label, content.attribute("src")?, depth)
                } else {
                    return None;
                };
                let label = label
                    .descendants()
                    .filter(Node::is_text)
                    .filter_map(|node| node.text())
                    .collect::<String>();
                let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
                (!label.is_empty()).then_some(())?;
                Some((label, link(&path, href)?, depth))
            })
            .collect();
        if !entries.is_empty() {
            return entries;
        }
    }
    Vec::new()
}

fn append_contents(index: &mut String, entries: &[TocEntry]) {
    index.push_str("<ol>\n");
    let mut open = 0;
    for entry in entries {
        let depth = entry.depth.min(open);
        while open > depth + 1 {
            index.push_str("</li></ol>\n");
            open -= 1;
        }
        if open == depth + 1 {
            index.push_str("</li>\n");
        } else if open > 0 {
            index.push_str("<ol>\n");
        }
        write!(
            index,
            "<li><a href=\"{}\">{}</a>",
            xml_escape(&entry.href),
            xml_escape(&entry.label)
        )
        .unwrap();
        open = depth + 1;
    }
    while open > 1 {
        index.push_str("</li></ol>\n");
        open -= 1;
    }
    index.push_str("</li></ol>\n");
}

fn index_html(title: &str, language: &str, spine: &[String], toc: &[TocEntry]) -> String {
    let mut index = format!(
        "<!doctype html>\n<html lang=\"{}\"><head><meta charset=\"utf-8\"><title>{}</title></head>\n<body><h1>{}</h1>\n",
        xml_escape(language), xml_escape(title), xml_escape(title)
    );
    let mut labels = HashMap::new();
    for entry in toc {
        let member = entry.href.split('#').next().unwrap_or(&entry.href);
        labels.entry(member).or_insert(&entry.label);
    }
    if toc.is_empty() {
        index.push_str("<nav id=\"toc\" role=\"doc-toc\" aria-label=\"Reading order\">\n");
    } else {
        index.push_str("<nav aria-label=\"Reading order\">\n");
    }
    let sequence: Vec<_> = spine
        .iter()
        .enumerate()
        .map(|(i, path)| {
            let href = archive_href(path);
            let label = labels
                .get(href.as_str())
                .map_or_else(|| format!("Part {}", i + 1), |label| (*label).clone());
            TocEntry {
                label,
                href,
                depth: 0,
            }
        })
        .collect();
    append_contents(&mut index, &sequence);
    index.push_str("</nav>\n");
    if !toc.is_empty() {
        index.push_str(
            "<nav id=\"toc\" role=\"doc-toc\" aria-label=\"Table of contents\"><h2>Contents</h2>\n",
        );
        append_contents(&mut index, toc);
        index.push_str("</nav>\n");
    }
    index.push_str("</body></html>\n");
    index
}

fn metadata(
    book: &Book,
    package: &Document<'_>,
    title: &str,
    language: &str,
    cover: Option<&str>,
) -> String {
    let identifier = book
        .identifier
        .clone()
        .unwrap_or_else(|| crate::util::content_uuid(&[title, language]));
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" xmlns:opf=\"http://www.idpf.org/2007/opf\" unique-identifier=\"source-id\" version=\"2.0\">\n<metadata xmlns:dc=\"{DC_NS}\">\n<dc:title>{}</dc:title>\n<dc:language>{}</dc:language>\n<dc:identifier id=\"source-id\">{}</dc:identifier>\n",
        xml_escape(title), xml_escape(language), xml_escape(&identifier),
    );
    for (tag, role, names) in [
        ("creator", "aut", &book.authors),
        ("contributor", "trl", &book.translators),
        ("contributor", "edt", &book.editors),
    ] {
        for name in names {
            writeln!(
                xml,
                "<dc:{tag} opf:role=\"{role}\">{}</dc:{tag}>",
                xml_escape(name)
            )
            .unwrap();
        }
    }
    let fields = ["publisher", "description", "subject", "date", "rights"];
    for node in package
        .descendants()
        .filter(|node| node.tag_name().namespace() == Some(DC_NS))
    {
        let field = node.tag_name().name();
        if let Some(text) = node.text().filter(|_| fields.contains(&field)) {
            writeln!(xml, "<dc:{field}>{}</dc:{field}>", xml_escape(text)).unwrap();
        }
    }
    if cover.is_some() {
        xml.push_str("<meta name=\"cover\" content=\"cover\"/>\n");
    }
    xml.push_str("</metadata>\n");
    if let Some(cover) = cover {
        let href = xml_escape(&archive_href(cover));
        let media = book
            .manifest
            .iter()
            .find(|item| item.path == cover)
            .map_or("application/octet-stream", |item| &item.media_type);
        writeln!(
            xml,
            "<manifest><item id=\"cover\" href=\"{href}\" media-type=\"{}\"/></manifest>",
            xml_escape(media)
        )
        .unwrap();
        writeln!(
            xml,
            "<guide><reference type=\"cover\" title=\"Cover\" href=\"{href}\"/></guide>"
        )
        .unwrap();
    }
    xml.push_str("</package>\n");
    xml
}

pub(crate) fn cover_id<'a>(package: &'a Document<'_>) -> Option<&'a str> {
    package
        .descendants()
        .find(|node| {
            name(*node, "item")
                && node
                    .attribute("properties")
                    .is_some_and(|value| value.split_whitespace().any(|part| part == "cover-image"))
        })
        .and_then(|node| node.attribute("id"))
        .or_else(|| {
            package
                .descendants()
                .find(|node| name(*node, "meta") && node.attribute("name") == Some("cover"))
                .and_then(|node| node.attribute("content"))
        })
}

pub fn export(input: &Path, output: &Path) -> Result<String> {
    let mut book = Book::open(input)?;
    let package_path = book.package_path.clone();
    let package_bytes = book.read_bytes(&package_path)?;
    let package_text = crate::plain::decode(&package_bytes)?;
    ensure!(
        crate::plain::xml_nesting(&package_text)
            .is_none_or(|depth| depth <= crate::htmlbook::XML_NESTING),
        "EPUB package metadata nests too deeply for HTMLZ"
    );
    let package =
        parse_xml(&package_text).context("cannot read EPUB package metadata for HTMLZ")?;
    let remote: HashSet<_> = package
        .descendants()
        .filter(|node| {
            name(*node, "item")
                && node.attribute("href").is_some_and(|href| {
                    href.starts_with("//")
                        || href.split_once(':').is_some_and(|(scheme, _)| {
                            scheme.eq_ignore_ascii_case("https")
                                || scheme.eq_ignore_ascii_case("http")
                        })
                })
        })
        .filter_map(|node| node.attribute("id"))
        .collect();
    let spine: Vec<_> = book
        .spine
        .iter()
        .map(|&i| &book.manifest[i])
        .filter(|item| !remote.contains(item.id.as_str()) && page(item))
        .map(|item| item.path.clone())
        .collect();
    ensure!(
        !spine.is_empty(),
        "EPUB has no HTML or SVG reading-order documents"
    );

    let mut seen = HashSet::new();
    let mut portable = HashMap::new();
    let mut members = Vec::new();
    for item in &book.manifest {
        if remote.contains(item.id.as_str()) {
            continue;
        }
        let path = &item.path;
        if !seen.insert(path.clone()) {
            continue;
        }
        ensure!(
            portable_path(path),
            "cannot package non-portable EPUB path {path}"
        );
        ensure!(
            portable.insert(path.to_lowercase(), path).is_none(),
            "cannot package EPUB paths that differ only in letter case: {path}"
        );
        let compression = if page(item) || item.media_type == "text/css" {
            CompressionMethod::Deflated
        } else {
            CompressionMethod::Stored
        };
        members.push((path.clone(), compression));
    }
    for path in portable.keys() {
        ensure!(
            !path
                .match_indices('/')
                .any(|(i, _)| portable.contains_key(&path[..i])),
            "cannot package an EPUB file as both a file and a directory: {path}"
        );
    }

    let cover_id = cover_id(&package);
    let cover = book
        .manifest
        .iter()
        .find(|item| {
            cover_id == Some(item.id.as_str())
                && !remote.contains(item.id.as_str())
                && item.media_type.starts_with("image/")
        })
        .map(|item| item.path.clone());
    let pages = book
        .manifest
        .iter()
        .filter(|item| !remote.contains(item.id.as_str()) && page(item))
        .map(|item| item.path.clone())
        .collect();
    let toc: Vec<_> = navigation(&mut book, &package, |base, href| {
        toc_link(base, href, &pages)
    })
    .into_iter()
    .map(|(label, href, depth)| TocEntry { label, href, depth })
    .collect();
    let title = book
        .title
        .as_deref()
        .or_else(|| input.file_stem().and_then(|stem| stem.to_str()))
        .unwrap_or("Untitled");
    let language = book.language.as_deref().unwrap_or("und");
    let index = index_html(title, language, &spine, &toc);
    let metadata = metadata(&book, &package, title, language, cover.as_deref());

    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("cannot create HTMLZ beside {}", output.display()))?;
    let mut zip = ZipWriter::new(temp.as_file_mut());
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file("index.html", deflated)?;
    zip.write_all(index.as_bytes())?;
    zip.start_file("metadata.opf", deflated)?;
    zip.write_all(metadata.as_bytes())?;
    for (member, compression) in &members {
        let options = SimpleFileOptions::default().compression_method(*compression);
        zip.start_file(format!("book/{member}"), options)?;
        book.copy_member(member, &mut zip)?;
    }
    zip.finish()?;
    temp.persist(output)
        .with_context(|| format!("cannot write {}", output.display()))?;
    Ok(format!(
        "{} reading-order documents, {} packaged files",
        spine.len(),
        members.len()
    ))
}
