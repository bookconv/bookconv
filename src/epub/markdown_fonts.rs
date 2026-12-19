//! Collect EPUB text fonts for the Markdown asset bundle.

use super::{destination, parse_xml, Book};
use crate::mdexport::{
    fonts::{self, FamilyList, FontRule, Media},
    visibility::{self, Sheet},
};
use cssparser::serialize_string;
use roxmltree::Node;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::ops::Range;
use std::sync::Arc;

struct Stylesheet {
    path: String,
    styles: Sheet,
    rules: Vec<FontRule>,
    conditional: bool,
}

impl Stylesheet {
    fn new(path: &str, css: &str, media: Media) -> Self {
        let css = css.trim_start_matches('\u{feff}');
        Self {
            path: path.to_owned(),
            styles: Sheet::parse_font_styles(css, media),
            rules: fonts::rules_for_media(css, media),
            conditional: fonts::has_media_at_rules(css),
        }
    }
}

struct Stylesheets {
    declared: HashSet<String>,
    cache: HashMap<(String, Media), Option<Arc<Stylesheet>>>,
}

impl Stylesheets {
    fn linked(
        &mut self,
        book: &mut Book,
        base: &str,
        href: &str,
        active: &mut Vec<Arc<Stylesheet>>,
        ancestry: &mut HashSet<String>,
        media: Media,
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
            .entry((target.path.clone(), media))
            .or_insert_with_key(|(path, _)| {
                let bytes = book.read_bytes_limited(path, 1 << 20).ok()?;
                Some(Arc::new(Stylesheet::new(
                    path,
                    std::str::from_utf8(&bytes).ok()?,
                    media,
                )))
            })
            .clone();
        if let Some(sheet) = sheet {
            self.extend(book, sheet, active, ancestry, media);
        }
        ancestry.remove(&target.path);
    }

