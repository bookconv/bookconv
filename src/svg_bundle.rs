//! Make exported SVG images independent of the original EPUB's ZIP layout.

mod fonts;

use crate::epub::destination;
use crate::util::{raster_type, xml_escape};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::borrow::Cow;
use std::fmt::Write;
use std::ops::Range;

const SVG: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const RESOURCE_LIMIT: usize = 8 << 20;
const STYLESHEET_LIMIT: usize = 1 << 20;
const EMBEDDED_LIMIT: usize = 24 << 20;

fn asset_path(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') {
        return None;
    }
    let target = destination(base, href)?;
    target.fragment.is_empty().then_some(target.path)
}

fn media_type(bytes: &[u8], fonts: bool) -> Option<&'static str> {
    if let Some((_, media)) = raster_type(bytes) {
        return Some(media);
    }
    if fonts {
        Some(match bytes.get(..4)? {
            b"OTTO" => "font/otf",
            b"\0\x01\0\0" | b"true" => "font/ttf",
            b"wOFF" => "font/woff",
            b"wOF2" => "font/woff2",
            _ => return None,
        })
    } else {
        None
    }
}

fn asset_url(
    base: &str,
    href: &str,
    fonts: bool,
    remaining: &mut usize,
    read: &mut impl FnMut(&str, usize) -> Option<Vec<u8>>,
) -> Option<String> {
    let target = asset_path(base, href)?;
    let bytes = read(&target, RESOURCE_LIMIT.min(*remaining))?;
    let media = media_type(&bytes, fonts)?;
    let length = bytes.len().div_ceil(3) * 4;
    *remaining = remaining.checked_sub(length)?;
    Some(format!("data:{media};base64,{}", STANDARD.encode(bytes)))
}

fn inline_css(
    css: &str,
    base: &str,
    remaining: &mut usize,
    read: &mut impl FnMut(&str, usize) -> Option<Vec<u8>>,
) -> String {
    crate::htmlbook::css::rewrite(css, &mut |href| {
        let href = href.trim();
        if href.starts_with('#') || href.starts_with("data:") {
            Some(href.to_owned())
        } else {
            asset_url(base, href, true, remaining, read)
        }
    })
}

struct Style {
    css: String,
    path: String,
    media: Option<String>,
}

/// Only loads referenced, manifest-listed files via `read`. Raster images and
/// ordinary fonts can be embedded in an SVG used as a Markdown image, including
/// in viewers that limit external resource loads inside images.
pub(crate) fn embed(
    bytes: Vec<u8>,
    path: &str,
    read: impl FnMut(&str, usize) -> Option<Vec<u8>>,
) -> Vec<u8> {
    embed_with_styles(bytes, path, None, read)
}

