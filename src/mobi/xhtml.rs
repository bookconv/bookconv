//! Turn tag-soup HTML (as found in old MOBI files) into well-formed XHTML.

use html5ever::tendril::TendrilSink;
use html5ever::{parse_document, ParseOpts};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];
/// Elements dropped together with everything inside them.
pub(crate) const DROP: &[&str] = &[
    "guide", "reference", "title", "meta", "link", "base", "script", "style", "template",
    // Old Mobipocket files embed their package metadata in the text. Only the
    // innermost containers are dropped with their content: in tag soup an outer
    // <metadata> or <package> can be left open and end up wrapping the whole book.
    "dc-metadata", "x-metadata", "output", "embeddedcover",
];
/// Unknown containers whose content is kept but separated from its neighbours
/// by spaces, so words on either side do not run together.
const SPACED: &[&str] = &[
    "form", "textarea", "select", "option", "optgroup", "svg", "video", "audio", "xmp", "object",
    "noscript", "iframe", "applet", "canvas", "dialog", "fieldset", "button", "label", "legend",
    "details", "summary", "main", "map", "picture", "datalist",
];
/// Link schemes that are safe to keep. Anything else, and any link to a
/// local file (an old MOBI has none besides its own anchors), is dropped.
const SCHEMES: &[&str] = &["http:", "https:", "mailto:", "ftp:", "tel:"];
/// Attribute carrying an image's resolved file name, set by the old-MOBI
/// reader before parsing and turned into `src` here.
pub(super) const IMAGE_ATTR: &str = "data-bookconv-src";
/// The only elements written out. Anything else is unwrapped: its content is
/// kept and the unknown tag itself is dropped, so the page stays valid XHTML5.
pub(crate) const ALLOWED: &[&str] = &[
    "a", "abbr", "address", "article", "aside", "b", "bdi", "bdo", "blockquote", "br", "caption",
    "cite", "code", "col", "colgroup", "dd", "del", "dfn", "div", "dl", "dt", "em", "figcaption",
    "figure", "footer", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hr", "i", "img", "ins",
    "kbd", "li", "mark", "nav", "ol", "p", "pre", "q", "rp", "rt", "ruby", "s", "samp", "section",
    "small", "span", "strong", "sub", "sup", "table", "tbody", "td", "tfoot", "th",
    "thead", "time", "tr", "u", "ul", "var", "wbr",
    // Legacy tags that open_tag rewrites into modern ones.
    "font", "big", "tt", "nobr", "center", "strike", "acronym", "dir", "menu",
];

const BLOCK: &[&str] = &[
    "address", "blockquote", "center", "dd", "div", "dl", "dt", "form", "h1", "h2", "h3", "h4",
    "h5", "h6", "hr", "li", "ol", "p", "pre", "table", "tbody", "td", "th", "tr", "ul",
];
const TEXT_BLOCK: &[&str] = &[
    "p", "div", "blockquote", "h1", "h2", "h3", "h4", "h5", "h6", "li", "span",
];
/// Attributes that HTML5 no longer allows and that carry nothing worth keeping.
const OBSOLETE: &[&str] = &[
    "cellpadding", "cellspacing", "hspace", "vspace", "bordercolor", "nowrap", "compact", "frame",
    "rules", "noshade", "link", "vlink", "alink", "text", "background", "marginwidth",
    "marginheight", "topmargin", "leftmargin", "summary", "char", "charoff", "axis", "language",
];

/// Does this subtree contain a block element? (Bounded so tag soup cannot make it slow.)
fn has_block(node: &Handle) -> bool {
    let mut stack: Vec<Handle> = node.children.borrow().iter().cloned().collect();
    let mut budget = 400;
    while let Some(n) = stack.pop() {
        budget -= 1;
        if budget == 0 {
            return true;
        }
        if let NodeData::Element { name, .. } = &n.data {
            if BLOCK.contains(&&*name.local) {
                return true;
            }
            stack.extend(n.children.borrow().iter().cloned());
        }
    }
    false
}

fn parent_is(node: &Handle, tag: &str) -> bool {
    let weak = node.parent.take();
    let hit = weak
        .as_ref()
        .and_then(|w| w.upgrade())
        .map_or(false, |p| match &p.data {
            NodeData::Element { name, .. } => &*name.local == tag,
            _ => false,
        });
    node.parent.set(weak);
    hit
}

