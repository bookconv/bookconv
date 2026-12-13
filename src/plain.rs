//! Plain-text ebook import and a reading-order text renderer for EPUB.

use crate::epub::Book;
use crate::md2epub::Options;
use crate::mdexport::Styles;
use crate::publication::{Part, Publication, TocEntry};
use crate::util::xml_escape;
use anyhow::{ensure, Context, Result};
use html5ever::{parse_document, tendril::TendrilSink, Attribute, ParseOpts};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use regex::Regex;
use std::borrow::Cow;
use std::fmt::Write;
use std::path::Path;
use std::sync::LazyLock;

static HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(?:chapter|book|part|section|chapitre|capítulo|kapitel)\s+(?:[0-9]+|[ivxlcdm]+)\b.*|prologue|epilogue|preface|appendix)$").unwrap()
});

const MAX_SECTIONS: usize = 4_096;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ImageDescriptions {
    Include,
    Omit,
}

/// Write an EPUB's text to a file without leaving a partial result on failure.
pub fn export(input: &Path, output: &Path, descriptions: ImageDescriptions) -> Result<String> {
    let mut book = Book::open(input)?;
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("cannot create output beside {}", output.display()))?;
    let parts = book.write_plain_text_with_descriptions(temp.as_file_mut(), descriptions)?;
    temp.persist(output)
        .with_context(|| format!("cannot write {}", output.display()))?;
    Ok(format!("{parts} text sections"))
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Cow<'_, str>> {
    if let Some((encoding, offset)) = encoding_rs::Encoding::for_bom(bytes) {
        let (text, errors) = encoding.decode_without_bom_handling(&bytes[offset..]);
        ensure!(!errors, "invalid text for the encoding declared by the BOM");
        Ok(text)
    } else if let Ok(text) = std::str::from_utf8(bytes) {
        Ok(Cow::Borrowed(text))
    } else {
        Ok(encoding_rs::WINDOWS_1252
            .decode_without_bom_handling(bytes)
            .0)
    }
}

/// Deepest element nesting an XML parser reaches in `text`. `None` means the
/// DOCTYPE has an internal subset, whose entities this scan does not expand.
pub(crate) fn xml_nesting(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let after = |from: usize, end: &[u8]| {
        bytes[from..]
            .windows(end.len())
            .position(|window| window == end)
            .map(|at| from + at + end.len())
    };
    let tag_end = |from: usize, subset: bool| {
        let mut quote = None;
        for (at, &byte) in bytes.iter().enumerate().skip(from) {
            match quote {
                Some(open) if open == byte => quote = None,
                Some(_) => {}
                None if matches!(byte, b'"' | b'\'') => quote = Some(byte),
                None if byte == b'>' || subset && byte == b'[' => return Some(at),
                None => {}
            }
        }
        None
    };
    let (mut depth, mut deepest, mut next) = (0usize, 0usize, 0usize);
    while let Some(start) = bytes[next..].iter().position(|&byte| byte == b'<') {
        let start = next + start;
        let rest = &bytes[start..];
        let end = if rest.starts_with(b"<!--") {
            after(start + 4, b"-->")
        } else if rest.starts_with(b"<![CDATA[") {
            after(start + 9, b"]]>")
        } else if rest.starts_with(b"<?") {
            after(start + 2, b"?>")
        } else if rest.starts_with(b"<!") {
            let end = tag_end(start, true);
            if end.is_some_and(|end| bytes[end] == b'[') {
                return None;
            }
            end.map(|end| end + 1)
        } else if rest.starts_with(b"</") {
            depth = depth.saturating_sub(1);
            after(start + 2, b">")
        } else {
            let end = tag_end(start, false);
            if end.is_some_and(|end| bytes[end - 1] != b'/') {
                depth += 1;
                deepest = deepest.max(depth);
            }
            end.map(|end| end + 1)
        };
        let Some(end) = end else {
            break;
        };
        next = end;
    }
    Some(deepest)
}

