//! Import a local HTML publication or a portable HTMLZ bundle.

pub(crate) mod css;
mod source;
mod vector;

pub(crate) use vector::artwork as safe_svg_artwork;

use crate::md2epub::Options;
use crate::mobi::xhtml::{serialize_body_with, ALLOWED, DROP};
use crate::publication::{Part, Publication, PublicationMetadata, Resource, Style, TocEntry};
use crate::util::{raster_type, xml_escape};
use anyhow::{ensure, Context, Result};
use base64::prelude::{Engine, BASE64_STANDARD};
use html5ever::tendril::TendrilSink;
use html5ever::{namespace_url, ns, parse_document, Attribute, ParseOpts};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use source::{decode_html, extension, is_html, location, resolve, Source};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;

const PAGE_LIMIT: usize = 256;
const DOCUMENT_BYTES: u64 = 8 * 1024 * 1024;
const ASSET_BYTES: u64 = 16 * 1024 * 1024;
const STYLE_BYTES: u64 = 1024 * 1024;
const XHTML: &str = "http://www.w3.org/1999/xhtml";
const FRAGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'%')
    .add(b'#')
    .add(b'"')
    .add(b'<')
    .add(b'>')
    .add(b'\\');

fn tag(node: &Handle) -> &str {
    match &node.data {
        NodeData::Element { name, .. } if name.ns.as_ref() == XHTML => &name.local,
        _ => "",
    }
}

/// Whether this is a MathML equation. Anything in it that is not plain MathML,
/// such as HTML annotations, links and event handlers, is removed.
fn keep_equation(node: &Handle) -> bool {
    let mathml = |node: &Handle| match &node.data {
        NodeData::Element { name, .. } if name.ns == ns!(mathml) => Some(name.local.to_string()),
        _ => None,
    };
    if mathml(node).as_deref() != Some("math") {
        return false;
    }
    let mut stack = vec![node.clone()];
    while let Some(node) = stack.pop() {
        if let NodeData::Element { attrs, .. } = &node.data {
            attrs.borrow_mut().retain(|attr| {
                let name = attr.name.local.as_ref();
                attr.name.ns == ns!() && !name.starts_with("on")
                    && !matches!(name, "href" | "src" | "altimg" | "actiontype")
                    // RDFa, which EPUB does not allow on MathML.
                    && !matches!(name, "about" | "typeof" | "property" | "resource" | "content" | "datatype" | "vocab" | "prefix" | "rel" | "rev")
            });
        }
        node.children.borrow_mut().retain(|child| {
            matches!(child.data, NodeData::Text { .. })
                || mathml(child).is_some_and(|name| !matches!(name.as_str(), "annotation" | "annotation-xml"))
        });
        stack.extend(node.children.borrow().iter().cloned());
    }
    true
}

fn html_children(node: &Handle) -> impl DoubleEndedIterator<Item = Handle> {
    node.children.borrow().clone().into_iter()
}

fn find(node: &Handle, name: &str) -> Option<Handle> {
    html_children(node).find(|item| tag(item) == name)
}

fn walk(node: &Handle) -> impl Iterator<Item = Handle> {
    let mut stack: Vec<_> = html_children(node).rev().collect();
    std::iter::from_fn(move || {
        while let Some(node) = stack.pop() {
            match &node.data {
                NodeData::Element { .. } if tag(&node).is_empty() || DROP.contains(&tag(&node)) => {
                    continue
                }
                _ => stack.extend(html_children(&node).rev()),
            }
            return Some(node);
        }
        None
    })
}

