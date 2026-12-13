//! Rebuild EPUB page navigation from semantic markers in the reading order.

use crate::epub::{destination, parse_xml};
use crate::publication::Part;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use roxmltree::Node;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

const XHTML: &str = "http://www.w3.org/1999/xhtml";
const OPS: &str = "http://www.idpf.org/2007/ops";
const FRAGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub(crate) struct Pages<'a> {
    pub xhtml: Cow<'a, str>,
    pub links: Vec<(String, String)>,
}

fn has_token(value: Option<&str>, token: &str) -> bool {
    value.is_some_and(|value| value.split_ascii_whitespace().any(|value| value == token))
}

fn marked(node: Node<'_, '_>) -> bool {
    node.tag_name().namespace() == Some(XHTML)
        && (has_token(node.attribute((OPS, "type")), "pagebreak")
            || has_token(node.attribute("role"), "doc-pagebreak"))
}

pub(crate) fn marker_label(node: Node<'_, '_>) -> Option<String> {
    if !marked(node) {
        return None;
    }
    let label = label(node);
    (!label.is_empty()).then_some(label)
}

fn body<'a, 'input>(tree: &'a roxmltree::Document<'input>) -> Option<Node<'a, 'input>> {
    tree.root_element()
        .children()
        .find(|node| node.has_tag_name((XHTML, "body")))
}

