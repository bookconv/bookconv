//! Collect EPUB text fonts for the Markdown asset bundle.

use super::{destination, parse_xml, Book};
use crate::mdexport::{
    fonts::{self, FamilyList, FontRule},
    visibility::{self, Sheet},
};
use cssparser::serialize_string;
use roxmltree::Node;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

struct Stylesheet {
    path: String,
    styles: Sheet,
    rules: Vec<FontRule>,
}

impl Stylesheet {
    fn new(path: &str, css: &str) -> Self {
        let css = css.trim_start_matches('\u{feff}');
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

#[derive(Clone, PartialEq, Eq)]
struct Typeface {
    css: Arc<str>,
    embedded: bool,
}

type Appearance = fonts::Appearance<String>;

fn applied_appearance(
    node: Node<'_, '_>,
    mut inherited: Appearance,
    values: Appearance,
) -> Appearance {
    let tag = node.tag_name().name();
    let native = [
        matches!(
            tag,
            "b" | "strong" | "th" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        ),
        matches!(tag, "i" | "em" | "cite" | "dfn" | "var" | "address"),
        false,
    ];
    for ((inherited, value), native) in inherited.iter_mut().zip(values).zip(native) {
        match value {
            Some(value) if value != "inherit" => *inherited = Some(value),
            None if native => *inherited = None,
            _ => {}
        }
    }
    inherited
}

#[derive(Default)]
pub(super) struct MarkdownFonts {
    pub(super) families: Vec<String>,
    pub(super) faces: Vec<String>,
    pub(super) files: Vec<(String, Vec<u8>)>,
    pub(super) chapters: Vec<Option<usize>>,
}

struct Assets<'a> {
    book: &'a mut Book,
    declared: HashSet<String>,
    directory: &'a str,
    reserved: &'a mut HashSet<String>,
    sources: HashMap<String, Option<String>>,
    aliases: HashMap<Vec<String>, String>,
    remaining: usize,
    result: MarkdownFonts,
}

impl Assets<'_> {
    fn source(&mut self, base: &str, href: &str) -> Option<String> {
        let target = destination(base, href).filter(|target| target.fragment.is_empty())?;
        if !self.declared.contains(&target.path) {
            return None;
        }
        self.sources
            .entry(target.path)
            .or_insert_with_key(|path| {
                let mut bytes = self
                    .book
                    .read_bytes_limited(path, self.remaining.min(fonts::FONT_LIMIT))
                    .ok()?;
                if !self.book.restore_font(path, &mut bytes) {
                    return None;
                }
                let (ext, _) = fonts::media_type(&bytes)?;
                self.remaining = self.remaining.checked_sub(bytes.len())?;
                let mut index = self.result.files.len() + 1;
                let name = loop {
                    let name = format!("bookconv-font-{index:04}.{ext}");
                    if self.reserved.insert(name.clone()) {
                        break name;
                    }
                    index += 1;
                };
                let url = format!("{}/{name}", self.directory);
                self.result.files.push((name, bytes));
                Some(url)
            })
            .clone()
    }

    fn typeface(&mut self, family: &FamilyList, sheets: &[Arc<Stylesheet>]) -> Typeface {
        let mut aliases = HashMap::new();
        for name in family.names() {
            let lower = name.to_lowercase();
            if aliases.contains_key(&lower) {
                continue;
            }
            let mut sources = Vec::new();
            for sheet in sheets {
                for rule in &sheet.rules {
                    if let FontRule::Face(face) = rule {
                        if face.name().to_lowercase() == lower {
                            sources.extend(face.sources_css(|href| self.source(&sheet.path, href)));
                        }
                    }
                }
            }
            if sources.is_empty() {
                continue;
            }
            // Merge identical definitions while isolating chapters that use
            // the same CSS family name for different font files or faces.
            let index = self.aliases.len() + 1;
            let alias = self
                .aliases
                .entry(sources)
                .or_insert_with_key(|sources| {
                    let alias = format!("Bookconv Embedded {index}");
                    let mut prefix = String::from("@font-face{font-family:");
                    serialize_string(&alias, &mut prefix).unwrap();
                    self.result
                        .faces
                        .extend(sources.iter().map(|source| format!("{prefix}{source}")));
                    alias
                })
                .clone();
            aliases.insert(lower, alias);
        }
        Typeface {
            css: family
                .css_with_aliases(|name| aliases.get(&name.to_lowercase()).map(String::as_str))
                .into(),
            embedded: !aliases.is_empty(),
        }
    }

    fn family_id(&mut self, css: &str) -> usize {
        let families = &mut self.result.families;
        families
            .iter()
            .position(|existing| *existing == css)
            .unwrap_or_else(|| {
                families.push(css.to_owned());
                families.len() - 1
            })
            + 1
    }