fn text(node: &Handle) -> String {
    let mut content = String::new();
    for item in walk(node) {
        if let NodeData::Text { contents } = &item.data {
            content.push_str(&contents.borrow());
        }
    }
    content.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn attribute(node: &Handle, key: &str) -> Option<String> {
    let NodeData::Element { attrs, .. } = &node.data else {
        return None;
    };
    attrs
        .borrow()
        .iter()
        .find(|attr| attr.name.local.as_ref() == key)
        .map(|attr| attr.value.to_string())
}

fn set_value(attr: &mut Attribute, value: String) {
    attr.value = value.into();
}

fn set_attribute(node: &Handle, key: &'static str, value: &str) {
    if let NodeData::Element { attrs, .. } = &node.data {
        let mut attrs = attrs.borrow_mut();
        if let Some(attr) = attrs
            .iter_mut()
            .find(|attr| attr.name.local.as_ref() == key)
        {
            attr.value = value.into();
        } else {
            attrs.push(Attribute {
                name: html5ever::QualName::new(None, html5ever::Namespace::default(), key.into()),
                value: value.into(),
            });
        }
    }
}

fn meta(head: &Handle, keys: &[&str]) -> Vec<String> {
    html_children(head)
        .filter(|node| tag(node) == "meta")
        .filter_map(|node| {
            let name = attribute(&node, "name").or_else(|| attribute(&node, "property"))?;
            if !keys.iter().any(|key| name.eq_ignore_ascii_case(key)) {
                return None;
            }
            attribute(&node, "content")
                .map(|content| content.trim().to_owned())
                .filter(|s| !s.is_empty())
        })
        .collect()
}

fn page_name(index: usize) -> String {
    format!("part-{}.xhtml", index + 1)
}

fn with_fragment(index: usize, fragment: Option<&str>) -> String {
    let mut target = page_name(index);
    if let Some(fragment) = fragment {
        target.push('#');
        target.extend(utf8_percent_encode(fragment, FRAGMENT).flat_map(str::chars));
    }
    target
}

fn heading(node: &Handle) -> Option<u8> {
    let name = tag(node).as_bytes();
    match name {
        [b'h', value @ b'1'..=b'6'] => Some(value - b'0'),
        _ => None,
    }
}

struct Page {
    path: String,
    html: Handle,
    head: Handle,
    body: Handle,
    anchors: HashMap<String, String>,
    headings: Vec<(u8, String, String)>,
    artwork: HashMap<*const markup5ever_rcdom::Node, String>,
    _dom: RcDom,
}

impl Page {
    fn parse(path: String, input: &[u8]) -> Result<Self> {
        let mut options = ParseOpts::default();
        options.tree_builder.scripting_enabled = false;
        let dom = parse_document(RcDom::default(), options)
            .one(crate::mdexport::unprefix_mathml(&decode_html(input)).as_ref());
        let html =
            find(&dom.document, "html").context("HTML parser produced no document element")?;
        let head = find(&html, "head").context("HTML parser produced no head")?;
        let body = find(&html, "body").context("HTML parser produced no body")?;
        let mut svg = Vec::new();
        for node in std::iter::once(body.clone()).chain(walk(&body)) {
            node.children.borrow_mut().retain(|item| {
                if !matches!(item.data, NodeData::Element { .. }) || !tag(item).is_empty() {
                    return true;
                }
                if keep_equation(item) {
                    return true;
                }
                if vector::is_inline_svg(item) {
                    svg.push(item.clone());
                    return true;
                }
                false
            });
        }
        let mut anchors = HashMap::new();
        let mut used = HashSet::new();
        let mut headings = Vec::new();
        let nodes: Vec<_> = walk(&body)
            .filter(|node| ALLOWED.contains(&tag(node)))
            .collect();
        for node in &nodes {
            let id = attribute(node, "id").or_else(|| {
                (tag(node) == "a")
                    .then(|| attribute(node, "name"))
                    .flatten()
            });
            if let Some(id) = id.filter(|id| !id.is_empty()) {
                if !used.contains(&id)
                    && id.chars().all(|ch| !ch.is_whitespace() && !ch.is_control())
                {
                    used.insert(id.clone());
                    anchors.insert(id.clone(), id);
                }
            }
        }
        let artwork = svg
            .into_iter()
            .map(|node| {
                let svg = vector::inline_artwork(&node, &mut used, &mut anchors);
                (std::rc::Rc::as_ptr(&node), svg)
            })
            .collect();
        let mut seen = HashSet::new();
        let mut next_id = 0;
        for node in nodes {
            let id = attribute(&node, "id")
                .or_else(|| {
                    (tag(&node) == "a")
                        .then(|| attribute(&node, "name"))
                        .flatten()
                })
                .filter(|id| !id.is_empty());
            let first = id.as_ref().is_some_and(|id| seen.insert(id.clone()));
            let name = heading(&node)
                .map(|_| text(&node))
                .filter(|name| !name.is_empty());
            let anchor = if first || name.is_some() {
                id.as_ref()
                    .filter(|_| first)
                    .and_then(|id| anchors.get(id))
                    .cloned()
                    .or_else(|| {
                        let candidate = loop {
                            next_id += 1;
                            let candidate = format!("pagemink-heading-{next_id}");
                            if used.insert(candidate.clone()) {
                                break candidate;
                            }
                        };
                        if let Some(original) = id.filter(|_| first) {
                            anchors.insert(original, candidate.clone());
                        }
                        Some(candidate)
                    })
            } else {
                None
            };
            if let NodeData::Element { attrs, .. } = &node.data {
                attrs
                    .borrow_mut()
                    .retain(|attr| !matches!(attr.name.local.as_ref(), "id" | "name"));
            }
            if let Some(anchor) = anchor {
                set_attribute(&node, "id", &anchor);
                if let Some((level, title)) = heading(&node).zip(name) {
                    headings.push((level, title, anchor));
                }
            }
        }
        Ok(Self {
            path,
            html,
            head,
            body,
            anchors,
            headings,
            artwork,
            _dom: dom,
        })
    }

    fn title(&self) -> Option<String> {
        find(&self.head, "title")
            .map(|node| text(&node))
            .filter(|title| !title.is_empty())
            .or_else(|| self.headings.first().map(|(_, title, _)| title.clone()))
    }

    fn add_toc(&self, index: usize, book_title: &str, toc: &mut Vec<TocEntry>) {
        let fallback = || self.title().unwrap_or_else(|| book_title.to_owned());
        if self.headings.is_empty() {
            toc.push(TocEntry {
                label: fallback(),
                href: page_name(index),
                depth: 0,
            });
            return;
        }
        let mut levels = Vec::new();
        for (level, label, anchor) in &self.headings {
            while levels.last().is_some_and(|parent| parent >= level) {
                levels.pop();
            }
            toc.push(TocEntry {
                label: label.clone(),
                href: with_fragment(index, Some(anchor)),
                depth: levels.len(),
            });
            levels.push(*level);
        }
    }
}

fn explicit_toc(page: &Page, pages: &[Page], names: &HashMap<String, usize>) -> Vec<TocEntry> {
    let Some(nav) = walk(&page.body).find(|node| {
        tag(node) == "nav"
            && (attribute(node, "role").as_deref() == Some("doc-toc")
                || attribute(node, "id").as_deref() == Some("toc"))
    }) else {
        return Vec::new();
    };
    let mut stack: Vec<_> = html_children(&nav)
        .rev()
        .map(|node| (node, 0usize))
        .collect();
    let mut toc: Vec<TocEntry> = Vec::new();
    while let Some((node, depth)) = stack.pop() {
        if tag(&node) == "a" {
            let label = text(&node);
            if let Some(link) = attribute(&node, "href")
                .filter(|link| !allows_link(link))
                .and_then(|link| page_link(page, &link, pages, names))
                .filter(|_| !label.is_empty())
            {
                let depth = depth
                    .saturating_sub(1)
                    .min(toc.last().map_or(0, |entry| entry.depth + 1));
                toc.push(TocEntry {
                    label,
                    href: link,
                    depth,
                });
            }
        } else {
            let depth = depth + usize::from(matches!(tag(&node), "ol" | "ul"));
            stack.extend(html_children(&node).rev().map(|node| (node, depth)));
        }
    }
    toc
}

fn allows_link(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        ["https", "http", "mailto", "tel"]
            .iter()
            .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
    })
}

