//! EPUB chapter to Markdown: stylesheet hints, XHTML preparation (images,
//! internal links, anchors), and the element handlers layered over `htmd`.

pub(crate) mod capitalization;
pub(crate) mod fonts;
pub(crate) mod list_style;
pub(crate) mod pagination;
pub(crate) mod semantics;
pub(crate) mod visibility;
pub(crate) mod verse;
pub(crate) mod writing;

use crate::util::{resolve, text_direction};
use html5ever::{parse_document, tendril::TendrilSink, ParseOpts};
use markup5ever_rcdom::{NodeData, RcDom};
use htmd::element_handler::{Context, ContextKind, Element, HandlerResult, Handlers};
use htmd::node::Node;
use htmd::options::Options;
use htmd::HtmlToMarkdown;
use percent_encoding::percent_decode_str;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};
use url::Url;

static CSS_COMMENTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)/\*.*?\*/").unwrap());
static CSS_RULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([^{}]+)\{([^{}]*)\}").unwrap());
static CLASS_SELECTOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z][A-Za-z0-9]*)?\.([A-Za-z0-9_-]+)$").unwrap());

/// What a stylesheet says about an element, as far as Markdown can express it.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Hint {
    pub italic: bool,
    pub bold: bool,
    pub hidden: bool,
    /// `display: block` on an inline element: it sits on a line of its own.
    pub block: bool,
}

fn hint_of(declarations: &str) -> Hint {
    let mut hint = Hint::default();
    for decl in declarations.to_ascii_lowercase().split(';') {
        let Some((key, value)) = decl.split_once(':') else {
            continue;
        };
        let value = value.trim().trim_end_matches("!important").trim();
        match key.trim() {
            "font-style" => hint.italic = value == "italic" || value == "oblique",
            "font-weight" => {
                hint.bold = matches!(value, "bold" | "bolder" | "600" | "700" | "800" | "900")
            }
            "display" => {
                hint.hidden = value == "none";
                hint.block = value == "block";
            }
            _ => {}
        }
    }
    hint
}

/// Class rules (`.name` or `tag.name`) that set italics, bold or `display: none`.
#[derive(Default)]
pub struct Styles {
    rules: HashMap<String, Vec<(Option<String>, Hint)>>,
}

impl Styles {
    pub fn add_css(&mut self, css: &str) {
        let css = CSS_COMMENTS.replace_all(css, "");
        for cap in CSS_RULE.captures_iter(&css) {
            let hint = hint_of(&cap[2]);
            if hint == Hint::default() {
                continue;
            }
            for sel in cap[1].split(',') {
                let sel = sel.trim();
                // For a descendant selector (`.poem span.i0`) only the line
                // layout is taken from its last part; the rest depends on
                // context this converter does not track.
                let last = sel.rsplit([' ', '>']).next().unwrap_or(sel);
                let hint = if last.len() == sel.len() {
                    hint
                } else {
                    Hint {
                        block: hint.block,
                        ..Hint::default()
                    }
                };
                if hint == Hint::default() {
                    continue;
                }
                if let Some(c) = CLASS_SELECTOR.captures(last) {
                    let tag = c.get(1).map(|t| t.as_str().to_ascii_lowercase());
                    self.rules
                        .entry(c[2].to_string())
                        .or_default()
                        .push((tag, hint));
                }
            }
        }
    }

    pub(crate) fn lookup(&self, tag: &str, class: Option<&str>, style: Option<&str>) -> Hint {
        let mut hint = style.map(hint_of).unwrap_or_default();
        if self.rules.is_empty() {
            return hint;
        }
        for class in class.unwrap_or("").split_whitespace() {
            for (rule_tag, h) in self.rules.get(class).map(Vec::as_slice).unwrap_or(&[]) {
                if rule_tag.as_deref().is_none_or(|t| t == tag) {
                    hint.italic |= h.italic;
                    hint.bold |= h.bold;
                    hint.hidden |= h.hidden;
                    hint.block |= h.block;
                }
            }
        }
        hint
    }
}

#[derive(Clone)]
struct BackgroundRule {
    class: String,
    tag: Option<String>,
    asset: Option<String>,
}

/// Local background images attached to simple class selectors.
#[derive(Default)]
pub struct Backgrounds {
    rules: Vec<BackgroundRule>,
}

fn background_path(declarations: &str, base: &str) -> Option<Option<String>> {
    static URL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)url\(\s*(?:"([^"]*)"|'([^']*)'|([^()\s"']+))\s*\)"#).unwrap()
    });
    declarations
        .split(';')
        .filter_map(|decl| {
            let (name, value) = decl.split_once(':')?;
            if !name.trim().eq_ignore_ascii_case("background")
                && !name.trim().eq_ignore_ascii_case("background-image")
            {
                return None;
            }
            let asset = URL.captures(value).and_then(|m| {
                let href = m.get(1).or_else(|| m.get(2)).or_else(|| m.get(3))?.as_str();
                let href = href.split('?').next().unwrap_or("").trim();
                (!href.is_empty() && !href.starts_with("//") && !has_scheme(href))
                    .then(|| resolve(base, href))
            });
            Some(asset)
        })
        .next_back()
}

impl Backgrounds {
    pub fn add_css(&mut self, css: &str, base: &str) {
        let css = CSS_COMMENTS.replace_all(css, "");
        for rule in CSS_RULE.captures_iter(&css) {
            let Some(asset) = background_path(&rule[2], base) else {
                continue;
            };
            for selector in rule[1].split(',') {
                if let Some(parts) = CLASS_SELECTOR.captures(selector.trim()) {
                    self.rules.push(BackgroundRule {
                        class: parts[2].to_string(),
                        tag: parts.get(1).map(|m| m.as_str().to_ascii_lowercase()),
                        asset: asset.clone(),
                    });
                }
            }
        }
    }

    pub fn extend(&mut self, other: &Self) {
        self.rules.extend_from_slice(&other.rules);
    }

    pub(crate) fn source(
        &self,
        tag: &str,
        class: Option<&str>,
        style: Option<&str>,
        base: &str,
    ) -> Option<String> {
        if let Some(asset) = style.and_then(|style| background_path(style, base)) {
            return asset;
        }
        let class = class?;
        self.rules
            .iter()
            .filter(|rule| {
                rule.tag.as_deref().is_none_or(|t| t == tag)
                    && class.split_whitespace().any(|name| name == rule.class)
            })
            .max_by_key(|rule| rule.tag.is_some())
            .and_then(|rule| rule.asset.clone())
    }
}

/// Link targets inside the book, and the anchor name each one gets in the
/// Markdown. The key is (chapter zip path, fragment id); an empty id is the
/// start of the chapter.
#[derive(Default)]
pub struct Links {
    chapters: HashSet<String>,
    remote_bases: HashMap<String, Url>,
    slugs: HashMap<(String, String), usize>,
    names: Vec<String>,
}

impl Links {
    pub(crate) fn slug(&self, path: &str, id: &str) -> Option<usize> {
        self.slugs.get(&(path.to_string(), id.to_string())).copied()
    }

    pub(crate) fn set_remote_base(&mut self, path: &str, html: &str) {
        static BASE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<base[\s/>]").unwrap());
        if !BASE.is_match(html) {
            return;
        }

        // Parse only when the chapter might have a base, so a comment or
        // a code example cannot supply the document's URL.
        let dom = parse_document(RcDom::default(), ParseOpts::default()).one(html);
        let is_element = |node: &markup5ever_rcdom::Handle, tag| {
            matches!(&node.data, NodeData::Element { name, .. } if name.local.as_ref() == tag)
        };
        let children = dom.document.children.borrow();
        let Some(root) = children.iter().find(|node| is_element(node, "html")) else {
            return;
        };
        let sections = root.children.borrow();
        let Some(head) = sections.iter().find(|node| is_element(node, "head")) else {
            return;
        };
        for node in head.children.borrow().iter().filter(|node| is_element(node, "base")) {
            let NodeData::Element { attrs, .. } = &node.data else {
                continue;
            };
            let attrs = attrs.borrow();
            if let Some(href) = attrs.iter().find(|attr| attr.name.local.as_ref() == "href") {
                if let Ok(base) = Url::parse(href.value.trim()) {
                    if matches!(base.scheme(), "http" | "https") {
                        self.remote_bases.insert(path.to_owned(), base);
                    }
                }
                break;
            }
        }
    }

    pub(crate) fn target_name(&self, path: &str, fragment: &str) -> Option<&str> {
        self.slug(path, fragment).map(|index| self.names[index].as_str())
    }

    /// The anchor to put at the top of a chapter that is linked to as a whole.
    pub fn chapter_anchor(&self, path: &str) -> Option<String> {
        self.slug(path, "").map(|i| anchor(&self.names[i]))
    }
}

fn anchor(name: &str) -> String {
    format!("<a id=\"{name}\"></a>")
}

fn slugify(id: &str) -> String {
    let s: String = id
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':') {
                c
            } else {
                '-'
            }
        })
        .collect();
    if s.is_empty() {
        "a".to_string()
    } else {
        s
    }
}

const TOKEN_PREFIX: &str = "BCANCHOR";

fn token(index: usize) -> String {
    format!("{TOKEN_PREFIX}{index}Z")
}