pub fn read(path: &Path, opts: &Options) -> Result<Publication> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let text = decode(&bytes)?;
    ensure!(
        !text.chars().any(|ch| matches!(ch, '\0'..='\u{8}' | '\u{b}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}')),
        "plain text contains characters that EPUB cannot represent"
    );
    let title = opts.title.clone().unwrap_or_else(|| {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    });
    let language = opts.language.clone().unwrap_or_else(|| "und".to_string());
    let language_xml = xml_escape(&language);
    let mut book = Publication {
        title,
        authors: opts.author.iter().cloned().collect(),
        language,
        identifier: None,
        metadata: Default::default(),
        parts: Vec::new(),
        styles: Vec::new(),
        resources: Vec::new(),
        toc: Vec::new(),
    };
    let mut content = String::new();
    let mut label = book.title.clone();
    let mut paragraph = String::new();

    let finish_part = |book: &mut Publication, label: &str, content: &mut String| {
        if content.is_empty() {
            return;
        }
        let name = format!("text-{:04}.xhtml", book.parts.len() + 1);
        let title = xml_escape(label);
        let xhtml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"{language_xml}\" xml:lang=\"{language_xml}\">\n\
<head><meta charset=\"utf-8\"/><title>{title}</title></head>\n<body>\n{content}</body></html>\n"
        );
        book.toc.push(TocEntry {
            label: label.to_owned(),
            href: name.clone(),
            depth: 0,
        });
        book.parts.push(Part { name, xhtml });
        content.clear();
    };

    let text = if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        text
    };
    for (index, page) in text.split('\u{c}').enumerate() {
        if index != 0 && book.parts.len() + 1 < MAX_SECTIONS {
            finish_part(&mut book, &label, &mut content);
            label = format!("Section {}", book.parts.len() + 1);
        }
        for line in page.lines().chain(std::iter::once("")) {
            if !line.trim().is_empty() {
                if !paragraph.is_empty() {
                    paragraph.push('\n');
                }
                paragraph.push_str(line);
                continue;
            }
            if paragraph.is_empty() {
                continue;
            }
            let trimmed = paragraph.trim();
            if trimmed.len() <= 120 && !trimmed.contains('\n') && HEADING.is_match(trimmed) {
                if book.parts.len() + 1 < MAX_SECTIONS {
                    finish_part(&mut book, &label, &mut content);
                    label = trimmed.to_owned();
                }
                writeln!(content, "<h1>{}</h1>", xml_escape(&paragraph)).unwrap();
            } else {
                writeln!(
                    content,
                    "<p style=\"white-space:pre-wrap\">{}</p>",
                    xml_escape(&paragraph)
                )
                .unwrap();
            }
            paragraph.clear();
        }
    }
    finish_part(&mut book, &label, &mut content);
    ensure!(!book.parts.is_empty(), "plain text has no readable content");
    Ok(book)
}

struct Text {
    out: String,
    pending: &'static str,
}

impl Text {
    fn boundary(&mut self, separator: &'static str) {
        if !self.out.is_empty() && separator.len() >= self.pending.len() {
            self.pending = separator;
        }
    }

    fn flush(&mut self) {
        self.out.push_str(self.pending);
        self.pending = "";
    }

    fn push(&mut self, text: &str, verbatim: bool) {
        if verbatim {
            if !text.is_empty() {
                self.flush();
                self.out.push_str(text);
            }
            return;
        }
        for fragment in
            text.split_inclusive(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}'))
        {
            let content = fragment.trim_end_matches([' ', '\t', '\n', '\r', '\u{c}']);
            if !content.is_empty() {
                self.flush();
                self.out.push_str(content);
            }
            if content.len() != fragment.len()
                && self.pending.is_empty()
                && !self.out.ends_with('\n')
            {
                self.boundary(" ");
            }
        }
    }
}

fn attr_value<'a>(attrs: &'a [Attribute], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|attr| attr.name.local.as_ref() == name)
        .map(|attr| attr.value.as_ref())
}

fn starts_with_lowercase(node: &Handle, styles: &Styles) -> bool {
    match &node.data {
        NodeData::Text { contents } => contents
            .borrow()
            .chars()
            .next()
            .is_some_and(char::is_lowercase),
        NodeData::Element { name, attrs, .. } if name.local.as_ref() == "span" => {
            let attrs = attrs.borrow();
            let hint = styles.lookup(
                "span",
                attr_value(&attrs, "class"),
                attr_value(&attrs, "style"),
            );
            if hint.hidden
                || hint.block
                || attr_value(&attrs, "hidden").is_some()
                || attr_value(&attrs, "aria-hidden") == Some("true")
            {
                return false;
            }
            node.children.borrow().first().is_some_and(|child| {
                matches!(&child.data, NodeData::Text { contents }
                    if contents.borrow().chars().next().is_some_and(char::is_lowercase))
            })
        }
        _ => false,
    }
}

