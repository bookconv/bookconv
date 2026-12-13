//! Turn tag-soup HTML (as found in old MOBI files) into well-formed XHTML.

use html5ever::tendril::TendrilSink;
use html5ever::{namespace_url, ns, parse_document, ParseOpts};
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
/// Members of DROP that are only dropped while they hold little text.
const SMALL_ONLY: &[&str] = &[
    "guide", "reference", "dc-metadata", "x-metadata", "output", "embeddedcover",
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

pub(crate) fn legacy_html_tag(tag: &str) -> bool {
    matches!(tag, "font" | "big" | "tt" | "nobr" | "center" | "strike" | "acronym" | "dir" | "menu")
}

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

fn has_descendant(node: &Handle, matches_tag: impl Fn(&str) -> bool) -> bool {
    let mut stack: Vec<Handle> = node.children.borrow().iter().cloned().collect();
    while let Some(child) = stack.pop() {
        if let NodeData::Element { name, .. } = &child.data {
            if matches_tag(&name.local) {
                return true;
            }
            stack.extend(child.children.borrow().iter().cloned());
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
fn open_tag(
    out: &mut String,
    tag: &str,
    node: &Handle,
    attrs: &[(String, String)],
    preserve_paths: bool,
    replacement: Option<(&str, &str)>,
) -> String {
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
    let (new_tag, presentation) = replacement.unwrap_or((new_tag, ""));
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
                if preserve_paths || SCHEMES.iter().any(|s| lower.starts_with(s)) {
                    kept.push((k, v.to_string()));
                } else if let Some(fragment) = v.strip_prefix('#') {
                    // Same rule as for ids: no spaces.
                    let fragment = fragment.split_whitespace().collect::<Vec<_>>().join("_");
                    kept.push((k, format!("#{fragment}")));
                } else if v.starts_with("//") {
                    kept.push((k, format!("https:{v}")));
                } else if lower.starts_with("www.") {
                    kept.push((k, format!("http://{v}")));
                }
            }
            // Kindle-only attributes that were not resolved (a non-numeric position, say).
            "filepos" | "recindex" | "hirecindex" | "lowrecindex" | "lorecindex" | "mediarecindex" => {}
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
    if !presentation.is_empty() {
        if !style.is_empty() {
            style.insert(0, ';');
        }
        style.insert_str(0, presentation);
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

/// Inline formatting tags that an HTML parser re-opens around every later
/// block when they are left unclosed.
const FORMATTING: &[&str] = &[
    "a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u",
];
/// Deepest nesting of unclosed formatting tags that is kept.
const MAX_FORMAT_DEPTH: usize = 32;
/// Longest single tag that is kept. A real tag is a few hundred bytes.
const MAX_TAG_BYTES: usize = 32 * 1024;

/// Make tag soup safe to hand to the HTML parser.
///
/// The parser re-opens every unclosed formatting tag around each later block,
/// so N unclosed tags followed by M paragraphs cost N x M elements: a 47 KB
/// page could take a minute and gigabytes. Formatting tags nested deeper than
/// `MAX_FORMAT_DEPTH` are dropped (their text is kept), which makes the cost
/// linear. Tags longer than `MAX_TAG_BYTES` (thousands of attributes, which
/// the parser handles in quadratic time) are dropped too.
fn tame_soup(html: &str) -> String {
    let bytes = html.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut depth = 0usize;
    let mut dropped: Vec<(String, usize)> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let Some(lt) = bytes[i..].iter().position(|&b| b == b'<').map(|p| p + i) else {
            out.push_str(&html[i..]);
            break;
        };
        out.push_str(&html[i..lt]);
        let Some(gt) = bytes[lt..].iter().position(|&b| b == b'>').map(|p| p + lt) else {
            out.push_str(&html[lt..]);
            break;
        };
        let tag = &html[lt..=gt];
        i = gt + 1;
        if tag.len() > MAX_TAG_BYTES {
            continue;
        }
        let inner = &tag[1..tag.len() - 1];
        let closing = inner.starts_with('/');
        let name: String = inner
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if !FORMATTING.contains(&name.as_str()) || inner.ends_with('/') {
            out.push_str(tag);
            continue;
        }
        if closing {
            match dropped.iter_mut().find(|(n, count)| *n == name && *count > 0) {
                Some((_, count)) => *count -= 1,
                None => {
                    depth = depth.saturating_sub(1);
                    out.push_str(tag);
                }
            }
        } else if depth >= MAX_FORMAT_DEPTH {
            match dropped.iter_mut().find(|(n, _)| *n == name) {
                Some((_, count)) => *count += 1,
                None => dropped.push((name, 1)),
            }
        } else {
            depth += 1;
            out.push_str(tag);
        }
    }
    out
}

/// True for an image path this reader itself assigns: `images/imgNNNN.ext`.
/// A book cannot use the internal attribute to point an image anywhere else.
fn is_book_image(v: &str) -> bool {
    v.strip_prefix("images/img").map_or(false, |rest| {
        !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '.') && !rest.contains("..")
    })
}

/// Length of the text inside a node, counting no further than `cap`.
fn text_len_capped(node: &Handle, cap: usize) -> usize {
    let mut total = 0;
    let mut stack: Vec<Handle> = vec![node.clone()];
    let mut budget = 5000;
    while let Some(n) = stack.pop() {
        budget -= 1;
        if budget == 0 {
            return cap;
        }
        match &n.data {
            NodeData::Text { contents } => {
                total += contents.borrow().trim().len();
                if total >= cap {
                    return cap;
                }
            }
            _ => stack.extend(n.children.borrow().iter().cloned()),
        }
    }
    total
}

fn valid_name(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// Escape text for XML. Quotes are escaped in text too (not only in
/// attributes), so that later attribute rewrites can never match prose.
pub(crate) fn push_escaped(out: &mut String, s: &str, _attr: bool) {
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
    Open(Handle, Context),
    Close(String),
    Space,
}

#[derive(Clone, Copy, Default)]
struct Context {
    mathml: bool,
    phrasing: bool,
    linked: bool,
}

/// Legacy formatting is sometimes left open across paragraphs. In flow
/// content, retain its inherited styling on a wrapper that can hold blocks.
fn flow_formatting(tag: &str) -> Option<&'static str> {
    match tag {
        "b" | "strong" => Some("font-weight:bold"),
        "i" | "em" => Some("font-style:italic"),
        "code" => Some("font-family:monospace"),
        "s" | "strike" => Some("text-decoration:line-through"),
        "u" => Some("text-decoration:underline"),
        "small" => Some("font-size:smaller"),
        _ => None,
    }
}

fn requires_phrasing(tag: &str) -> bool {
    matches!(tag, "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre" | "span")
        || flow_formatting(tag).is_some()
}

fn list_separator(node: &Handle) -> bool {
    (parent_is(node, "ol") || parent_is(node, "ul"))
        && node.children.borrow().iter().all(|child| match &child.data {
            NodeData::Text { contents } => contents.borrow().trim().is_empty(),
            NodeData::Comment { .. } => true,
            _ => false,
        })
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
    let dom = parse_document(RcDom::default(), ParseOpts::default()).one(tame_soup(&single_breaks));
    let Some(body) = find_body(&dom.document) else {
        return String::new();
    };
    serialize_body(&body, html.len() + html.len() / 8, preserve_paths)
}

fn serialize_body(body: &Handle, capacity: usize, preserve_paths: bool) -> String {
    serialize_body_with(body, capacity, preserve_paths, |_, _| false)
}

pub(crate) fn serialize_body_with(
    body: &Handle,
    capacity: usize,
    preserve_paths: bool,
    write_foreign: impl Fn(&Handle, &mut String) -> bool,
) -> String {
    let mut out = String::with_capacity(capacity);
    let mut stack: Vec<Step> = body
        .children
        .borrow()
        .iter()
        .rev()
        .map(|c| Step::Open(c.clone(), Context::default()))
        .collect();

    // Anchors found where they are not allowed, waiting for the next valid spot.
    let mut pending: Vec<String> = Vec::new();
    while let Some(step) = stack.pop() {
        let (node, mut context) = match step {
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
            Step::Open(node, context) => (node, context),
        };
        match &node.data {
            NodeData::Text { contents } => push_escaped(&mut out, &contents.borrow(), false),
            NodeData::Element { name, attrs, .. } => {
                let tag: &str = &name.local;
                if name.ns != ns!(html) && write_foreign(&node, &mut out) {
                    continue;
                }
                let mathml = preserve_paths && name.ns == ns!(mathml);
                if mathml && valid_name(tag) {
                    out.push('<');
                    out.push_str(tag);
                    if !context.mathml {
                        out.push_str(r#" xmlns="http://www.w3.org/1998/Math/MathML""#);
                    }
                    let attrs = attrs.borrow();
                    if attrs.iter().any(|attr| attr.name.ns == ns!(xlink)) {
                        out.push_str(r#" xmlns:xlink="http://www.w3.org/1999/xlink""#);
                    }
                    for attr in attrs.iter() {
                        let local = attr.name.local.as_ref();
                        if !valid_name(local) || local == "xmlns" || local.starts_with("on") {
                            continue;
                        }
                        let prefix = match attr.name.ns {
                            ref ns if *ns == ns!() => "",
                            ref ns if *ns == ns!(xml) => "xml:",
                            ref ns if *ns == ns!(xlink) => "xlink:",
                            _ => continue,
                        };
                        out.push(' ');
                        out.push_str(prefix);
                        out.push_str(local);
                        out.push_str("=\"");
                        push_escaped(&mut out, &attr.value, true);
                        out.push('"');
                    }
                    out.push('>');
                    stack.push(Step::Close(tag.to_owned()));
                    for child in node.children.borrow().iter().rev() {
                        stack.push(Step::Open(child.clone(), Context { mathml: true, ..context }));
                    }
                    continue;
                }
                // Metadata debris is dropped with its content, unless it holds real
                // amounts of text: left unclosed in tag soup, such an element ends up
                // wrapping the rest of the page, and dropping it would empty the book.
                let swallowed = SMALL_ONLY.contains(&tag) && text_len_capped(&node, 2000) >= 2000;
                if DROP.contains(&tag) && !swallowed {
                    continue;
                }
                let keep = !swallowed && valid_name(tag) && ALLOWED.contains(&tag);
                let void = VOID.contains(&tag);
                if keep && !preserve_paths && tag == "a" && attrs.borrow().is_empty()
                    && (context.linked || has_descendant(&node, |tag| tag == "a")
                        || list_separator(&node))
                {
                    // Reconstructed attribute-free anchors can wrap entire
                    // chapters or sit between list items. Keep their children.
                    for child in node.children.borrow().iter().rev() {
                        stack.push(Step::Open(child.clone(), context));
                    }
                    continue;
                }
                if keep {
                    let mut list: Vec<(String, String)> = Vec::new();
                    let mut names: std::collections::HashSet<String> = std::collections::HashSet::new();
                    let attrs = attrs.borrow();
                    let has_lang = attrs.iter().any(|attr| attr.name.ns == ns!() && attr.name.local.as_ref() == "lang");
                    for a in attrs.iter() {
                        let an: &str = &a.name.local;
                        let an = if preserve_paths && an == "xml:lang" {
                            if has_lang { continue; }
                            "lang"
                        } else {
                            an
                        };
                        // Namespace declarations from the book would change what the page means.
                        if (!valid_name(an) && !(preserve_paths && an == "epub:type"))
                            || an.starts_with("xmlns")
                            || !names.insert(an.to_string())
                        {
                            continue;
                        }
                        let mut value = a.value.to_string();
                        if an == "id" && value.contains(char::is_whitespace) {
                            // An id may not contain spaces; links are rewritten the same way.
                            value = value.split_whitespace().collect::<Vec<_>>().join("_");
                        }
                        list.push((an.to_string(), value));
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
                            .find(|(k, v)| k == IMAGE_ATTR && is_book_image(v))
                            .map(|(_, v)| v.clone());
                        let Some(src) = resolved else { continue };
                        // Keep the attribute where the reader wrote it; drop any stale `src`.
                        list.retain(|(k, v)| k != "src" && (k != IMAGE_ATTR || *v == src));
                        for (k, _) in list.iter_mut() {
                            if k == IMAGE_ATTR {
                                *k = "src".to_string();
                            }
                        }
                    }
                    let replacement = if preserve_paths {
                        None
                    } else if context.phrasing && matches!(tag, "div" | "center")
                        && !has_descendant(&node, |tag| BLOCK.contains(&tag))
                    {
                        // Keep the line break in a heading without putting a
                        // flow-only element inside its phrasing content.
                        Some(("span", "display:block"))
                    } else if !context.phrasing {
                        flow_formatting(tag)
                            .filter(|_| has_descendant(&node, |tag| BLOCK.contains(&tag)))
                            .map(|style| ("div", style))
                    } else {
                        None
                    };
                    let new_tag = open_tag(&mut out, tag, &node, &list, preserve_paths, replacement);
                    if list.iter().any(|(name, _)| name == "epub:type") {
                        out.push_str(r#" xmlns:epub="http://www.idpf.org/2007/ops""#);
                    }
                    if context.mathml && name.ns == ns!(html) {
                        out.push_str(r#" xmlns="http://www.w3.org/1999/xhtml""#);
                    }
                    if void {
                        out.push_str("/>");
                        continue;
                    }
                    out.push('>');
                    if !pending.is_empty() && HOLDS_ANCHOR.contains(&new_tag.as_str()) {
                        flush_anchors(&mut out, &mut pending);
                    }
                    if !preserve_paths {
                        context.phrasing = context.phrasing || requires_phrasing(&new_tag);
                        context.linked = context.linked || new_tag == "a";
                    }
                    stack.push(Step::Close(new_tag));
                }
                let spaced = !keep && SPACED.contains(&tag);
                if spaced {
                    out.push(' ');
                    stack.push(Step::Space);
                }
                context.mathml &= !keep;
                for c in node.children.borrow().iter().rev() {
                    stack.push(Step::Open(c.clone(), context));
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

#[cfg(test)]
mod tests {
    use super::body_xhtml;

    #[test]
    fn removes_reconstructed_link_wrappers() {
        let html = r##"<a><h2>Contents</h2><table><tr><td><a href="#one">One</a></td></tr></table></a>
<ul><a>
</a><li id="one">First chapter</li></ul>"##;
        let body = body_xhtml(html);
        assert!(body.contains(r##"<td><a href="#one">One</a></td>"##), "{body}");
        assert!(body.contains("<ul>\n<li id=\"one\">"), "{body}");
        assert_eq!(body.matches("<a").count(), 1, "{body}");
    }

    #[test]
    fn keeps_headings_and_formatting_when_repairing_blocks() {
        let html = r#"<h2>Section <div id="heading">Subtitle</div></h2><i><p>A verse</p></i>"#;
        let body = body_xhtml(html);
        assert!(body.contains(r#"<h2>Section <span id="heading" style="display:block">Subtitle</span></h2>"#), "{body}");
        assert!(body.contains(r#"<div style="font-style:italic"><p>A verse</p></div>"#), "{body}");
        let styled = body_xhtml(r#"<i style="font-style:normal"><p>Plain verse</p></i>"#);
        assert!(styled.contains(r#"style="font-style:italic;font-style:normal""#), "{styled}");
    }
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
