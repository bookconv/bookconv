//! Add Kobo reading-position markup to an EPUB in place within its package.

use crate::epub::{parse_xml, Book};
use anyhow::{ensure, Context, Result};
use roxmltree::Node;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::io::Write;
use std::ops::Range;
use std::path::Path;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

const XHTML: &str = "http://www.w3.org/1999/xhtml";
const MARKUP_LIMIT: usize = 16 << 20;
const METADATA_LIMIT: usize = 4 << 20;
const SPAN_STYLE: &str = ".koboSpan { -webkit-text-combine: inherit; }";
const BODY_STYLE: &str = "#book-inner { margin-top: 0; margin-bottom: 0; }";

fn start_tag_end(source: &str, at: usize) -> Option<usize> {
    let mut quote = None;
    for (offset, byte) in source.as_bytes()[at..].iter().copied().enumerate() {
        if let Some(active) = quote {
            if byte == active {
                quote = None;
            }
        } else if matches!(byte, b'\'' | b'"') {
            quote = Some(byte);
        } else if byte == b'>' {
            return Some(at + offset + 1);
        }
    }
    None
}

fn inner(source: &str, node: Node<'_, '_>) -> Option<Range<usize>> {
    let range = node.range();
    let start = start_tag_end(source, range.start)?;
    let end = source[start..range.end].rfind("</")? + start;
    Some(start..end)
}

fn prefix<'a>(source: &'a str, node: Node<'_, '_>) -> &'a str {
    let from = node.range().start + 1;
    let to = source[from..]
        .find(|ch: char| ch.is_ascii_whitespace() || matches!(ch, '/' | '>'))
        .unwrap_or(0)
        + from;
    source[from..to]
        .rsplit_once(':')
        .map_or("", |(name, _)| &source[from..from + name.len() + 1])
}

fn element(node: Node<'_, '_>, name: &str) -> bool {
    node.has_tag_name((XHTML, name))
        || node.tag_name().namespace().is_none() && node.has_tag_name(name)
}

fn paragraph(node: Node<'_, '_>) -> bool {
    matches!(
        node.tag_name().name(),
        "p" | "li"
            | "dt"
            | "dd"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "td"
            | "th"
            | "figcaption"
            | "caption"
            | "blockquote"
            | "div"
            | "section"
    )
}

fn ignore(node: Node<'_, '_>) -> bool {
    (node.tag_name().namespace().is_some() && node.tag_name().namespace() != Some(XHTML))
        || matches!(
            node.tag_name().name(),
            "script"
                | "style"
                | "pre"
                | "textarea"
                | "template"
                | "noscript"
                | "ruby"
                | "svg"
                | "math"
                | "object"
                | "audio"
                | "video"
                | "select"
        )
        || node.attribute("hidden").is_some()
}

fn text_parent(node: Node<'_, '_>) -> bool {
    !matches!(
        node.tag_name().name(),
        "ol" | "ul" | "dl" | "table" | "tr" | "thead" | "tbody" | "tfoot" | "colgroup" | "picture"
    )
}

/// Return boundaries in the original XML. A markup entity or CDATA section is
/// kept intact. Each text fragment retains its original spaces and punctuation.
fn sentences(text: &str) -> Vec<&str> {
    if text.contains(['&', '<']) {
        return vec![text];
    }
    let mut fragments = Vec::new();
    let mut start = 0;
    let mut end = None;
    for (i, ch) in text.char_indices() {
        let after = i + ch.len_utf8();
        if let Some(boundary) = end {
            if ch.is_whitespace() {
                continue;
            }
            if matches!(
                ch,
                '"' | '\'' | '”' | '’' | '»' | ')' | ']' | '」' | '』' | '】'
            ) {
                end = Some(after);
                continue;
            }
            if i > boundary || text[..boundary].ends_with(['。', '！', '？', '」', '』', '】'])
            {
                fragments.push(&text[start..boundary]);
                start = boundary;
            }
            end = None;
        }
        if matches!(
            ch,
            '.' | '!' | '?' | '…' | '。' | '！' | '？' | '؟' | '।' | '॥'
        ) {
            end = Some(after);
        }
    }
    fragments.push(&text[start..]);
    fragments
}