pub(crate) fn isolated_initial(text: &str) -> Option<char> {
    let mut letters = text
        .trim_start_matches(['“', '‘', '„', '‚', '«', '‹', '"', '\''])
        .chars();
    letters
        .next()
        .filter(|letter| letter.is_uppercase() && letters.next().is_none())
}

// Books with illustrated drop caps can hide the initial in a span so the
// image takes its place on screen. The inline text completes the body word.
fn drop_cap_initial(node: &Handle) -> Option<char> {
    let children = node.children.borrow();
    let [child] = children.as_slice() else {
        return None;
    };
    let NodeData::Text { contents } = &child.data else {
        return None;
    };
    let contents = contents.borrow();
    isolated_initial(&contents)
}

pub(crate) fn render_html(html: &str, styles: &Styles, descriptions: ImageDescriptions) -> String {
    enum Visit {
        Open(Handle, bool),
        Close(&'static str),
    }
    let dom = parse_document(RcDom::default(), ParseOpts::default()).one(html);
    let mut stack = vec![Visit::Open(dom.document.clone(), false)];
    let mut text = Text {
        out: String::new(),
        pending: "",
    };
    let mut image_initial = None;
    while let Some(visit) = stack.pop() {
        let (node, mut verbatim) = match visit {
            Visit::Open(node, verbatim) => (node, verbatim),
            Visit::Close(separator) => {
                text.boundary(separator);
                continue;
            }
        };
        match &node.data {
            NodeData::Text { contents } => {
                let contents = contents.borrow();
                if image_initial.is_some() && !contents.trim().is_empty() {
                    image_initial = None;
                }
                text.push(&contents, verbatim);
            }
            NodeData::Element { name, attrs, .. } => {
                let name = name.local.as_ref();
                if matches!(
                    name,
                    "head" | "script" | "style" | "template" | "title" | "desc" | "rt" | "rp"
                ) {
                    continue;
                }
                let attrs = attrs.borrow();
                let attr = |name: &str| attr_value(&attrs, name);
                let style = attr("style");
                let hint = styles.lookup(name, attr("class"), style);
                if attr("hidden").is_some() || attr("aria-hidden") == Some("true") {
                    continue;
                }
                if hint.hidden {
                    let starts_line = text.out.is_empty() || text.pending.starts_with('\n');
                    if name != "span" || !starts_line {
                        continue;
                    }
                    let Some(initial) = drop_cap_initial(&node) else {
                        continue;
                    };
                    let completes_word = matches!(stack.last(), Some(Visit::Open(next, _))
                        if starts_with_lowercase(next, styles));
                    if !completes_word && image_initial != Some(initial) {
                        continue;
                    }
                }
                verbatim |= name == "pre"
                    || style.is_some_and(|style| {
                        style.split(';').any(|item| {
                            item.split_once(':').is_some_and(|(key, value)| {
                                key.trim().eq_ignore_ascii_case("white-space")
                                    && matches!(value.trim(), "pre" | "pre-wrap" | "break-spaces")
                            })
                        })
                    });
                match name {
                    "br" => {
                        if text.pending == "\n" {
                            text.boundary("\n\n");
                        } else {
                            text.boundary("\n");
                        }
                    }
                    "img" => {
                        let alt = attr("alt").unwrap_or("");
                        if descriptions == ImageDescriptions::Include {
                            text.push(alt, verbatim);
                        } else {
                            // An immediately preceding image can stand for a whole word like “I”.
                            image_initial = isolated_initial(alt.trim());
                        }
                    }
                    "td" | "th" => stack.push(Visit::Close("\t")),
                    "tr" | "li" | "dt" | "dd" => {
                        text.boundary("\n");
                        stack.push(Visit::Close("\n"));
                    }
                    "article" | "aside" | "blockquote" | "div" | "figure" | "figcaption" | "p"
                    | "section" | "pre" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "hr"
                    | "table" | "ul" | "ol" | "header" | "footer" | "nav" | "main" => {
                        text.boundary("\n\n");
                        stack.push(Visit::Close("\n\n"));
                    }
                    _ if hint.block => {
                        text.boundary("\n");
                        stack.push(Visit::Close("\n"));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        stack.extend(
            node.children
                .borrow()
                .iter()
                .rev()
                .cloned()
                .map(|child| Visit::Open(child, verbatim)),
        );
    }
    text.out
}
