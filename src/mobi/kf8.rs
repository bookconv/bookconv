//! KF8 (AZW3): rebuild the original XHTML files from skeletons and fragments,
//! and turn `kindle:` links back into ordinary file links.

use super::index::{place_unlinked, read_index, toc_order};
use super::{kf8_resources, metadata, raw_text, u32be, Container, Header, NONE};
use crate::publication::{Part, Publication, Style, TocEntry};
use crate::util::xml_escape;
use anyhow::Result;
use regex::{bytes, Captures, Regex};
use std::ops::Range;
use std::sync::LazyLock;

/// An SVG loaded via an HTML image cannot fetch its own external raster.
/// Return the raster directly for the simple, full-page wrappers Kindle emits.
fn raster_wrapper(svg: &str) -> Option<String> {
    const SVG: &str = "http://www.w3.org/2000/svg";
    const XLINK: &str = "http://www.w3.org/1999/xlink";
    let doc = roxmltree::Document::parse(svg).ok()?;
    let root = doc.root_element();
    let mut children = root.children().filter(|node| node.is_element());
    let image = children.next()?;
    if !root.has_tag_name((SVG, "svg"))
        || !image.has_tag_name((SVG, "image"))
        || children.next().is_some()
        || root.attributes().any(|attribute| matches!(attribute.name(), "transform" | "style"))
        || image.attributes().any(|attribute| {
            !matches!(attribute.name(), "width" | "height" | "href")
        })
    {
        return None;
    }
    image.attribute((XLINK, "href")).or_else(|| image.attribute("href")).map(str::to_owned)
}

#[test]
fn finds_raster_in_an_image_only_svg_wrapper() {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><image width="1600" height="2400" xlink:href="images/cover.jpg"/></svg>"#;
    assert_eq!(raster_wrapper(svg).as_deref(), Some("images/cover.jpg"));
    assert!(raster_wrapper(&svg.replace("</svg>", "<rect/></svg>")).is_none());
}

/// Deepest element nesting the XML parser is given; it recurses once per level.
/// Real books stay under a tenth of this.
const MAX_NESTING: usize = 256;

/// How deeply elements nest in `markup`, never less than an XML parser would
/// find. Tags inside a DOCTYPE count, so markup held in entities is included.
fn nesting(markup: &[u8]) -> usize {
    let skip = |from: usize, end: &[u8]| {
        markup[from..]
            .windows(end.len())
            .position(|window| window == end)
            .map_or(markup.len(), |at| from + at + end.len())
    };
    let (mut depth, mut deepest) = (0usize, 0usize);
    let mut i = 0;
    while let Some(lt) = markup[i..].iter().position(|&b| b == b'<').map(|at| i + at) {
        let rest = &markup[lt..];
        i = if rest.starts_with(b"<!--") {
            skip(lt + 4, b"-->")
        } else if rest.starts_with(b"<![CDATA[") {
            skip(lt + 9, b"]]>")
        } else if rest.starts_with(b"<?") {
            skip(lt + 2, b"?>")
        } else if rest.starts_with(b"</") {
            depth = depth.saturating_sub(1);
            lt + 2
        } else if rest
            .get(1)
            .is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_' || b == b':' || b >= 0x80)
        {
            let mut quote = None;
            let end = rest.iter().position(|&b| match quote {
                Some(open) => {
                    if b == open {
                        quote = None;
                    }
                    false
                }
                None if b == b'"' || b == b'\'' => {
                    quote = Some(b);
                    false
                }
                None => b == b'>',
            });
            let Some(end) = end else { break };
            if rest[end - 1] != b'/' {
                depth += 1;
                deepest = deepest.max(depth);
            }
            lt + end + 1
        } else {
            lt + 1
        };
    }
    deepest
}

/// Build one file from its skeleton and fragments.
///
/// Each fragment is inserted at `min(position, current length)`, where the
/// position is in the coordinates of the file as assembled so far. Fragments
/// almost always arrive in increasing order, which lets the file be built in
/// one pass; the first one that does not switches to inserting in place.
///
/// Inserting in place moves the rest of the buffer each time. `work` is the
/// number of bytes that may still be moved that way; `None` means it ran out,
/// which only a crafted fragment table can cause.
fn assemble(skel: &[u8], fragments: &[(usize, &[u8])], work: &mut u64) -> Option<Vec<u8>> {
    let mut built: Vec<u8> = Vec::with_capacity(skel.len());
    let mut consumed = 0usize; // skeleton bytes already copied into `built`
    let mut in_place: Option<Vec<u8>> = None;
    for &(position, slice) in fragments {
        if let Some(buf) = &mut in_place {
            let at = position.min(buf.len());
            *work = work.checked_sub((buf.len() - at + slice.len()) as u64)?;
            buf.splice(at..at, slice.iter().copied());
            continue;
        }
        // While building in one pass the file so far is `built` + `skel[consumed..]`.
        let at = position.min(built.len() + (skel.len() - consumed));
        if at >= built.len() {
            let upto = consumed + (at - built.len());
            built.extend_from_slice(&skel[consumed..upto]);
            built.extend_from_slice(slice);
            consumed = upto;
        } else {
            let mut buf = std::mem::take(&mut built);
            buf.extend_from_slice(&skel[consumed..]);
            consumed = skel.len();
            buf.splice(at..at, slice.iter().copied());
            in_place = Some(buf);
        }
    }
    Some(match in_place {
        Some(buf) => buf,
        None => {
            built.extend_from_slice(&skel[consumed..]);
            built
        }
    })
}

#[cfg(test)]
mod assemble_tests {
    use super::assemble;

    /// The definition: insert each fragment in place, one after another.
    fn reference(skel: &[u8], fragments: &[(usize, &[u8])]) -> Vec<u8> {
        let mut buf = skel.to_vec();
        for &(position, slice) in fragments {
            let at = position.min(buf.len());
            buf.splice(at..at, slice.iter().copied());
        }
        buf
    }