fn normalized(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn href(path: &str, fragment: &str) -> String {
    if fragment.is_empty() {
        return path.to_owned();
    }
    let fragment = utf8_percent_encode(fragment, FRAGMENT);
    format!("{path}#{fragment}")
}

pub(super) fn authored(parts: &[Part]) -> Vec<(String, String)> {
    let contains_navigation =
        |part: &&Part| part.xhtml.contains("page-list") || part.xhtml.contains("doc-pagelist");
    let sources = parts.iter().filter(contains_navigation);
    if sources.clone().next().is_none() {
        return Vec::new();
    }
    let spine: HashMap<_, _> = parts
        .iter()
        .map(|part| (part.name.as_str(), part))
        .collect();
    let mut anchors = HashMap::<String, HashSet<String>>::new();
    let mut links = Vec::new();
    let mut seen = HashSet::new();
    for source in sources {
        let Ok(doc) = parse_xml(&source.xhtml) else {
            continue;
        };
        let Some(content) = body(&doc) else {
            continue;
        };
        for nav in content.descendants().filter(|node| {
            node.has_tag_name((XHTML, "nav"))
                && (has_token(node.attribute((OPS, "type")), "page-list")
                    || has_token(node.attribute("role"), "doc-pagelist"))
        }) {
            for link in nav
                .descendants()
                .filter(|node| node.has_tag_name((XHTML, "a")))
            {
                let Some(target) = link
                    .attribute("href")
                    .and_then(|href| destination(&source.name, href))
                else {
                    continue;
                };
                let Some(part) = spine.get(target.path.as_str()) else {
                    continue;
                };
                if !target.fragment.is_empty() {
                    let ids = anchors.entry(target.path.clone()).or_insert_with(|| {
                        let Ok(tree) = parse_xml(&part.xhtml) else {
                            return HashSet::new();
                        };
                        body(&tree)
                            .into_iter()
                            .flat_map(|body| body.descendants())
                            .filter_map(|node| node.attribute("id").map(str::to_owned))
                            .collect()
                    });
                    if !ids.contains(&target.fragment) {
                        continue;
                    }
                }
                let text = normalized(&text(link));
                let name = if text.is_empty() { label(link) } else { text };
                let page = (name, href(&target.path, &target.fragment));
                if !page.0.is_empty() && seen.insert(page.clone()) {
                    links.push(page);
                }
            }
        }
    }
    links
}

fn text(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(Node::is_text)
        .filter_map(|child| child.text())
        .collect()
}

fn label(node: Node<'_, '_>) -> String {
    let name = ["aria-label", "title"]
        .into_iter()
        .filter_map(|name| node.attribute(name))
        .find(|text| !text.trim().is_empty());
    let content;
    let text = match name {
        Some(text) => text,
        None => {
            content = self::text(node);
            &content
        }
    };
    normalized(text)
}

pub(crate) fn collect<'a>(path: &str, xhtml: &'a str) -> Pages<'a> {
    let mut result = Pages {
        xhtml: Cow::Borrowed(xhtml),
        links: Vec::new(),
    };
    if !xhtml.contains("pagebreak") {
        return result;
    }
    let original = xhtml;
    let xhtml = original.trim_start_matches('\u{feff}');
    let prefix = original.len() - xhtml.len();
    let Ok(tree) = parse_xml(xhtml) else {
        return result;
    };
    let Some(body) = body(&tree) else {
        return result;
    };

    let reserved: HashSet<_> = tree
        .descendants()
        .filter_map(|node| node.attribute("id"))
        .collect();
    let mut visited = HashSet::new();
    let mut edits = Vec::new();
    let mut next_id = 1;
    for node in body.descendants().filter(Node::is_element) {
        let id = node.attribute("id");
        let first_target = id.is_none_or(|id| !id.trim().is_empty() && visited.insert(id));
        let Some(label) = first_target.then(|| marker_label(node)).flatten() else {
            continue;
        };
        let fragment = match id {
            Some(id) => Cow::Borrowed(id),
            None => {
                let fresh = loop {
                    let id = format!("bookconv-page-{next_id}");
                    next_id += 1;
                    if !reserved.contains(id.as_str()) {
                        break id;
                    }
                };
                let range = node.range();
                // Expanded XML entities can point into a DTD. Only edit
                // start tags stored directly in this body.
                if !body.range().contains(&range.start) || range.end > body.range().end {
                    continue;
                }
                let Some(tag) = xhtml.as_bytes()[range.clone()].strip_prefix(b"<") else {
                    continue;
                };
                let Some(name_len) = tag
                    .iter()
                    .position(|byte| byte.is_ascii_whitespace() || matches!(byte, b'/' | b'>'))
                else {
                    continue;
                };
                edits.push((
                    prefix + range.start + 1 + name_len,
                    format!(" id=\"{fresh}\""),
                ));
                Cow::Owned(fresh)
            }
        };
        let encoded = utf8_percent_encode(&fragment, FRAGMENT);
        result
            .links
            .push((label, format!("{}#{encoded}", path)));
    }
    if !edits.is_empty() {
        let mut rewritten = String::with_capacity(original.len());
        let mut from = 0;
        for (to, attr) in edits {
            rewritten.push_str(&original[from..to]);
            rewritten.push_str(&attr);
            from = to;
        }
        rewritten.push_str(&original[from..]);
        result.xhtml = Cow::Owned(rewritten);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_navigation_retains_resolving_unmarked_destinations() {
        let chapter = |name: &str, html: &str| Part {
            name: name.into(),
            xhtml: format!(r#"<html xmlns="{XHTML}" xmlns:e="{OPS}"><body>{html}</body></html>"#),
        };
        let spine = [
            chapter("start.xhtml", r#"<p id="preface">Preface</p>"#),
            chapter(
                "last.xhtml",
                r##"
                <nav e:type="page-list"><ol>
                    <li><a href="start.xhtml#preface" aria-label="Page one">i</a></li>
                    <li><a href="#last%25">2</a></li>
                    <li><a href="#missing">Skip this broken destination</a></li>
                    <li><a href="https://example.com/start.xhtml#preface">Skip this external destination</a></li>
                    <li><a href="start.xhtml#preface">i</a></li>
                </ol></nav><p id="last%">Last page</p>
            "##,
            ),
        ];
        assert_eq!(
            authored(&spine),
            [
                ("i".into(), "start.xhtml#preface".into()),
                ("2".into(), "last.xhtml#last%25".into()),
            ]
        );
    }
}