struct Positions<'a> {
    ids: HashSet<&'a str>,
    block: Option<roxmltree::NodeId>,
    paragraph: usize,
    segment: usize,
    count: usize,
}

impl Positions<'_> {
    fn wrap(&mut self, out: &mut String, xml: &str, block: roxmltree::NodeId, prefix: &str) {
        if self.block != Some(block) {
            self.block = Some(block);
            self.paragraph += 1;
            self.segment = 0;
        }
        let id = loop {
            self.segment += 1;
            let id = format!("kobo.{}.{}", self.paragraph, self.segment);
            if !self.ids.contains(id.as_str()) {
                break id;
            }
        };
        self.count += 1;
        write!(
            out,
            r#"<{prefix}span class="koboSpan" id="{id}">{xml}</{prefix}span>"#
        )
        .unwrap();
    }
}

fn add_markup(source: &str) -> Result<Option<(String, usize)>> {
    let tree = parse_xml(source).context("invalid XHTML")?;
    let root = tree.root_element();
    ensure!(element(root, "html"), "chapter is not XHTML");
    let body = root
        .children()
        .find(|n| element(*n, "body"))
        .context("XHTML has no body")?;
    let head = root
        .children()
        .find(|n| element(*n, "head"))
        .context("XHTML has no head")?;
    let (Some(body_range), Some(head_range)) = (inner(source, body), inner(source, head)) else {
        // Empty self-closing bodies have no reading positions.
        if source[body.range()].ends_with("/>") {
            return Ok(None);
        }
        anyhow::bail!("XHTML head or body has no closing tag");
    };
    let body_prefix = prefix(source, body);
    let head_prefix = prefix(source, head);

    let ids: HashSet<_> = root
        .descendants()
        .filter_map(|n| n.attribute("id"))
        .collect();
    if body.children().any(|n| {
        element(n, "div")
            && n.attribute("id") == Some("book-columns")
            && n.children()
                .any(|inner| element(inner, "div") && inner.attribute("id") == Some("book-inner"))
    }) {
        return Ok(None);
    }
    ensure!(
        !ids.contains("book-columns") && !ids.contains("book-inner"),
        "chapter uses reserved Kobo wrapper IDs"
    );
    let mut positions = Positions {
        ids,
        block: None,
        paragraph: 0,
        segment: 0,
        count: 0,
    };
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut cursor = body_range.start;
    for node in body.descendants().skip(1) {
        let text = node.is_text();
        let image = element(node, "img");
        if !(text || image) {
            continue;
        }
        let range = node.range();
        if range.start < cursor || range.end > body_range.end {
            // A parsed entity can refer into its declaration instead of the body.
            continue;
        }
        let Some(parent) = node.parent() else {
            continue;
        };
        if !text_parent(parent) || parent.ancestors().take_while(|n| *n != body).any(ignore) {
            continue;
        }
        let xml = &source[range.clone()];
        if text && node.text().is_none_or(|value| value.trim().is_empty()) {
            continue;
        }
        let block = parent
            .ancestors()
            .find(|n| paragraph(*n))
            .unwrap_or(body)
            .id();
        let tag_prefix = prefix(source, parent);
        let mut value = String::new();
        if image {
            positions.wrap(&mut value, xml, block, tag_prefix);
        } else {
            for fragment in sentences(xml) {
                if fragment.trim().is_empty() {
                    value.push_str(fragment);
                } else {
                    positions.wrap(&mut value, fragment, block, tag_prefix);
                }
            }
        }
        cursor = range.end;
        edits.push((range, value));
    }

    let mut css = String::new();
    for (id, style) in [
        ("kobostylehacks", BODY_STYLE),
        ("koboSpanStyle", SPAN_STYLE),
    ] {
        if !positions.ids.contains(id) {
            write!(
                css,
                r#"<{head_prefix}style type="text/css">{style}</{head_prefix}style>"#
            )
            .unwrap();
        }
    }
    let mut result = String::with_capacity(source.len() + positions.count * 48);
    // A well-formed XHTML head precedes its body.
    ensure!(
        head_range.end <= body_range.start,
        "XHTML head must precede the body"
    );
    result.push_str(&source[..head_range.end]);
    result.push_str(&css);
    result.push_str(&source[head_range.end..body_range.start]);
    write!(
        result,
        r#"<{body_prefix}div id="book-columns"><{body_prefix}div id="book-inner">"#
    )
    .unwrap();
    let mut from = body_range.start;
    for (range, replacement) in edits {
        result.push_str(&source[from..range.start]);
        result.push_str(&replacement);
        from = range.end;
    }
    result.push_str(&source[from..body_range.end]);
    write!(result, "</{body_prefix}div></{body_prefix}div>").unwrap();
    result.push_str(&source[body_range.end..]);
    Ok(Some((result, positions.count)))
}