    #[test]
    fn one_pass_assembly_matches_in_place_insertion() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for case in 0..20_000 {
            let skel: Vec<u8> = (0..next() % 40).map(|i| b'a' + (i % 26) as u8).collect();
            let count = (next() % 7) as usize;
            let pieces: Vec<Vec<u8>> = (0..count)
                .map(|k| vec![b'0' + k as u8; (next() % 6) as usize])
                .collect();
            let mut position = 0usize;
            let fragments: Vec<(usize, &[u8])> = pieces
                .iter()
                .map(|piece| {
                    // Mostly increasing, sometimes jumping backwards or far past the end.
                    position = match next() % 10 {
                        0..=6 => position.saturating_add(piece.len() + (next() % 8) as usize),
                        7 => position.saturating_sub((next() % 12) as usize),
                        8 => (next() % 60) as usize,
                        _ => usize::MAX - (next() % 3) as usize,
                    };
                    (position, piece.as_slice())
                })
                .collect();
            assert_eq!(
                assemble(&skel, &fragments, &mut u64::MAX.clone()).unwrap(),
                reference(&skel, &fragments),
                "case {case}: skel {:?} fragments {:?}",
                String::from_utf8_lossy(&skel),
                fragments
            );
        }
    }

    #[test]
    fn fragments_after_an_out_of_order_one_keep_their_positions() {
        // The second fragment lands inside what is already built, forcing the
        // in-place path; the third must still go where it says, not at offset 0.
        let fragments: Vec<(usize, &[u8])> = vec![(4, b"XX"), (1, b"YY"), (9, b"ZZ")];
        assert_eq!(assemble(b"abcdefgh", &fragments, &mut u64::MAX.clone()).unwrap(), b"aYYbcdXXeZZfgh");
    }

    #[test]
    fn in_place_insertion_stops_when_its_work_budget_runs_out() {
        // Every fragment goes to the front, so each one moves the whole buffer.
        let skel = vec![b's'; 1000];
        let fragments: Vec<(usize, &[u8])> = (0..100).map(|_| (0usize, &b"f"[..])).collect();
        assert!(assemble(&skel, &fragments, &mut 10_000).is_none());
        assert!(assemble(&skel, &fragments, &mut 10_000_000).is_some());
        // In-order fragments never touch the budget.
        let ordered: Vec<(usize, &[u8])> = (0..100).map(|i| (i * 3, &b"f"[..])).collect();
        assert!(assemble(&skel, &ordered, &mut 0).is_some());
    }
}

#[cfg(test)]
mod head_tests {
    use super::normalize_document;