    fn chapter(
        &mut self,
        stylesheets: &mut Stylesheets,
        path: &str,
        text: &mut String,
    ) -> Option<usize> {
        let doc = parse_xml(text).ok()?;
        let root = doc.root_element();
        let body = root.children().find(|node| node.has_tag_name("body"))?;
        let sheets = stylesheets.for_chapter(self.book, path, root);
        if !sheets.iter().any(|sheet| {
            sheet
                .rules
                .iter()
                .any(|rule| matches!(rule, FontRule::Face(_)))
        }) {
            return None;
        }
        let styles = || sheets.iter().map(|sheet| &sheet.styles);
        let scope = full_chapter_scope(body).unwrap_or(body);
        let explicit = |node| visibility::font_style(node, styles());
        let mut base_family = None;
        let mut base_style = Appearance::default();
        for ancestor in [Some(root), Some(body), (scope != body).then_some(scope)]
            .into_iter()
            .flatten()
        {
            let (family, style) = explicit(ancestor);
            if let Some(family) = family.filter(|family| !matches!(family, FamilyList::Inherit)) {
                base_family = Some(family);
            }
            base_style = applied_appearance(ancestor, base_style, style);
        }
        let base = base_family.map_or(
            Typeface {
                css: Arc::from("initial"),
                embedded: false,
            },
            |family| self.typeface(&family, &sheets),
        );
        let mut packaged = base.embedded;
        let mut replacements = Vec::new();
        let mut shells = Vec::new();
        let mut cached = HashMap::<String, Typeface>::new();
        let mut stack = vec![(scope, Some(base.clone()), base_style)];
        while let Some((node, inherited, appearance)) = stack.pop() {
            if node.is_text() {
                if let Some(face) =
                    inherited.filter(|face| *face != base || appearance.iter().any(Option::is_some))
                {
                    if node.text().is_some_and(|value| !value.trim().is_empty()) {
                        packaged |= face.embedded;
                        replacements.push((node.range(), face.css, appearance));
                    }
                }
                continue;
            }
            if !node.is_element()
                || node
                    .tag_name()
                    .namespace()
                    .is_some_and(|ns| ns != "http://www.w3.org/1999/xhtml")
                || matches!(node.tag_name().name(), "script" | "style" | "textarea")
            {
                continue;
            }
            if node.has_tag_name("span")
                && node.attributes().len() == 1
                && node.attribute("class").is_some_and(|class| {
                    class.strip_prefix(fonts::FAMILY_CLASS).is_some_and(|id| {
                        !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
                    })
                })
            {
                if let (Some(first), Some(last)) = (node.first_child(), node.last_child()) {
                    let range = node.range();
                    shells.extend([
                        range.start..first.range().start,
                        last.range().end..range.end,
                    ]);
                }
            }
            let (declared, local_appearance) = if node == scope {
                (Some(FamilyList::Inherit), Appearance::default())
            } else {
                explicit(node)
            };
            let appearance = applied_appearance(node, appearance, local_appearance);
            let applied = match declared {
                Some(FamilyList::Inherit) => inherited,
                Some(family) => Some(
                    cached
                        .entry(family.css())
                        .or_insert_with(|| self.typeface(&family, &sheets))
                        .clone(),
                ),
                // These elements have their own reader-supplied default
                // when the publication does not set a font family.
                None if matches!(
                    node.tag_name().name(),
                    "code" | "kbd" | "samp" | "tt" | "pre"
                ) =>
                {
                    None
                }
                None => inherited,
            };
            stack.extend(
                node.children()
                    .rev()
                    .map(|child| (child, applied.clone(), appearance.clone())),
            );
        }
        if !packaged {
            return None;
        }
        self.annotate(text, replacements, shells);
        (base.css.as_ref() != "initial").then(|| self.family_id(&base.css))
    }

    fn annotate(
        &mut self,
        text: &mut String,
        replacements: Vec<(Range<usize>, Arc<str>, Appearance)>,
        shells: Vec<Range<usize>>,
    ) {
        if replacements.is_empty() && shells.is_empty() {
            return;
        }
        let bom = text.len() - text.trim_start_matches('\u{feff}').len();
        let mut edits: Vec<_> = shells
            .into_iter()
            .map(|range| (range, String::new()))
            .collect();
        for (range, css, appearance) in replacements {
            let raw = &text[range.start + bom..range.end + bom];
            let content = raw.trim_ascii();
            if content.is_empty() || content.starts_with('<') {
                continue;
            }
            let first = range.start + (raw.len() - raw.trim_ascii_start().len());
            let mut declaration = css.to_string();
            for (key, value) in fonts::APPEARANCE.into_iter().zip(appearance) {
                if let Some(value) = value {
                    use std::fmt::Write;
                    write!(declaration, ";{key}:{value}").unwrap();
                }
            }
            let id = self.family_id(&declaration);
            edits.push((
                first..first + content.len(),
                format!(
                    r#"<span class="{}{id}">{content}</span>"#,
                    fonts::FAMILY_CLASS
                ),
            ));
        }
        edits.sort_unstable_by_key(|(range, _)| range.start);
        let mut out = String::with_capacity(text.len());
        let mut previous = 0;
        for (range, replacement) in edits {
            if range.start == range.end {
                continue;
            }
            out.push_str(&text[previous..range.start + bom]);
            out.push_str(&replacement);
            previous = range.end + bom;
        }
        out.push_str(&text[previous..]);
        *text = out;
    }
}

impl MarkdownFonts {
    pub(super) fn collect(
        book: &mut Book,
        chapters: &[String],
        texts: &mut [String],
        directory: &str,
        reserved: &mut HashSet<String>,
    ) -> Self {
        // EPUB 2 often declares the same font formats under legacy media types.
        let declared: HashSet<_> = book
            .manifest
            .iter()
            .filter(|item| {
                item.media_type.contains("font")
                    || item.path.rsplit_once('.').is_some_and(|(_, ext)| {
                        matches!(
                            ext.to_ascii_lowercase().as_str(),
                            "otf" | "ttf" | "woff" | "woff2"
                        )
                    })
            })
            .map(|item| item.path.clone())
            .collect();
        if declared.is_empty() {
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
        let mut assets = Assets {
            book,
            declared,
            directory,
            reserved,
            sources: HashMap::new(),
            aliases: HashMap::new(),
            remaining: fonts::TOTAL_LIMIT,
            result: Self::default(),
        };
        for (path, text) in chapters.iter().zip(texts) {
            let family = assets.chapter(&mut stylesheets, path, text);
            assets.result.chapters.push(family);
        }
        assets.result
    }
}