fn is_heading(name: &str) -> bool {
    matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

/// Elements that XHTML may write as `<x/>` but HTML parses as an open tag.
fn needs_end_tag(name: &str) -> bool {
    is_heading(name)
        || matches!(
            name,
            "a" | "span"
                | "section"
                | "article"
                | "aside"
                | "header"
                | "footer"
                | "nav"
                | "main"
                | "figure"
                | "figcaption"
                | "blockquote"
                | "center"
                | "ul"
                | "ol"
                | "div"
                | "p"
                | "i"
                | "b"
                | "em"
                | "strong"
                | "td"
                | "th"
                | "li"
                | "dl"
                | "dt"
                | "dd"
                | "sup"
                | "sub"
                | "small"
                | "big"
                | "cite"
                | "tt"
                | "u"
                | "s"
        )
}

fn table_shell(name: &str) -> bool {
    matches!(name, "table" | "thead" | "tbody" | "tfoot" | "tr" | "colgroup" | "col")
}

/// Elements that cannot hold text directly, so an anchor goes in front.
fn anchor_goes_before(name: &str) -> bool {
    matches!(
        name,
        "table" | "thead" | "tbody" | "tfoot" | "tr" | "ul" | "ol" | "dl" | "colgroup"
    )
}

fn has_scheme(href: &str) -> bool {
    let Some(colon) = href.find(':') else {
        return false;
    };
    let scheme = &href[..colon];
    !scheme.is_empty()
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

fn unescape_attr(value: &str) -> String {
    if !value.contains('&') {
        return value.to_string();
    }
    value
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn escape_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

/// Prepares chapter XHTML for conversion.
pub struct Prep {
    attr: &'static Regex,
    style: &'static Regex,
    token: &'static Regex,
    stylesheet: &'static Regex,
}

impl Default for Prep {
    fn default() -> Self {
        Self::new()
    }
}

impl Prep {
    pub fn new() -> Self {
        static ATTR: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"([A-Za-z_:][-A-Za-z0-9_:.]*)\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap()
        });
        static STYLE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?is)<style\b[^>]*>(.*?)</style>").unwrap());
        static TOKEN: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"BCANCHOR(\d+)Z").unwrap());
        static STYLESHEET: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?is)<link\b[^>]*>").unwrap());
        Prep {
            attr: &ATTR,
            style: &STYLE,
            token: &TOKEN,
            stylesheet: &STYLESHEET,
        }
    }

    // Both passes need the same simple tag boundaries. As before, a nested
    // '<' starts a new candidate, even inside a quoted attribute.
    fn tags(body: &str) -> impl Iterator<Item = (usize, &str, bool, &str, &str)> {
        let mut end = 0;
        body.split_inclusive('>').filter_map(move |chunk| {
            end += chunk.len();
            let start = chunk.rfind('<')?;
            let whole = &chunk[start..];
            let inner = whole[1..].strip_suffix('>')?;
            let closing = inner.starts_with('/');
            let inner = inner.strip_prefix('/').unwrap_or(inner);
            if !inner.as_bytes().first()?.is_ascii_alphabetic() {
                return None;
            }
            let name_len = inner.bytes().take_while(|b| {
                b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-')
            }).count();
            let (name, attrs) = inner.split_at(name_len);
            Some((end - whole.len(), whole, closing, name, attrs))
        })
    }

    /// Stylesheets embedded in a chapter's `<head>`.
    pub fn embedded_css<'a>(&'a self, html: &'a str) -> impl Iterator<Item = &'a str> {
        self.style
            .captures_iter(html)
            .map(|c| c.get(1).unwrap().as_str())
    }

    pub fn linked_css<'a>(&'a self, html: &'a str) -> impl Iterator<Item = String> + 'a {
        self.stylesheet.find_iter(html).filter_map(|link| {
            let mut href = None;
            let mut stylesheet = false;
            for attr in self.attr.captures_iter(link.as_str()) {
                let value = attr.get(2).or_else(|| attr.get(3)).unwrap().as_str();
                if attr[1].eq_ignore_ascii_case("rel") {
                    stylesheet = value
                        .split_whitespace()
                        .any(|rel| rel.eq_ignore_ascii_case("stylesheet"));
                } else if attr[1].eq_ignore_ascii_case("href") {
                    href = Some(unescape_attr(value.trim()));
                }
            }
            href.filter(|href| {
                stylesheet && !href.is_empty() && !href.starts_with("//") && !has_scheme(href)
            })
        })
    }

    /// (chapter path, fragment) of a link that stays inside the book.
    fn internal_target(
        &self,
        chapters: &HashSet<String>,
        path: &str,
        href: &str,
    ) -> Option<(String, String)> {
        let href = unescape_attr(href.trim());
        if href.is_empty() || href.starts_with("//") || has_scheme(&href) {
            return None;
        }
        let (file, frag) = match href.split_once('#') {
            Some((f, g)) => (f, percent_decode_str(g).decode_utf8_lossy().to_string()),
            None => (href.as_str(), String::new()),
        };
        let target = if file.is_empty() {
            path.to_string()
        } else {
            resolve(path, file)
        };
        chapters.contains(&target).then_some((target, frag))
    }

    /// Work out which ids are link targets. `bodies` is (zip path, body XHTML)
    /// for every chapter in reading order.
    pub fn links<'a>(&self, bodies: impl Iterator<Item = (&'a str, &'a str)> + Clone) -> Links {
        self.links_with_targets(bodies, std::iter::empty())
    }

    pub(crate) fn links_with_targets<'a, 'b>(
        &self,
        bodies: impl Iterator<Item = (&'a str, &'a str)> + Clone,
        destinations: impl Iterator<Item = (&'b str, &'b str)>,
    ) -> Links {
        let chapters: HashSet<String> = bodies.clone().map(|(p, _)| p.to_string()).collect();
        let mut wanted: HashSet<(String, String)> = HashSet::new();
        let mut ids: Vec<(String, String)> = Vec::new();
        let mut order: Vec<String> = Vec::new();
        for (path, body) in bodies {
            order.push(path.to_string());
            for (_, _, closing, name, attrs) in Self::tags(body) {
                if closing || !attrs.contains('=') {
                    continue;
                }
                let is_a = name.eq_ignore_ascii_case("a");
                let pagebreak = self.pagebreak(attrs);
                for a in self.attr.captures_iter(attrs) {
                    let key = a[1].to_ascii_lowercase();
                    let value = a.get(2).or(a.get(3)).map_or("", |v| v.as_str());
                    if key == "id" || (is_a && key == "name") {
                        let id = (path.to_owned(), unescape_attr(value));
                        if pagebreak && key == "id" {
                            wanted.insert(id.clone());
                        }
                        ids.push(id);
                    } else if is_a && key == "href" {
                        if let Some(t) = self.internal_target(&chapters, path, value) {
                            wanted.insert(t);
                        }
                    }
                }
            }
        }

        let existing: HashSet<&(String, String)> = ids.iter().collect();
        for (path, fragment) in destinations {
            let key = (path.to_owned(), fragment.to_owned());
            if (fragment.is_empty() && chapters.contains(path)) || existing.contains(&key) {
                wanted.insert(key);
            }
        }
        let mut starts: HashSet<&str> = HashSet::new();
        for (path, frag) in &wanted {
            if frag.is_empty() || !existing.contains(&(path.clone(), frag.clone())) {
                starts.insert(path);
            }
        }

        let mut links = Links {
            chapters,
            ..Default::default()
        };
        let mut used: HashSet<String> = HashSet::new();
        let mut add = |links: &mut Links, key: (String, String), base: String| {
            if links.slugs.contains_key(&key) {
                return;
            }
            let mut name = base.clone();
            let mut n = 2;
            while !used.insert(name.clone()) {
                name = format!("{base}-{n}");
                n += 1;
            }
            links.slugs.insert(key, links.names.len());
            links.names.push(name);
        };
        for key in ids {
            if wanted.contains(&key) {
                let base = slugify(&key.1);
                add(&mut links, key, base);
            }
        }
        for (i, path) in order.iter().enumerate() {
            if starts.contains(path.as_str()) {
                add(
                    &mut links,
                    (path.clone(), String::new()),
                    format!("chapter-{}", i + 1),
                );
            }
        }
        links
    }

    fn pagebreak(&self, attrs: &str) -> bool {
        (attrs.contains("pagebreak") || attrs.contains("&#")) && self.attr.captures_iter(attrs).any(|a| {
            let value = a.get(2).or(a.get(3)).map_or("", |v| v.as_str());
            pagebreak_attribute(&a[1], &unescape_attr(value))
        })
    }

    /// Rewrite one chapter body: image sources point at the exported files,
    /// links inside the book point at anchors, link targets get an anchor
    /// placeholder, and XHTML-only syntax is made safe for an HTML parser.
    /// `image` maps the zip path of an image to its exported location.
    pub fn rewrite(
        &self,
        body: &str,
        path: &str,
        links: &Links,
        backgrounds: &Backgrounds,
        image: &mut dyn FnMut(&str) -> Option<String>,
    ) -> String {
        let mut out = String::with_capacity(body.len() + body.len() / 16);
        let mut last = 0;
        let mut in_heading = false;
        let mut raw_html_depth = 0usize;
        let mut verse_tags = 0usize;
        let mut verse_tag = String::new();
        for (start, whole, closing, name, rest) in Self::tags(body) {
            out.push_str(&body[last..start]);
            last = start + whole.len();
            let name = name.to_ascii_lowercase();
            let raw_html = matches!(name.as_str(), "math" | "ruby" | "dl");
            if closing {
                if verse_tags > 0 && verse_tag == name {
                    verse_tags -= 1;
                }
                if raw_html {
                    raw_html_depth = raw_html_depth.saturating_sub(1);
                }
                if is_heading(&name) {
                    in_heading = false;
                }
                // `<br></br>` is one break in XHTML but two to an HTML parser.
                if !matches!(name.as_str(), "br" | "hr" | "img") {
                    out.push_str(whole);
                }
                continue;
            }
            let self_closing = rest.trim_end().ends_with('/');
            if !self_closing {
                if verse_tags > 0 && verse_tag == name {
                    verse_tags += 1;
                } else if verse_tags == 0 && rest.starts_with(verse::MARKER_ATTR) {
                    verse_tag.clone_from(&name);
                    verse_tags = 1;
                }
            }
            if raw_html && !self_closing {
                raw_html_depth += 1;
            }
            if is_heading(&name) {
                in_heading = !self_closing;
            }
            // A line break inside a heading would end the Markdown heading.
            if name == "br" && in_heading {
                out.push(' ');
                continue;
            }

            let pagebreak = self.pagebreak(rest);
            let mut edits: Vec<(usize, usize, String)> = Vec::new();
            let mut anchors: Vec<usize> = Vec::new();
            let mut svg_image: Option<String> = None;
            let mut has_href = false;
            let mut class = None;
            let mut style = None;
            for a in self.attr.captures_iter(rest) {
                let key = a[1].to_ascii_lowercase();
                let v = a.get(2).or(a.get(3)).unwrap();
                let value = v.as_str();
                let offset = whole.len() - rest.len() - 1;
                let span = (offset + v.start(), offset + v.end());
                match (name.as_str(), key.as_str()) {
                    ("img", "src") => {
                        let src = unescape_attr(value.trim());
                        if !has_scheme(&src) {
                            if let Some(new) = image(&resolve(path, &src)) {
                                edits.push((span.0, span.1, escape_attr(&new)));
                            }
                        }
                    }
                    ("image", "href" | "xlink:href") => {
                        let src = unescape_attr(value.trim());
                        if !has_scheme(&src) {
                            svg_image = image(&resolve(path, &src));
                        }
                    }
                    ("a", "href") => {
                        has_href = true;
                        if let Some((target, frag)) =
                            self.internal_target(&links.chapters, path, value)
                        {
                            let slug = links
                                .slug(&target, &frag)
                                .or_else(|| links.slug(&target, ""));
                            if let Some(i) = slug {
                                edits.push((span.0, span.1, format!("#{}", links.names[i])));
                            }
                        } else if let Some(base) = links.remote_bases.get(path) {
                            let href = unescape_attr(value.trim());
                            if !href.is_empty() && !href.starts_with('#') && !has_scheme(&href) {
                                if let Ok(absolute) = base.join(&href) {
                                    edits.push((span.0, span.1, escape_attr(absolute.as_str())));
                                }
                            }
                        }
                    }
                    (_, "id") | ("a", "name") => {
                        if let Some(i) = links.slug(path, &unescape_attr(value)) {
                            if key == "id" && (table_shell(&name) || raw_html || raw_html_depth > 0 || verse_tags > 0 || pagebreak) {
                                // A placeholder could become invalid text or markup inside
                                // a raw HTML block. Keep its ID on the element.
                                edits.push((span.0, span.1, links.names[i].clone()));
                            } else if !anchors.contains(&i) {
                                anchors.push(i);
                            }
                        }
                    }
                    (_, "class") => class = Some(value),
                    (_, "style") => style = Some(value),
                    _ => {}
                }
            }

            // An SVG wrapper around a picture (common for covers) becomes a
            // plain image, which Markdown can express.
            if let Some(src) = svg_image {
                out.push_str(&format!("<img src=\"{}\" alt=\"\"/>", escape_attr(&src)));
                continue;
            }

            let mut tag = whole.to_string();
            edits.sort_by_key(|e| std::cmp::Reverse(e.0));
            for (start, end, new) in edits {
                tag.replace_range(start..end, &new);
            }
            // An anchor on a link itself goes in front, not into the link text.
            let before = anchor_goes_before(&name) || (name == "a" && has_href);
            if before {
                for &i in &anchors {
                    out.push_str(&token(i));
                }
            }
            if self_closing && needs_end_tag(&name) {
                let open = tag.trim_end_matches('>').trim_end().trim_end_matches('/');
                out.push_str(open.trim_end());
                out.push_str("></");
                out.push_str(&name);
                out.push('>');
            } else {
                out.push_str(&tag);
            }
            if !before {
                for &i in &anchors {
                    out.push_str(&token(i));
                }
            }
            if (class.is_some() || style.is_some()) && supports_background_image(&name, self_closing) {
                let style = style.map(unescape_attr);
                if let Some(src) = backgrounds
                    .source(&name, class, style.as_deref(), path)
                    .and_then(|target| image(&target))
                {
                    out.push_str(&format!("<img src=\"{}\" alt=\"\"/>", escape_attr(&src)));
                }
            }
        }
        out.push_str(&body[last..]);
        out
    }

    /// Finish the converted Markdown of one chapter: turn anchor placeholders
    /// into anchors, and escape characters that would start a heading, list or
    /// quote on the line after a hard line break.
    pub fn finish(&self, md: &str, links: &Links) -> String {
        let mut out = String::with_capacity(md.len() + 16);
        let mut after_break = false;
        let mut quote_depth = 0; // `>` markers that opened the previous line
        let mut blank = false;
        let mut in_fence = false;
        let mut fence_start = 0;
        let mut fence_anchors = String::new();
        let mut open_fence = ('`', 3);
        let has_tokens = md.contains(TOKEN_PREFIX);
        let anchor_for = |c: &regex::Captures| match c[1]
            .parse::<usize>()
            .ok()
            .and_then(|i| links.names.get(i))
        {
            Some(name) => anchor(name),
            None => c[0].to_string(),
        };
        for line in md.split('\n') {
            // Anchor placeholders become anchors. Inside a code block HTML
            // would print literally, so those anchors go in front of the block.
            let replaced;
            let line = if has_tokens && line.contains(TOKEN_PREFIX) {
                if in_fence {
                    for c in self.token.captures_iter(line) {
                        fence_anchors.push_str(&anchor_for(&c));
                    }
                    replaced = self.token.replace_all(line, "");
                } else {
                    replaced = self.token.replace_all(line, anchor_for);
                }
                replaced.as_ref()
            } else {
                line
            };
            // A fence closes only on a line of the same character, at least as
            // long as the opening run, with nothing after it: code that happens to
            // start with backticks or tildes must not end the block.
            let marker = line.trim_start();
            let run = marker
                .chars()
                .next()
                .filter(|c| matches!(c, '`' | '~'))
                .map(|c| (c, marker.chars().take_while(|&x| x == c).count()))
                .filter(|&(_, length)| length >= 3);
            let fence = match (run, in_fence) {
                (Some((c, length)), false) if c != '`' || !marker[length..].contains('`') => {
                    open_fence = (c, length);
                    true
                }
                (Some((c, length)), true) => {
                    c == open_fence.0
                        && length >= open_fence.1
                        && marker[length..].trim().is_empty()
                }
                _ => false,
            };
            if fence {
                in_fence = !in_fence;
                if in_fence {
                    fence_start = out.len();
                } else if !fence_anchors.is_empty() {
                    fence_anchors.push_str("\n\n");
                    out.insert_str(fence_start, &fence_anchors);
                    fence_anchors.clear();
                }
            }
            if in_fence || fence {
                out.push_str(line);
                out.push('\n');
                after_break = false;
                blank = false;
                continue;
            }
            // Lines of only spaces carry nothing; runs of blank lines add nothing.
            if line.bytes().all(|b| b == b' ' || b == b'\t') {
                if !blank {
                    out.push('\n');
                }
                blank = true;
                after_break = false;
                quote_depth = 0;
                continue;
            }
            // One to three leading spaces mean nothing to Markdown, so a
            // paragraph written ` 1. The present` would still start a list.
            let indent = line.len() - line.trim_start_matches(' ').len();
            let loose_start = blank && (1..=3).contains(&indent);
            blank = false;
            let (prefix, text) = split_quote_prefix(line, if after_break { quote_depth } else { usize::MAX });
            out.push_str(prefix);
            if after_break || (loose_start && prefix.is_empty()) {
                let trimmed = text.trim_start();
                out.push_str(&text[..text.len() - trimmed.len()]);
                out.push_str(&escape_block_start(trimmed));
            } else {
                out.push_str(text);
            }
            out.push('\n');
            quote_depth = prefix.bytes().filter(|b| *b == b'>').count();
            after_break = line.ends_with("  ") || line.ends_with('\\');
        }
        if !fence_anchors.is_empty() {
            fence_anchors.push_str("\n\n");
            out.insert_str(fence_start, &fence_anchors);
        }
        while out.ends_with('\n') {
            out.pop();
        }
        unescape_ampersands(&out)
    }
}

