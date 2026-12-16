//! Measure what a conversion kept, by reading the result back and counting.
//!
//! Both books are reduced to the same lists: words, headings, links, notes, and
//! so on. Everything in the original's list that is absent from the result's list
//! is reported as lost, with examples.

use crate::epub::{parse_xml, Book};
use crate::mdexport::{visibility, Prep, Styles};
use crate::util::{primary_language, readable_xhtml, resolve, text_direction};
use crate::{convert_file, Format};
use anyhow::{Context, Result};
use regex::Regex;
use roxmltree::Node;
use std::rc::Rc;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::LazyLock;

const OPS: &str = "http://www.idpf.org/2007/ops";
const MATHML: &str = "http://www.w3.org/1998/Math/MathML";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
/// Enough of a paragraph to recognise it in a list of losses.
const SAMPLE: usize = 60;

/// Everything a report counts, in the order it is shown.
const KINDS: [&str; 25] = [
    "Words",
    "Headings",
    "Contents entries",
    "Links inside the book",
    "Links to websites",
    "Pictures",
    "Picture descriptions",
    "Tables",
    "Nested tables",
    "Table cells",
    "List items",
    "Definition list entries",
    "Note references",
    "Footnotes and endnotes",
    "Equations",
    "Ruby annotations",
    "Italic words",
    "Bold words",
    "Right-to-left words",
    "Words marked as another language",
    "Print page numbers",
    "Embedded fonts",
    "Audio and video",
    "Title",
    "Authors",
];

/// How often each item of each kind occurs in a book.
#[derive(Default)]
pub struct Inventory(BTreeMap<usize, BTreeMap<String, usize>>);

/// One line of a report.
pub struct Line {
    pub kind: &'static str,
    pub original: usize,
    pub kept: usize,
    /// Up to five examples of what was lost. Empty for things without a name.
    pub lost: Vec<String>,
}

impl Inventory {
    fn add(&mut self, kind: &str, key: impl Into<String>) {
        let index = KINDS.iter().position(|name| *name == kind).expect("known kind");
        *self.0.entry(index).or_default().entry(key.into()).or_default() += 1;
    }

    /// Compare with the same book after a conversion.
    pub fn compare(&self, result: &Inventory) -> Vec<Line> {
        let none = BTreeMap::new();
        self.0
            .iter()
            .map(|(&index, items)| {
                let found = result.0.get(&index).unwrap_or(&none);
                let mut kept = 0;
                let mut missing: Vec<(usize, &str)> = Vec::new();
                for (key, &count) in items {
                    let same = count.min(found.get(key).copied().unwrap_or(0));
                    kept += same;
                    if same < count && !key.is_empty() {
                        missing.push((count - same, key));
                    }
                }
                missing.sort_by_key(|&(count, _)| std::cmp::Reverse(count));
                Line {
                    kind: KINDS[index],
                    original: items.values().sum(),
                    kept,
                    lost: missing.into_iter().take(5).map(|(_, key)| key.to_owned()).collect(),
                }
            })
            .collect()
    }

    pub fn counts(&self) -> Vec<(&'static str, usize)> {
        self.0.iter().map(|(&index, items)| (KINDS[index], items.values().sum())).collect()
    }
}

fn condensed(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(&text).into_owned();
    match text.char_indices().nth(SAMPLE) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

fn content(node: Node<'_, '_>) -> String {
    condensed(&raw_content(node))
}

fn raw_content(node: Node<'_, '_>) -> String {
    let mut text = String::new();
    for child in node.descendants() {
        if child.is_text() && !child.ancestors().take_while(|&up| up != node).any(|up| matches!(up.tag_name().name(), "rt" | "rp")) {
            text.push_str(child.text().unwrap_or(""));
        } else if child.is_element() && is_block(child.tag_name().name()) {
            text.push(' ');
        }
    }
    text
}

fn is_block(tag: &str) -> bool {
    !matches!(
        tag,
        "a" | "abbr" | "b" | "bdi" | "bdo" | "big" | "cite" | "code" | "del" | "dfn" | "em" | "font" | "i" | "ins"
            | "kbd" | "mark" | "q" | "rb" | "ruby" | "s" | "samp" | "small" | "span" | "strike" | "strong" | "sub"
            | "sup" | "time" | "tt" | "u" | "var" | "wbr"
    )
}

fn is_heading(tag: &str) -> bool {
    matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

fn is_a(node: Node<'_, '_>, types: &[&str], roles: &[&str]) -> bool {
    let has = |value: Option<&str>, names: &[&str]| {
        value.is_some_and(|value| value.split_whitespace().any(|word| names.contains(&word)))
    };
    has(node.attribute((OPS, "type")), types) || has(node.attribute("role"), roles)
}

/// What applies to the text at one point of a chapter.
#[derive(Clone, Copy, Default, PartialEq)]
struct Formatting<'a> {
    italic: bool,
    bold: bool,
    rtl: bool,
    language: Option<&'a str>,
}

struct Reader<'a> {
    inventory: &'a mut Inventory,
    book_language: String,
    /// Simple class rules, which say what is hidden.
    styles: Styles,
    emphasis: Vec<Rc<visibility::Sheet>>,
    /// Files of the chapter's book, to ignore pictures that were already missing.
    files: &'a HashMap<String, bool>,
    path: &'a str,
}