fn embed_with_styles(
    bytes: Vec<u8>,
    path: &str,
    chapter_styles: Option<&[Style]>,
    mut read: impl FnMut(&str, usize) -> Option<Vec<u8>>,
) -> Vec<u8> {
    let Some(text) = std::str::from_utf8(&bytes).ok() else {
        return bytes;
    };
    let Ok(tree) = roxmltree::Document::parse(text) else {
        return bytes;
    };
    let root = tree.root_element();
    if !root.has_tag_name((SVG, "svg")) {
        return bytes;
    }
    let svg_styles = root.descendants().filter_map(svg_style_text);
    let fonts = chapter_styles.and_then(|sheets| {
        if root.descendants().any(|node| {
            node.has_tag_name((SVG, "style")) && svg_style_text(node).is_none()
                || matches!(
                    node.tag_name().name(),
                    "foreignObject"
                        | "animate"
                        | "animateColor"
                        | "animateMotion"
                        | "animateTransform"
                        | "set"
                        | "discard"
                )
        }) {
            return None;
        }
        let mut references = fonts::References::default();
        for sheet in sheets {
            references.add_sheet(&sheet.css);
        }
        for text in svg_styles.clone() {
            references.add_sheet(text.text().unwrap_or_default());
        }
        for node in root.descendants().filter(roxmltree::Node::is_element) {
            for name in ["font-family", "font", "style"] {
                if let Some(value) = node.attribute(name) {
                    references.add(value);
                }
            }
        }
        Some(references)
    });
    let prune = |css| {
        fonts
            .as_ref()
            .map_or(Cow::Borrowed(css), |refs| refs.prune(css))
    };

    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut remaining = EMBEDDED_LIMIT;
    let mut styles = String::new();
    for sheet in chapter_styles.unwrap_or_default() {
        let css = inline_css(&prune(&sheet.css), &sheet.path, &mut remaining, &mut read);
        append_style(&mut styles, &css, sheet.media.as_deref());
    }
    for node in tree.root().children() {
        let Some(pi) = node.pi().filter(|pi| pi.target == "xml-stylesheet") else {
            continue;
        };
        let Some(attrs) = pi.value else { continue };
        let xml = format!("<sheet {attrs}/>");
        let Ok(record) = roxmltree::Document::parse(&xml) else {
            continue;
        };
        let attrs = record.root_element();
        if attrs
            .attribute("type")
            .is_some_and(|kind| kind != "text/css")
            || attrs.attribute("alternate") == Some("yes")
        {
            continue;
        }
        let Some(target) = attrs
            .attribute("href")
            .and_then(|href| asset_path(path, href))
        else {
            continue;
        };
        let Some(css) = read(&target, STYLESHEET_LIMIT).and_then(|css| String::from_utf8(css).ok())
        else {
            continue;
        };
        let css = inline_css(&css, &target, &mut remaining, &mut read);
        append_style(&mut styles, &css, attrs.attribute("media"));
        edits.push((node.range(), String::new()));
    }
    if !styles.is_empty() {
        // An empty root has no visible content for a stylesheet to affect.
        if let Some(first) = root.first_child() {
            let at = first.range().start;
            edits.push((at..at, styles));
        }
    }

    for node in root.descendants().filter(|node| node.is_element()) {
        if node.has_tag_name((SVG, "image")) {
            for attr in node.attributes().filter(|attr| {
                attr.name() == "href" && matches!(attr.namespace(), None | Some(XLINK))
            }) {
                if let Some(url) = asset_url(path, attr.value(), false, &mut remaining, &mut read) {
                    edits.push((attr.range_value(), url));
                }
            }
        } else if let Some(child) = svg_style_text(node) {
            let css = child.text().unwrap_or_default();
            let bundled = inline_css(&prune(css), path, &mut remaining, &mut read);
            if css != bundled {
                edits.push((child.range(), xml_escape(&bundled)));
            }
        }
    }
    if edits.is_empty() {
        return bytes;
    }
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut out = String::with_capacity(text.len());
    let mut next = 0;
    for (range, value) in edits {
        out.push_str(&text[next..range.start]);
        out.push_str(&value);
        next = range.end;
    }
    out.push_str(&text[next..]);
    out.into_bytes()
}

fn svg_style_text<'a, 'input>(
    node: roxmltree::Node<'a, 'input>,
) -> Option<roxmltree::Node<'a, 'input>> {
    if !node.has_tag_name((SVG, "style")) {
        return None;
    }
    node.first_child()
        .filter(|child| child.is_text() && child.next_sibling().is_none())
}

fn append_style(styles: &mut String, css: &str, media: Option<&str>) {
    let media = media.map_or_else(String::new, |value| {
        format!(" media=\"{}\"", xml_escape(value))
    });
    let _ = write!(
        styles,
        "<style xmlns=\"{SVG}\" type=\"text/css\"{media}>{}</style>",
        xml_escape(css)
    );
}