fn supports_background_image(tag: &str, self_closing: bool) -> bool {
    !self_closing
        && matches!(tag, "div" | "span" | "p" | "figure" | "section" | "td" | "th")
}

/// Split off up to `max` leading block-quote markers (`> > text`).
fn split_quote_prefix(line: &str, max: usize) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut end = 0;
    let mut i = 0;
    let mut count = 0;
    while count < max {
        let mut j = i;
        while j < bytes.len() && bytes[j] == b' ' && j - i < 3 {
            j += 1;
        }
        if bytes.get(j) != Some(&b'>') {
            break;
        }
        j += 1;
        if bytes.get(j) == Some(&b' ') {
            j += 1;
        }
        count += 1;
        i = j;
        end = j;
    }
    line.split_at(end)
}

/// `\&` is only needed in front of something that reads as an entity.
/// Leaves fenced code blocks and inline backtick code spans untouched.
fn unescape_ampersands(md: &str) -> String {
    if !md.contains("\\&") {
        return md.to_string();
    }
    let mut out = String::with_capacity(md.len());
    let mut in_fence = false;
    let mut open_fence = ('`', 0usize);
    for (idx, line) in md.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let marker = line.trim_start();
        let run = marker
            .chars()
            .next()
            .filter(|c| matches!(c, '`' | '~'))
            .map(|c| (c, marker.chars().take_while(|&x| x == c).count()))
            .filter(|&(_, length)| length >= 3);
        let fence = match (run, in_fence) {
            (Some((c, length)), false) if c != '`' || !marker[length..].contains('`') => {
                open_fence = (c, length);
                true
            }
            (Some((c, length)), true) => {
                c == open_fence.0
                    && length >= open_fence.1
                    && marker[length..].trim().is_empty()
            }
            _ => false,
        };
        if fence {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence || !line.contains("\\&") {
            out.push_str(line);
            continue;
        }
        let bytes = line.as_bytes();
        let mut i = 0;
        let mut code_ticks = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'`' {
                let start = i;
                while i < bytes.len() && bytes[i] == b'`' {
                    i += 1;
                }
                let run_len = i - start;
                if code_ticks == 0 {
                    code_ticks = run_len;
                } else if run_len == code_ticks {
                    code_ticks = 0;
                }
                out.push_str(&line[start..i]);
                continue;
            }
            if code_ticks == 0 && bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'&') {
                let after = &line[i + 2..];
                let name = after
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'#')
                    .count();
                let escaped_backslash =
                    line[..i].bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1;
                let entity = name > 0 && after.as_bytes().get(name) == Some(&b';');
                out.push_str(if entity || escaped_backslash { "\\&" } else { "&" });
                i += 2;
                continue;
            }
            let ch = line[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Escape a leading `#`, `>`, bullet or `1.` so the line stays paragraph text.
fn escape_block_start(text: &str) -> std::borrow::Cow<'_, str> {
    let bytes = text.as_bytes();
    let Some(&first) = bytes.first() else {
        return text.into();
    };
    let space_or_end = |i: usize| bytes.get(i).is_none_or(|b| *b == b' ' || *b == b'\t');
    match first {
        b'#' => {
            let hashes = bytes.iter().take_while(|b| **b == b'#').count();
            if hashes <= 6 && space_or_end(hashes) {
                return format!("\\{text}").into();
            }
        }
        b'>' => return format!("\\{text}").into(),
        // A line of only `=` or `-` would turn the line above into a heading.
        b'=' | b'-' if text.trim_end().bytes().all(|b| b == first) => {
            return format!("\\{text}").into();
        }
        b'-' | b'+' | b'*' if space_or_end(1) && bytes.len() > 1 => {
            return format!("\\{text}").into();
        }
        b'0'..=b'9' => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits <= 9
                && matches!(bytes.get(digits), Some(b'.') | Some(b')'))
                && space_or_end(digits + 1)
            {
                return format!("{}\\{}", &text[..digits], &text[digits..]).into();
            }
        }
        _ => {}
    }
    text.into()
}

