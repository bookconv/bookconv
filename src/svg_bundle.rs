//! Make exported SVG images independent of the original EPUB's ZIP layout.

use crate::epub::destination;
use crate::util::{raster_type, xml_escape};
use base64::{engine::general_purpose::STANDARD, Engine};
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

/// Only loads referenced, manifest-listed files via `read`. Raster images and
/// ordinary fonts can be embedded in an SVG used as a Markdown image, including
/// in viewers that limit external resource loads inside images.
pub(crate) fn embed(
    bytes: Vec<u8>,
    path: &str,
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
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut remaining = EMBEDDED_LIMIT;
    let mut styles = String::new();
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
        let media = attrs.attribute("media").map_or_else(String::new, |value| {
            format!(" media=\"{}\"", xml_escape(value))
        });
        let css = inline_css(&css, &target, &mut remaining, &mut read);
        let _ = write!(
            styles,
            "<style type=\"text/css\"{media}>{}</style>",
            xml_escape(&css)
        );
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
        } else if node.has_tag_name((SVG, "style")) {
            if let Some(child) = node
                .first_child()
                .filter(|node| node.is_text() && node.next_sibling().is_none())
            {
                let css = child.text().unwrap_or_default();
                let bundled = inline_css(css, path, &mut remaining, &mut read);
                if css != bundled {
                    edits.push((child.range(), xml_escape(&bundled)));
                }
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