/// A CSS length from an HTML attribute value: bare numbers become pixels.
fn css_len(v: &str) -> Option<String> {
    let v = v.trim();
    if v.is_empty() || v.len() > 12 {
        return None;
    }
    if v.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-') {
        return v.parse::<f32>().ok().map(|_| format!("{v}px"));
    }
    let split = v.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))?;
    let (num, unit) = v.split_at(split);
    let ok_unit = matches!(unit, "em" | "ex" | "px" | "pt" | "%" | "in" | "cm" | "mm" | "rem");
    (num.parse::<f32>().is_ok() && ok_unit).then(|| v.to_string())
}

fn css_safe(v: &str) -> String {
    v.chars()
        .filter(|c| !matches!(c, ';' | '"' | '<' | '>' | '{' | '}' | '\\'))
        .collect::<String>()
        .trim()
        .to_string()
}

/// Write one element's opening tag (without the closing `>`), returning the tag
/// name actually used. Legacy tags and presentational attributes become modern
/// tags with inline CSS so the result is valid XHTML5.
fn open_tag(out: &mut String, tag: &str, node: &Handle, attrs: &[(String, String)], preserve_paths: bool) -> String {
    let mut css: Vec<String> = Vec::new();
    let new_tag = match tag {
        "font" | "big" | "tt" | "nobr" => {
            match tag {
                "big" => css.push("font-size:larger".into()),
                "tt" => css.push("font-family:monospace".into()),
                "nobr" => css.push("white-space:nowrap".into()),
                _ => {}
            }
            if has_block(node) { "div" } else { "span" }
        }
        "center" => {
            css.push("text-align:center".into());
            "div"
        }
        "strike" => "s",
        "acronym" => "abbr",
        "dir" | "menu" => "ul",
        other => other,
    };
    let has_id = attrs.iter().any(|(k, _)| k == "id");
    let mut kept: Vec<(&str, String)> = Vec::new();
    let mut style = String::new();
    for (k, v) in attrs {
        let (k, v) = (k.as_str(), v.trim());
        match k {
            "style" => style = v.to_string(),
            "align" => {
                let l = v.to_ascii_lowercase();
                match (tag, l.as_str()) {
                    ("img", "left") | ("img", "right") | ("table", "left") | ("table", "right") => {
                        css.push(format!("float:{l}"))
                    }
                    ("img", "top") | ("img", "middle") | ("img", "bottom") => {
                        css.push(format!("vertical-align:{l}"))
                    }
                    ("table", "center") => css.push("margin-left:auto;margin-right:auto".into()),
                    (_, "left") | (_, "right") | (_, "center") | (_, "justify") => {
                        css.push(format!("text-align:{l}"))
                    }
                    _ => {}
                }
            }
            "valign" => {
                let l = v.to_ascii_lowercase();
                if matches!(l.as_str(), "top" | "middle" | "bottom" | "baseline") {
                    css.push(format!("vertical-align:{l}"));
                }
            }
            "width" | "height" => {
                let digits = !v.is_empty() && v.chars().all(|c| c.is_ascii_digit());
                if tag == "img" && digits {
                    kept.push((k, v.to_string()));
                } else if let Some(len) = css_len(v) {
                    // In MOBI, width/height on text blocks mean first-line indent and top margin.
                    let prop = match (TEXT_BLOCK.contains(&tag), k) {
                        (true, "width") => "text-indent",
                        (true, _) => "margin-top",
                        (false, _) => k,
                    };
                    css.push(format!("{prop}:{len}"));
                }
            }
            "bgcolor" => css.push(format!("background-color:{}", css_safe(v))),
            "color" => css.push(format!("color:{}", css_safe(v))),
            "face" => css.push(format!("font-family:{}", css_safe(v))),
            "size" if tag == "font" => {
                let size = match v {
                    "1" => "x-small",
                    "2" => "small",
                    "3" => "medium",
                    "4" => "large",
                    "5" => "x-large",
                    "6" | "7" => "xx-large",
                    s if s.starts_with('+') => "larger",
                    s if s.starts_with('-') => "smaller",
                    _ => "",
                };
                if !size.is_empty() {
                    css.push(format!("font-size:{size}"));
                }
            }
            "size" if tag == "hr" || tag == "basefont" => {}
            "border" => {
                if let Ok(n) = v.parse::<u32>() {
                    if n > 0 {
                        css.push(format!("border:{n}px solid"));
                    }
                }
            }
            "clear" => {
                let l = v.to_ascii_lowercase();
                match l.as_str() {
                    "left" | "right" | "both" => css.push(format!("clear:{l}")),
                    "all" => css.push("clear:both".into()),
                    _ => {}
                }
            }
            "summary" if preserve_paths && tag == "table" => {
                if !v.is_empty() && !attrs.iter().any(|(name, _)| name == "aria-label") {
                    kept.push(("aria-label", v.to_string()));
                }
            }
            "cellpadding" if preserve_paths && tag == "table" => {
                if let Some(len) = css_len(v) {
                    css.push(format!("--bookconv-cell-padding:{len}"));
                }
            }
            "cellspacing" if preserve_paths && tag == "table" => {
                if let Some(len) = css_len(v) {
                    css.push(format!("border-collapse:separate;border-spacing:{len}"));
                }
            }
            "name" if tag == "a" => {
                if !has_id && !v.is_empty() {
                    kept.push(("id", v.to_string()));
                }
            }
            "name"
                if !matches!(
                    tag,
                    "input" | "select" | "textarea" | "button" | "map" | "param" | "form" | "meta"
                        | "object" | "iframe"
                ) => {}
            // A numbered list item is only valid inside <ol>.
            "value" if tag == "li" && !parent_is(node, "ol") => {}
            "value"
                if !matches!(
                    tag,
                    "li" | "input" | "option" | "button" | "param" | "data" | "meter" | "progress"
                ) => {}
            "type" if matches!(tag, "ul" | "li") => {}
            "href" => {
                let lower = v.to_ascii_lowercase();
                if preserve_paths || v.starts_with('#') || SCHEMES.iter().any(|s| lower.starts_with(s)) {
                    kept.push((k, v.to_string()));
                }
            }
            // Script event handlers (onclick and friends) do nothing in a converted book.
            k if k.len() > 2 && k.starts_with("on") => {}
            k if OBSOLETE.contains(&k) => {}
            _ => kept.push((k, v.to_string())),
        }
    }
    let css: Vec<String> = css.into_iter().filter(|c| !c.ends_with(':')).collect();
    if !css.is_empty() {
        if !style.is_empty() && !style.trim_end().ends_with(';') {
            style.push(';');
        }
        style.push_str(&css.join(";"));
    }
    if !style.is_empty() {
        kept.push(("style", style));
    }
    out.push('<');
    out.push_str(new_tag);
    for (k, v) in kept {
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        push_escaped(out, &v, true);
        out.push('"');
    }
    new_tag.to_string()
}