fn has_ancestor(node: &Node<'_>, tags: &[&str]) -> bool {
    let mut current = node.parent();
    while let Some(n) = current {
        if n.tag_name().is_some_and(|t| tags.contains(&t)) {
            return true;
        }
        current = n.parent();
    }
    false
}

fn inline(context: Context) -> Context {
    Context {
        kind: ContextKind::Inline,
        ..context
    }
}

/// Wrap `content` in an emphasis marker, keeping surrounding whitespace outside.
fn emphasize(content: &str, marker: &str) -> String {
    let inner = content.trim();
    if inner.is_empty() || inner.contains("\n\n") {
        return content.to_string();
    }
    let lead = &content[..content.len() - content.trim_start().len()];
    let trail = &content[content.trim_end().len()..];
    format!("{lead}{marker}{inner}{marker}{trail}")
}

fn edge_char(node: Option<Node<'_>>, last: bool) -> Option<char> {
    let node = node?;
    let text = node.text()?;
    if last {
        text.chars().next_back()
    } else {
        text.chars().next()
    }
}

fn is_punctuation(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace()
}

/// CommonMark will not open emphasis in `am*[Rising.*` (a letter before the
/// marker, punctuation after) nor close the mirror image. Only HTML works there.
fn markers_would_fail(node: &Node<'_>, inner: &str) -> bool {
    let opens_badly = inner.chars().next().is_some_and(is_punctuation)
        && edge_char(node.prev_sibling(), true).is_some_and(char::is_alphanumeric);
    let closes_badly = inner.chars().next_back().is_some_and(is_punctuation)
        && edge_char(node.next_sibling(), false).is_some_and(char::is_alphanumeric);
    opens_badly || closes_badly
}

fn html_emphasis(inner: &str, marker: usize) -> String {
    match marker {
        1 => format!("<em>{inner}</em>"),
        2 => format!("<strong>{inner}</strong>"),
        _ => format!("<em><strong>{inner}</strong></em>"),
    }
}

/// Wrap every run of non-blank lines in `marker`, leaving blank lines and
/// trailing hard-break spaces outside the markers.
fn emphasize_paragraphs(inner: &str, marker: &str) -> String {
    let mut out = String::with_capacity(inner.len() + 16);
    let mut open = false;
    let lines: Vec<&str> = inner.split('\n').collect();
    for (i, line) in lines.iter().enumerate() {
        let text = line.trim();
        let next_blank = lines.get(i + 1).is_none_or(|l| l.trim().is_empty());
        if text.is_empty() {
            out.push_str(line);
        } else {
            out.push_str(&line[..line.len() - line.trim_start().len()]);
            if !open {
                out.push_str(marker);
                open = true;
            }
            out.push_str(text);
            if next_blank {
                out.push_str(marker);
                open = false;
            }
            out.push_str(&line[line.trim_end().len()..]);
        }
        if i + 1 < lines.len() {
            out.push('\n');
        }
    }
    out
}

/// `<i>`, `<b>` and friends: Markdown markers, or HTML where markers cannot work.
fn emphasis_handler(handlers: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    let result = handlers.fallback(element)?;
    let content = result.content.as_str();
    let trimmed = content.trim();
    let expected = match element.tag {
        "b" | "strong" => 2,
        _ => 1,
    };
    let leading = trimmed.bytes().take_while(|b| *b == b'*').count();
    let trailing = trimmed.bytes().rev().take_while(|b| *b == b'*').count();
    let marker = leading.min(trailing).min(expected);
    if marker == 0 || trimmed.len() <= 2 * marker || content.len() != trimmed.len() {
        return Some(result);
    }
    let inner = &trimmed[marker..trimmed.len() - marker];
    // Inside a code block the markers would print as asterisks.
    if has_ancestor(element.node, &["pre"]) {
        return Some(inner.to_string().into());
    }
    // Emphasis cannot span a blank line: mark each paragraph of it.
    if inner.lines().any(|l| l.trim().is_empty()) {
        return Some(emphasize_paragraphs(inner, &trimmed[..marker]).into());
    }
    if !markers_would_fail(element.node, inner) {
        return Some(result);
    }
    Some(html_emphasis(inner, marker).into())
}

fn hint_for(styles: &Styles, element: &Element) -> Option<Hint> {
    let class = element.node.attr("class");
    let style = element.node.attr("style");
    if class.is_none() && style.is_none() {
        return None;
    }
    let hint = styles.lookup(element.tag, class.as_deref(), style.as_deref());
    (hint != Hint::default()).then_some(hint)
}

fn span_handler(
    styles: &Styles,
    handlers: &dyn Handlers,
    element: &Element,
) -> Option<HandlerResult> {
    let Some(hint) = hint_for(styles, element) else {
        return handlers.fallback(element);
    };
    if has_ancestor(element.node, &["pre"]) {
        return handlers.fallback(element);
    }
    // Hidden text is kept: books hide the first letter of a chapter behind a
    // decorative image, and dropping it would leave "he new house".
    let italic = hint.italic && !has_ancestor(element.node, &["i", "em", "cite"]);
    let bold = hint.bold
        && !has_ancestor(
            element.node,
            &["b", "strong", "th", "h1", "h2", "h3", "h4", "h5", "h6"],
        );
    let marker = match (italic, bold) {
        (true, true) => "***",
        (true, false) => "*",
        (false, true) => "**",
        (false, false) if !hint.block => return handlers.fallback(element),
        (false, false) => "",
    };
    let content = handlers.walk_children_content(element.node, inline(element.context));
    let inner = content.trim();
    let mut content = if !marker.is_empty() && !inner.is_empty() && markers_would_fail(element.node, inner) {
        html_emphasis(inner, marker.len())
    } else {
        emphasize(&content, marker)
    };
    // A verse line: end it with a hard line break unless it already has one.
    if hint.block && !content.trim().is_empty() && !content.trim_end_matches(' ').ends_with('\n') {
        content = format!("{}  \n", content.trim_end());
    }
    Some(content.into())
}

/// A rule the stylesheet hides is not drawn. (Hidden text is another matter;
/// see `span_handler`.)
fn hidden_rule_handler(
    styles: &Styles,
    handlers: &dyn Handlers,
    element: &Element,
) -> Option<HandlerResult> {
    match hint_for(styles, element) {
        Some(h) if h.hidden => Some("".into()),
        _ => handlers.fallback(element),
    }
}

/// Superscripts and subscripts have no Markdown form; dropping the tag turns
/// `x<sup>2</sup>` into `x2`, so they are kept as inline HTML.
fn sup_sub_handler(handlers: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    let content = handlers.walk_children_content(element.node, inline(element.context));
    let inner = content.trim();
    if inner.is_empty() || inner.contains('\n') || has_ancestor(element.node, &["pre"]) {
        return Some(content.into());
    }
    Some(format!("<{0}>{1}</{0}>", element.tag, inner).into())
}

fn starts_block(line: &str) -> bool {
    line.starts_with('|')
        || line.starts_with("```")
        || line.starts_with("~~~")
        || !matches!(escape_block_start(line), std::borrow::Cow::Borrowed(_))
}

