//! Collect EPUB body fonts for the Markdown asset bundle.

use super::{destination, parse_xml, Book};
use crate::mdexport::{
    fonts::{self, FamilyList, FontRule},
    visibility::{self, Sheet},
};
use roxmltree::Node;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

struct Stylesheet {
    path: String,
    styles: Sheet,
    rules: Vec<FontRule>,
}

impl Stylesheet {
    fn new(path: &str, css: &str) -> Self {
        Self {
            path: path.to_owned(),
            styles: Sheet::parse_font_styles(css),
            rules: fonts::rules(css),
        }
    }
}

struct Stylesheets {
    declared: HashSet<String>,
    cache: HashMap<String, Option<Arc<Stylesheet>>>,
}

impl Stylesheets {
    fn linked(
        &mut self,
        book: &mut Book,
        base: &str,
        href: &str,
        active: &mut Vec<Arc<Stylesheet>>,
        ancestry: &mut HashSet<String>,
    ) {
        if ancestry.len() >= 8 || active.len() >= 128 {
            return;
        }
        let Some(target) = destination(base, href).filter(|t| t.fragment.is_empty()) else {
            return;
        };
        if !self.declared.contains(&target.path) || !ancestry.insert(target.path.clone()) {
            return;
        }
        let sheet = self
            .cache
            .entry(target.path.clone())
            .or_insert_with_key(|path| {
                let bytes = book.read_bytes_limited(path, 1 << 20).ok()?;
                Some(Arc::new(Stylesheet::new(
                    path,
                    std::str::from_utf8(&bytes).ok()?,
                )))
            })
            .clone();
        if let Some(sheet) = sheet {
            self.extend(book, sheet, active, ancestry);
        }
        ancestry.remove(&target.path);
    }

    fn extend(
        &mut self,
        book: &mut Book,
        sheet: Arc<Stylesheet>,
        active: &mut Vec<Arc<Stylesheet>>,
        ancestry: &mut HashSet<String>,
    ) {
        for rule in &sheet.rules {
            if let FontRule::Import(href) = rule {
                self.linked(book, &sheet.path, href, active, ancestry);
            }
        }
        if active.len() < 128 {
            active.push(sheet);
        }
    }

    fn for_chapter(
        &mut self,
        book: &mut Book,
        path: &str,
        root: Node<'_, '_>,
    ) -> Vec<Arc<Stylesheet>> {
        let mut active = Vec::new();
        let Some(head) = root.children().find(|node| node.has_tag_name("head")) else {
            return active;
        };
        let mut ancestry = HashSet::new();
        for node in head.children().filter(Node::is_element) {
            if node.has_attribute("disabled")
                || !node.attribute("media").is_none_or(visibility::screen_media)
            {
                continue;
            }
            if node.has_tag_name("style") {
                if let Some(css) = node.text() {
                    let sheet = Arc::new(Stylesheet::new(path, css));
                    self.extend(book, sheet, &mut active, &mut ancestry);
                }
            } else if node.has_tag_name("link")
                && node
                    .attribute("rel")
                    .is_some_and(|rel| rel.eq_ignore_ascii_case("stylesheet"))
            {
                if let Some(href) = node.attribute("href") {
                    self.linked(book, path, href, &mut active, &mut ancestry);
                }
            }
        }
        active
    }
}

// A regenerated chapter can apply its body typeface through a single div.
fn full_chapter_scope<'a, 'input>(body: Node<'a, 'input>) -> Option<Node<'a, 'input>> {
    let mut children = body.children().filter(|child| {
        child.is_element()
            || child.is_text() && child.text().is_some_and(|text| !text.trim().is_empty())
    });
    let scope = children.next()?;
    if !scope.has_tag_name("div") || children.next().is_some() {
        return None;
    }
    let number = scope.attribute("class")?.strip_prefix("bookconv-font-")?;
    number.parse::<usize>().ok().filter(|number| *number != 0)?;
    Some(scope)
}