pub(crate) fn vector_content(node: roxmltree::Node<'_, '_>) -> bool {
    node.descendants().any(|child| {
        child.tag_name().namespace() == Some(SVG)
            && matches!(
                child.tag_name().name(),
                "text"
                    | "path"
                    | "line"
                    | "rect"
                    | "circle"
                    | "ellipse"
                    | "polygon"
                    | "polyline"
                    | "use"
                    | "foreignObject"
            )
    })
}

// A fragment can inherit namespace declarations from its XHTML wrapper. Rebuild
// the outer start tag with the effective declarations and the original attributes.
fn standalone(node: roxmltree::Node<'_, '_>, html: &str) -> Option<String> {
    let source = &html[node.range()];
    let end = source
        .as_bytes()
        .iter()
        .scan(None, |quote, &byte| {
            if *quote == Some(byte) {
                *quote = None;
                Some(false)
            } else if quote.is_none() && matches!(byte, b'"' | b'\'') {
                *quote = Some(byte);
                Some(false)
            } else {
                Some(byte == b'>' && quote.is_none())
            }
        })
        .position(|ends_tag| ends_tag)?;
    let tag = source[1..end]
        .split(|c: char| c.is_ascii_whitespace() || c == '/')
        .next()?;
    let mut svg = String::with_capacity(source.len());
    let _ = write!(svg, "<{tag}");
    for namespace in node.namespaces() {
        let uri = xml_escape(namespace.uri());
        if let Some(prefix) = namespace.name() {
            let _ = write!(svg, " xmlns:{prefix}=\"{uri}\"");
        } else {
            let _ = write!(svg, " xmlns=\"{uri}\"");
        }
    }
    for attr in node.attributes() {
        svg.push(' ');
        svg.push_str(&html[attr.range()]);
    }
    svg.push_str(&source[end..]);
    Some(svg)
}

fn chapter_styles(
    tree: &roxmltree::Document<'_>,
    path: &str,
    read: &mut impl FnMut(&str, usize) -> Option<Vec<u8>>,
) -> Vec<Style> {
    let mut styles = Vec::new();
    let mut available = STYLESHEET_LIMIT;
    for node in tree.descendants().filter(|node| {
        node.is_element()
            && !node
                .ancestors()
                .any(|parent| parent.has_tag_name((SVG, "svg")))
            && !node.has_attribute("disabled")
    }) {
        let sheet = if node.has_tag_name("link")
            && node
                .attribute("rel")
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("stylesheet"))
        {
            node.attribute("href")
                .and_then(|href| asset_path(path, href))
                .and_then(|target| {
                    let content = String::from_utf8(read(&target, available)?).ok()?;
                    Some((target, content))
                })
        } else if node.has_tag_name("style") {
            node.text()
                .filter(|text| text.len() <= available)
                .map(|css| (path.to_owned(), css.to_owned()))
        } else {
            None
        };
        if let Some((path, css)) = sheet {
            available -= css.len();
            styles.push(Style {
                css,
                path,
                media: node.attribute("media").map(str::to_owned),
            });
        }
    }

    styles
}

pub(crate) fn embed_figure(
    node: roxmltree::Node<'_, '_>,
    path: &str,
    mut read: impl FnMut(&str, usize) -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let svg = standalone(node, node.document().input_text())?.into_bytes();
    if node == node.document().root_element() {
        let mut available = STYLESHEET_LIMIT;
        let mut styles = Vec::new();
        for pi in node
            .document()
            .root()
            .children()
            .filter_map(|child| child.pi())
        {
            if pi.target != "xml-stylesheet" {
                continue;
            }
            let attributes = format!("<link {}/>", pi.value.unwrap_or_default());
            let Ok(source) = roxmltree::Document::parse(&attributes) else {
                continue;
            };
            let link = source.root_element();
            if link
                .attribute("type")
                .is_some_and(|kind| kind != "text/css")
                || link.attribute("alternate") == Some("yes")
            {
                continue;
            }
            let Some(path) = link
                .attribute("href")
                .and_then(|href| asset_path(path, href))
            else {
                continue;
            };
            let Some(css) = read(&path, available).and_then(|bytes| String::from_utf8(bytes).ok())
            else {
                continue;
            };
            available -= css.len();
            styles.push(Style {
                css,
                path,
                media: link.attribute("media").map(str::to_owned),
            });
        }
        Some(embed_with_styles(svg, path, Some(&styles), read))
    } else {
        let styles = chapter_styles(node.document(), path, &mut read);
        Some(embed_with_styles(svg, path, Some(&styles), read))
    }
}

