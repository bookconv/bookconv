//! Markdown footnotes and language marks for EPUB markup.
//!
//! Chapters are marked before conversion. The converter turns the marks into
//! tokens, because only the finished Markdown shows whether a note ended up in
//! a place where footnote syntax works.

use super::{inline, Links};
use crate::docxexport::notes;
use crate::epub::{parse_xml, Destination};
use crate::util::{primary_language, text_direction, xml_escape};
use htmd::element_handler::{Element, HandlerResult, Handlers};
use regex::{Captures, Regex};
use roxmltree::Node;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

const NOTE: &str = "data-pagemink-note";
const NOTE_LIST: &str = "data-pagemink-notes";
const REFERENCE: &str = "data-pagemink-ref";
const LANGUAGE: &str = "data-pagemink-lang";

fn language<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    node.attribute(("http://www.w3.org/XML/1998/namespace", "lang"))
        .or_else(|| node.attribute("lang"))
        .map(str::trim)
        .filter(|tag| valid_language(tag))
}

pub(crate) fn valid_language(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 35
        && tag.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && primary_language(tag) != "und"
}

/// The chapters with their marks, and the language of each chapter that is
/// not written in the language of the book.
pub(crate) struct Marked {
    pub(crate) chapters: Vec<(usize, String)>,
    pub(crate) languages: HashMap<usize, String>,
    notes: Vec<Destination>,
}

/// Where the attributes of an element's start tag can be added.
fn after_name(html: &str, node: Node<'_, '_>) -> usize {
    let start = node.range().start;
    let tag = &html[start..];
    start + tag.find(|c: char| c.is_whitespace() || matches!(c, '/' | '>')).unwrap_or(tag.len())
}

fn note_list(node: Node<'_, '_>, note: impl Fn(Node<'_, '_>) -> bool) -> bool {
    matches!(node.tag_name().name(), "ol" | "ul")
        && node.children().filter(Node::is_element).all(|item| item.has_tag_name("li") && note(item))
}

fn is_block(name: &str) -> bool {
    super::is_heading(name)
        || matches!(
            name,
            "address" | "article" | "aside" | "blockquote" | "body" | "caption" | "dd" | "details" | "div"
                | "dl" | "dt" | "figcaption" | "figure" | "footer" | "header" | "hgroup" | "hr" | "li" | "main"
                | "nav" | "ol" | "p" | "pre" | "section" | "summary" | "table" | "tbody" | "td" | "tfoot"
                | "th" | "thead" | "tr" | "ul"
        )
}

