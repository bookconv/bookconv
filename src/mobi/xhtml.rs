//! Turn tag-soup HTML (as found in old MOBI files) into well-formed XHTML.

use html5ever::tendril::TendrilSink;
use html5ever::{parse_document, ParseOpts};
use markup5ever_rcdom::{Handle, NodeData, RcDom};

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];
/// Elements dropped together with everything inside them.
const DROP: &[&str] = &["guide", "reference", "title", "meta", "link", "base", "script"];

fn valid_name(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

fn push_escaped(out: &mut String, s: &str, attr: bool) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attr => out.push_str("&quot;"),
            // Characters XML 1.0 does not allow.
            '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            _ => out.push(c),
        }
    }
}

enum Step {
    Open(Handle),
    Close(String),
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
    let dom = parse_document(RcDom::default(), ParseOpts::default()).one(html.to_string());
    let mut out = String::with_capacity(html.len() + html.len() / 8);
    let Some(body) = find_body(&dom.document) else {
        return out;
    };
    let mut stack: Vec<Step> = body
        .children
        .borrow()
        .iter()
        .rev()
        .map(|c| Step::Open(c.clone()))
        .collect();

    while let Some(step) = stack.pop() {
        let node = match step {
            Step::Close(name) => {
                out.push_str("</");
                out.push_str(&name);
                out.push('>');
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
                let keep = valid_name(tag);
                let void = VOID.contains(&tag);
                if keep {
                    out.push('<');
                    out.push_str(tag);
                    let mut seen: Vec<String> = Vec::new();
                    for a in attrs.borrow().iter() {
                        let an: &str = &a.name.local;
                        if !valid_name(an) || seen.iter().any(|s| s == an) {
                            continue;
                        }
                        seen.push(an.to_string());
                        out.push(' ');
                        out.push_str(an);
                        out.push_str("=\"");
                        push_escaped(&mut out, &a.value, true);
                        out.push('"');
                    }
                    if void {
                        out.push_str("/>");
                        continue;
                    }
                    out.push('>');
                    stack.push(Step::Close(tag.to_string()));
                }
                for c in node.children.borrow().iter().rev() {
                    stack.push(Step::Open(c.clone()));
                }
            }
            _ => {}
        }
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