pub(crate) fn embedded_font_faces(tree: &roxmltree::Document<'_>) -> Vec<(String, Vec<u8>)> {
    tree.descendants()
        .filter_map(svg_style_text)
        .filter_map(|text| text.text())
        .flat_map(fonts::embedded_faces)
        .collect()
}

/// Move static artwork out of XHTML before the Markdown parser flattens its
/// text. Simple raster cover wrappers keep their existing image export.
pub(crate) fn extract_inline<'a>(
    html: &'a str,
    path: &str,
    mut read: impl FnMut(&str, usize) -> Option<Vec<u8>>,
    mut save: impl FnMut(Vec<u8>) -> String,
) -> Cow<'a, str> {
    if !html.contains("<svg") && !html.contains(":svg") {
        return Cow::Borrowed(html);
    }
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let Ok(tree) = roxmltree::Document::parse_with_options(html, options) else {
        return Cow::Borrowed(html);
    };
    let mut figures = tree
        .descendants()
        .filter(|node| {
            node.has_tag_name((SVG, "svg"))
                && node
                    .ancestors()
                    .skip(1)
                    .any(|parent| parent.has_tag_name("body"))
                && !node
                    .ancestors()
                    .skip(1)
                    .any(|parent| parent.has_tag_name((SVG, "svg")))
                && vector_content(*node)
                && !node.descendants().any(|child| {
                    child.has_tag_name("script")
                        || child.attributes().any(|attr| attr.name().starts_with("on"))
                })
        })
        .peekable();
    if figures.peek().is_none() {
        return Cow::Borrowed(html);
    }

    let styles = chapter_styles(&tree, path, &mut read);

    let mut output = String::with_capacity(html.len());
    let mut offset = 0;
    for figure in figures {
        let Some(svg) = standalone(figure, html) else {
            continue;
        };
        if roxmltree::Document::parse(&svg).is_err() {
            continue;
        }
        let src = save(embed_with_styles(
            svg.into_bytes(),
            path,
            Some(&styles),
            &mut read,
        ));
        let alt = if figure.attribute("aria-hidden") == Some("true") {
            String::new()
        } else if let Some(label) = figure.attribute("aria-label").or_else(|| {
            figure
                .children()
                .find(|node| node.has_tag_name((SVG, "title")))
                .and_then(|node| node.text())
        }) {
            label.to_owned()
        } else {
            figure
                .descendants()
                .filter(|node| node.has_tag_name((SVG, "text")))
                .flat_map(|text| text.descendants().filter(roxmltree::Node::is_text))
                .filter_map(|node| node.text())
                .flat_map(str::split_whitespace)
                .collect::<Vec<_>>()
                .join(" ")
        };
        let range = figure.range();
        output.push_str(&html[offset..range.start]);
        for node in figure.descendants().filter(roxmltree::Node::is_element) {
            if let Some(id) = node.attribute("id") {
                let _ = write!(output, "<span id=\"{}\"></span>", xml_escape(id));
            }
        }
        let _ = write!(
            output,
            "<img src=\"{}\" alt=\"{}\"/>",
            xml_escape(&src),
            xml_escape(&alt)
        );
        offset = range.end;
    }
    if offset == 0 {
        return Cow::Borrowed(html);
    }
    output.push_str(&html[offset..]);
    Cow::Owned(output)
}