fn page_link(
    page: &Page,
    value: &str,
    pages: &[Page],
    names: &HashMap<String, usize>,
) -> Option<String> {
    let value = value.trim();
    if allows_link(value) {
        return Some(value.to_string());
    }
    if value.is_empty() {
        return None;
    }
    let (path, fragment) = location(value);
    let path = resolve(&page.path, path)?;
    let index = *names.get(&path)?;
    let fragment = fragment
        .filter(|fragment| !fragment.is_empty())
        .and_then(|fragment| percent_decode_str(fragment).decode_utf8().ok())
        .and_then(|decoded| pages[index].anchors.get(decoded.as_ref()));
    Some(with_fragment(index, fragment.map(String::as_str)))
}

struct Bundle {
    source: Source,
    resources: Vec<Resource>,
    styles: Vec<Style>,
    assets: HashMap<String, Option<String>>,
    stylesheets: HashMap<String, Option<String>>,
}

impl Bundle {
    fn asset(&mut self, base: &str, url: &str, only_image: bool) -> Result<Option<String>> {
        let url = url.trim();
        let embedded = url
            .strip_prefix("data:")
            .and_then(|data| data.split_once(','))
            .filter(|(header, _)| header.starts_with("image/") && header.ends_with(";base64"));
        let svg = embedded.is_some_and(|(header, _)| header == "image/svg+xml;base64");
        let key = if embedded.is_some() {
            url.to_owned()
        } else {
            let Some(path) = resolve(base, location(url).0).filter(|path| !path.is_empty()) else {
                return Ok(None);
            };
            path
        };
        if let Some(cached) = self.assets.get(&key) {
            return Ok(cached
                .as_ref()
                .filter(|name| !only_image || name.starts_with("image-"))
                .cloned());
        }
        let bytes = if let Some((_, data)) = embedded {
            BASE64_STANDARD.decode(data).ok()
        } else {
            self.source.read(&key, ASSET_BYTES)?
        };
        let asset = bytes.and_then(|mut bytes| {
            let raster = raster_type(&bytes);
            let (kind, extension, media) = if let Some((extension, media)) = raster {
                ("image", extension, media)
            } else if svg || extension(&key) == "svg" {
                if let std::borrow::Cow::Owned(safe) = vector::artwork(&bytes)? {
                    bytes = safe;
                }
                ("image", "svg", "image/svg+xml")
            } else {
                let (extension, media) = match bytes.get(..4)? {
                    b"wOFF" => ("woff", "font/woff"),
                    b"wOF2" => ("woff2", "font/woff2"),
                    b"OTTO" => ("otf", "font/otf"),
                    b"\0\x01\0\0" if matches!(source::extension(&key).as_str(), "ttf" | "otf") => {
                        ("ttf", "font/ttf")
                    }
                    _ => return None,
                };
                ("font", extension, media)
            };
            let name = format!("{kind}-{}.{extension}", self.resources.len() + 1);
            self.resources.push(Resource {
                name: name.clone(),
                media_type: media,
                data: bytes,
                cover: false,
            });
            Some(name)
        });
        let returned = asset
            .as_ref()
            .filter(|name| !only_image || name.starts_with("image-"))
            .cloned();
        self.assets.insert(key, asset);
        Ok(returned)
    }