/// One table cell as a single line, or `None` when it holds something a
/// table cell cannot (a list, heading, quote or code block).
fn cell_text(raw: &str) -> Option<(String, bool)> {
    let mut out = String::new();
    let mut blank = false;
    let mut prev_hard = false;
    for line in raw.trim_matches([' ', '\n', '\t']).split('\n') {
        let hard = line.ends_with("  ") || line.ends_with('\\');
        let text = line
            .trim_matches([' ', '\t'])
            .trim_end_matches('\\')
            .trim_end_matches(' ');
        // A rule inside a cell only separates what is above and below it.
        if text.is_empty() || text == "* * *" {
            blank = !out.is_empty();
            continue;
        }
        if starts_block(text) {
            return None;
        }
        if !out.is_empty() {
            out.push_str(if blank {
                "<br><br>"
            } else if prev_hard {
                "<br>"
            } else {
                " "
            });
        }
        let mut escaped = false;
        for c in text.chars() {
            if c == '|' && !escaped {
                out.push('\\');
            }
            escaped = c == '\\' && !escaped;
            out.push(c);
        }
        blank = false;
        prev_hard = hard;
    }
    // A long cell, or one with many line breaks, suggests a page laid out
    // with a table (verse beside a picture) rather than a table of data.
    let big = out.len() > 1000 || out.matches("<br>").count() > 3;
    Some((out, big))
}

struct Row {
    cells: Vec<String>,
    header: bool,
    /// Cells too large for a data table; see `cell_text`.
    big: usize,
}

fn collect_rows(
    handlers: &dyn Handlers,
    node: &Node<'_>,
    context: Context,
    rows: &mut Vec<Row>,
) -> bool {
    for child in &node.children() {
        match child.tag_name() {
            Some("thead" | "tbody" | "tfoot") => {
                if !collect_rows(handlers, &child, context, rows) {
                    return false;
                }
            }
            Some("tr") => {
                let mut row = Row {
                    cells: Vec::new(),
                    header: true,
                    big: 0,
                };
                for cell in &child.children() {
                    let Some(tag @ ("td" | "th")) = cell.tag_name() else {
                        continue;
                    };
                    row.header &= tag == "th";
                    let raw = handlers.walk_children_content(
                        &cell,
                        Context {
                            kind: ContextKind::Block,
                            ..context
                        },
                    );
                    match cell_text(&raw) {
                        Some((text, big)) => {
                            row.cells.push(text);
                            row.big += usize::from(big);
                        }
                        None => return false,
                    }
                }
                if !row.cells.is_empty() {
                    rows.push(row);
                }
            }
            _ => {}
        }
    }
    true
}

/// Whether a cell holds markup that produces a Markdown block of its own.
fn has_block(node: &Node<'_>) -> bool {
    node.children().into_iter().any(|child| {
        child.tag_name().is_some_and(|t| {
            matches!(
                t,
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "blockquote" | "pre" | "hr" | "dl" | "table"
            )
        }) || has_block(&child)
    })
}

fn unwrap_cells(handlers: &dyn Handlers, node: &Node<'_>, context: Context, out: &mut Vec<String>) {
    if let Some(id) = node.attr("id") {
        out.push(anchor(&escape_attr(&id)));
    }
    for child in &node.children() {
        match child.tag_name() {
            Some("thead" | "tbody" | "tfoot" | "tr" | "colgroup" | "col") => {
                unwrap_cells(handlers, &child, context, out);
            }

            Some("td" | "th" | "caption") => {
                let content = handlers.walk_children_content(&child, context);
                // Only plain whitespace is trimmed: a no-break space is
                // padding the book asked for.
                let content = content.trim_matches([' ', '\n', '\t']);
                if content.trim().is_empty() {
                    continue;
                }
                // A one-line cell such as `12.` or `4. Title` is text, not
                // the start of a list (a real list item is written `4.  x`).
                if !content.contains('\n') && !has_block(&child) {
                    out.push(escape_block_start(content).into_owned());
                } else {
                    out.push(content.to_string());
                }
            }
            _ => {}
        }
    }
}

/// A table used for layout, or one whose cells hold headings, lists or other
/// blocks: its cells in reading order, each as ordinary block content.
fn unwrapped_table(handlers: &dyn Handlers, element: &Element) -> HandlerResult {
    let mut cells = Vec::new();
    let context = Context {
        kind: ContextKind::Block,
        ..element.context
    };
    unwrap_cells(handlers, element.node, context, &mut cells);
    format!("\n\n{}\n\n", cells.join("\n\n")).into()
}

fn has_heading(node: &Node<'_>) -> bool {
    node.children().into_iter().any(|child| {
        child
            .tag_name()
            .is_some_and(|t| matches!(t, "h1" | "h2" | "h3" | "h4" | "h5" | "h6"))
            || has_heading(&child)
    })
}

fn has_cell_image(node: &Node<'_>) -> bool {
    node.children()
        .into_iter()
        .any(|child| match child.tag_name() {
            Some("img" | "svg" | "picture") => true,
            Some("table") | None => false,
            _ => has_cell_image(&child),
        })
}

#[derive(Default)]
struct TableStructure {
    headers: bool,
    blocks: bool,
    illustrated: bool,
    html: bool,
}

/// Inspect the table's own rows and cells. A nested table can have a different
/// purpose from its parent.
fn inspect_table(node: &Node<'_>, structure: &mut TableStructure) {
    if node.attr("id").is_some()
        || ["role", "aria-label", "aria-labelledby", "aria-describedby", "summary"]
            .iter()
            .any(|name| node.attr(name).is_some())
    {
        structure.html = true;
    }
    for child in &node.children() {
        match child.tag_name() {
            Some("thead" | "tbody") => inspect_table(&child, structure),
            Some("caption" | "tfoot" | "colgroup") => structure.html = true,
            Some("tr") => {
                structure.html |= child.attr("id").is_some();
                let mut th = false;
                let mut td = false;
                for cell in &child.children() {
                    let Some(tag @ ("td" | "th")) = cell.tag_name() else {
                        continue;
                    };
                    th |= tag == "th";
                    td |= tag == "td";
                    structure.html |= ["colspan", "rowspan", "scope", "headers"]
                        .iter()
                        .any(|name| cell.attr(name).is_some());
                    structure.illustrated |= has_cell_image(&cell);
                    structure.blocks |= has_block(&cell)
                        || cell.children().into_iter().any(|n| n.tag_name() == Some("p"));
                }
                structure.html |= th && (td || structure.headers);
                structure.headers |= th;
            }
            _ => {}
        }
    }
}

/// CommonMark parses the text between inline HTML tags. Character references
/// keep Markdown punctuation and line breaks literal inside the annotation.
fn annotation_handler(_: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)<!--.*?-->|</?[A-Za-z][A-Za-z0-9:_-]*(?:[^<>"']|"[^"]*"|'[^']*')*>|[\\`*_\[\]~|\r\n]"#).unwrap()
    });
    let html = element.node.html();
    let escaped = TOKENS.replace_all(&html, |captures: &regex::Captures| {
        let token = &captures[0];
        if token.len() == 1 {
            format!("&#{};", token.as_bytes()[0])
        } else {
            token.replace('|', "&#124;").replace('\r', "&#13;").replace('\n', "&#10;")
        }
    });
    Some(escaped.into_owned().into())
}

fn pagebreak_attribute(name: &str, value: &str) -> bool {
    let token = match name {
        "epub:type" => "pagebreak",
        "role" => "doc-pagebreak",
        _ => return false,
    };
    value.split_ascii_whitespace().any(|word| word == token)
}

fn is_pagebreak(node: &Node<'_>) -> bool {
    ["epub:type", "role"].into_iter().any(|name| {
        node.attr(name).is_some_and(|value| pagebreak_attribute(name, &value))
    })
}

fn has_text_direction(node: &Node<'_>) -> bool {
    node.attr("dir")
        .as_deref()
        .and_then(text_direction)
        .is_some()
}

fn has_font_annotation(node: &Node<'_>) -> bool {
    node.attr("class").is_some_and(|classes| {
        classes.split_ascii_whitespace().any(|class| {
            class.strip_prefix(fonts::FAMILY_CLASS)
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
        })
    })
}

fn styled_code(handlers: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    let node = element.node;
    if node.html().contains(fonts::FAMILY_CLASS) {
        if node.tag_name() == Some("pre") {
            Some(html_block(node))
        } else {
            annotation_handler(handlers, element)
        }
    } else {
        handlers.fallback(element)
    }
}

fn has_writing_layout(node: &Node<'_>) -> bool {
    node.attr("style").is_some_and(|style| {
        writing::might_contain(&style) && writing::inline(&style) != writing::Layout::default()
    })
}

/// Emphasis that a class or inline style gives to a whole paragraph.
fn paragraph_handler(styles: &Styles, handlers: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    let result = block_layout_handler(handlers, element)?;
    let Some(hint) = hint_for(styles, element).filter(|hint| hint.italic || hint.bold) else {
        return Some(result);
    };
    let inner = result.content.trim();
    if inner.is_empty()
        || inner.contains("\n\n")
        || inner.contains("BCNOTE")
        || !matches!(escape_block_start(inner), std::borrow::Cow::Borrowed(_))
        || inner.starts_with('<') && !inner.starts_with("<span") && !inner.starts_with("<a ")
        || has_block(element.node)
        || has_cell_image(element.node)
        || has_ancestor(element.node, &["pre", "table", "i", "em", "cite", "b", "strong"])
    {
        return Some(result);
    }
    let marker = match (hint.italic, hint.bold) {
        (true, true) => "***",
        (true, false) => "*",
        _ => "**",
    };
    let inner = if inner.contains('*') || markers_would_fail(element.node, inner) {
        html_emphasis(inner, marker.len())
    } else {
        format!("{marker}{inner}{marker}")
    };
    Some(format!("\n\n{inner}\n\n").into())
}