#[derive(Default)]
pub(super) struct MarkdownFonts {
    pub(super) families: Vec<String>,
    pub(super) faces: Vec<String>,
    pub(super) files: Vec<(String, Vec<u8>)>,
    pub(super) chapters: Vec<Option<usize>>,
}

impl MarkdownFonts {
    pub(super) fn collect(
        book: &mut Book,
        chapters: &[String],
        texts: &[String],
        directory: &str,
        reserved: &mut HashSet<String>,
    ) -> Self {
        // EPUB 2 often declares the same font formats under legacy media types.
        let declared_fonts: HashSet<_> = book
            .manifest
            .iter()
            .filter(|item| {
                item.media_type.starts_with("font/")
                    || item.media_type.contains("font")
                    || item.path.rsplit_once('.').is_some_and(|(_, ext)| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "otf" | "ttf" | "woff" | "woff2"
                        )
                    })
            })
            .map(|item| item.path.clone())
            .collect();
        if declared_fonts.is_empty() {
            return Self::default();
        }
        let mut stylesheets = Stylesheets {
            declared: book
                .manifest
                .iter()
                .filter(|item| item.media_type == "text/css")
                .map(|item| item.path.clone())
                .collect(),
            cache: HashMap::new(),
        };
        let mut result = Self::default();
        let mut sources = HashMap::<String, Option<String>>::new();
        let mut written = HashSet::new();
        let mut remaining = fonts::TOTAL_LIMIT;
        for (path, text) in chapters.iter().zip(texts) {
            let family = parse_xml(text).ok().and_then(|doc| {
                let root = doc.root_element();
                let body = root.children().find(|node| node.has_tag_name("body"))?;
                let sheets = stylesheets.for_chapter(book, path, root);
                let styles = || sheets.iter().map(|sheet| &sheet.styles);
                let family = full_chapter_scope(body)
                    .and_then(|scope| visibility::font_family(scope, styles()))
                    .filter(|family| !matches!(family, FamilyList::Inherit))
                    .or_else(|| visibility::font_family(body, styles()));
                let family = match family {
                    None | Some(FamilyList::Inherit) => visibility::font_family(root, styles())?,
                    Some(family) => family,
                };
                let mut packaged = false;
                for sheet in &sheets {
                    for rule in &sheet.rules {
                        let FontRule::Face(face) = rule else { continue };
                        let face_family = face.name().to_lowercase();
                        if !family
                            .names()
                            .any(|name| name.to_lowercase() == face_family)
                        {
                            continue;
                        }
                        let css = face.css(|href| {
                            let target = destination(&sheet.path, href)
                                .filter(|target| target.fragment.is_empty())?;
                            if !declared_fonts.contains(&target.path) {
                                return None;
                            }
                            sources
                                .entry(target.path)
                                .or_insert_with_key(|path| {
                                    let mut bytes = book
                                        .read_bytes_limited(path, remaining.min(fonts::FONT_LIMIT))
                                        .ok()?;
                                    if !book.restore_font(path, &mut bytes) {
                                        return None;
                                    }
                                    let (ext, _) = fonts::media_type(&bytes)?;
                                    remaining = remaining.checked_sub(bytes.len())?;
                                    let mut index = result.files.len() + 1;
                                    let name = loop {
                                        let name = format!("bookconv-font-{index:04}.{ext}");
                                        if reserved.insert(name.clone()) {
                                            break name;
                                        }
                                        index += 1;
                                    };
                                    let url = format!("{directory}/{name}");
                                    result.files.push((name, bytes));
                                    Some(url)
                                })
                                .clone()
                        });
                        if let Some(css) = css {
                            packaged = true;
                            if written.insert(css.clone()) {
                                result.faces.push(css);
                            }
                        }
                    }
                }
                if !packaged {
                    return None;
                }
                let css = family.css();
                let index = result
                    .families
                    .iter()
                    .position(|existing| *existing == css)
                    .unwrap_or_else(|| {
                        result.families.push(css);
                        result.families.len() - 1
                    });
                Some(index + 1)
            });
            result.chapters.push(family);
        }
        result
    }
}