/// Surround text with a span naming its language where that differs from `outer`.
fn mark_languages<'a>(node: Node<'a, '_>, html: &str, outer: &str, inherited: &'a str, depth: usize, edits: &mut Vec<(usize, String)>) {
    let name = node.tag_name().name();
    if depth > 256 || matches!(name, "pre" | "code" | "math" | "svg" | "script" | "style") {
        return;
    }
    let own = language(node);
    let current = own.unwrap_or(inherited);
    let mut outer = outer;
    if primary_language(current) != primary_language(outer) {
        // Direction needs the element itself, which then keeps its language.
        let kept = own.is_some()
            && matches!(name, "p" | "div" | "section" | "blockquote" | "span" | "bdi" | "bdo" | "ruby")
            && (matches!(name, "bdi" | "bdo" | "ruby") || super::verse::root(node) || node.attribute("dir").and_then(text_direction).is_some());
        let container = is_block(name)
            && node.descendants().skip(1).any(|child| child.is_element() && is_block(child.tag_name().name()));
        let words = || {
            node.descendants().any(|text| text.is_text() && text.text().is_some_and(|text| text.contains(char::is_alphabetic)))
        };
        if kept {
            outer = current;
        } else if !container && words() {
            if let (Some(first), Some(last)) = (node.first_child(), node.last_child()) {
                edits.push((first.range().start, format!(r#"<span {LANGUAGE}="" lang="{}">"#, xml_escape(current))));
                let end = last.range().end;
                debug_assert!(html.is_char_boundary(end));
                edits.push((end, "</span>".to_owned()));
                outer = current;
            }
        }
    }
    for child in node.children().filter(Node::is_element) {
        mark_languages(child, html, outer, current, depth + 1, edits);
    }
}

pub(crate) fn mark(chapters: &[String], texts: &[String], book_language: Option<&str>) -> Marked {
    static LANGUAGES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\blang\s*=\s*["']([^"']*)"#).unwrap());
    let mut marked = Marked { chapters: Vec::new(), languages: HashMap::new(), notes: Vec::new() };
    let base = book_language.map(str::trim).filter(|tag| valid_language(tag));
    let foreign = |html: &str| {
        base.is_some_and(|base| {
            let base = primary_language(base);
            LANGUAGES.captures_iter(html).any(|tag| primary_language(&tag[1]) != base)
        })
    };
    let has_notes = texts.iter().any(|html| html.contains("noteref"));
    let sources: Vec<&str> = texts.iter().map(|html| html.trim_start_matches('\u{feff}')).collect();
    let documents: Vec<_> = sources
        .iter()
        .map(|html| {
            let note = has_notes && (html.contains("note") || html.contains("&#"));
            (note || foreign(html)).then(|| parse_xml(html).ok()).flatten()
        })
        .collect();
    let mut index = notes::Index::default();
    for (path, document) in chapters.iter().zip(&documents) {
        if let Some(document) = document {
            index.scan(path, document.root_element());
        }
    }
    let used = index.used();
    let mut numbers: HashMap<Destination, usize> = HashMap::new();
    let destination = |path: &str, node: Node<'_, '_>| {
        let fragment = node.attribute("id")?.to_owned();
        Some(Destination { path: path.to_owned(), fragment })
    };
    // Notes first: a chapter can refer to notes in any other chapter.
    for (path, document) in chapters.iter().zip(&documents) {
        for node in document.iter().flat_map(|document| document.descendants()).filter(Node::is_element) {
            let Some(target) = destination(path, node).filter(|target| used.contains_key(target)) else {
                continue;
            };
            let is_note = |node: Node<'_, '_>| destination(path, node).is_some_and(|target| used.contains_key(&target));
            let supported = match node.tag_name().name() {
                "aside" | "div" | "section" | "p" => true,
                "li" => node.parent_element().is_some_and(|list| note_list(list, is_note)),
                _ => false,
            };
            if supported && !numbers.contains_key(&target) {
                numbers.insert(target.clone(), marked.notes.len());
                marked.notes.push(target);
            }
        }
    }
    for (chapter, ((path, document), html)) in chapters.iter().zip(&documents).zip(&sources).enumerate() {
        let Some(document) = document else {
            continue;
        };
        let mut edits: Vec<(usize, String)> = Vec::new();
        if !numbers.is_empty() {
            for node in document.descendants().filter(Node::is_element) {
                let number = |node: Node<'_, '_>| destination(path, node).and_then(|target| numbers.get(&target).copied());
                if let Some(number) = number(node) {
                    edits.push((after_name(html, node), format!(r#" {NOTE}="{number}""#)));
                } else if note_list(node, |item| number(item).is_some()) && node.children().any(|node| node.is_element()) {
                    edits.push((after_name(html, node), format!(r#" {NOTE_LIST}="""#)));
                }
                if let Some(number) = notes::target(node, path).and_then(|target| numbers.get(&target)) {
                    edits.push((after_name(html, node), format!(r#" {REFERENCE}="{number}""#)));
                }
            }
        }
        if let Some(base) = base.filter(|_| foreign(html)) {
            let root = document.root_element();
            if let Some(body) = root.children().find(|node| node.has_tag_name("body")) {
                let main = language(body).or_else(|| language(root)).unwrap_or(base);
                if primary_language(main) != primary_language(base) {
                    marked.languages.insert(chapter, main.to_owned());
                }
                for child in body.children().filter(Node::is_element) {
                    mark_languages(child, html, main, main, 0, &mut edits);
                }
            }
        }
        if edits.is_empty() {
            continue;
        }
        // Edits at one place are kept in order: an outer span opens first, and
        // the element that ends first closes first.
        edits.sort_by_key(|(offset, _)| *offset);
        let mut output = String::with_capacity(html.len() + edits.len() * 32);
        let mut last = 0;
        for (offset, text) in edits {
            output.push_str(&html[last..offset]);
            output.push_str(&text);
            last = offset;
        }
        output.push_str(&html[last..]);
        marked.chapters.push((chapter, output));
    }
    marked
}

pub(super) fn note_handler(handlers: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    if element.node.attr(NOTE_LIST).is_some() {
        let content = handlers.walk_children_content(element.node, element.context);
        return Some(format!("\n\n{}\n\n", content.trim()).into());
    }
    let number = element.node.attr(NOTE)?;
    let content = handlers.walk_children_content(element.node, element.context);
    Some(format!("\n\nBCNOTE{number}S\n\n{}\n\nBCNOTE{number}E\n\n", content.trim()).into())
}

pub(super) fn reference_handler(handlers: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    let number = element.node.attr(REFERENCE).filter(|_| !super::has_ancestor(element.node, &["pre"]))?;
    let link = handlers.fallback(element)?;
    Some(format!("BCREF{number}Z{}BCREFZ", link.content).into())
}

pub(super) fn language_handler(handlers: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    element.node.attr(LANGUAGE)?;
    let language = element.node.attr("lang")?;
    let content = handlers.walk_children_content(element.node, inline(element.context));
    let inner = content.trim();
    if inner.is_empty() || inner.contains("\n\n") {
        return Some(content.into());
    }
    let start = content.len() - content.trim_start().len();
    let (before, after) = (&content[..start], &content[start + inner.len()..]);
    Some(format!(r#"{before}<span lang="{language}">{inner}</span>{after}"#).into())
}

/// Remove the marks that are left in blocks kept as HTML.
pub(crate) fn unmark(markdown: String) -> String {
    static MARKS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#" data-pagemink-(?:notes?|ref|lang)="[0-9]*""#).unwrap());
    if markdown.contains(" data-pagemink-") {
        MARKS.replace_all(&markdown, "").into_owned()
    } else {
        markdown
    }
}

fn anchors(text: &str) -> usize {
    let mut length = 0;
    while let Some(rest) = text[length..].trim_start().strip_prefix("<a id=\"") {
        let Some(end) = rest.find("\"></a>") else { break };
        length = text.len() - rest.len() + end + "\"></a>".len();
    }
    length
}

/// The note without the number it repeats as a link back to the text.
fn without_label<'a>(content: &'a str, label: &str) -> std::borrow::Cow<'a, str> {
    static BACKLINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*(?:<sup>)?\[(?:<sup>)?((?:\\.|[^\]\\])*?)(?:</sup>)?\]\(#[^)\s]*\)(?:</sup>)?[.:)]?\s+").unwrap()
    });
    let start = anchors(content);
    match BACKLINK.captures(&content[start..]) {
        Some(link) if !label.is_empty() && link[1] == *label => {
            format!("{}{}", &content[..start], &content[start + link[0].len()..]).into()
        }
        _ => content.into(),
    }
}

impl Marked {
    /// Turn the tokens of the finished book into Markdown footnotes.
    pub(crate) fn finish(&self, markdown: String, links: &Links) -> String {
        static START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^BCNOTE([0-9]+)S$").unwrap());
        static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t>]*BCNOTE[0-9]+[SE]\n?").unwrap());
        static REFERENCES: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"(?s)(<sup>\s*)?((?:<a id="[^"]*"></a>)*)BCREF([0-9]+)Z(.*?)BCREFZ(\s*</sup>)?"#).unwrap()
        });
        static TARGETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r##"(?:\]\(|href=")#([^)"\s]+)"##).unwrap());
        static LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)^\[(.*)\]\(#[^)\s]*\)$").unwrap());
        if self.notes.is_empty() {
            return markdown;
        }
        // A note inside a quotation, table or HTML block stays an ordinary link target.
        let native: HashSet<usize> = START
            .captures_iter(&markdown)
            .filter_map(|token| token[1].parse().ok())
            .filter(|number| markdown.contains(&format!("\nBCNOTE{number}E\n")))
            .collect();
        let mut names: HashMap<usize, (usize, String)> = HashMap::new();
        let mut next = 0;
        let used: HashSet<&str> = links.names.iter().map(String::as_str).collect();
        let text = REFERENCES.replace_all(&markdown, |token: &Captures| {
            let number: usize = token[3].parse().unwrap_or(usize::MAX);
            let anchors = &token[2];
            let opening = token.get(1).map_or("", |tag| tag.as_str());
            let closing = token.get(5).map_or("", |tag| tag.as_str());
            if !native.contains(&number) {
                return format!("{opening}{anchors}{}{closing}", &token[4]);
            }
            let (name, _) = names.entry(number).or_insert_with(|| {
                next += 1;
                while used.contains(next.to_string().as_str()) {
                    next += 1;
                }
                let label = LABEL.captures(&token[4]).map_or("", |label| label.get(1).map_or("", |label| label.as_str()));
                (next, label.trim_start_matches("<sup>").trim_end_matches("</sup>").to_owned())
            });
            // Footnote marks are raised already, but half of a pair must stay.
            match (opening, closing) {
                ("", _) | (_, "") => format!("{opening}{anchors}[^{name}]{closing}"),
                _ => format!("{anchors}[^{name}]"),
            }
        });
        let targets: HashSet<&str> =
            TARGETS.captures_iter(&text).filter_map(|link| link.get(1)).map(|name| name.as_str()).collect();
        let mut output = String::with_capacity(text.len());
        let mut rest = text.as_ref();
        while let Some(token) = START.captures(rest) {
            let whole = token.get(0).unwrap();
            let number: usize = token[1].parse().unwrap_or(usize::MAX);
            let end = format!("\nBCNOTE{number}E\n");
            let after = &rest[whole.end()..];
            output.push_str(&rest[..whole.start()]);
            let Some(length) = after.find(&end) else {
                rest = after;
                continue;
            };
            let mut content = after[..length].trim();
            rest = &after[length + end.len()..];
            let Some((name, label)) = names.get(&number) else {
                // Only a block kept as HTML refers to this note. Markdown readers
                // may leave out a footnote that has no Markdown reference.
                output.push_str(&format!("<aside epub:type=\"footnote\">\n\n{content}\n\n</aside>\n"));
                continue;
            };
            // A footnote needs no anchor of its own unless something else links to it.
            let own = self.notes.get(number).and_then(|note| links.target_name(&note.path, &note.fragment));
            if let Some(own) = own.filter(|name| !targets.contains(name)) {
                content = content.strip_prefix(super::anchor(own).as_str()).unwrap_or(content).trim_start();
            }
            let content = without_label(content, label);
            output.push_str(&format!("[^{name}]: "));
            for (index, line) in content.lines().enumerate() {
                if index > 0 {
                    output.push('\n');
                    if !line.is_empty() {
                        output.push_str("    ");
                    }
                }
                output.push_str(line);
            }
            output.push('\n');
        }
        output.push_str(rest);
        TOKEN.replace_all(&output, "").into_owned()
    }
}