#[derive(Clone, Copy)]
enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    fn of(bytes: &[u8]) -> Self {
        match bytes {
            [0xff, 0xfe, ..] => Self::Utf16Le,
            [0xfe, 0xff, ..] => Self::Utf16Be,
            _ => Self::Utf8,
        }
    }

    fn write(self, text: &str, mut to: impl Write) -> std::io::Result<()> {
        match self {
            Self::Utf8 => to.write_all(text.as_bytes()),
            Self::Utf16Le | Self::Utf16Be => {
                let little = matches!(self, Self::Utf16Le);
                let mut result = Vec::with_capacity(text.len() * 2 + 2);
                result.extend_from_slice(if little { &[0xff, 0xfe] } else { &[0xfe, 0xff] });
                for unit in text.encode_utf16() {
                    result.extend_from_slice(&if little {
                        unit.to_le_bytes()
                    } else {
                        unit.to_be_bytes()
                    });
                }
                to.write_all(&result)
            }
        }
    }
}

fn rendition_property<'a>(prefixes: &HashSet<&str>, value: &'a str) -> Option<&'a str> {
    let (prefix, property) = value.split_once(':')?;
    prefixes.contains(prefix).then_some(property)
}

pub(crate) fn export(input: &Path, output: &Path) -> Result<String> {
    let mut book = Book::open(input)?;
    if book
        .archive
        .index_for_name("META-INF/encryption.xml")
        .is_some()
    {
        let bytes = book.read_bytes_limited("META-INF/encryption.xml", METADATA_LIMIT)?;
        let text = crate::plain::decode(&bytes)?;
        let encryption = parse_xml(&text).context("invalid EPUB encryption metadata")?;
        for item in encryption
            .descendants()
            .filter(|n| n.tag_name().name() == "EncryptedData")
        {
            let algorithm = item
                .children()
                .find(|n| n.tag_name().name() == "EncryptionMethod")
                .and_then(|n| n.attribute("Algorithm"));
            ensure!(
                matches!(
                    algorithm,
                    Some("http://www.idpf.org/2008/embedding" | "http://ns.adobe.com/pdf/enc#RC")
                ),
                "EPUB contains DRM-protected content"
            );
        }
    }
    ensure!(
        book.archive
            .index_for_name("META-INF/signatures.xml")
            .is_none(),
        "a signed EPUB cannot be modified without invalidating its signature"
    );
    let package_path = book.package_path.clone();
    let package = book.read_bytes_limited(&package_path, METADATA_LIMIT)?;
    let package_text = crate::plain::decode(&package)?;
    let package = parse_xml(&package_text).context("invalid EPUB package document")?;
    const RENDITION: &str = "http://www.idpf.org/vocab/rendition/#";
    let mut rendition = HashSet::from(["rendition"]);
    let declarations: Vec<_> = package
        .root_element()
        .attribute("prefix")
        .unwrap_or("")
        .split_ascii_whitespace()
        .collect();
    for pair in declarations.chunks_exact(2) {
        if let Some(prefix) = pair[0].strip_suffix(':') {
            if pair[1] == RENDITION {
                rendition.insert(prefix);
            } else {
                rendition.remove(prefix);
            }
        }
    }

    let fixed = package.descendants().any(|n| {
        n.has_tag_name("meta")
            && n.attribute("property")
                .and_then(|value| rendition_property(&rendition, value))
                == Some("layout")
            && n.attribute("refines").is_none()
            && n.text().is_some_and(|text| text.trim() == "pre-paginated")
    });
    let fixed_or_reflowable = package
        .descendants()
        .filter(|n| n.has_tag_name("itemref"))
        .filter_map(|n| {
            let property = n.attribute("properties")?;
            let fixed = property
                .split_ascii_whitespace()
                .filter_map(|name| rendition_property(&rendition, name))
                .find_map(|name| match name {
                    "layout-pre-paginated" => Some(true),
                    "layout-reflowable" => Some(false),
                    _ => None,
                })?;
            Some((n.attribute("idref")?, fixed))
        })
        .collect::<std::collections::HashMap<_, _>>();
    let chapters: HashSet<_> = book
        .spine
        .iter()
        .map(|&i| &book.manifest[i])
        .filter(|item| item.media_type == "application/xhtml+xml" || item.media_type == "text/html")
        .filter(|item| {
            !fixed_or_reflowable
                .get(item.id.as_str())
                .copied()
                .unwrap_or(fixed)
        })
        .map(|item| item.path.as_str())
        .collect();
    for path in &chapters {
        ensure!(
            book.archive.index_for_name(path).is_some(),
            "EPUB chapter {path} is missing"
        );
    }

    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    let mut temp = builder
        .tempfile_in(parent)
        .with_context(|| format!("cannot create KEPUB in {}", parent.display()))?;
    let mut zip = ZipWriter::new(temp.as_file_mut());
    zip.start_file(
        "mimetype",
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
    )?;
    zip.write_all(b"application/epub+zip")?;
    let compression = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(3));
    let mut count = 0;
    let mut marked = 0;
    for i in 0..book.archive.len() {
        let member = book.archive.by_index_raw(i)?;
        let path = member.name().to_owned();
        ensure!(
            !member.encrypted(),
            "ZIP-encrypted EPUB content is not supported"
        );
        ensure!(
            member.enclosed_name().is_some() && !member.is_symlink(),
            "unsafe EPUB archive entry: {path}"
        );
        if path == "mimetype" {
            continue;
        }
        if !chapters.contains(path.as_str()) {
            zip.raw_copy_file(member)?;
            continue;
        }
        drop(member);
        {
            let mut chapter = book.archive.by_index(i)?;
            let bytes = crate::epub::read_member_limited(&mut chapter, &path, MARKUP_LIMIT)?;
            let encoding = Encoding::of(&bytes);
            let text = match encoding {
                Encoding::Utf8 => std::borrow::Cow::Borrowed(
                    std::str::from_utf8(&bytes)
                        .with_context(|| format!("XHTML chapter {path} is not UTF-8 or UTF-16"))?,
                ),
                _ => crate::plain::decode(&bytes)?,
            };
            if let Some((html, spans)) = add_markup(text.trim_start_matches('\u{feff}'))
                .with_context(|| format!("cannot annotate {path}"))?
            {
                ensure!(
                    html.len() <= 64 << 20,
                    "annotated XHTML exceeds the size limit"
                );
                zip.start_file(&path, compression)?;
                encoding.write(&html, &mut zip)?;
                marked += 1;
                count += spans;
                continue;
            }
        }
        zip.raw_copy_file(book.archive.by_index_raw(i)?)?;
    }
    zip.finish()?;
    // The source handle must be closed before replacing it on Windows.
    drop(book);
    temp.persist(output)
        .with_context(|| format!("cannot write {}", output.display()))?;
    Ok(format!(
        "{marked} chapters annotated, {count} Kobo locations"
    ))
}