fn valid_name(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// Escape text for XML. Quotes are escaped in text too (not only in
/// attributes), so that later attribute rewrites can never match prose.
pub(super) fn push_escaped(out: &mut String, s: &str, _attr: bool) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // Characters XML 1.0 does not allow.
            '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            _ => out.push(c),
        }
    }
}

/// Containers whose direct children must be specific elements (li, tr, ...),
/// so a link anchor cannot sit directly inside them.
const STRICT: &[&str] = &[
    "ul", "ol", "dl", "table", "tbody", "thead", "tfoot", "tr", "colgroup", "select",
];
/// Elements that can hold a link anchor as their first child.
const HOLDS_ANCHOR: &[&str] = &[
    "li", "td", "th", "p", "div", "dd", "dt", "blockquote", "caption", "h1", "h2", "h3", "h4",
    "h5", "h6",
];

fn flush_anchors(out: &mut String, pending: &mut Vec<String>) {
    for id in pending.drain(..) {
        out.push_str("<span id=\"");
        push_escaped(out, &id, true);
        out.push_str("\"></span>");
    }
}

enum Step {
    Open(Handle),
    Close(String),
    Space,
}

fn find_body(doc: &Handle) -> Option<Handle> {
    for html in doc.children.borrow().iter() {
        if let NodeData::Element { name, .. } = &html.data {
            if &*name.local == "html" {
                for child in html.children.borrow().iter() {
                    if let NodeData::Element { name, .. } = &child.data {
                        if &*name.local == "body" {
                            return Some(child.clone());
                        }
                    }
                }
            }
        }
    }
    None
}

/// Parse an HTML fragment and return the inside of its body as XHTML.
/// Uses an explicit stack so deeply nested tag soup cannot overflow the stack.
pub fn body_xhtml(html: &str) -> String {
    normalize_body(html, false)
}

/// Markdown HTML already uses manuscript paths and packaged image paths.
pub(crate) fn markdown_body_xhtml(html: &str) -> String {
    normalize_body(html, true)
}