    fn stylesheet(&mut self, base: &str, css_text: &str, depth: Option<usize>) -> Result<String> {
        let mut error = None;
        let result = css::rewrite_css(css_text, depth.is_some(), &mut |url, import| {
            let found = if import {
                self.link_style(base, url, depth.unwrap_or_default() + 1)
            } else if let Some(fragment) = vector::local_reference(url) {
                Ok(Some(fragment))
            } else {
                self.asset(base, url, false)
            };
            match found {
                Ok(name) => name,
                Err(failure) => {
                    error.get_or_insert(failure);
                    None
                }
            }
        });
        match error {
            Some(error) => Err(error),
            None => Ok(result),
        }
    }

    fn add_style(&mut self, css: String) -> Option<String> {
        if css.trim().is_empty() {
            return None;
        }
        let name = format!("style-{}.css", self.styles.len() + 1);
        self.styles.push(Style {
            name: name.clone(),
            content: css,
            media_type: "text/css",
        });
        Some(name)
    }

    fn link_style(&mut self, base: &str, href: &str, depth: usize) -> Result<Option<String>> {
        let Some(path) = resolve(base, location(href).0).filter(|path| extension(path) == "css")
        else {
            return Ok(None);
        };
        if let Some(cached) = self.stylesheets.get(&path) {
            return Ok(cached.clone());
        }
        const MAX_IMPORT_DEPTH: usize = 64;
        if depth == MAX_IMPORT_DEPTH {
            return Ok(None);
        }
        // Mark the sheet before traversing its imports to sever cycles.
        self.stylesheets.insert(path.clone(), None);
        let mut name = None;
        if let Some(raw) = self.source.read(&path, STYLE_BYTES)? {
            let css = self.stylesheet(&path, &decode_html(&raw), Some(depth))?;
            name = self.add_style(css);
        }
        self.stylesheets.insert(path, name.clone());
        Ok(name)
    }
}

