//! Turn tag-soup HTML (as found in old MOBI files) into well-formed XHTML.

use crate::util::xml_forbidden;
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use html5ever::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::{namespace_url, ns, parse_document, Attribute, ExpandedName, ParseOpts, QualName};
use markup5ever_rcdom::{Handle, Node, NodeData, RcDom};
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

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
        .is_some_and(|p| match &p.data {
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

/// A single CSS value taken from a legacy attribute (a colour, a font name).
/// Anything that could load a resource is refused outright.
fn css_safe(v: &str) -> String {
    // Remove the punctuation first: checking before stripping would let
    // "u;rl(" or "u\\rl(" be assembled into the very word being refused.
    let cleaned: String = v
        .chars()
        .filter(|c| !matches!(c, ';' | ':' | '"' | '\'' | '<' | '>' | '{' | '}' | '\\' | '(' | ')'))
        .collect();
    let lower = cleaned.to_ascii_lowercase();
    if ["url", "expression", "import", "image-set", "binding"].iter().any(|w| lower.contains(w)) {
        return String::new();
    }
    cleaned.trim().to_string()
}

/// Keep the declarations of an inline style that cannot load anything: a
/// converted book must not fetch pictures or scripts from outside itself.
fn style_without_loads(style: &str) -> String {
    let loads = |d: &str| {
        let lower = d.to_ascii_lowercase();
        ["url(", "expression", "@import", "image-set", "binding", "behavior", "\\"]
            .iter()
            .any(|w| lower.contains(w))
    };
    // The usual case: nothing to remove, so the style is kept exactly as written.
    if !loads(style) {
        return style.to_string();
    }
    style
        .split(';')
        .map(str::trim)
        .filter(|d| !d.is_empty() && !loads(d))
        .collect::<Vec<_>>()
        .join(";")
}

/// Attributes that name a resource to load or a place to send data.
const LOADING: &[&str] = &[
    "srcset", "lowsrc", "dynsrc", "longdesc", "poster", "ping", "formaction", "action", "data",
    "codebase", "usemap", "manifest", "profile", "archive", "classid",
];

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
            "style" => {
                style = if preserve_paths { v.to_string() } else { style_without_loads(v) }
            }
            k if !preserve_paths && LOADING.contains(&k) => {}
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

/// Deepest element nesting a page may reach before it is treated as hostile.
/// A sloppy real page can leave a block unclosed per section and reach several
/// hundred. The parser's cost grows with depth times later tags (about two
/// seconds per megabyte of tags at this depth), so the limit is kept modest.
const MAX_DEPTH: u32 = 1024;
/// A tag with more attributes than this is removed: the parser checks every
/// attribute of a tag against all earlier ones.
const MAX_ATTRIBUTES: usize = 512;
/// Elements a whole book may create beyond one per two bytes of each page.
/// A well-formed page creates far fewer; tag soup that re-opens unclosed
/// formatting around every block creates more.
const SPARE_NODES: usize = 200_000;
/// Attribute bytes a whole book may hold beyond 32 per input byte. Re-opened
/// formatting elements are copied with all their attributes, so a sloppy but
/// real page with a few unclosed `<font face=… size=… color=…>` tags and
/// thousands of paragraphs holds many times its own size in attributes.
const SPARE_ATTR_BYTES: usize = 4 << 20;
/// The page is handed to the parser in pieces this size, with the limits
/// checked after each.
const PIECE: usize = 512;
/// A stretch this long in which the parser reports nothing is one unfinished
/// token: a tag, a comment or a declaration.
const SILENT: usize = 8 * 1024;

/// What a book may use beyond what its size explains. One budget is shared by
/// all pages of a book, so many small pages cannot each claim a fresh allowance.
pub(crate) struct Budget {
    nodes: Cell<usize>,
    attr_bytes: Cell<usize>,
    max_depth: u32,
}

impl Budget {
    pub(crate) fn new() -> Self {
        Self::with_depth(MAX_DEPTH)
    }

    fn with_depth(max_depth: u32) -> Self {
        Budget {
            max_depth,
            nodes: Cell::new(SPARE_NODES),
            attr_bytes: Cell::new(SPARE_ATTR_BYTES),
        }
    }
}

/// What the parser has done so far, readable while it is still running.
#[derive(Default)]
struct Progress {
    /// Anything the parser reported: an element, text, a comment.
    events: Cell<usize>,
    nodes: Cell<usize>,
    attr_bytes: Cell<usize>,
    tripped: Cell<bool>,
}

/// A DOM builder that notices when a page costs far more than its size.
///
/// The HTML parser re-opens every unclosed formatting element around each
/// later block (copying its attributes), and scans the whole stack of open
/// elements for some tags, so a small hostile page can create millions of
/// elements, gigabytes of attributes, or nest tens of thousands deep. This
/// wrapper counts all three. Once a limit is passed it stops attaching nodes
/// to the tree, so whatever the parser still does costs no more memory.
struct BoundedDom {
    dom: RcDom,
    depth: HashMap<*const Node, u32>,
    max_depth: u32,
    node_limit: usize,
    attr_limit: usize,
    /// Attributes merged into <html>/<body> by repeated root tags.
    merged: usize,
    progress: Rc<Progress>,
}

impl BoundedDom {
    fn event(&self) -> bool {
        self.progress.events.set(self.progress.events.get() + 1);
        !self.progress.tripped.get()
    }

    fn placed_under(&mut self, parent: &Handle, child: &NodeOrText<Handle>) {
        if let NodeOrText::AppendNode(node) = child {
            let depth = self.depth.get(&Rc::as_ptr(parent)).copied().unwrap_or(0) + 1;
            self.depth.insert(Rc::as_ptr(node), depth);
            if depth > self.max_depth {
                self.progress.tripped.set(true);
            }
        }
    }

    fn placed_beside(&mut self, sibling: &Handle, child: &NodeOrText<Handle>) {
        if let NodeOrText::AppendNode(node) = child {
            let depth = self.depth.get(&Rc::as_ptr(sibling)).copied().unwrap_or(1);
            self.depth.insert(Rc::as_ptr(node), depth);
        }
    }
}

impl TreeSink for BoundedDom {
    type Handle = Handle;
    type Output = RcDom;

    fn finish(self) -> RcDom {
        self.dom
    }
    fn parse_error(&mut self, _msg: Cow<'static, str>) {}
    fn get_document(&mut self) -> Handle {
        self.dom.get_document()
    }
    fn elem_name<'a>(&'a self, target: &'a Handle) -> ExpandedName<'a> {
        self.dom.elem_name(target)
    }
    fn create_element(&mut self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Handle {
        if self.event() {
            let p = &self.progress;
            p.nodes.set(p.nodes.get() + 1);
            let bytes: usize = attrs.iter().map(|a| a.name.local.len() + a.value.len() + 16).sum();
            p.attr_bytes.set(p.attr_bytes.get() + bytes);
            if p.nodes.get() > self.node_limit || p.attr_bytes.get() > self.attr_limit {
                p.tripped.set(true);
            }
        }
        // Still a real element after tripping, so the parser's own bookkeeping
        // stays consistent; it is simply never attached, and is freed when popped.
        self.dom.create_element(name, attrs, flags)
    }
    fn create_comment(&mut self, text: StrTendril) -> Handle {
        self.event();
        self.dom.create_comment(text)
    }
    fn create_pi(&mut self, target: StrTendril, data: StrTendril) -> Handle {
        self.dom.create_pi(target, data)
    }
    fn append(&mut self, parent: &Handle, child: NodeOrText<Handle>) {
        if self.event() {
            self.placed_under(parent, &child);
            self.dom.append(parent, child)
        }
    }
    fn append_based_on_parent_node(&mut self, element: &Handle, prev_element: &Handle, child: NodeOrText<Handle>) {
        if self.event() {
            self.placed_beside(element, &child);
            self.dom.append_based_on_parent_node(element, prev_element, child)
        }
    }
    fn append_doctype_to_document(&mut self, name: StrTendril, public_id: StrTendril, system_id: StrTendril) {
        self.event();
        self.dom.append_doctype_to_document(name, public_id, system_id)
    }
    fn get_template_contents(&mut self, target: &Handle) -> Handle {
        self.dom.get_template_contents(target)
    }
    fn same_node(&self, x: &Handle, y: &Handle) -> bool {
        self.dom.same_node(x, y)
    }
    fn set_quirks_mode(&mut self, mode: QuirksMode) {
        self.dom.set_quirks_mode(mode)
    }
    fn append_before_sibling(&mut self, sibling: &Handle, new_node: NodeOrText<Handle>) {
        if self.event() {
            self.placed_beside(sibling, &new_node);
            self.dom.append_before_sibling(sibling, new_node)
        }
    }
    fn add_attrs_if_missing(&mut self, target: &Handle, attrs: Vec<Attribute>) {
        // Each repeated <html> or <body> tag merges its attributes into the first,
        // comparing against everything merged so far. A real page repeats the tag
        // a handful of times at most; beyond that the extras are ignored.
        self.merged += attrs.len().max(1);
        if self.event() && self.merged <= MAX_ATTRIBUTES {
            self.dom.add_attrs_if_missing(target, attrs)
        }
    }
    fn remove_from_parent(&mut self, target: &Handle) {
        self.dom.remove_from_parent(target)
    }
    fn reparent_children(&mut self, node: &Handle, new_parent: &Handle) {
        if !self.progress.tripped.get() {
            self.dom.reparent_children(node, new_parent)
        }
    }
}

/// How handing a page to a parser ended.
enum Fed {
    Done,
    /// A limit was passed.
    Tripped,
    /// These bytes are one tag with an absurd number of attributes.
    Flood(std::ops::Range<usize>),
}

/// Hand `html` to a parser piece by piece, watching its progress.
///
/// A parser reports something for every bit of text and every finished tag,
/// so a long stretch with no report means it is inside one unfinished token.
/// If that token is a tag with too many attributes it is reported as a flood
/// before the parser has spent long on it. Finding the tag this way, from the
/// parser's own silence, is what makes the check hold in every context: inside
/// `<title>` or `<textarea>`, after a comment, in CDATA, the parser decides
/// what is a tag, and this only measures the one it is stuck in.
fn feed_pieces(
    html: &str,
    mut feed: impl FnMut(&str),
    events: impl Fn() -> usize,
    tripped: impl Fn() -> bool,
) -> Fed {
    let bytes = html.as_bytes();
    let mut offset = 0;
    let mut seen = events();
    // Where the current silent stretch began, and how much of it has been examined.
    let mut silent_from: Option<usize> = None;
    let mut examined = 0;
    while offset < html.len() {
        let start = offset;
        let mut cut = (offset + PIECE).min(html.len());
        while !html.is_char_boundary(cut) {
            cut += 1;
        }
        feed(&html[start..cut]);
        offset = cut;
        if tripped() {
            return Fed::Tripped;
        }
        let now = events();
        if now != seen {
            seen = now;
            silent_from = None;
            examined = 0;
            continue;
        }
        let from = *silent_from.get_or_insert(start);
        if offset - from < examined + SILENT {
            continue;
        }
        examined = offset - from;
        // The unfinished token starts at a "<" shortly before the silence began
        // (the piece before it still reported the content ahead of that "<").
        let window = from.saturating_sub(2 * PIECE);
        for lt in (window..(from + PIECE).min(bytes.len())).filter(|&k| bytes[k] == b'<') {
            let name_at = match bytes.get(lt + 1) {
                Some(c) if c.is_ascii_alphabetic() => lt + 2,
                Some(b'/') if bytes.get(lt + 2).is_some_and(|c| c.is_ascii_alphabetic()) => lt + 3,
                _ => continue,
            };
            let (end, attributes) = scan_tag(bytes, name_at);
            let end = end.map_or(bytes.len(), |e| e + 1);
            if attributes > MAX_ATTRIBUTES && end > from {
                return Fed::Flood(lt..end);
            }
        }
    }
    Fed::Done
}

enum Parsed {
    Dom(RcDom),
    TooCostly,
    Flood(std::ops::Range<usize>),
}

/// Parse a page into a DOM within the book's budget.
fn parse_bounded(html: &str, budget: &Budget) -> Parsed {
    let progress = Rc::new(Progress::default());
    let fair_nodes = html.len() / 2;
    let fair_attr_bytes = html.len().saturating_mul(32);
    let sink = BoundedDom {
        dom: RcDom::default(),
        depth: HashMap::new(),
        max_depth: budget.max_depth,
        node_limit: fair_nodes + budget.nodes.get(),
        attr_limit: fair_attr_bytes + budget.attr_bytes.get(),
        merged: 0,
        progress: progress.clone(),
    };
    let mut parser = parse_document(sink, ParseOpts::default());
    let fed = feed_pieces(
        html,
        |piece| parser.process(StrTendril::from_slice(piece)),
        || progress.events.get(),
        || progress.tripped.get(),
    );
    if let Fed::Flood(range) = fed {
        return Parsed::Flood(range);
    }
    // Whatever this page used beyond its fair share comes out of the book's allowance.
    let over = |used: usize, fair: usize, spare: &Cell<usize>| {
        spare.set(spare.get().saturating_sub(used.saturating_sub(fair)))
    };
    over(progress.nodes.get(), fair_nodes, &budget.nodes);
    over(progress.attr_bytes.get(), fair_attr_bytes, &budget.attr_bytes);
    match fed {
        Fed::Done => Parsed::Dom(parser.finish()),
        _ => Parsed::TooCostly,
    }
}

/// True when a page is nested so deeply that recursive code must not be given it.
///
/// Nesting needs tags, so a page with few of them is not parsed to find out: at
/// most about two levels per start tag, which the command line's stacks hold.
pub(crate) fn is_hostile(html: &str) -> bool {
    const DEEPEST: u32 = 8000;
    const TAGS_WORTH_CHECKING: usize = 4000;
    let start_tags = html.as_bytes().windows(2).filter(|w| w[0] == b'<' && w[1].is_ascii_alphabetic());
    start_tags.take(TAGS_WORTH_CHECKING).count() == TAGS_WORTH_CHECKING
        && !matches!(parse_bounded(html, &Budget::with_depth(DEEPEST)), Parsed::Dom(_))
}

fn is_html_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

/// Walk one tag the way the HTML tokenizer does, starting just after its
/// name's first character. Returns the index of the closing `>` (`None` if
/// the input ends first) and the number of attributes.
///
/// The rules that matter: a quote only opens a value directly after `=`;
/// an attribute needs no `=`; `/` separates like a space.
fn scan_tag(b: &[u8], mut j: usize) -> (Option<usize>, usize) {
    let n = b.len();
    while j < n && !is_html_space(b[j]) && b[j] != b'/' && b[j] != b'>' {
        j += 1;
    }
    let mut attributes = 0;
    loop {
        while j < n && (is_html_space(b[j]) || b[j] == b'/') {
            j += 1;
        }
        if j >= n {
            return (None, attributes);
        }
        if b[j] == b'>' {
            return (Some(j), attributes);
        }
        attributes += 1;
        if b[j] == b'=' {
            j += 1; // a leading "=" belongs to the name
        }
        while j < n && !is_html_space(b[j]) && !matches!(b[j], b'/' | b'>' | b'=') {
            j += 1;
        }
        while j < n && is_html_space(b[j]) {
            j += 1;
        }
        if j < n && b[j] == b'=' {
            j += 1;
            while j < n && is_html_space(b[j]) {
                j += 1;
            }
            if j >= n {
                return (None, attributes);
            }
            match b[j] {
                quote @ (b'"' | b'\'') => {
                    j += 1;
                    while j < n && b[j] != quote {
                        j += 1;
                    }
                    if j >= n {
                        return (None, attributes);
                    }
                    j += 1;
                }
                b'>' => return (Some(j), attributes),
                _ => {
                    while j < n && !is_html_space(b[j]) && b[j] != b'>' {
                        j += 1;
                    }
                }
            }
        }
    }
}

/// Elements that end the current paragraph in the plain rendering.
const BREAKS: &[&str] = &[
    "p", "div", "br", "h1", "h2", "h3", "h4", "h5", "h6", "li", "tr", "table", "blockquote",
    "hr", "pre", "dd", "dt", "ul", "ol", "center", "section", "article",
];

/// Plain rendering of a page that could not be parsed within bounds: its
/// text as paragraphs, with link targets, in-book links and images kept and
/// all other markup dropped. It uses only the tokenizer, which is linear.
struct PlainText {
    out: String,
    para: String,
    link_open: bool,
    skipping: Option<(String, usize)>,
    preserve_paths: bool,
    tokens: Rc<Cell<usize>>,
}

impl PlainText {
    fn flush(&mut self) {
        if self.link_open {
            self.para.push_str("</a>");
            self.link_open = false;
        }
        if !self.para.trim().is_empty() {
            self.out.push_str("<p>");
            self.out.push_str(self.para.trim());
            self.out.push_str("</p>\n");
        }
        self.para.clear();
    }

    fn attr<'a>(tag: &'a Tag, name: &str) -> Option<&'a str> {
        tag.attrs.iter().find(|a| &*a.name.local == name).map(|a| &*a.value)
    }

    fn start(&mut self, tag: &Tag) {
        let name: &str = &tag.name;
        if matches!(name, "script" | "style" | "title" | "dc-metadata" | "x-metadata") {
            self.skipping = Some((name.to_string(), 0));
            return;
        }
        if BREAKS.contains(&name) {
            self.flush();
        }
        // A link target is an id, or the older `<a name>`.
        let target = Self::attr(tag, "id")
            .filter(|id| !id.is_empty())
            .or_else(|| Self::attr(tag, "name").filter(|v| name == "a" && !v.is_empty()));
        if let Some(id) = target {
            let id = id.split_whitespace().collect::<Vec<_>>().join("_");
            self.para.push_str("<span id=\"");
            push_escaped(&mut self.para, &id, true);
            self.para.push_str("\"></span>");
        }
        match name {
            "img" => {
                let src = if self.preserve_paths {
                    Self::attr(tag, "src").filter(|v| !v.is_empty())
                } else {
                    Self::attr(tag, IMAGE_ATTR).filter(|v| is_book_image(v))
                };
                if let Some(src) = src {
                    self.para.push_str("<img src=\"");
                    push_escaped(&mut self.para, src, true);
                    self.para.push_str("\" alt=\"\"/>");
                }
            }
            "a" => {
                let href = Self::attr(tag, "href").unwrap_or("");
                let lower = href.to_ascii_lowercase();
                let keep = href.starts_with('#')
                    || SCHEMES.iter().any(|s| lower.starts_with(s))
                    || (self.preserve_paths && !href.is_empty());
                if keep && !self.link_open {
                    // Fragments follow the same rule as ids: no spaces.
                    let href = match href.strip_prefix('#') {
                        Some(f) => format!("#{}", f.split_whitespace().collect::<Vec<_>>().join("_")),
                        None => href.to_string(),
                    };
                    self.para.push_str("<a href=\"");
                    push_escaped(&mut self.para, &href, true);
                    self.para.push_str("\">");
                    self.link_open = true;
                }
            }
            _ => {}
        }
    }
}

impl TokenSink for PlainText {
    type Handle = ();

    fn process_token(&mut self, token: Token, _line: u64) -> TokenSinkResult<()> {
        self.tokens.set(self.tokens.get() + 1);
        match token {
            Token::CharacterTokens(text) => match &mut self.skipping {
                // An unclosed <title> or <style> must not swallow the page.
                Some((_, skipped)) if *skipped < 4096 => *skipped += text.len(),
                _ => {
                    self.skipping = None;
                    push_escaped(&mut self.para, &text, false);
                }
            },
            Token::TagToken(tag) => match tag.kind {
                TagKind::StartTag => {
                    self.skipping = None;
                    self.start(&tag);
                }
                TagKind::EndTag => {
                    self.skipping = None;
                    let name: &str = &tag.name;
                    if name == "a" && self.link_open {
                        self.para.push_str("</a>");
                        self.link_open = false;
                    }
                    if BREAKS.contains(&name) {
                        self.flush();
                    }
                }
            },
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn plain_fallback(html: &str, preserve_paths: bool) -> String {
    let mut page = html.to_string();
    loop {
        let tokens = Rc::new(Cell::new(0));
        let sink = PlainText {
            out: String::with_capacity(page.len()),
            para: String::new(),
            link_open: false,
            skipping: None,
            preserve_paths,
            tokens: tokens.clone(),
        };
        let mut tokenizer = Tokenizer::new(sink, TokenizerOpts::default());
        let mut input = BufferQueue::default();
        let fed = feed_pieces(
            &page,
            |piece| {
                input.push_back(StrTendril::from_slice(piece));
                let _ = tokenizer.feed(&mut input);
            },
            || tokens.get(),
            || false,
        );
        if let Fed::Flood(range) = fed {
            page.replace_range(range, "");
            continue;
        }
        tokenizer.end();
        tokenizer.sink.flush();
        return std::mem::take(&mut tokenizer.sink.out);
    }
}

/// True for an image path this reader itself assigns: `images/imgNNNN.ext`.
/// A book cannot use the internal attribute to point an image anywhere else.
fn is_book_image(v: &str) -> bool {
    v.strip_prefix("images/img").is_some_and(|rest| {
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
            c if xml_forbidden(c) => {}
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
#[cfg(test)]
pub fn body_xhtml(html: &str) -> String {
    normalize_body(html, false, &Budget::new())
}

/// As `body_xhtml`, drawing on a budget shared with the book's other pages.
pub(crate) fn body_xhtml_in(html: &str, budget: &Budget) -> String {
    normalize_body(html, false, budget)
}

/// Markdown HTML already uses manuscript paths and packaged image paths.
pub(crate) fn markdown_body_xhtml(html: &str) -> String {
    normalize_body(html, true, &Budget::new())
}

fn normalize_body(html: &str, preserve_paths: bool, budget: &Budget) -> String {
    // Old Kindle markup writes a line break as `<br></br>`. An HTML parser
    // reads the stray end tag as a second break, doubling every line gap.
    let mut page = html.replace("</br>", "").replace("</BR>", "");
    loop {
        match parse_bounded(&page, budget) {
            Parsed::Dom(dom) => {
                let Some(body) = find_body(&dom.document) else {
                    return String::new();
                };
                return serialize_body(&body, html.len() + html.len() / 8, preserve_paths);
            }
            // A tag with an absurd number of attributes is cut out and the page
            // parsed again; each round removes at least one whole tag.
            Parsed::Flood(range) => page.replace_range(range, ""),
            // A page that costs far more to parse than its size is rendered
            // plainly: all of its text, link targets, links and images.
            Parsed::TooCostly => {
                eprintln!(
                    "warning: a page has markup far beyond what its size explains; \
its text, links and images are kept but other formatting is dropped"
                );
                return plain_fallback(&page, preserve_paths);
            }
        }
    }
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
                        // Characters that cannot be written to the page are removed first,
                        // so every later check sees the value exactly as it will be output.
                        let mut value: String = a.value.chars().filter(|c| !xml_forbidden(*c)).collect();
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

#[cfg(test)]
mod guard_tests {
    use super::*;

    #[test]
    fn a_long_tag_with_few_attributes_is_kept_on_the_markdown_path() {
        // An inline data: image is one very long tag. It is not an attribute bomb.
        let data = "A".repeat(200_000);
        let html = format!("<p>before <img src=\"data:image/png;base64,{data}\" alt=\"x\"> after</p>");
        let out = markdown_body_xhtml(&html);
        assert!(out.contains(&data), "the image was dropped");
        assert!(out.contains("before") && out.contains("after"));
    }

    #[test]
    fn tags_are_counted_the_way_the_parser_reads_them() {
        let end = |html: &str, from: usize| scan_tag(html.as_bytes(), from);
        // Attributes need no "=", and a quote only opens a value after "=".
        assert_eq!(end("<p a b c>", 2), (Some(8), 3));
        assert_eq!(end("<p x\" a=1 b=2>", 2), (Some(13), 3));
        assert_eq!(end("<p a=\">\" b>", 2), (Some(10), 2));
        assert_eq!(end("<p a='x y' b = c/>", 2), (Some(17), 2));
        assert_eq!(end("<p a=1 b", 2), (None, 2));
    }

    #[test]
    fn the_plain_rendering_keeps_named_anchors_and_normalises_fragments() {
        let out = plain_fallback("<p><a name=\"n 1\">Head</a> <a href=\"#n 1\">go</a><dc-metadata>junk</dc-metadata> end", false);
        assert_eq!(out, "<p><span id=\"n_1\"></span>Head <a href=\"#n_1\">go</a> end</p>\n");
    }

    #[test]
    fn a_page_within_bounds_parses_the_same_in_pieces() {
        // Feeding the parser in pieces must not change the tree, including
        // when a piece boundary falls inside a tag or a multi-byte character.
        let mut html = String::from("<html><body>");
        for i in 0..800 {
            html.push_str(&format!("<p class=\"c{i}\">caf\u{e9} \u{4e2d}\u{6587} <b>bold {i}</b> &amp; <i>it</i></p>"));
        }
        html.push_str("</body></html>");
        let whole = parse_document(RcDom::default(), ParseOpts::default()).one(html.clone());
        let expected = serialize_body(&find_body(&whole.document).unwrap(), 0, false);
        assert_eq!(body_xhtml(&html), expected);
    }

    #[test]
    fn the_plain_rendering_keeps_text_links_targets_and_images() {
        let html = "<title>T</title><p id=\"a b\">One &amp; <a href=\"#x\">two</a><script>var z;</script>\
<img data-bookconv-src=\"images/img0003.png\"><img data-bookconv-src=\"http://e/x.png\"><div>Three &nbsp;&lt;";
        let out = plain_fallback(html, false);
        assert_eq!(
            out,
            "<p><span id=\"a_b\"></span>One &amp; <a href=\"#x\">two</a><img src=\"images/img0003.png\" alt=\"\"/></p>\n<p>Three \u{a0}&lt;</p>\n"
        );
    }
}