/// The text of one paragraph, with the formatting of each stretch.
#[derive(Default)]
struct Paragraph<'a> {
    text: String,
    runs: Vec<(usize, Formatting<'a>)>,
}

impl Reader<'_> {
    /// Count a finished paragraph's words. Chinese and Japanese, which do not
    /// separate words, are counted by character.
    fn finish(&mut self, paragraph: &mut Paragraph<'_>) {
        static WORD: LazyLock<Regex> = LazyLock::new(|| {
            let single = r"\p{Han}\p{Hiragana}\p{Katakana}";
            Regex::new(&format!(r"[{single}]|[[\p{{L}}\p{{N}}\p{{M}}\x{{200c}}\x{{200d}}]--[{single}]]+")).unwrap()
        });
        let normalizer = icu_normalizer::ComposingNormalizerBorrowed::new_nfc();
        for found in WORD.find_iter(&paragraph.text) {
            let word = normalizer.normalize(found.as_str());
            let run = paragraph.runs.partition_point(|&(start, _)| start <= found.start());
            let context = paragraph.runs[run - 1].1;
            for (applies, kind) in [
                (true, "Words"),
                (context.italic, "Italic words"),
                (context.bold, "Bold words"),
                (context.rtl, "Right-to-left words"),
            ] {
                if applies {
                    self.inventory.add(kind, word.as_ref());
                }
            }
            if let Some(language) = context.language.map(primary_language) {
                if !language.is_empty() && language != "und" && language != self.book_language {
                    self.inventory.add("Words marked as another language", format!("{word} ({language})"));
                }
            }
        }
        paragraph.text.clear();
        paragraph.runs.clear();
    }

    fn element(&mut self, node: Node<'_, '_>) {
        let tag = node.tag_name().name();
        let inside = |names: &[&str]| node.ancestors().skip(1).any(|up| names.contains(&up.tag_name().name()));
        if is_heading(tag) {
            let text = content(node);
            if !text.is_empty() {
                self.inventory.add("Headings", text);
            }
        }
        if is_a(node, &["footnote", "endnote", "rearnote", "note"], &["doc-footnote", "doc-endnote"]) {
            let text = raw_content(node);
            // Converters add their own numbers and return arrows around a note.
            let text = text.trim_matches(|c: char| !c.is_alphabetic());
            self.inventory.add("Footnotes and endnotes", condensed(text));
        }
        match tag {
            "a" => {
                if is_a(node, &["noteref"], &["doc-noteref"]) {
                    let label = content(node);
                    self.inventory.add("Note references", label.trim_matches(['[', ']', '(', ')']));
                } else if let Some(href) = node.attribute("href").map(str::trim) {
                    if href.contains("://") || href.starts_with("mailto:") {
                        self.inventory.add("Links to websites", href.trim_end_matches('/'));
                    } else if !href.is_empty() {
                        self.inventory.add("Links inside the book", content(node));
                    }
                }
            }
            "img" | "image" => {
                let source = node.attributes().find(|attribute| matches!(attribute.name(), "src" | "href"));
                let Some(source) = source.map(|attribute| attribute.value()) else { return };
                if source.contains("://") || !self.files.contains_key(&resolve(self.path, source)) {
                    return;
                }
                self.inventory.add("Pictures", "");
                if let Some(alt) = node.attribute("alt").map(condensed).filter(|alt| !alt.is_empty()) {
                    self.inventory.add("Picture descriptions", alt);
                }
            }
            "table" => {
                self.inventory.add("Tables", "");
                if inside(&["table"]) {
                    self.inventory.add("Nested tables", "");
                }
            }
            "td" | "th" => {
                let text = content(node);
                if !text.is_empty() {
                    self.inventory.add("Table cells", text);
                }
            }
            // A note in a list is counted as a note.
            "li" if is_a(node, &["footnote", "endnote", "rearnote", "note"], &["doc-footnote", "doc-endnote"]) => {}
            "dt" | "dd" => self.inventory.add("Definition list entries", content(node)),
            "li" => {
                let own = node.children().filter(|child| !matches!(child.tag_name().name(), "ul" | "ol" | "dl"));
                let text: String = own.map(|child| child.text().filter(|_| child.is_text()).map_or_else(|| raw_content(child), str::to_owned)).collect();
                self.inventory.add("List items", condensed(&text));
            }
            "math" if node.tag_name().namespace() == Some(MATHML) => self.inventory.add("Equations", ""),
            "rt" => {
                let text = content(node);
                if !text.is_empty() {
                    self.inventory.add("Ruby annotations", text);
                }
            }
            "audio" | "video" => self.inventory.add("Audio and video", ""),
            _ => {}
        }
        if is_a(node, &["pagebreak"], &["doc-pagebreak"]) {
            let label = ["title", "aria-label"].iter().find_map(|name| node.attribute(*name)).map(condensed);
            let label = label.filter(|label| !label.is_empty()).unwrap_or_else(|| content(node));
            self.inventory.add("Print page numbers", label);
        }
    }

    fn chapter(&mut self, root: Node<'_, '_>) {
        enum Step<'a, 'input> {
            Open(Node<'a, 'input>, Formatting<'a>),
            /// The end of a block, which also ends a word.
            Break,
        }
        let mut paragraph = Paragraph::default();
        let mut steps = vec![Step::Open(root, Formatting::default())];
        while let Some(step) = steps.pop() {
            let (node, mut context) = match step {
                Step::Open(node, context) => (node, context),
                Step::Break => {
                    self.finish(&mut paragraph);
                    continue;
                }
            };
            if let Some(text) = node.text().filter(|_| node.is_text()) {
                if !text.is_empty() {
                    if paragraph.runs.last().map(|run| run.1) != Some(context) {
                        paragraph.runs.push((paragraph.text.len(), context));
                    }
                    // Soft hyphens are invisible and may be dropped or kept.
                    paragraph.text.extend(text.chars().filter(|&c| c != '\u{ad}'));
                }
                continue;
            }
            if !node.is_element() {
                // The document itself only leads to its root element.
                if node.is_root() {
                    steps.push(Step::Open(node.document().root_element(), context));
                }
                continue;
            }
            let tag = node.tag_name().name();
            if matches!(tag, "head" | "script" | "style" | "template" | "rp" | "desc" | "title" | "metadata") {
                continue;
            }
            let hint = self.styles.lookup(tag, node.attribute("class"), node.attribute("style"));
            if hint.hidden || node.attribute("hidden").is_some() {
                continue;
            }
            self.element(node);
            // Their text belongs to the annotation or equation, not to the prose.
            if matches!(tag, "rt" | "math") {
                continue;
            }
            let [bold, italic] = visibility::emphasis(node, self.emphasis.iter().map(Rc::as_ref));
            context.italic = italic.unwrap_or(context.italic || matches!(tag, "i" | "em" | "cite" | "dfn" | "var"));
            context.bold = bold.unwrap_or(context.bold || matches!(tag, "b" | "strong" | "th") || is_heading(tag));
            match node.attribute("dir").and_then(text_direction) {
                Some("rtl") => context.rtl = true,
                Some("ltr") => context.rtl = false,
                _ => {}
            }
            if let Some(language) = node.attribute((XML, "lang")).or_else(|| node.attribute("lang")) {
                context.language = Some(language);
            }
            let block = is_block(tag);
            if block {
                self.finish(&mut paragraph);
                steps.push(Step::Break);
            }
            let first = steps.len();
            steps.extend(node.children().map(|child| Step::Open(child, context)));
            steps[first..].reverse();
        }
        self.finish(&mut paragraph);
    }
}