fn block_layout_handler(handlers: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    if element.node.attr(verse::MARKER).is_some() || has_text_direction(element.node) || has_writing_layout(element.node) || is_pagebreak(element.node) {
        return Some(html_block(element.node));
    }
    semantics::note_handler(handlers, element).or_else(|| handlers.fallback(element))
}

fn html_block(node: &Node<'_>) -> HandlerResult {
    // Keep the entire block on one Markdown line. A blank line inside HTML
    // would restart Markdown parsing. References retain literal breaks in pre.
    let html = node.html()
        .replace(verse::MARKER_ATTR, "")
        .replace('\r', "&#13;")
        .replace('\n', "&#10;");
    format!("\n\n{html}\n\n").into()
}

/// Pipe tables require a single header row and a rectangular grid.
fn table_handler(handlers: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    let node = element.node;
    if node.attr("role").is_some_and(|role| matches!(&*role, "presentation" | "none")) {
        return Some(unwrapped_table(handlers, element));
    }
    let mut structure = TableStructure::default();
    inspect_table(node, &mut structure);
    // Keep icons attached to their values and preserve explicit empty cells.
    if structure.html || structure.illustrated || (structure.headers && structure.blocks) {
        return Some(html_block(node));
    }
    let mut rows = Vec::new();
    if has_heading(node) || !collect_rows(handlers, node, element.context, &mut rows) {
        return Some(if structure.headers {
            html_block(node)
        } else {
            unwrapped_table(handlers, element)
        });
    }
    let columns = rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
    let cells: usize = rows.iter().map(|r| r.cells.len()).sum();
    let big: usize = rows.iter().map(|r| r.big).sum();
    // Large cells in an unlabelled short table suggest page layout.
    let layout = big > 0 && (rows.len() <= 4 || big * 10 > cells);
    if rows.len() < 2 || columns < 2 || layout {
        return Some(if structure.headers {
            html_block(node)
        } else {
            unwrapped_table(handlers, element)
        });
    }
    if !rows[0].header || rows.iter().any(|row| row.cells.len() != columns) {
        return Some(html_block(node));
    }
    let header = rows.remove(0).cells;
    let mut out = String::from("\n\n");
    let mut line = |cells: &[String]| {
        out.push('|');
        for i in 0..columns {
            out.push(' ');
            out.push_str(cells.get(i).map_or("", String::as_str));
            out.push_str(" |");
        }
        out.push('\n');
    };
    line(&header);
    line(&vec!["---".to_string(); columns]);
    for row in &rows {
        line(&row.cells);
    }
    out.push('\n');
    Some(out.into())
}

/// HTML parsers recognize MathML by its local names. Use the XML namespace
/// bindings to rewrite qualified MathML tags before HTML parsing.
pub fn unprefix_mathml(html: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    const MATHML: &str = "http://www.w3.org/1998/Math/MathML";
    if !html.contains(MATHML) || !html.contains("xmlns:") {
        return Cow::Borrowed(html);
    }
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(doc) = roxmltree::Document::parse_with_options(html, options) else {
        return Cow::Borrowed(html);
    };
    let mut prefixes = Vec::new();
    for node in doc.descendants().filter(|node| node.tag_name().namespace() == Some(MATHML)) {
        let range = node.range();
        let opening = range.start + 1;
        let name = html[opening..].split([' ', '\t', '\r', '\n', '>', '/']).next().unwrap();
        let Some((prefix, _)) = name.split_once(':') else {
            continue;
        };
        let length = prefix.len() + 1;
        prefixes.push(opening..opening + length);
        let contents = &html[range.clone()];
        if !contents.ends_with("/>") {
            if let Some(close) = contents.rfind("</") {
                let start = range.start + close + 2;
                prefixes.push(start..start + length);
            }
        }
    }
    if prefixes.is_empty() {
        return Cow::Borrowed(html);
    }
    prefixes.sort_unstable_by_key(|range| std::cmp::Reverse(range.start));
    let mut normalized = html.to_owned();
    for range in prefixes {
        normalized.replace_range(range, "");
    }
    Cow::Owned(normalized)
}

/// The HTML to Markdown converter used for every chapter of a book.
/// Remove markup whose text is not book text before the body reaches the HTML parser.
///
/// Scripts and style sheets would be exported as paragraphs, and a self-closing
/// `<script/>` or `<style/>` (legal XHTML) makes an HTML parser swallow the text
/// after it. Inline markup inside `<pre>` (syntax highlighting, permalinks) would
/// leak link syntax into the code block, so a bare `<pre>` keeps only its text;
/// IDs inside it move in front so links to them still resolve.
pub fn strip_non_content(body: &str) -> std::borrow::Cow<'_, str> {
    use std::sync::LazyLock;
    static EMPTY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<(?:script|style|title|textarea|iframe|noscript)\b[^>]*/>").unwrap()
    });
    static SCRIPT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*>.*?</script\s*>").unwrap());
    static STYLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<style\b[^>]*>.*?</style\s*>").unwrap());
    static PRE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<pre\b([^>]*)>(.*?)</pre\s*>").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"</?[A-Za-z][A-Za-z0-9:_-]*(?:[^<>"']|"[^"]*"|'[^']*')*>"#).unwrap()
    });
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\sid\s*=\s*("[^"]*"|'[^']*')"#).unwrap());
    static LANGUAGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?:data-language\s*=\s*["']|\blang(?:uage)?-)([A-Za-z0-9_+#.-]+)"#).unwrap()
    });

    let mut text = std::borrow::Cow::Borrowed(body);
    for pattern in [&*EMPTY, &*SCRIPT, &*STYLE] {
        if let std::borrow::Cow::Owned(cleaned) = pattern.replace_all(&text, "") {
            text = std::borrow::Cow::Owned(cleaned);
        }
    }
    let keep_font_spans = |inner: &str| {
        let mut spans = Vec::new();
        TAG.replace_all(inner, |tag: &regex::Captures| {
            let tag = &tag[0];
            if tag == "</span>" {
                return if spans.pop() == Some(true) { tag.to_owned() } else { String::new() };
            }
            if tag.starts_with("<span ") || tag == "<span>" {
                let keep = tag.starts_with("<span class=\"pagemink-font-")
                    && tag.strip_prefix("<span class=\"pagemink-font-")
                        .and_then(|tail| tail.strip_suffix("\">"))
                        .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()));
                if !tag.ends_with("/>") {
                    spans.push(keep);
                }
                if keep {
                    return tag.to_owned();
                }
            }
            String::new()
        }).into_owned()
    };
    let rewritten = PRE.replace_all(&text, |pre: &regex::Captures| {
        let inner = &pre[2];
        let starts_with_code = inner
            .trim_start()
            .get(..5)
            .is_some_and(|start| start.eq_ignore_ascii_case("<code"));
        if starts_with_code || !inner.contains('<') {
            return pre[0].to_string();
        }
        let anchors: String = TAG
            .find_iter(inner)
            .filter_map(|tag| ID.captures(tag.as_str()))
            .map(|id| format!("<span id={}></span>", &id[1]))
            .collect();
        let class = LANGUAGE
            .captures(&pre[1])
            .map(|language| format!(" class=\"language-{}\"", &language[1]))
            .unwrap_or_default();
        let code = if inner.contains(fonts::FAMILY_CLASS) {
            std::borrow::Cow::Owned(keep_font_spans(inner))
        } else {
            TAG.replace_all(inner, "")
        };
        format!("{anchors}<pre{}><code{class}>{code}</code></pre>", &pre[1])
    });
    match rewritten {
        std::borrow::Cow::Owned(rewritten) => std::borrow::Cow::Owned(rewritten),
        std::borrow::Cow::Borrowed(_) => text,
    }
}

pub fn converter(styles: Arc<Styles>) -> HtmlToMarkdown {
    let for_span = styles.clone();
    let for_paragraphs = styles.clone();
    let for_blocks = styles;
    HtmlToMarkdown::builder()
        .options(Options {
            bare_pre_as_code_block: true,
            ..Default::default()
        })
        .add_handler(vec!["dl"], |_: &dyn Handlers, element: &Element| {
            Some(html_block(element.node))
        })
        .add_handler(vec!["section", "blockquote", "aside", "li", "ol", "ul"], block_layout_handler)
        .add_handler(vec!["div", "p"], move |handlers: &dyn Handlers, element: &Element| {
            paragraph_handler(&for_paragraphs, handlers, element)
        })
        .add_handler(vec!["i", "em", "b", "strong"], emphasis_handler)
        .add_handler(vec!["pre", "code", "kbd", "samp", "tt"], styled_code)
        .add_handler(
            vec!["span"],
            move |handlers: &dyn Handlers, element: &Element| {
                if let Some(marked) = semantics::language_handler(handlers, element) {
                    Some(marked)
                } else if has_text_direction(element.node) || has_writing_layout(element.node) || has_font_annotation(element.node) || is_pagebreak(element.node) {
                    annotation_handler(handlers, element)
                } else {
                    span_handler(&for_span, handlers, element)
                }
            },
        )
        .add_handler(
            vec!["hr"],
            move |handlers: &dyn Handlers, element: &Element| {
                hidden_rule_handler(&for_blocks, handlers, element)
            },
        )
        .add_handler(vec!["a"], |handlers: &dyn Handlers, element: &Element| {
            if is_pagebreak(element.node) {
                annotation_handler(handlers, element)
            } else {
                semantics::reference_handler(handlers, element).or_else(|| handlers.fallback(element))
            }
        })
        .add_handler(vec!["sup", "sub"], sup_sub_handler)
        .add_handler(vec!["math", "ruby", "bdi", "bdo"], annotation_handler)
        .add_handler(vec!["table"], table_handler)
        .build()
}