    fn extend(
        &mut self,
        book: &mut Book,
        sheet: Arc<Stylesheet>,
        active: &mut Vec<Arc<Stylesheet>>,
        ancestry: &mut HashSet<String>,
        media: Media,
    ) {
        for rule in &sheet.rules {
            if let FontRule::Import(href) = rule {
                self.linked(book, &sheet.path, href, active, ancestry, media);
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
        media: Media,
    ) -> (Vec<Arc<Stylesheet>>, bool) {
        let mut active = Vec::new();
        let Some(head) = root.children().find(|node| node.has_tag_name("head")) else {
            return (active, false);
        };
        let mut conditional = false;
        let mut ancestry = HashSet::new();
        for node in head.children().filter(Node::is_element) {
            if node.has_attribute("disabled") || !matches!(node.tag_name().name(), "link" | "style")
            {
                continue;
            }
            if let Some(query) = node.attribute("media") {
                conditional |= Media::Print.matches(query) != Media::Screen.matches(query);
                if !media.matches(query) {
                    continue;
                }
            }
            if node.has_tag_name("style") {
                if let Some(css) = node.text() {
                    let sheet = Arc::new(Stylesheet::new(path, css, media));
                    self.extend(book, sheet, &mut active, &mut ancestry, media);
                }
            } else if node.has_tag_name("link")
                && node
                    .attribute("rel")
                    .is_some_and(|rel| rel.eq_ignore_ascii_case("stylesheet"))
            {
                if let Some(href) = node.attribute("href") {
                    self.linked(book, path, href, &mut active, &mut ancestry, media);
                }
            }
        }
        conditional |= active.iter().any(|sheet| sheet.conditional);
        (active, conditional)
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
    let number = scope.attribute("class")?.strip_prefix("pagemink-font-")?;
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

#[derive(Clone)]
struct Run {
    face: Option<Typeface>,
    overrides_monospace: bool,
    appearance: Appearance,
}

impl Run {
    fn css(&self) -> String {
        // Elements such as code and pre have their own reader-supplied family.
        let mut css = self
            .face
            .as_ref()
            .map_or("monospace", |face| &face.css)
            .to_owned();
        for (key, value) in fonts::APPEARANCE.into_iter().zip(&self.appearance) {
            if let Some(value) = value {
                write!(css, ";{key}:{value}").unwrap();
            }
        }
        css
    }

    fn uses_font(&self) -> bool {
        self.face.as_ref().is_some_and(|face| face.embedded)
    }
}

struct ChapterStyle<'a> {
    sheets: &'a [Arc<Stylesheet>],
    base: Typeface,
    cached: HashMap<String, Typeface>,
}

impl ChapterStyle<'_> {
    fn explicit(&self, node: Node<'_, '_>) -> (Option<FamilyList>, Appearance) {
        visibility::font_style(node, self.sheets.iter().map(|sheet| &sheet.styles))
    }

    fn apply(&mut self, assets: &mut Assets<'_>, node: Node<'_, '_>, run: Run) -> Run {
        let (declared, local_appearance) = self.explicit(node);
        let monospace = matches!(
            node.tag_name().name(),
            "code" | "kbd" | "samp" | "tt" | "pre"
        );
        let overrides_monospace = if monospace {
            declared.is_some()
        } else {
            run.overrides_monospace
        };
        let face = match declared {
            Some(FamilyList::Inherit) => run.face,
            Some(family) => Some(
                self.cached
                    .entry(family.css())
                    .or_insert_with(|| assets.typeface(&family, self.sheets))
                    .clone(),
            ),
            None if monospace => None,
            None => run.face,
        };
        Run {
            face,
            overrides_monospace,
            appearance: applied_appearance(node, run.appearance, local_appearance),
        }
    }

    fn needs_annotation(&self, run: &Run) -> bool {
        run.face.as_ref().is_some_and(|face| {
            *face != self.base
                || run.overrides_monospace
                || run.appearance.iter().any(Option::is_some)
        })
    }
}

#[derive(Default)]
pub(super) struct MarkdownFonts {
    pub(super) families: Vec<String>,
    pub(super) print_families: Vec<String>,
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
    family_ids: HashMap<(String, Option<String>), usize>,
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
                    let name = format!("pagemink-font-{index:04}.{ext}");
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
                    let alias = format!("PageMink Embedded {index}");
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

    fn family_id(&mut self, screen: String, print: Option<String>) -> usize {
        let print = print.filter(|print| *print != screen);
        *self
            .family_ids
            .entry((screen, print))
            .or_insert_with_key(|(screen, print)| {
                self.result.families.push(screen.clone());
                let id = self.result.families.len();
                if let Some(print) = print {
                    self.result.print_families.push(format!("{id}:{print}"));
                }
                id
            })
    }

    fn chapter_style<'a, 'doc, 'input: 'doc>(
        &mut self,
        sheets: &'a [Arc<Stylesheet>],
        ancestors: impl Iterator<Item = Node<'doc, 'input>>,
    ) -> (ChapterStyle<'a>, Run) {
        let mut family = None;
        let mut appearance = Appearance::default();
        for ancestor in ancestors {
            let (local_family, local_appearance) =
                visibility::font_style(ancestor, sheets.iter().map(|sheet| &sheet.styles));
            if let Some(local_family) =
                local_family.filter(|value| !matches!(value, FamilyList::Inherit))
            {
                family = Some(local_family);
            }
            appearance = applied_appearance(ancestor, appearance, local_appearance);
        }
        let base = family.map_or(
            Typeface {
                css: Arc::from("initial"),
                embedded: false,
            },
            |family| self.typeface(&family, sheets),
        );
        let run = Run {
            face: Some(base.clone()),
            overrides_monospace: false,
            appearance,
        };
        (
            ChapterStyle {
                sheets,
                base,
                cached: HashMap::new(),
            },
            run,
        )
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
        let (sheets, conditional) = stylesheets.for_chapter(self.book, path, root, Media::Screen);
        let print_sheets = conditional.then(|| {
            stylesheets
                .for_chapter(self.book, path, root, Media::Print)
                .0
        });
        if !sheets
            .iter()
            .chain(print_sheets.iter().flatten())
            .any(|sheet| {
                sheet
                    .rules
                    .iter()
                    .any(|rule| matches!(rule, FontRule::Face(_)))
            })
        {
            return None;
        }
        let scope = full_chapter_scope(body).unwrap_or(body);
        let ancestors = || {
            [Some(root), Some(body), (scope != body).then_some(scope)]
                .into_iter()
                .flatten()
        };
        let (mut screen, initial) = self.chapter_style(&sheets, ancestors());
        let (mut print, initial_print) = print_sheets
            .as_ref()
            .map(|sheets| self.chapter_style(sheets, ancestors()))
            .unzip();
        let mut packaged =
            initial.uses_font() || initial_print.as_ref().is_some_and(Run::uses_font);
        let mut replacements = Vec::new();
        let mut shells = Vec::new();
        let mut stack = vec![(scope, initial, initial_print)];
        while let Some((node, run, print_run)) = stack.pop() {
            if node.is_text() {
                let print_differs_from_base = print
                    .as_ref()
                    .zip(print_run.as_ref())
                    .is_some_and(|(print, run)| print.needs_annotation(run));
                if (screen.needs_annotation(&run) || print_differs_from_base)
                    && node.text().is_some_and(|value| !value.trim().is_empty())
                {
                    packaged |= run.uses_font() || print_run.as_ref().is_some_and(Run::uses_font);
                    replacements.push((node.range(), run.css(), print_run.map(|run| run.css())));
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
            let (run, print_run) = if node == scope {
                (run, print_run)
            } else {
                (
                    screen.apply(self, node, run),
                    print
                        .as_mut()
                        .zip(print_run)
                        .map(|(print, run)| print.apply(self, node, run)),
                )
            };
            stack.extend(
                node.children()
                    .rev()
                    .map(|child| (child, run.clone(), print_run.clone())),
            );
        }
        if !packaged {
            return None;
        }
        self.annotate(text, replacements, shells);
        let print_base = print.map(|print| print.base.css.to_string());
        (screen.base.css.as_ref() != "initial"
            || print_base.as_deref().is_some_and(|base| base != "initial"))
        .then(|| self.family_id(screen.base.css.to_string(), print_base))
    }

    fn annotate(
        &mut self,
        text: &mut String,
        replacements: Vec<(Range<usize>, String, Option<String>)>,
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
        for (range, screen, print) in replacements {
            let raw = &text[range.start + bom..range.end + bom];
            let content = raw.trim_ascii();
            if content.is_empty() || content.starts_with('<') {
                continue;
            }
            let first = range.start + (raw.len() - raw.trim_ascii_start().len());
            let id = self.family_id(screen, print);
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
            family_ids: HashMap::new(),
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