/// Count the contents of an EPUB or KEPUB.
pub fn inventory(path: &Path) -> Result<Inventory> {
    let mut book = Book::open(path)?;
    let mut inventory = Inventory::default();
    if let Some(title) = &book.title {
        inventory.add("Title", condensed(title));
    }
    for author in &book.authors {
        inventory.add("Authors", condensed(author));
    }
    for item in &book.manifest {
        let font = item.media_type.contains("font") || item.media_type.contains("opentype");
        if font && book.archive.index_for_name(&item.path).is_some() {
            inventory.add("Embedded fonts", "");
        }
    }
    let package = book.read_bytes(&book.package_path.clone())?;
    let package = crate::plain::decode(&package)?.into_owned();
    let package = parse_xml(&package)?;
    let contents = crate::htmlz::navigation(&mut book, &package, |_, _| Some(()));
    for (label, ..) in contents {
        inventory.add("Contents entries", condensed(&label));
    }

    // Converters rebuild the navigation page instead of carrying it over.
    let navigation = package
        .descendants()
        .find(|node| node.attribute("properties").is_some_and(|value| value.split_whitespace().any(|name| name == "nav")))
        .and_then(|node| node.attribute("href"))
        .map(|href| resolve(&book.package_path, href));
    let files = book.archive.file_names().map(|name| (name.to_owned(), true)).collect();
    let book_language = primary_language(book.language.as_deref().unwrap_or(""));
    let prep = Prep::new();
    let mut sheets: HashMap<String, Option<(String, Rc<visibility::Sheet>)>> = HashMap::new();
    for index in book.spine.clone() {
        let item = &book.manifest[index];
        let (path, kind) = (item.path.clone(), item.media_type.clone());
        if Some(&path) == navigation.as_ref() {
            continue;
        }
        if kind.starts_with("image/") && kind != "image/svg+xml" {
            inventory.add("Pictures", "");
            continue;
        }
        let Ok(bytes) = book.read_bytes(&path) else { continue };
        let text = crate::plain::decode(&bytes).with_context(|| format!("cannot decode {path}"))?;
        anyhow::ensure!(!crate::mobi::xhtml::is_hostile(&text), "chapter {path} is damaged (its markup is nested too deeply)");
        let mut styles = Styles::default();
        let mut emphasis = Vec::new();
        for href in prep.linked_css(&text) {
            let sheet = sheets.entry(resolve(&path, &href)).or_insert_with_key(|sheet| {
                let css = String::from_utf8_lossy(&book.read_bytes(sheet).ok()?).into_owned();
                let emphasis = Rc::new(visibility::Sheet::parse_emphasis(&css));
                Some((css, emphasis))
            });
            if let Some((css, sheet)) = sheet {
                styles.add_css(css);
                emphasis.push(Rc::clone(sheet));
            }
        }
        for css in prep.embedded_css(&text) {
            styles.add_css(css);
            emphasis.push(Rc::new(visibility::Sheet::parse_emphasis(css)));
        }
        let markup = readable_xhtml(&text);
        let document = parse_xml(markup.markup()).with_context(|| format!("cannot read chapter {path}"))?;
        let mut reader = Reader {
            inventory: &mut inventory,
            book_language: book_language.clone(),
            styles,
            emphasis,
            files: &files,
            path: &path,
        };
        reader.chapter(document.root());
    }
    Ok(inventory)
}

/// Read any supported book as an EPUB, converting it in `folder` if needed.
fn as_epub(path: &Path, folder: &Path) -> Result<Inventory> {
    match Format::from_path(path) {
        Some(Format::Epub | Format::Kepub) => inventory(path),
        _ => {
            let epub = folder.join("book.epub");
            convert_file(path, &epub, &Default::default())?;
            inventory(&epub)
        }
    }
}

/// Compare a finished conversion with its source.
///
/// Anything that is not an EPUB is read back through Bookconv's own importer, so
/// a loss here can come from writing the file or from reading it again.
pub fn compare(original: &Path, result: &Path) -> Result<Vec<Line>> {
    let folder = tempfile::Builder::new().prefix("bookconv-").tempdir().context("cannot create a temporary folder")?;
    let (first, second) = (folder.path().join("original"), folder.path().join("result"));
    std::fs::create_dir(&first)?;
    std::fs::create_dir(&second)?;
    let original = as_epub(original, &first).with_context(|| format!("cannot examine {}", original.display()))?;
    let result = as_epub(result, &second).with_context(|| format!("cannot read back {}", result.display()))?;
    Ok(original.compare(&result))
}