    #[test]
    fn normalizes_kindlegen_content_type_without_discarding_other_metadata() {
        let document = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><meta http-equiv="Content-Type" content="application/xml+xhtml; charset=UTF-8"/><meta name="generator" content="x"/><title>T</title></head><body><p>x</p></body></html>"#;
        let xhtml = normalize_document(document, "Test");
        assert!(xhtml.contains(r#"<meta charset="utf-8"/>"#));
        assert!(!xhtml.contains("http-equiv"));
        assert!(xhtml.contains(r#"<meta name="generator" content="x"/>"#));

        let valid = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><meta content='text/html; charset=UTF-8' http-equiv='content-type'/><title>T</title></head><body/></html>"#;
        assert_eq!(normalize_document(valid, "Test"), valid.replace(
            "<meta content='text/html; charset=UTF-8' http-equiv='content-type'/>",
            r#"<meta charset="utf-8"/>"#,
        ));
    }
}

/// A fresh page holding what the bounded HTML cleaner keeps of `xhtml`: its
/// text, links and images. Used for a page the XML repair pass cannot read.
/// Local style sheets the page linked stay linked.
fn rebuild_page(
    xhtml: &str,
    book_title: &str,
    language: &str,
    names: &std::collections::HashSet<String>,
    budget: &super::xhtml::Budget,
) -> String {
    static BODY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?is)<body\b(?:[^>"']|"[^"]*"|'[^']*')*>(.*)</body\s*>"#).unwrap());
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<link\b(?:[^>"']|"[^"]*"|'[^']*')*>"#).unwrap());
    static HREF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)\bhref\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
    let body = BODY.captures(xhtml).and_then(|c| c.get(1)).map_or(xhtml, |m| m.as_str());
    let head_end = BODY.find(xhtml).map_or(0, |m| m.start());
    let mut head = String::new();
    for link in LINK.find_iter(&xhtml[..head_end]) {
        let href = HREF.captures(link.as_str()).and_then(|c| c.get(1).or(c.get(2))).map(|m| m.as_str());
        if let Some(href) = href.filter(|href| names.contains(*href)) {
            if link.as_str().to_ascii_lowercase().contains("stylesheet") {
                head.push_str("<link rel=\"stylesheet\" type=\"text/css\" href=\"");
                super::xhtml::push_escaped(&mut head, href, true);
                head.push_str("\"/>");
            }
        }
    }
    let (mut title, mut lang) = (String::new(), String::new());
    super::xhtml::push_escaped(&mut title, book_title, false);
    super::xhtml::push_escaped(&mut lang, language, true);
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"{lang}\">\n\
<head><meta charset=\"utf-8\"/><title>{title}</title>{head}</head>\n<body>\n{}\n</body>\n</html>\n",
        super::xhtml::body_xhtml_keeping_paths_in(body, budget)
    )
}

/// KF8 can carry HTML or pre-HTML5 XHTML chapter headers. Make their document
/// metadata EPUB-compatible without reserializing the body or its anchors.
fn normalize_document(xhtml: &str, title: &str) -> String {
    static DOCTYPE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)^(\u{feff}?\s*(?:<\?xml\s[^?]*\?>\s*)?(?:<!--.*?-->\s*)*)<!doctype\s+html\b(?:[^>"'\[]|"[^"]*"|'[^']*')*>"#).unwrap()
    });
    static HTML: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?is)<html(?:\s(?:[^>"']|"[^"]*"|'[^']*')*)?>"#).unwrap());
    static ATTRIBUTES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\s+([^\s"'=<>/]+)\s*=\s*("[^"]*"|'[^']*')"#).unwrap());
    static HEAD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)(<head(?:\s[^>]*)?>)(.*?)(</head\s*>)").unwrap());
    static META: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?is)<meta\b(?:[^>"']|"[^"]*"|'[^']*')*>"#).unwrap());
    static TITLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<title(?:\s[^>]*?)?>(.*?)</title\s*>|<title\s*/>").unwrap()
    });

    let mut document = DOCTYPE.replace(xhtml, "${1}<!DOCTYPE html>").into_owned();
    let html_start = HTML.find(&document).map(|root| root.start());
    if let Some(root) = HTML.find(&document) {
        if !ATTRIBUTES
            .captures_iter(root.as_str())
            .any(|attribute| &attribute[1] == "xmlns")
        {
            document.insert_str(root.end() - 1, " xmlns=\"http://www.w3.org/1999/xhtml\"");
        }
    }
    if let Some(head) = HEAD.captures(&document) {
        let contents = head.get(2).unwrap();
        let mut normalized = META
            .replace_all(contents.as_str(), |meta: &Captures| {
                let tag = &meta[0];
                let mut tag_out = tag.to_string();
                if let Some(attribute) = ATTRIBUTES
                    .captures_iter(tag)
                    .find(|attribute| attribute[1].eq_ignore_ascii_case("charset"))
                {
                    let value = attribute.get(2).unwrap();
                    let quoted = value.as_str();
                    if !quoted[1..quoted.len() - 1].eq_ignore_ascii_case("utf-8") {
                        tag_out.replace_range(value.range(), "\"utf-8\"");
                    }
                }
                let equiv = ATTRIBUTES
                    .captures_iter(tag)
                    .find(|attr| attr[1].eq_ignore_ascii_case("http-equiv"));
                if let Some(equiv) = equiv {
                    let value = &equiv[2];
                    if value[1..value.len() - 1].eq_ignore_ascii_case("content-type") {
                        return "<meta charset=\"utf-8\"/>".to_string();
                    }
                    if value[1..value.len() - 1].eq_ignore_ascii_case("content-style-type") {
                        return String::new();
                    }
                }
                tag_out
            })
            .into_owned();
        let range = match TITLE.captures(&normalized) {
            Some(found)
                if found
                    .get(1)
                    .is_some_and(|value| !value.as_str().trim().is_empty()) =>
            {
                None
            }
            Some(found) => Some(found.get(0).unwrap().range()),
            None => Some(0..0),
        };
        if let Some(range) = range {
            normalized.replace_range(range, &format!("<title>{}</title>", xml_escape(title)));
        }
        document.replace_range(contents.range(), &normalized);
    }
    if let Some(start) = html_start {
        repair_structure(&mut document, start);
    }
    document
}

/// Repair well-formed XML whose nesting the XHTML content model forbids:
/// nested anchors, non-cell children of table rows, and tables inside
/// paragraphs or spans. Every repair renames or inserts tags in place and
/// leaves the surrounding markup alone, so text, links, styles and IDs survive.
fn repair_structure(document: &mut String, start: usize) {
    const XHTML: &str = "http://www.w3.org/1999/xhtml";
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\s+id\s*=\s*("[^"]*"|'[^']*')"#).unwrap());

    let source = &document[start..];
    if !["<table", "</a>", "<big", "<tt", "<img"]
        .iter()
        .any(|tag| source.contains(tag))
    {
        return;
    }
    let Ok(tree) = roxmltree::Document::parse(source) else {
        return;
    };
    let is = |node: roxmltree::Node, name: &str| node.has_tag_name((XHTML, name));
    let blank = |node: roxmltree::Node| {
        node.is_comment() || (node.is_text() && node.text().unwrap_or("").trim().is_empty())
    };
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    // Rename an element's start and end tags, keeping its attributes.
    // Only the generated unprefixed XHTML spelling is rewritten.
    let rename = |edits: &mut Vec<(Range<usize>, String)>, node: roxmltree::Node, to: &str| {
        let (range, name) = (node.range(), node.tag_name().name());
        let markup = &source[range.clone()];
        if markup
            .strip_prefix('<')
            .and_then(|text| text.strip_prefix(name))
            .is_some_and(|rest| rest.starts_with([' ', '>', '/', '\n', '\t', '\r']))
        {
            edits.push((
                range.start + 1..range.start + 1 + name.len(),
                to.to_string(),
            ));
            if !markup.ends_with("/>") {
                if let Some(closing) = markup.rfind("</") {
                    let from = range.start + closing + 2;
                    edits.push((from..from + name.len(), to.to_string()));
                }
            }
        }
    };

    for node in tree.descendants().filter(|node| node.is_element()) {
        if node.tag_name().namespace() == Some(XHTML) {
            normalize_legacy_markup(node, &mut edits, &rename);
        }
        if is(node, "table") {
            // A table is flow content. Turn the paragraphs and spans that
            // hold it into divs, looking through transparent elements.
            for parent in node.ancestors().skip(1) {
                if is(parent, "p") || is(parent, "span") {
                    rename(&mut edits, parent, "div");
                } else if !["a", "ins", "del"].iter().any(|name| is(parent, name)) {
                    break;
                }
            }
        } else if is(node, "tr") {
            // A row holds cells only: give anything else a cell of its own.
            for child in node.children().filter(|child| child.is_element()) {
                if !["td", "th", "script", "template"]
                    .iter()
                    .any(|name| is(child, name))
                {
                    let range = child.range();
                    edits.push((range.start..range.start, "<td>".to_string()));
                    edits.push((range.end..range.end, "</td>".to_string()));
                }
            }
        } else if is(node, "a") {
            let Some(outer) = node.ancestors().skip(1).find(|parent| is(*parent, "a")) else {
                continue;
            };
            if node.attribute("href").is_none() {
                // A link target inside a link: a span carries the id as well.
                rename(&mut edits, node, "span");
            } else if outer.attribute("href").is_none() {
                rename(&mut edits, outer, "span");
            } else if node.parent() == Some(outer) {
                // A link directly inside a link: end the outer link before
                // it, and resume the outer link afterwards if content remains.
                let (inner, whole) = (node.range(), outer.range());
                let Some(first) = outer.first_child() else {
                    continue;
                };
                let Some(closing) = source[whole.clone()].rfind("</") else {
                    continue;
                };
                edits.push((inner.start..inner.start, "</a>".to_string()));
                if node.next_siblings().skip(1).all(blank) {
                    edits.push((whole.start + closing..whole.end, String::new()));
                } else {
                    let open = &source[whole.start..first.range().start];
                    edits.push((inner.end..inner.end, ID.replace(open, "").into_owned()));
                }
            }
        }
    }
    // Stable, so insertions at one offset keep document order.
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    edits.dedup();
    for (range, replacement) in edits.into_iter().rev() {
        document.replace_range(start + range.start..start + range.end, &replacement);
    }
}

/// Translate the deprecated presentational markup found in EPUB 2 and KF8
/// into XHTML vocabulary and CSS while keeping existing inline CSS in charge.
fn normalize_legacy_markup(
    node: roxmltree::Node<'_, '_>,
    edits: &mut Vec<(Range<usize>, String)>,
    rename: &impl Fn(&mut Vec<(Range<usize>, String)>, roxmltree::Node<'_, '_>, &str),
) {
    fn length(value: &str) -> Option<String> {
        let value = value.trim();
        let number = value.strip_suffix('%').unwrap_or(value);
        number.parse::<u32>().ok()?;
        Some(if number == value {
            format!("{value}px")
        } else {
            value.to_owned()
        })
    }

    let tag = node.tag_name().name();
    let mut css = String::new();
    match tag {
        "big" => {
            rename(edits, node, "span");
            css.push_str("font-size:larger;");
        }
        "tt" => {
            rename(edits, node, "span");
            css.push_str("font-family:monospace;");
        }
        "td" | "th" => {
            if let Some(padding) = node
                .ancestors()
                .skip(1)
                .find(|parent| parent.has_tag_name(("http://www.w3.org/1999/xhtml", "table")))
                .and_then(|table| table.attribute("cellpadding"))
                .and_then(length)
            {
                css.push_str(&format!("padding:{padding};"));
            }
        }
        _ => {}
    }
    for attribute in node.attributes().filter(|attr| attr.namespace().is_none()) {
        let value = attribute.value().trim();
        let declaration = match (tag, attribute.name()) {
            ("table", "summary") => {
                let label = if !value.is_empty()
                    && node.attribute("aria-label").is_none()
                    && node.attribute("aria-labelledby").is_none()
                {
                    format!("aria-label=\"{}\"", xml_escape(value))
                } else {
                    String::new()
                };
                edits.push((attribute.range(), label));
                continue;
            }
            ("table", "cellpadding") => None,
            ("table", "cellspacing") => length(value).map(|n| format!("border-spacing:{n};")),
            ("table", "border") if !matches!(value, "" | "1") => {
                length(value).map(|n| format!("border:{n} outset;"))
            }
            ("table", "frame") => match value.to_ascii_lowercase().as_str() {
                "void" => Some("border-style:none;".to_string()),
                "box" | "border" => Some("border-style:outset;".to_string()),
                "above" => Some("border-style:outset none none;".to_string()),
                "below" => Some("border-style:none none outset;".to_string()),
                "hsides" => Some("border-style:outset none;".to_string()),
                "vsides" => Some("border-style:none outset;".to_string()),
                "lhs" => Some("border-style:none none none outset;".to_string()),
                "rhs" => Some("border-style:none outset none none;".to_string()),
                _ => None,
            },
            ("table", "rules") if value.eq_ignore_ascii_case("none") => None,
            ("table" | "tr" | "td" | "th" | "col" | "colgroup", "align") => {
                let align = value.to_ascii_lowercase();
                matches!(align.as_str(), "left" | "right" | "center" | "justify")
                    .then(|| format!("text-align:{align};"))
            }
            ("thead" | "tbody" | "tfoot" | "tr" | "td" | "th" | "col" | "colgroup", "valign") => {
                let align = value.to_ascii_lowercase();
                matches!(align.as_str(), "baseline" | "bottom" | "middle" | "top")
                    .then(|| format!("vertical-align:{align};"))
            }
            ("col" | "colgroup" | "td" | "th" | "table", "width") => {
                length(value).map(|n| format!("width:{n};"))
            }
            ("img", name @ ("width" | "height")) if value.ends_with('%') => {
                length(value).map(|n| format!("{name}:{n};"))
            }
            _ => continue,
        };
        if let Some(declaration) = declaration {
            css.push_str(&declaration);
        }
        edits.push((attribute.range(), String::new()));
    }
    if !css.is_empty() {
        if let Some(style) = node.attribute_node("style") {
            let from = style.range_value().start;
            edits.push((from..from, css));
        } else {
            let after_name = node.range().start + 1 + tag.len();
            edits.push((after_name..after_name, format!(" style=\"{css}\"")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_document;

    fn repaired(body: &str) -> String {
        let document = format!(
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Test</title></head><body>{body}</body></html>"#
        );
        let xhtml = normalize_document(&document, "Test");
        let text = |source: &str| -> String {
            let tree = roxmltree::Document::parse(source).expect("well-formed XHTML");
            let body = tree.descendants().find(|node| node.has_tag_name("body"));
            let nodes = body.unwrap().descendants();
            nodes.filter_map(|node| node.text().filter(|_| node.is_text())).collect()
        };
        assert_eq!(text(&xhtml), text(&document), "repairs must keep all text");
        let body = xhtml.split_once("<body>").unwrap().1;
        body.strip_suffix("</body></html>").unwrap().to_string()
    }

    #[test]
    fn repairs_invalid_table_and_anchor_structure() {
        let xhtml = repaired(concat!(
            r##"<p id="note">Text<table><tbody><tr><td>Cell</td></tr><tr><div class="break" id="calibre_pb_1"></div></tr></tbody></table></p>"##,
            "\n",
            r##"<p><a href="#note">Note<span><a id="page1"></a></span></a></p>"##
        ));
        assert!(xhtml.contains(r#"<div id="note">Text<table>"#));
        assert!(xhtml.contains(r#"<tr><td><div class="break" id="calibre_pb_1"></div></td></tr>"#));
        assert!(
            xhtml.contains(r##"<a href="#note">Note<span><span id="page1"></span></span></a>"##)
        );
    }

    #[test]
    fn legacy_html_preserves_content_and_translates_presentation() {
        let xhtml = repaired(concat!(
            r#"<table summary="Contents" cellpadding="4" cellspacing="0"><tr>"#,
            r#"<td valign="top" style="padding:2px"><big>Chapter</big> <tt>1</tt></td>"#,
            "</tr></table>",
        ));
        assert!(xhtml.contains(r#"aria-label="Contents""#));
        assert!(xhtml.contains("border-spacing:0px;"));
        assert!(xhtml.contains(r#"style="padding:4px;vertical-align:top;padding:2px""#));
        assert!(xhtml.contains(r#"<span style="font-size:larger;">Chapter</span>"#));
        assert!(xhtml.contains(r#"<span style="font-family:monospace;">1</span>"#));
        let document = r#"<html><head><meta http-equiv="Content-Type" content="application/xhtml+xml; charset=utf-8"/><meta http-equiv="Content-Style-Type" content="text/css"/></head><body/></html>"#;
        let xhtml = normalize_document(document, "Test");
        assert!(xhtml.contains(r#"<meta charset="utf-8"/>"#));
        assert!(!xhtml.contains("http-equiv"));
    }

    #[test]
    fn nested_anchors_keep_targets_links_and_text() {
        // A target inside a link, self-closing or not, becomes a span.
        assert_eq!(
            repaired(r##"<p><a class="fn" href="n.xhtml#f1">[1]<span title="2"><a id="Page_2" title="2"/></span><a id="x" class="c">y</a></a></p>"##),
            r##"<p><a class="fn" href="n.xhtml#f1">[1]<span title="2"><span id="Page_2" title="2"/></span><span id="x" class="c">y</span></a></p>"##
        );
        // A target wrapped around a link becomes a span.
        assert_eq!(
            repaired(r##"<p><a id="top">See <b><a href="#n1">one</a></b></a></p>"##),
            r##"<p><span id="top">See <b><a href="#n1">one</a></b></span></p>"##
        );
        // A link directly inside a link splits the outer link around it.
        assert_eq!(
            repaired(r##"<p><a id="o" class="k" href="#a">A <a href="#b">B</a> C <a href="#c"><i>D</i></a> </a>E</p>"##),
            r##"<p><a id="o" class="k" href="#a">A </a><a href="#b">B</a><a class="k" href="#a"> C </a><a href="#c"><i>D</i></a> E</p>"##
        );
        // Sibling and unnested anchors are left alone.
        let valid = r##"<p><a id="a"></a><a href="#a">A</a><span><a href="#b">B</a></span></p>"##;
        assert_eq!(repaired(valid), valid);
    }

    #[test]
    fn table_rows_wrap_stray_blocks_in_cells() {
        assert_eq!(
            repaired(r##"<table><tbody><tr class="r"><div class="pb" id="calibre_pb_3"></div>
</tr><tr><th>H</th><p id="p1">Loose <a href="#x">text</a></p><img src="i.png" alt=""/><td>Cell</td></tr></tbody></table>"##),
            r##"<table><tbody><tr class="r"><td><div class="pb" id="calibre_pb_3"></div></td>
</tr><tr><th>H</th><td><p id="p1">Loose <a href="#x">text</a></p></td><td><img src="i.png" alt=""/></td><td>Cell</td></tr></tbody></table>"##
        );
        let valid = r##"<table><tr><td><div id="d">x</div></td><th>y</th></tr></table>"##;
        assert_eq!(repaired(valid), valid);
    }

    #[test]
    fn tables_in_phrasing_parents_become_flow_content() {
        // The paragraph keeps its attributes, text and inline children.
        assert_eq!(
            repaired(r##"<p class="c1" id="n81"><b>Note 81:</b> Chiffre exact.
<table class="t"><tr><td>1830</td></tr></table> Suite.</p>"##),
            r##"<div class="c1" id="n81"><b>Note 81:</b> Chiffre exact.
<table class="t"><tr><td>1830</td></tr></table> Suite.</div>"##
        );
        // Every paragraph or span up to the nearest flow container changes.
        assert_eq!(
            repaired(r##"<div><p id="p"><span class="s"><a href="#p"><table><tr><td><p><span>in</span></p></td></tr></table></a></span><span>after</span></p></div>"##),
            r##"<div><div id="p"><div class="s"><a href="#p"><table><tr><td><p><span>in</span></p></td></tr></table></a></div><span>after</span></div></div>"##
        );
        let valid = r##"<div><table><tr><td><p>x</p></td></tr></table><p><span>y</span></p></div>"##;
        assert_eq!(repaired(valid), valid);
    }
}

pub(super) fn build(c: &Container, main: &Header, h: &Header) -> Result<Publication> {
    let raw = raw_text(c, h)?;

    // Flow boundaries: flow 0 is the XHTML text, later flows are CSS or SVG.
    let mut bounds: Vec<usize> = Vec::new();
    if h.fdst != NONE {
        if let Ok(rec) = c.record(h.start + h.fdst as usize) {
            if rec.starts_with(b"FDST") {
                let n = (u32be(rec, 8)? as usize).min(rec.len() / 8);
                for j in 0..n {
                    bounds.push((u32be(rec, 12 + 8 * j)? as usize).min(raw.len()));
                }
            }
        }
    }
    if bounds.is_empty() {
        bounds.push(0);
    }
    bounds.push(raw.len());
    let flows: Vec<&[u8]> = bounds
        .windows(2)
        .map(|w| &raw[w[0].min(w[1])..w[1]])
        .collect();
    let text = flows[0];

    // Rebuild each file: a skeleton with its fragments inserted.
    let mut parts: Vec<Vec<u8>> = Vec::new();
    let mut spans: Vec<(usize, usize)> = Vec::new(); // position range of each part in flow 0
    let mut frag_rows: Vec<(usize, usize)> = Vec::new(); // (insert position, part number)
    // A book that names these tables needs both: without them its files cannot be
    // told apart, and the text would come out as one malformed document.
    let table = |index: u32, name: &str| -> Result<Option<super::index::Index>> {
        if index == NONE {
            return Ok(None);
        }
        match read_index(c, h.start + index as usize) {
            Ok(index) => Ok(Some(index)),
            Err(e) => anyhow::bail!("Kindle book is corrupt ({name} table: {e})"),
        }
    };
    let skel = table(h.skeleton_index, "skeleton")?;
    let frag = table(h.fragment_index, "fragment")?;
    if skel.is_some() != frag.is_some() {
        anyhow::bail!("Kindle book is corrupt (skeleton or fragment table is missing)");
    }
    if let (Some(skel), Some(frag)) = (&skel, &frag) {
        let mut fragptr = 0;
        let mut assembled = 0usize;
        // Bytes that out-of-order fragments may move: enough for any real book.
        let mut work: u64 = (text.len() as u64).saturating_mul(64).saturating_add(1 << 26);
        for e in &skel.entries {
            let fragcnt = e.tag(1, 0).unwrap_or(0);
            let skelpos = e.tag(6, 0).unwrap_or(0).min(text.len());
            // Each file starts where the one before it ended.
            if spans.last().is_some_and(|&(_, end)| skelpos < end) {
                anyhow::bail!("Kindle book is corrupt (skeleton entries overlap)");
            }
            let skellen = e.tag(6, 1).unwrap_or(0);
            let mut baseptr = skelpos.saturating_add(skellen).min(text.len());
            let skel = &text[skelpos..baseptr];
            let mut fragments: Vec<(usize, &[u8])> = Vec::new();
            for _ in 0..fragcnt {
                let Some(f) = frag.entries.get(fragptr) else { break };
                let insertpos: usize = std::str::from_utf8(&f.text)
                    .ok()
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(skelpos);
                let length = f.tag(6, 1).unwrap_or(0);
                let end = baseptr.saturating_add(length).min(text.len());
                fragments.push((insertpos.saturating_sub(skelpos), &text[baseptr..end]));
                frag_rows.push((insertpos, parts.len()));
                baseptr = end;
                fragptr += 1;
            }
            let Some(skeleton) = assemble(skel, &fragments, &mut work) else {
                anyhow::bail!("Kindle book is corrupt (fragment table is out of order throughout)");
            };
            // Skeletons and fragments are disjoint slices of the text, so the files
            // together cannot be larger than it. Overlapping entries are how a small
            // file would otherwise turn into gigabytes of output.
            assembled += skeleton.len();
            if assembled > text.len().saturating_mul(2).saturating_add(1 << 20) {
                anyhow::bail!("Kindle book is corrupt (skeleton entries overlap)");
            }
            if skeleton.is_empty() {
                anyhow::bail!("Kindle book is corrupt (skeleton entry is empty)");
            }
            spans.push((skelpos, baseptr));
            parts.push(skeleton);
        }
    }
    if parts.is_empty() {
        spans.push((0, text.len()));
        parts.push(text.to_vec());
    }
    let markup = parts.iter().map(|part| part.as_slice()).chain(flows[1..].iter().copied());
    if markup.into_iter().any(|markup| nesting(markup) > MAX_NESTING) {
        anyhow::bail!(
            "Kindle book cannot be converted (markup is nested more than {MAX_NESTING} elements deep)"
        );
    }
    let part_name = |i: usize| format!("part{:04}.xhtml", i + 1);

    // Every id attribute in each part's body, by the position where it ends.
    // An id in the head names an element that is never shown.
    let anchor_re =
        bytes::Regex::new(r#"<[^<>]*\sid\s*=\s*["']([^"']*)["']"#).unwrap();
    let body_re = bytes::Regex::new(r"(?i)<body\b").unwrap();
    let anchors: Vec<Vec<(usize, String)>> = parts
        .iter()
        .map(|p| {
            let body = body_re.find(p).map_or(0, |m| m.start());
            anchor_re
                .captures_iter(p)
                .filter(|m| m.get(0).unwrap().start() >= body)
                .map(|m| {
                    (
                        m.get(0).unwrap().end(),
                        String::from_utf8_lossy(&m[1]).into_owned(),
                    )
                })
                .collect()
        })
        .collect();

    // Where each part's tags open and close, found once for a part that is linked to.
    let brackets: Vec<std::cell::OnceCell<[Vec<usize>; 2]>> =
        parts.iter().map(|_| Default::default()).collect();

    // kindle:pos:fid:X:off:Y  ->  file name plus the nearest anchor at or before the target.
    let resolve = |fid: usize, off: usize| -> String {
        let Some(&(insertpos, fpart)) = frag_rows.get(fid) else {
            return part_name(0);
        };
        let pos = insertpos.saturating_add(off);
        // The spans are in order and do not overlap.
        let pi = spans.partition_point(|&(_, e)| e <= pos);
        if !spans.get(pi).is_some_and(|&(s, _)| pos >= s) {
            return part_name(fpart);
        }
        let block = &parts[pi];
        let mut npos = (pos - spans[pi].0).min(block.len());
        let [opens, closes] = brackets[pi].get_or_init(|| {
            [b'<', b'>'].map(|bracket| {
                (0..block.len()).filter(|&i| block[i] == bracket).collect()
            })
        });
        let find = |list: &[usize]| list.get(list.partition_point(|&p| p < npos)).copied();
        match (find(opens), find(closes)) {
            (Some(l), Some(g)) if l == npos || g < l => npos = g + 1,
            (None, Some(g)) => npos = g + 1,
            _ => {}
        }
        let list = &anchors[pi];
        let k = list.partition_point(|a| a.0 <= npos);
        match k.checked_sub(1).map(|i| &list[i].1) {
            Some(id) if !id.is_empty() => format!("{}#{}", part_name(pi), id),
            _ => part_name(pi),
        }
    };

    let res = kf8_resources(c, main, h);

    let b32 = |s: &str| usize::from_str_radix(s, 32).unwrap_or(usize::MAX);
    let flow_re = Regex::new(r#"kindle:flow:([0-9A-Va-v]+)(?:\?mime=([^"')\s?&;]*)[^"')\s]*)?"#)
        .unwrap();

    // Decide each extra flow's file name from how it is referenced, else from its content.
    let mut flow_ext: Vec<Option<&'static str>> = vec![None; flows.len()];
    let pages = super::pages::read(c, h);
    let decoded_parts: Vec<String> = parts
        .iter()
        .zip(&spans)
        .map(|(part, &(base, end))| {
            let first = pages.partition_point(|page| page.offset < base);
            let last = first + pages[first..].partition_point(|page| page.offset < end);
            let page_slice = &pages[first..last];
            let mut points = super::pages::positions(part, page_slice, base, true);
            if !points.is_empty() && part.windows(9).any(|bytes| bytes == b"pagebreak") {
                // An exporter can write a native PAGE record for a chapter's
                // existing EPUB marker. Leave that element and its ID intact.
                if let Ok(raw) = std::str::from_utf8(part) {
                    let xml = raw.trim_start_matches('\u{feff}');
                    if let Ok(document) = crate::epub::parse_xml(xml) {
                        let bom = raw.len() - xml.len();
                        let marks: std::collections::HashMap<_, _> = document.descendants()
                            .filter(|node| node.is_element())
                            .filter_map(|node| {
                                Some((base + bom + node.range().start, crate::epubwrite::pages::marker_label(node)?))
                            }).collect();
                        points.retain(|(_, page)| marks.get(&page.offset) != Some(&page.label));
                    }
                }
            }
            if points.is_empty() {
                return String::from_utf8_lossy(part).into_owned();
            }
            let mut marked = Vec::with_capacity(part.len());
            let mut from = 0;
            for (at, page) in points {
                marked.extend_from_slice(&part[from..at]);
                marked.extend_from_slice(page.marker().as_bytes());
                from = at;
            }
            marked.extend_from_slice(&part[from..]);
            String::from_utf8_lossy(&marked).into_owned()
        })
        .collect();
    let decoded_flows: Vec<String> = flows
        .iter()
        .skip(1)
        .map(|f| String::from_utf8_lossy(f).into_owned())
        .collect();
    for text in decoded_parts.iter().chain(decoded_flows.iter()) {
        for m in flow_re.captures_iter(text) {
            let i = b32(&m[1]);
            if let (Some(slot), Some(mime)) = (flow_ext.get_mut(i), m.get(2)) {
                *slot = Some(if mime.as_str().contains("svg") { "svg" } else { "css" });
            }
        }
    }
    let flow_name = |i: usize| -> Option<String> {
        if i == 0 || i >= flows.len() {
            return None;
        }
        let ext = flow_ext[i].unwrap_or_else(|| {
            if decoded_flows[i - 1].trim_start().starts_with('<') { "svg" } else { "css" }
        });
        Some(format!("flow{i:04}.{ext}"))
    };

    let pos_re = Regex::new(r"kindle:pos:fid:([0-9A-Va-v]+):off:([0-9A-Va-v]+)").unwrap();
    let embed_re =
        Regex::new(r#"kindle:embed:([0-9A-Va-v]+)(?:\?mime=[^"')\s]*)?"#).unwrap();
    // A <meta> with only a content attribute is invalid and carries nothing.
    let bare_meta_re = Regex::new(r#"<meta\s+content=(?:"[^"]*"|'[^']*')\s*/?>"#).unwrap();
    let aid_re = Regex::new(r#"\s+(?:aid|cid)=(?:"[^"]*"|'[^']*')"#).unwrap();
    // An image whose resource could not be found has no valid form; drop the tag.
    // (normalize_document handles the rest of each page's head.)
    let empty_img_re = Regex::new(r#"<img\b(?:[^>"']|"[^"]*"|'[^']*')*?\ssrc=""(?:[^>"']|"[^"]*"|'[^']*')*>"#).unwrap();
    let normalize_shell = |t: &str| -> String { empty_img_re.replace_all(t, "").into_owned() };

    let rewrite = |text: &str, strip_aid: bool| -> String {
        let t = pos_re.replace_all(text, |m: &Captures| resolve(b32(&m[1]), b32(&m[2])));
        let t = embed_re.replace_all(&t, |m: &Captures| {
            b32(&m[1])
                .checked_sub(1)
                .and_then(|i| res.names.get(i).cloned().flatten())
                .unwrap_or_default()
        });
        let t = flow_re.replace_all(&t, |m: &Captures| flow_name(b32(&m[1])).unwrap_or_default());
        if strip_aid {
            let t = aid_re.replace_all(&t, "");
            normalize_shell(&bare_meta_re.replace_all(&t, ""))
        } else {
            t.into_owned()
        }
    };

    let (title, authors, language, identifier) = metadata(main, h);
    let chapter_title = if title.is_empty() { "Untitled" } else { &title };
    let covers: std::collections::HashMap<_, _> = decoded_flows
        .iter()
        .enumerate()
        .filter_map(|(i, flow)| {
            let name = flow_name(i + 1)?;
            if !name.ends_with(".svg") {
                return None;
            }
            let svg = rewrite(flow, false);
            let raster = raster_wrapper(&svg)?;
            res.items.iter().any(|item| item.name == raster && item.media_type.starts_with("image/"))
                .then_some((name, raster))
        })
        .collect();
    let svg_src = Regex::new(r#"(?i)(<img\b[^>]*?\ssrc\s*=\s*["'])(flow\d+\.svg)(["'])"#).unwrap();
    let out_parts: Vec<Part> = decoded_parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let xhtml = rewrite(p, true);
            let xhtml = svg_src.replace_all(&xhtml, |m: &Captures| {
                format!("{}{}{}", &m[1], covers.get(&m[2]).map_or(&m[2], String::as_str), &m[3])
            });
            Part {
                name: part_name(i),
                xhtml: normalize_document(&xhtml, chapter_title),
            }
        })
        .collect();
    let styles: Vec<Style> = decoded_flows
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let name = flow_name(i + 1)?;
            let media_type = if name.ends_with(".svg") { "image/svg+xml" } else { "text/css" };
            Some(Style {
                name,
                content: rewrite(f, false),
                media_type,
            })
        })
        .collect();

    // Table of contents from the NCX index.
    let mut toc = Vec::new();
    if h.ncx_index != NONE {
        let ncx = match read_index(c, h.start + h.ncx_index as usize) {
            Ok(ncx) => ncx,
            Err(e) => anyhow::bail!("Kindle book is corrupt (contents table: {e})"),
        };
        // The target of the latest entry at each depth.
        let mut trail: Vec<String> = Vec::new();
        let positions: Vec<Option<(usize, usize)>> = ncx
            .entries
            .iter()
            .map(|e| Some((e.tag(6, 0)?, e.tag(6, 1)?)))
            .collect();
        for (i, depth, position) in place_unlinked(&toc_order(&ncx.entries), &positions) {
            let e = &ncx.entries[i];
            let label = e
                .tag(3, 0)
                .and_then(|o| ncx.ctoc.get(&o))
                .map(|b| String::from_utf8_lossy(b).trim().to_string())
                .unwrap_or_default();
            if label.is_empty() {
                continue;
            }
            let href = match position {
                Some((fid, off)) => resolve(fid, off),
                // An unlinked label with nothing under it shares its parent's target.
                None if depth > 0 && trail.len() >= depth => trail[depth - 1].clone(),
                None => continue,
            };
            trail.truncate(depth);
            while trail.len() < depth {
                trail.push(href.clone());
            }
            trail.push(href.clone());
            toc.push(TocEntry {
                label,
                href,
                depth,
            });
        }
    }

    // Restore dropped namespace prefixes and remove references to files the book lacks.
    let names: std::collections::HashSet<String> = out_parts
        .iter()
        .map(|part| part.name.clone())
        .chain(styles.iter().map(|style| style.name.clone()))
        .chain(res.items.iter().map(|resource| resource.name.clone()))
        .collect();
    let (mut out_parts, mut styles) = (out_parts, styles);
    let budget = super::xhtml::Budget::new();
    for part in &mut out_parts {
        if super::repair::nested_beyond(&part.xhtml, super::repair::MAX_NESTING) {
            anyhow::bail!(
                "{} nests elements more than {} deep, which no real book does; refusing to convert it",
                part.name,
                super::repair::MAX_NESTING
            );
        }
        let exists = |name: &str| names.contains(name);
        if !super::repair::repair_document(&mut part.xhtml, &part.name, &exists) {
            // The page could not be checked as it stands, so it is rebuilt by
            // the bounded HTML cleaner, which keeps text, links and images and
            // nothing that runs, and is then checked again.
            part.xhtml = rebuild_page(&part.xhtml, &title, &language, &names, &budget);
            if !super::repair::repair_document(&mut part.xhtml, &part.name, &exists) {
                anyhow::bail!("{} could not be made safe to open; refusing to convert it", part.name);
            }
            eprintln!(
                "warning: {} is not well-formed XHTML; it was rebuilt from its text, links and images",
                part.name
            );
        }
    }
    // Standalone SVG flows get the same treatment as pages: no scripts, no outside loads.
    for style in styles.iter_mut().filter(|style| style.media_type == "image/svg+xml") {
        if super::repair::nested_beyond(&style.content, super::repair::MAX_NESTING) {
            anyhow::bail!("{} nests elements more than {} deep; refusing to convert it", style.name, super::repair::MAX_NESTING);
        }
        if !super::repair::repair_document(&mut style.content, &style.name, &|name| names.contains(name)) {
            eprintln!("warning: {} is not well-formed SVG and was left out", style.name);
            style.content = "<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_string();
        }
    }
    for style in styles.iter_mut().filter(|style| style.media_type == "text/css") {
        if style.content.contains("url()") {
            style.content = super::repair::repair_css(&style.content);
        }
        if let Some(safe) = super::repair::css_without_loads(&style.content) {
            style.content = safe;
        }
    }

    Ok(Publication {
        metadata: crate::publication::PublicationMetadata {
            page_progression: super::kindle_page_progression(main, h),
            ..Default::default()
        },
        title,
        authors,
        language,
        identifier,
        parts: out_parts,
        styles,
        resources: res.items,
        toc,
    })
}
