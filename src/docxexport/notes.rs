//! Semantic EPUB note destinations and their Word reference marks.

use super::{anchor, render::visible};
use crate::epub::{destination, Destination};
use roxmltree::Node;
use std::collections::{HashMap, HashSet};

const OPS: &str = "http://www.idpf.org/2007/ops";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Kind {
    Footnote,
    Endnote,
}

impl Kind {
    pub(super) fn tag(self) -> &'static str {
        match self {
            Self::Footnote => "footnote",
            Self::Endnote => "endnote",
        }
    }
}

fn has(value: Option<&str>, names: &[&str]) -> bool {
    value.is_some_and(|value| {
        value
            .split_ascii_whitespace()
            .any(|word| names.contains(&word))
    })
}

fn kind(node: Node<'_, '_>) -> Option<Kind> {
    let properties = node.attribute((OPS, "type"));
    let role = node.attribute("role");
    if has(properties, &["rearnote", "endnote"]) || has(role, &["doc-endnote"]) {
        Some(Kind::Endnote)
    } else if has(properties, &["footnote", "note"]) || has(role, &["doc-footnote"]) {
        Some(Kind::Footnote)
    } else {
        None
    }
}

pub(super) fn target(node: Node<'_, '_>, path: &str) -> Option<Destination> {
    if !node.has_tag_name("a")
        || !(has(node.attribute((OPS, "type")), &["noteref"])
            || has(node.attribute("role"), &["doc-noteref"]))
    {
        return None;
    }
    destination(path, node.attribute("href")?).filter(|target| !target.fragment.is_empty())
}

#[derive(Default)]
pub(super) struct Index {
    candidates: HashMap<Destination, Kind>,
    referenced: HashSet<Destination>,
}

impl Index {
    pub(super) fn scan(&mut self, path: &str, root: Node<'_, '_>) {
        for node in root.descendants().filter(Node::is_element) {
            if let Some(id) = anchor(node) {
                if let Some(kind) = kind(node) {
                    // A note nested in another note is left inside its parent.
                    if !node
                        .ancestors()
                        .skip(1)
                        .any(|parent| self::kind(parent).is_some())
                    {
                        self.candidates
                            .entry(Destination {
                                path: path.to_owned(),
                                fragment: id.to_owned(),
                            })
                            .or_insert(kind);
                    }
                }
            }
            if let Some(target) = target(node, path) {
                if visible(node)
                    && !node
                        .ancestors()
                        .skip(1)
                        .any(|parent| kind(parent).is_some())
                {
                    self.referenced.insert(target);
                }
            }
        }
    }

    pub(super) fn used(mut self) -> HashMap<Destination, Kind> {
        self.candidates
            .retain(|key, _| self.referenced.contains(key));
        self.candidates
    }
}

#[derive(Clone)]
pub(super) struct Reference {
    pub(super) id: usize,
    pub(super) kind: Kind,
    pub(super) label: String,
}

pub(super) fn label(node: Node<'_, '_>) -> String {
    let text: String = node
        .descendants()
        .filter(Node::is_text)
        .filter_map(|node| node.text())
        .collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
