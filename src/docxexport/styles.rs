//! Read the styles used by Word export.

use super::{Book, CHAPTER_LIMIT};
use crate::epub::destination;
use crate::mdexport::{list_style::Marker, pagination::Break, visibility, Backgrounds};
use roxmltree::Node;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct PageStyles {
    backgrounds: Backgrounds,
    visibility: Vec<Arc<visibility::Sheet>>,
    pagination: Vec<Arc<visibility::Sheet>>,
    has_pagination: bool,
}

impl PageStyles {
    fn apply(&mut self, sheet: &Sheet, screen: bool, print: bool) {
        if screen {
            self.backgrounds.extend(&sheet.background);
            self.visibility.push(Arc::clone(&sheet.screen));
        }
        if print {
            self.has_pagination |= sheet.print.sets_pagination();
            self.pagination.push(Arc::clone(&sheet.print));
        }
    }

    pub(super) fn page_breaks(&self, node: Node<'_, '_>, block: bool) -> [Option<Break>; 2] {
        if self.has_pagination || node.attribute("style").is_some() {
            visibility::page_breaks(node, self.pagination.iter().map(Arc::as_ref), block)
        } else {
            [None; 2]
        }
    }

    pub(super) fn marker(&self, node: Node<'_, '_>) -> Option<Marker> {
        visibility::list_marker(node, self.visibility.iter().map(Arc::as_ref))
            .or_else(|| node.attribute("type").and_then(Marker::html))
    }

    pub(super) fn drop_cap<'a, 'input>(
        &self,
        node: Node<'a, 'input>,
        path: &str,
    ) -> Option<(String, Node<'a, 'input>, &'a str)> {
        if !node.has_tag_name("span") {
            return None;
        }
        let source = self.backgrounds.source(
            "span",
            node.attribute("class"),
            node.attribute("style"),
            path,
        )?;
        let hidden = |node| visibility::hidden_with(node, self.visibility.iter().map(Arc::as_ref));
        if node.ancestors().any(hidden) {
            return None;
        }
        // Only replace a hidden textual initial. A normal span with a
        // decorative background still contains visible, editable text.
        let mut fallback = only_span(node)?;
        while let Some(child) = only_span(fallback) {
            fallback = child;
        }
        let text = only_child(fallback).filter(Node::is_text)?.text()?.trim();
        crate::plain::isolated_initial(text)?;
        fallback
            .ancestors()
            .take_while(|span| *span != node)
            .any(hidden)
            .then_some((source, fallback, text))
    }
}

fn only_child<'a, 'input>(node: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
    let mut contents = node.children().filter(|child| {
        child.is_element()
            || child.is_text() && child.text().is_some_and(|text| !text.trim().is_empty())
    });
    let child = contents.next()?;
    contents.next().is_none().then_some(child)
}

fn only_span<'a, 'input>(node: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
    only_child(node).filter(|child| child.has_tag_name("span"))
}

struct Sheet {
    background: Backgrounds,
    screen: Arc<visibility::Sheet>,
    print: Arc<visibility::Sheet>,
}

fn stylesheet(css: &str, path: &str) -> Sheet {
    let mut background = Backgrounds::default();
    background.add_css(css, path);
    Sheet {
        background,
        screen: Arc::new(visibility::Sheet::parse_with_markers(
            css,
            css.to_ascii_lowercase().contains("list-style"),
        )),
        print: Arc::new(visibility::Sheet::parse_pagination(css)),
    }
}

pub(super) struct Stylesheets {
    members: HashSet<String>,
    cached: HashMap<String, Option<Sheet>>,
}

impl Stylesheets {
    pub(super) fn new(book: &Book) -> Self {
        Self {
            members: book
                .manifest
                .iter()
                .filter(|item| item.media_type == "text/css")
                .map(|item| item.path.clone())
                .collect(),
            cached: HashMap::new(),
        }
    }

    pub(super) fn page(&mut self, root: Node<'_, '_>, path: &str, book: &mut Book) -> PageStyles {
        let mut result = PageStyles::default();
        let use_screen = root.descendants().any(|node| {
            matches!(node.tag_name().name(), "ol" | "ul")
                || node.has_tag_name("span")
                    && node
                        .parent_element()
                        .is_some_and(|parent| parent.has_tag_name("span"))
                    && only_child(node)
                        .filter(Node::is_text)
                        .and_then(|text| text.text())
                        .and_then(|text| crate::plain::isolated_initial(text.trim()))
                        .is_some()
        });
        let Some(head) = root.children().find(|node| node.has_tag_name("head")) else {
            return result;
        };
        for node in head
            .children()
            .filter(|node| !node.has_attribute("disabled"))
        {
            let media = node.attribute("media");
            let screen = use_screen && media.is_none_or(visibility::screen_media);
            let print = media.is_none_or(visibility::print_media);
            if !screen && !print {
                continue;
            }
            match node.tag_name().name() {
                "style" => {
                    if let Some(css) = node.text() {
                        result.apply(&stylesheet(css, path), screen, print);
                    }
                }
                "link"
                    if node
                        .attribute("rel")
                        .is_some_and(|rel| rel.eq_ignore_ascii_case("stylesheet")) =>
                {
                    let Some(target) = node
                        .attribute("href")
                        .and_then(|url| destination(path, url))
                        .filter(|target| self.members.contains(&target.path))
                    else {
                        continue;
                    };
                    let sheet = self.cached.entry(target.path).or_insert_with_key(|path| {
                        let bytes = book.read_bytes_limited(path, CHAPTER_LIMIT).ok()?;
                        let css = crate::plain::decode(&bytes).ok()?;
                        Some(stylesheet(&css, path))
                    });
                    if let Some(sheet) = sheet {
                        result.apply(sheet, screen, print);
                    }
                }
                _ => {}
            }
        }
        result
    }
}