fn valid_attribute(element: &str, attribute: &str) -> bool {
    match attribute {
        "href" => element == "a",
        "src" | "alt" => element == "img",
        "width" | "height" => matches!(element, "img" | "table" | "td" | "th" | "col" | "colgroup"),
        "rowspan" | "colspan" | "headers" => matches!(element, "td" | "th"),
        "scope" | "abbr" => element == "th",
        "span" => matches!(element, "col" | "colgroup"),
        "reversed" | "start" => element == "ol",
        "value" => element == "li",
        "datetime" => matches!(element, "time" | "del" | "ins"),
        "align" | "valign" | "bgcolor" => {
            matches!(element, "img" | "p" | "div" | "table" | "td" | "th")
        }
        "face" | "size" | "color" => element == "font",
        "border" | "cellpadding" | "cellspacing" => element == "table",
        "id" | "class" | "style" | "title" | "lang" | "xml:lang" | "dir" | "role" | "aria-label"
        | "aria-hidden" | "aria-labelledby" | "aria-describedby" | "epub:type" => true,
        _ => false,
    }
}

fn render_page(
    page: &Page,
    pages: &[Page],
    names: &HashMap<String, usize>,
    bundle: &mut Bundle,
    book_title: &str,
    language: &str,
) -> Result<String> {
    let mut links = String::new();
    for node in html_children(&page.head) {
        let style = match tag(&node) {
            "style" => {
                let raw = html_children(&node)
                    .filter_map(|item| match &item.data {
                        NodeData::Text { contents } => Some(contents.borrow().to_string()),
                        _ => None,
                    })
                    .collect::<String>();
                let css = bundle.stylesheet(&page.path, &raw, Some(0))?;
                bundle.add_style(css)
            }
            "link"
                if attribute(&node, "rel").is_some_and(|rel| {
                    rel.split_ascii_whitespace()
                        .any(|item| item.eq_ignore_ascii_case("stylesheet"))
                }) =>
            {
                if let Some(href) = attribute(&node, "href") {
                    bundle.link_style(&page.path, &href, 0)?
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(style) = style {
            let media = attribute(&node, "media")
                .map(|value| format!(" media=\"{}\"", xml_escape(&value)))
                .unwrap_or_default();
            let _ = write!(links, "<link rel=\"stylesheet\" href=\"{style}\"{media}/>");
        }
    }

    for node in walk(&page.body) {
        let NodeData::Element { attrs, name, .. } = &node.data else {
            continue;
        };
        let element = name.local.as_ref();
        let mut attrs = attrs.borrow_mut();
        let mut safe = Vec::with_capacity(attrs.len());
        for mut attr in attrs.drain(..) {
            let key = attr.name.local.as_ref();
            if !valid_attribute(element, key) {
                continue;
            }
            let value = match key {
                "href" => page_link(page, &attr.value, pages, names),
                "src" => bundle.asset(&page.path, &attr.value, true)?,
                "style" => Some(bundle.stylesheet(&page.path, &attr.value, None)?),
                // A term such as `z3998:poem` needs a prefix that only the original page declares.
                "epub:type" => {
                    let terms: Vec<_> = attr.value.split_ascii_whitespace().filter(|term| !term.contains(':')).collect();
                    (!terms.is_empty()).then(|| terms.join(" "))
                }
                _ => Some(attr.value.to_string()),
            };
            if let Some(value) = value {
                set_value(&mut attr, value);
                safe.push(attr);
            }
        }
        *attrs = safe;
        if element == "img" && !attrs.iter().any(|attr| attr.name.local.as_ref() == "alt") {
            attrs.push(Attribute {
                name: html5ever::QualName::new(None, html5ever::Namespace::default(), "alt".into()),
                value: "".into(),
            });
        }
    }
    replace_missing_images(&page.body);
    let body = serialize_body_with(&page.body, 16_384, true, |node, output| {
        let Some(svg) = page.artwork.get(&std::rc::Rc::as_ptr(node)) else {
            return false;
        };
        output.push_str(svg);
        true
    });
    let mut body_attributes = String::new();
    for key in ["class", "dir"] {
        // The page's own direction applies unless the body sets another.
        let page_value = || attribute(&page.html, key).filter(|_| key == "dir");
        if let Some(value) = attribute(&page.body, key).or_else(page_value) {
            let _ = write!(body_attributes, " {key}=\"{}\"", xml_escape(&value));
        }
    }
    if let Some(value) = attribute(&page.body, "style") {
        let css = bundle.stylesheet(&page.path, &value, None)?;
        let _ = write!(body_attributes, " style=\"{}\"", xml_escape(&css));
    }
    let title = xml_escape(&page.title().unwrap_or_else(|| book_title.to_owned()));
    let lang = xml_escape(
        &["lang", "xml:lang"]
            .into_iter()
            .find_map(|key| attribute(&page.html, key).filter(|lang| !lang.is_empty()))
            .unwrap_or_else(|| language.to_owned()),
    );
    let epub = if body.contains(" epub:type=") { " xmlns:epub=\"http://www.idpf.org/2007/ops\"" } else { "" };
    Ok(format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"{XHTML}\"{epub} lang=\"{lang}\" xml:lang=\"{lang}\"><head><meta charset=\"utf-8\"/><title>{title}</title>{links}</head><body{body_attributes}>{body}</body></html>"))
}

fn replace_missing_images(body: &Handle) {
    use markup5ever_rcdom::Node;
    for parent in std::iter::once(body.clone()).chain(walk(body)) {
        for child in parent.children.borrow_mut().iter_mut() {
            if tag(child) != "img" || attribute(child, "src").is_some() {
                continue;
            }
            let element = Node::new(NodeData::Element {
                name: html5ever::QualName::new(None, XHTML.into(), "span".into()),
                attrs: Default::default(),
                template_contents: Default::default(),
                mathml_annotation_xml_integration_point: false,
            });
            if let Some(id) = attribute(child, "id") {
                set_attribute(&element, "id", &id);
            }
            if let Some(alt) = attribute(child, "alt").filter(|alt| !alt.is_empty()) {
                element
                    .children
                    .borrow_mut()
                    .push(Node::new(NodeData::Text {
                        contents: std::cell::RefCell::new(alt.into()),
                    }));
            }
            *child = element;
        }
    }
}

fn opf_values(opf: Option<&roxmltree::Document<'_>>, name: &str) -> Vec<String> {
    const DC: &str = "http://purl.org/dc/elements/1.1/";
    opf.into_iter()
        .flat_map(|document| document.descendants())
        .filter(|node| node.has_tag_name((DC, name)))
        .filter_map(|node| node.text().map(str::trim).filter(|value| !value.is_empty()))
        .map(str::to_owned)
        .collect()
}

fn opf_cover<'a>(opf: Option<&'a roxmltree::Document<'_>>) -> Option<&'a str> {
    opf?.descendants()
        .find(|node| node.has_tag_name("reference") && node.attribute("type") == Some("cover"))?
        .attribute("href")
}

pub fn read(path: &Path, opts: &Options) -> Result<Publication> {
    let (mut source, entry) = Source::open(path)?;
    let mut pending = vec![entry.clone()];
    let mut scheduled = HashSet::from([entry]);
    let mut pages = Vec::new();
    let mut names = HashMap::new();
    let mut next = 0;
    while next < pending.len() {
        let path = pending[next].clone();
        next += 1;
        let Some(input) = source.read(&path, DOCUMENT_BYTES)? else {
            continue;
        };
        let page = Page::parse(path.clone(), &input)?;
        names.insert(path.clone(), pages.len());
        for node in walk(&page.body).filter(|node| tag(node) == "a") {
            let Some(href) = attribute(&node, "href") else {
                continue;
            };
            let (target, _) = location(href.trim());
            let Some(path) = resolve(&path, target).filter(|path| is_html(path)) else {
                continue;
            };
            if scheduled.insert(path.clone()) {
                ensure!(
                    pending.len() < PAGE_LIMIT,
                    "HTML publication exceeds {PAGE_LIMIT} linked documents"
                );
                pending.push(path);
            }
        }
        pages.push(page);
    }
    let first = pages.first().context("HTML entry document is missing")?;
    let sidecar = source.read_opf()?;
    let sidecar = sidecar.as_deref().map(decode_html);
    let opf = sidecar
        .as_deref()
        .and_then(|xml| roxmltree::Document::parse(xml).ok());
    let values = |name| opf_values(opf.as_ref(), name);
    let value = |name| values(name).into_iter().next();
    let title = opts
        .title
        .clone()
        .or_else(|| value("title"))
        .or_else(|| first.title())
        .or_else(|| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "Untitled".into());
    let language = opts
        .language
        .clone()
        .or_else(|| attribute(&first.html, "lang").filter(|lang| !lang.trim().is_empty()))
        .or_else(|| value("language"))
        .unwrap_or_else(|| "und".into());
    let authors = opts
        .author
        .clone()
        .map(|author| vec![author])
        .unwrap_or_else(|| {
            let authors = values("creator");
            if authors.is_empty() {
                meta(&first.head, &["author", "dc.creator"])
            } else {
                authors
            }
        });
    let metadata = PublicationMetadata {
        description: value("description").or_else(|| {
            meta(&first.head, &["description", "dc.description"])
                .into_iter()
                .next()
        }),
        publisher: value("publisher")
            .or_else(|| meta(&first.head, &["dc.publisher"]).into_iter().next()),
        subjects: values("subject"),
        ..PublicationMetadata::default()
    };
    let identifier =
        value("identifier").or_else(|| meta(&first.head, &["dc.identifier"]).into_iter().next());
    let mut bundle = Bundle {
        source,
        resources: Vec::new(),
        styles: Vec::new(),
        assets: HashMap::new(),
        stylesheets: HashMap::new(),
    };
    let mut parts = Vec::with_capacity(pages.len());
    if let Some(cover) = opf_cover(opf.as_ref()) {
        if let Some(name) = bundle.asset("", cover, true)? {
            if let Some(resource) = bundle.resources.iter_mut().find(|item| item.name == name) {
                resource.cover = true;
            }
            let body = format!(
                "<div><img src=\"{name}\" alt=\"{}\" style=\"max-width:100%;height:auto\"/></div>",
                xml_escape(&title)
            );
            parts.push(Part {
                name: "cover.xhtml".into(),
                xhtml: crate::mobi::xhtml::wrap(&title, &language, &body, None),
            });
        }
    }
    let mut toc = explicit_toc(first, &pages, &names);
    let infer_toc = toc.is_empty();
    for (index, page) in pages.iter().enumerate() {
        let xhtml = render_page(page, &pages, &names, &mut bundle, &title, &language)?;
        parts.push(Part {
            name: page_name(index),
            xhtml,
        });
        if infer_toc {
            page.add_toc(index, &title, &mut toc);
        }
    }
    Ok(Publication {
        title,
        authors,
        language,
        identifier,
        metadata,
        parts,
        styles: bundle.styles,
        resources: bundle.resources,
        toc,
    })
}