fn normalize_body(html: &str, preserve_paths: bool) -> String {
    // Old Kindle markup writes a line break as `<br></br>`. An HTML parser
    // reads the stray end tag as a second break, doubling every line gap.
    let single_breaks = html.replace("</br>", "").replace("</BR>", "");
    let dom = parse_document(RcDom::default(), ParseOpts::default()).one(single_breaks);
    let Some(body) = find_body(&dom.document) else {
        return String::new();
    };
    serialize_body(&body, html.len() + html.len() / 8, preserve_paths)
}

pub(crate) fn serialize_body(body: &Handle, capacity: usize, preserve_paths: bool) -> String {
    let mut out = String::with_capacity(capacity);
    let mut stack: Vec<Step> = body
        .children
        .borrow()
        .iter()
        .rev()
        .map(|c| Step::Open(c.clone()))
        .collect();

    // Anchors found where they are not allowed, waiting for the next valid spot.
    let mut pending: Vec<String> = Vec::new();
    while let Some(step) = stack.pop() {
        let node = match step {
            Step::Close(name) => {
                out.push_str("</");
                out.push_str(&name);
                out.push('>');
                continue;
            }
            Step::Space => {
                out.push(' ');
                continue;
            }
            Step::Open(n) => n,
        };
        match &node.data {
            NodeData::Text { contents } => push_escaped(&mut out, &contents.borrow(), false),
            NodeData::Element { name, attrs, .. } => {
                let tag: &str = &name.local;
                if DROP.contains(&tag) {
                    continue;
                }
                let keep = valid_name(tag) && ALLOWED.contains(&tag);
                let void = VOID.contains(&tag);
                if keep {
                    let mut list: Vec<(String, String)> = Vec::new();
                    for a in attrs.borrow().iter() {
                        let an: &str = &a.name.local;
                        if valid_name(an) && !list.iter().any(|(k, _)| k == an) {
                            list.push((an.to_string(), a.value.to_string()));
                        }
                    }
                    // A bare anchor inside a list or table shell moves into the next item.
                    if tag == "span"
                        && list.len() == 1
                        && list[0].0 == "id"
                        && node.children.borrow().is_empty()
                        && STRICT.iter().any(|t| parent_is(&node, t))
                    {
                        pending.push(list[0].1.clone());
                        continue;
                    }
                    // An anchor with no attributes and no content is leftover debris.
                    if tag == "a" && list.is_empty() && node.children.borrow().is_empty() {
                        continue;
                    }
                    // An image is kept only if the reader resolved it to a file in the book.
                    if tag == "img" && !preserve_paths {
                        let resolved = list
                            .iter()
                            .find(|(k, v)| k == IMAGE_ATTR && !v.is_empty())
                            .map(|(_, v)| v.clone());
                        let Some(src) = resolved else { continue };
                        // Keep the attribute where the reader wrote it; drop any stale `src`.
                        list.retain(|(k, _)| k != "src");
                        for (k, v) in list.iter_mut() {
                            if k == IMAGE_ATTR {
                                *k = "src".to_string();
                                *v = src.clone();
                            }
                        }
                    }
                    let new_tag = open_tag(&mut out, tag, &node, &list, preserve_paths);
                    if void {
                        out.push_str("/>");
                        continue;
                    }
                    out.push('>');
                    if !pending.is_empty() && HOLDS_ANCHOR.contains(&new_tag.as_str()) {
                        flush_anchors(&mut out, &mut pending);
                    }
                    stack.push(Step::Close(new_tag));
                }
                let spaced = !keep && SPACED.contains(&tag);
                if spaced {
                    out.push(' ');
                    stack.push(Step::Space);
                }
                for c in node.children.borrow().iter().rev() {
                    stack.push(Step::Open(c.clone()));
                }
            }
            _ => {}
        }
    }
    if !pending.is_empty() {
        out.push_str("<p>");
        flush_anchors(&mut out, &mut pending);
        out.push_str("</p>");
    }
    out
}

pub fn wrap(title: &str, lang: &str, body: &str, css: Option<&str>) -> String {
    let mut t = String::new();
    push_escaped(&mut t, title, false);
    let mut l = String::new();
    push_escaped(&mut l, lang, true);
    let link = match css {
        Some(href) => format!("<link rel=\"stylesheet\" type=\"text/css\" href=\"{href}\"/>"),
        None => String::new(),
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"{l}\">\n\
<head><meta charset=\"utf-8\"/><title>{t}</title>{link}</head>\n<body>\n{body}\n</body>\n</html>\n"
    )
}