/// A double-quoted YAML scalar.
pub fn yaml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' | '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Convert chapters the way `Book::to_markdown` does. Images named in
    /// `images` are exported under `img/`.
    fn convert_book(chapters: &[(&str, &str)], css: &str, images: &[&str]) -> Vec<String> {
        let prep = Prep::new();
        let mut styles = Styles::default();
        styles.add_css(css);
        let links = prep.links(chapters.iter().copied());
        let conv = converter(Arc::new(styles));
        chapters
            .iter()
            .map(|(path, body)| {
                let mut image = |p: &str| {
                    images
                        .contains(&p)
                        .then(|| format!("img/{}", p.rsplit('/').next().unwrap()))
                };
                let html = prep.rewrite(body, path, &links, &Backgrounds::default(), &mut image);
                let md = conv.convert(html.as_str()).unwrap();
                prep.finish(md.trim(), &links)
            })
            .collect()
    }

    fn convert(body: &str) -> String {
        convert_book(&[("c1.xhtml", body)], "", &[]).remove(0)
    }

    #[test]
    fn tag_boundaries_match_the_original_pattern() {
        let body = r#"π < 2 > <h2 id="é">a</h2><x:y_z-1/><bad <A href='x>y'>
            <!doctype html><!-- <i> --><1><pλ> <<b><img src="a<b"> </unfinished"#;
        let pattern = Regex::new(r"<(/?)([A-Za-z][A-Za-z0-9:_-]*)([^<>]*)>").unwrap();
        let expected = pattern.captures_iter(body).map(|captures| {
            let whole = captures.get(0).unwrap();
            let [slash, name, attrs] = captures.extract().1;
            (whole.start(), whole.as_str(), slash == "/", name, attrs)
        });
        assert!(Prep::tags(body).eq(expected));
    }

    #[test]
    fn decimals_keep_every_digit() {
        let md = convert("<ul><li>31.2 per cent are Buddhists,</li></ul><p>59.78 ° at noon</p>");
        assert!(md.contains("31.2 per cent"), "{md}");
        assert!(md.contains("59.78 °"), "{md}");
    }

    #[test]
    fn exclamation_mark_before_a_link_stays_a_link() {
        let chapters = [
            ("c1.xhtml", "<p>denied a grave!<a href=\"c2.xhtml#n42\">42</a></p>"),
            ("c2.xhtml", "<p id=\"n42\">The note.</p>"),
        ];
        let md = convert_book(&chapters, "", &[]);
        assert!(md[0].contains("grave\\![42](#n42)"), "{}", md[0]);
        assert!(!md[0].contains("img/"), "{}", md[0]);
    }

    #[test]
    fn angle_bracket_text_is_escaped() {
        let md = convert("<p>&lt;A rapid and intense whisper-chorus.&gt;</p>");
        assert!(md.contains("\\<A rapid"), "{md}");
    }

    #[test]
    fn double_encoded_ampersand_is_decoded_once() {
        let md = convert("<p>R&amp;amp;D</p>");
        assert!(md.contains("R\\&amp;D") || md.contains("R&amp;amp;D"), "{md}");
    }

    #[test]
    fn italics_inside_a_word_use_asterisks() {
        let md = convert("<p>Tripi<i>t</i>aka and <i>Oktav</i>band</p>");
        assert_eq!(md, "Tripi*t*aka and *Oktav*band");
    }

    #[test]
    fn space_between_inline_elements_is_kept() {
        let md = convert("<p>book of <i>Paradise Lost</i> without</p><p><i>Enter</i> <b>Edward</b></p>");
        assert!(md.contains("book of *Paradise Lost* without"), "{md}");
        assert!(md.contains("*Enter* **Edward**"), "{md}");
    }

    #[test]
    fn internal_links_point_at_anchors() {
        let chapters = [
            (
                "text/c1.xhtml",
                "<p><a href=\"c2.xhtml#Footnote_1\">[1]</a> <a href=\"c2.xhtml\">next</a> \
                 <a href=\"#top\">top</a> <a href=\"https://example.org/a#b\">out</a></p>\
                 <h2 id=\"top\">Start</h2>",
            ),
            (
                "text/c2.xhtml",
                "<h2>Notes</h2><p><a id=\"Footnote_1\"/>The note.</p><p id=\"unused\">x</p>",
            ),
        ];
        let prep = Prep::new();
        let links = prep.links(chapters.iter().copied());
        assert_eq!(
            links.chapter_anchor("text/c2.xhtml").as_deref(),
            Some("<a id=\"chapter-2\"></a>")
        );
        assert_eq!(links.chapter_anchor("text/c1.xhtml"), None);
        let md = convert_book(&chapters, "", &[]);
        assert!(md[0].contains("(#Footnote_1)"), "{}", md[0]);
        assert!(md[0].contains("[next](#chapter-2)"), "{}", md[0]);
        assert!(md[0].contains("[top](#top)"), "{}", md[0]);
        assert!(md[0].contains("(https://example.org/a#b)"), "{}", md[0]);
        assert!(md[0].contains("## <a id=\"top\"></a>Start"), "{}", md[0]);
        let both = convert_book(
            &[("c.xhtml", "<p><a id=\"r1\" href=\"#n1\">1</a></p><p><a id=\"n1\" href=\"#r1\">1</a> note</p>")],
            "",
            &[],
        );
        assert!(both[0].contains("<a id=\"r1\"></a>[1](#n1)"), "{}", both[0]);
        assert!(md[1].contains("<a id=\"Footnote_1\"></a>The note."), "{}", md[1]);
        assert!(!md[1].contains("unused"), "{}", md[1]);
    }

    #[test]
    fn a_link_to_a_missing_id_goes_to_the_chapter() {
        let chapters = [
            ("c1.xhtml", "<p><a href=\"c2.xhtml#gone\">see</a></p>"),
            ("c2.xhtml", "<p>Text</p>"),
        ];
        let md = convert_book(&chapters, "", &[]);
        assert!(md[0].contains("[see](#chapter-2)"), "{}", md[0]);
    }

    #[test]
    fn css_classes_and_inline_styles_become_emphasis() {
        let css = ".it { font-style: italic } span.b, .x { font-weight: bold; } \
                   .gone { display: none } /* .no { font-style: italic } */";
        let body = "<p>a <span class=\"it\">ship</span> and <span class=\"b\">bold</span> \
                    <span style=\"font-style:italic; font-weight: 700\">both</span> \
                    <span class=\"no\">plain</span> <span class=\"gone\">T</span>he end</p>\
                    <p><i>in <span class=\"it\">italics</span> already</i></p>\
                    <hr class=\"gone\"/><p>end</p>";
        let md = convert_book(&[("c1.xhtml", body)], css, &[]).remove(0);
        assert!(md.contains("a *ship* and **bold** ***both*** plain"), "{md}");
        assert!(md.contains("plain The end"), "{md}");
        assert!(md.contains("*in italics already*"), "{md}");
        assert!(!md.contains("* * *"), "{md}");
    }

    #[test]
    fn a_line_break_in_a_heading_keeps_one_heading() {
        let md = convert("<h2>CHAPTER I.<br/>The Period</h2><p>It was</p>");
        assert!(md.starts_with("## CHAPTER I. The Period\n"), "{md}");
    }

    #[test]
    fn images_keep_alt_and_title_and_point_at_the_export() {
        let body = "<p><img src=\"../images/t_055.jpg\" alt=\"His Doctor\" \
                    title=\"His Doctor (Crossing the Line)\"/></p>\
                    <svg><image xlink:href=\"../images/cover.jpg\"/></svg>\
                    <p><img src=\"https://example.org/x.png\" alt=\"remote\"/></p>";
        let md = convert_book(
            &[("text/c1.xhtml", body)],
            "",
            &["images/t_055.jpg", "images/cover.jpg"],
        )
        .remove(0);
        assert!(
            md.contains("![His Doctor](img/t_055.jpg \"His Doctor (Crossing the Line)\")"),
            "{md}"
        );
        assert!(md.contains("![](img/cover.jpg)"), "{md}");
        assert!(md.contains("![remote](https://example.org/x.png)"), "{md}");
    }

    #[test]
    fn tables_keep_their_rows() {
        let body = "<table><tbody><tr><td>Im</td><td>1870</td><td>486</td></tr>\
                    <tr><td>\"</td><td>1871</td><td>a|b</td></tr></tbody></table>\
                    <table><tr><th>Year</th><th>Ships</th></tr><tr><td>1872</td><td>1082</td></tr>\
                    <tr><td>1873</td><td>1173</td></tr></table>";
        let md = convert(body);
        assert!(md.contains("<tr><td>Im</td><td>1870</td><td>486</td></tr>"), "{md}");
        assert!(md.contains("<td>a|b</td>"), "{md}");
        assert!(md.contains("| Year | Ships |\n| --- | --- |\n| 1872 | 1082 |"), "{md}");
    }

    #[test]
    fn blocks_inside_a_layout_table_keep_their_type() {
        let md = convert(
            "<table><tbody><tr><td><h3>Preface to the <i>Gutenberg</i> Edition</h3>\
             <p>James Fields at age 14.</p><table><tr><td>a</td><td>b</td></tr>\
             <tr><td>c</td><td>d</td></tr></table></td></tr></tbody></table>",
        );
        assert!(md.starts_with("### Preface to the *Gutenberg* Edition\n\nJames Fields at age 14."), "{md}");
        assert!(md.contains("<tr><td>a</td><td>b</td></tr>"), "{md}");
    }

    #[test]
    fn unwrapped_cells_do_not_start_lists() {
        let md = convert(
            "<p>Contents</p><table><tr><td>&#160;4. LITTLE RED RIDING HOOD.</td></tr><tr><td>12.</td></tr>\
             <tr><td>4. Title</td></tr><tr><td><ol><li>real</li></ol></td></tr></table>",
        );
        assert_eq!(
            md,
            "Contents\n\n\u{a0}4. LITTLE RED RIDING HOOD.\n\n12\\.\n\n4\\. Title\n\n1.  real"
        );
    }

    #[test]
    fn a_heading_in_a_cell_stays_a_heading() {
        let md = convert(
            "<table><tr><td>a</td><td><h4>The Trunk</h4></td></tr><tr><td>b</td><td>c</td></tr></table>",
        );
        assert_eq!(md, "a\n\n#### The Trunk\n\nb\n\nc");
    }

    #[test]
    fn headerless_illustrated_rows_keep_their_cells() {
        let md = convert(
            r#"<table><tr><td><img src="cell.png" alt="price category"/></td><td></td><td>8 €</td></tr></table>"#,
        );
        assert!(md.starts_with("<table>"), "{md}");
        assert!(
            md.contains(r#"<img src="cell.png" alt="price category">"#),
            "{md}"
        );
        assert!(md.contains("<td></td><td>8 €</td>"), "{md}");
    }

    #[test]
    fn a_layout_table_is_left_as_paragraphs() {
        let md = convert("<table><tr><td><p>Only one cell of prose.</p></td></tr></table>");
        assert_eq!(md, "Only one cell of prose.");
    }

    #[test]
    fn text_that_looks_like_markdown_stays_text() {
        let md = convert(
            "<p>1859. A year</p><p>one<br/># Fett / bold<br/>- dash<br/>12. twelve<br/>&gt;From</p>\
             <p>---</p><p>Title</p><p>==</p>",
        );
        assert!(md.contains("1859\\. A year"), "{md}");
        assert!(md.contains("\n\\# Fett / bold"), "{md}");
        assert!(md.contains("\n\\- dash"), "{md}");
        assert!(md.contains("\n12\\. twelve"), "{md}");
        assert!(md.contains("\n\\>From"), "{md}");
        assert!(!md.contains("\n---"), "{md}");
        assert!(!md.contains("\n=="), "{md}");
        let md = convert("<p>\n 1. The present</p>");
        assert!(md.trim_start().starts_with("1\\. The present"), "{md}");
        let md = convert("<p>verse line<br/>==<br/>more</p>");
        assert!(md.contains("\n\\=="), "{md}");
    }

    #[test]
    fn verse_lines_set_by_css_stay_separate_lines() {
        let css = ".poem span.i0, .poem span.i2 { display: block; margin-left: 2em }";
        let body = "<div class=\"poem\"><div class=\"stanza\">\n<span class=\"i2\">Hunderttausend Schweine pferchen</span>\n<span class=\"i0\">Von der Desna bis zur Weichsel,</span>\n</div></div>";
        let md = convert_book(&[("c1.xhtml", body)], css, &[]).remove(0);
        let lines: Vec<&str> = md.lines().map(str::trim_start).collect();
        assert_eq!(
            lines,
            ["Hunderttausend Schweine pferchen  ", "Von der Desna bis zur Weichsel,"]
        );
    }

    #[test]
    fn definition_list_entries_keep_their_tags() {
        let md = convert("<dl><dt>1.</dt><dd>II. 11.</dd><dt>2.</dt><dd>Herod. I. 65.</dd></dl>");
        assert_eq!(md, "<dl><dt>1.</dt><dd>II. 11.</dd><dt>2.</dt><dd>Herod. I. 65.</dd></dl>");
    }

    #[test]
    fn an_xhtml_break_with_an_end_tag_is_one_break() {
        let md = convert("<p>one<br></br>two</p>");
        assert_eq!(md, "one  \ntwo");
    }

    #[test]
    fn block_quotes_keep_their_markers_after_a_line_break() {
        let md = convert("<blockquote><p>But some<br/>Were destined<br/>&gt; literal</p></blockquote>");
        assert_eq!(md, "> But some  \n> Were destined  \n> \\> literal");
    }

    #[test]
    fn spacer_lines_and_blank_runs_are_tidied() {
        let md = convert("<p>one</p><p>&#160;</p><p> </p><div><br/></div><p>two &amp;c. R&amp;amp;D</p>");
        assert_eq!(md, "one\n\n\u{a0}\n\ntwo &c. R\\&amp;D");
    }

    #[test]
    fn emphasis_that_markers_cannot_express_uses_html() {
        let md = convert("<p>I am<i>[Rising.</i> and <i>fine</i></p>");
        assert_eq!(md, "I am<em>\\[Rising.</em> and *fine*");
    }

    #[test]
    fn code_blocks_hold_no_markup() {
        let chapters = [(
            "c.xhtml",
            "<p><a href=\"#pag-35\">p. 35</a></p><pre>uma das <i>ellas</i>\n  criancices.<a id=\"pag-35\"/></pre>",
        )];
        let md = convert_book(&chapters, "", &[]).remove(0);
        assert!(md.contains("<a id=\"pag-35\"></a>\n\n```\numa das ellas\n  criancices.\n```"), "{md}");
    }

    #[test]
    fn adjacent_emphasis_stays_emphasis() {
        let md = convert("<p><b>D</b><b>E</b> SOLANIO<i>.</i></p>");
        assert_eq!(md, "**DE** SOLANIO<em>.</em>");
        let css = ".b { font-weight: bold }";
        let md = convert_book(&[("c.xhtml", "<p><span class=\"b\">ROSSBEHY,—</span>We arrived</p>")], css, &[]).remove(0);
        assert_eq!(md, "<strong>ROSSBEHY,—</strong>We arrived");
        let md = convert("<p><i>TO THE FRIENDS<br/>of the<br/><br/>Author</i></p>");
        assert_eq!(md, "*TO THE FRIENDS  \nof the*  \n\n*Author*");
    }

    #[test]
    fn superscripts_are_kept() {
        let md = convert("<p>x<sup>2</sup> and H<sub>2</sub>O</p>");
        assert_eq!(md, "x<sup>2</sup> and H<sub>2</sub>O");
    }

    #[test]
    fn empty_xhtml_elements_do_not_swallow_what_follows() {
        let md = convert("<p><i/>plain <a id=\"x\"/>text</p>");
        assert_eq!(md, "plain text");
    }

    #[test]
    fn yaml_strings_escape_quotes_and_backslashes() {
        assert_eq!(yaml_string("A \"B\" C\\D"), r#""A \"B\" C\\D""#);
    }
    #[test]
    fn scripts_and_style_sheets_are_not_book_text() {
        let body = "<p>one</p><style>.a { color: red }</style><script>var x = 1;</script><script src=\"a.js\"/><p>two</p><svg><style>.s{fill:#000}</style></svg><p>three</p>";
        let md = convert_book(&[("c.xhtml", strip_non_content(body).as_ref())], "", &[]);
        assert_eq!(md[0], "one\n\ntwo\n\nthree");
        // Nothing to remove: the text is borrowed, not copied.
        assert!(matches!(strip_non_content("<p>plain</p>"), std::borrow::Cow::Borrowed(_)));
    }

    #[test]
    fn highlighted_pre_blocks_become_clean_fences() {
        let body = "<p><a href=\"#c1\">listing</a></p>\
<pre class=\"snippet\" data-language=\"javascript\"><a class=\"c_ident\" id=\"c1\" href=\"#c1\"></a><span class=\"tok\">let</span> a = b &lt; c;</pre>\
<pre class=\"lang-rust\"><b>fn</b> main() {}</pre>\
<pre><code class=\"language-c\">int <i>x</i>;</code></pre><pre>no markup</pre>";
        let md = convert_book(&[("c.xhtml", strip_non_content(body).as_ref())], "", &[]);
        assert_eq!(
            md[0],
            "[listing](#c1)\n\n<a id=\"c1\"></a>\n\n```javascript\nlet a = b < c;\n```\n\n```rust\nfn main() {}\n```\n\n```c\nint x;\n```\n\n```\nno markup\n```"
        );
    }

    #[test]
    fn code_that_starts_with_fence_characters_does_not_end_the_block() {
        // Anchors after the block must not be pulled in front of it.
        let body = "<p><a href=\"#after\">down</a></p><pre>````\n```js\n~~~\n````</pre><p id=\"after\">after</p>";
        let md = convert_book(&[("c.xhtml", strip_non_content(body).as_ref())], "", &[]);
        let (fence_end, anchor) = (md[0].rfind("`````").unwrap(), md[0].find("<a id=\"after\"></a>").unwrap());
        assert!(fence_end < anchor, "{}", md[0]);
        assert!(md[0].ends_with("<a id=\"after\"></a>after"), "{}", md[0]);
    }

    #[test]
    fn asymmetric_nested_emphasis_ending_in_multibyte_char_does_not_panic_or_truncate() {
        let body = "<p><i><b>hello</b> world—</i></p><pre><i><b>hello</b> world</i></pre>";
        let md = convert_book(&[("c.xhtml", body)], "", &[]);
        assert!(md[0].contains("world—"), "{}", md[0]);
        assert!(md[0].contains("world"), "{}", md[0]);
    }

    #[test]
    fn unescape_ampersands_preserves_code_spans_and_fences() {
        let input = "a \\& b\n\n`c \\& d`\n\n```\ne \\& f\n```";
        assert_eq!(
            unescape_ampersands(input),
            "a & b\n\n`c \\& d`\n\n```\ne \\& f\n```"
        );
    }

}
