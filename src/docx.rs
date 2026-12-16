//! Read the main story of a WordprocessingML document into an EPUB publication.

mod fonts;
mod math;

use crate::md2epub::Options;
use crate::publication::{Part, Publication, Resource, Style, TocEntry};
use crate::util::{resolve, primary_language, xml_escape};
use anyhow::{anyhow, ensure, Context, Result};
use roxmltree::{Document, Node, NodeId};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::{result::ZipError, ZipArchive};

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const STRICT_WORD: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const STRICT_REL: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
const MAX_XML: u64 = 32 * 1024 * 1024;
const MAX_IMAGE: u64 = 64 * 1024 * 1024;
const MAX_IMAGES: usize = 256 * 1024 * 1024;
const PAGE: &str = "document.xhtml";
const CSS: &str = "img{max-width:100%;height:auto}table{border-collapse:collapse}td,th{border:1px solid;padding:.3em}p,li{white-space:pre-wrap}";
const CAPITALIZATION_CSS: &str =
    ".bookconv-uppercase{text-transform:uppercase}.bookconv-small-caps{font-variant:small-caps}";
const PAGINATION_CSS: &str = concat!(
    ".bookconv-page-before{page-break-before:always;break-before:page}",
    ".bookconv-page-odd{page-break-before:right;break-before:recto}",
    ".bookconv-page-even{page-break-before:left;break-before:verso}",
    ".bookconv-page-inline{display:block;page-break-after:always;break-after:page}",
);

fn word(node: Node<'_, '_>, name: &str) -> bool {
    node.has_tag_name((WORD, name)) || node.has_tag_name((STRICT_WORD, name))
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|n| word(*n, name))
}

fn attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attribute((WORD, name))
        .or_else(|| node.attribute((STRICT_WORD, name)))
}

fn relation_attr<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attribute((REL, name))
        .or_else(|| node.attribute((STRICT_REL, name)))
}

fn value<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    attr(child(node, name)?, "val")
}

fn read_part(zip: &mut ZipArchive<File>, path: &str, limit: u64) -> Result<Option<Vec<u8>>> {
    let part = match zip.by_name(path) {
        Ok(part) => part,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("cannot open DOCX part {path}")),
    };
    ensure!(
        part.size() <= limit,
        "DOCX part exceeds its size limit: {path}"
    );
    let mut bytes = Vec::new();
    part.take(limit + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("cannot read DOCX part {path}"))?;
    ensure!(
        bytes.len() as u64 <= limit,
        "DOCX part exceeds its size limit: {path}"
    );
    Ok(Some(bytes))
}

fn xml_part(zip: &mut ZipArchive<File>, path: &str) -> Result<Option<String>> {
    read_part(zip, path, MAX_XML)?
        .map(|bytes| {
            if let Some((little, body)) = bytes
                .strip_prefix(&[0xff, 0xfe])
                .map(|b| (true, b))
                .or_else(|| bytes.strip_prefix(&[0xfe, 0xff]).map(|b| (false, b)))
            {
                ensure!(body.len() % 2 == 0, "invalid UTF-16 in DOCX part {path}");
                let words: Vec<_> = body
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&pair| {
                        if little {
                            u16::from_le_bytes(pair)
                        } else {
                            u16::from_be_bytes(pair)
                        }
                    })
                    .collect();
                String::from_utf16(&words)
                    .with_context(|| format!("invalid UTF-16 in DOCX part {path}"))
            } else {
                String::from_utf8(bytes)
                    .with_context(|| format!("invalid UTF-8 in DOCX part {path}"))
            }
        })
        .transpose()
}

#[derive(Default)]
struct Relationship {
    kind: String,
    target: String,
    external: bool,
}

type Relations = HashMap<String, Relationship>;

fn relations(zip: &mut ZipArchive<File>, owner: &str) -> Result<Relations> {
    let path = if let Some((directory, file)) = owner.rsplit_once('/') {
        format!("{directory}/_rels/{file}.rels")
    } else {
        format!("_rels/{owner}.rels")
    };
    let Some(xml) = xml_part(zip, &path)? else {
        return Ok(Relations::new());
    };
    let doc =
        Document::parse(&xml).with_context(|| format!("invalid DOCX relationships: {path}"))?;
    Ok(doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("Relationship"))
        .filter_map(|n| {
            let kind = n.attribute("Type")?.rsplit('/').next()?.to_owned();
            let external = n.attribute("TargetMode") == Some("External");
            let target = n.attribute("Target")?;
            let target = if external {
                target.to_owned()
            } else {
                resolve(owner, target)
            };
            Some((
                n.attribute("Id")?.to_owned(),
                Relationship {
                    kind,
                    target,
                    external,
                },
            ))
        })
        .collect())
}

fn relationship_part<'a>(rels: &'a Relations, kind: &str) -> Option<&'a str> {
    rels.values()
        .find(|relationship| relationship.kind == kind && !relationship.external)
        .map(|relationship| relationship.target.as_str())
}

fn related_xml(zip: &mut ZipArchive<File>, rels: &Relations, kind: &str) -> Result<Option<String>> {
    relationship_part(rels, kind)
        .map(|target| xml_part(zip, target))
        .transpose()
        .map(Option::flatten)
}

fn toggle(properties: Node<'_, '_>, name: &str) -> Option<bool> {
    child(properties, name)
        .map(|node| !matches!(attr(node, "val"), Some("0" | "false" | "off" | "none")))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PageStart {
    Next,
    Odd,
    Even,
}

impl PageStart {
    fn attr(self) -> &'static str {
        match self {
            Self::Next => r#" class="bookconv-page-before""#,
            Self::Odd => r#" class="bookconv-page-odd""#,
            Self::Even => r#" class="bookconv-page-even""#,
        }
    }
}

fn page_start_attr(out: &mut String, page_start: Option<PageStart>) {
    if let Some(page_start) = page_start {
        out.push_str(page_start.attr());
    }
}

fn block_wrapper(node: Node<'_, '_>) -> bool {
    ["sdt", "sdtContent", "customXml", "ins", "moveTo"]
        .iter()
        .any(|tag| word(node, tag))
}

// Word shares one boundary when an empty section terminator follows a
// standalone manual break and the next section starts on the next page.
fn manual_break_before_empty_section_end(paragraph: Node<'_, '_>) -> bool {
    if paragraph
        .children()
        .filter(Node::is_element)
        .any(|node| !word(node, "pPr"))
    {
        return false;
    }
    let Some(previous) = paragraph
        .prev_sibling_element()
        .filter(|node| word(*node, "p"))
    else {
        return false;
    };
    let mut content = previous
        .children()
        .filter(Node::is_element)
        .filter(|node| !word(*node, "pPr"));
    let Some(run) = content.next().filter(|node| word(*node, "r")) else {
        return false;
    };
    if content.next().is_some() {
        return false;
    }
    let mut run_content = run
        .children()
        .filter(Node::is_element)
        .filter(|node| !word(*node, "rPr"));
    run_content
        .next()
        .is_some_and(|node| word(node, "br") && attr(node, "type") == Some("page"))
        && run_content.next().is_none()
}

fn section_page_starts(body: Node<'_, '_>) -> HashMap<NodeId, PageStart> {
    let mut starts = HashMap::new();
    let mut previous_end = None;
    let boundaries = body
        .descendants()
        .filter(|node| word(*node, "p"))
        .filter_map(|node| {
            let properties = child(child(node, "pPr")?, "sectPr")?;
            node.ancestors()
                .skip(1)
                .take_while(|ancestor| *ancestor != body)
                .all(block_wrapper)
                .then_some((Some(node), Some(properties)))
        })
        .chain(std::iter::once((None, child(body, "sectPr"))));
    // Section properties sit at the end of the section they describe.
    // Its start type applies after the preceding section's last paragraph.
    for (end, properties) in boundaries {
        let start = match properties.and_then(|p| value(p, "type")) {
            Some("continuous" | "nextColumn") => None,
            Some("oddPage") => Some(PageStart::Odd),
            Some("evenPage") => Some(PageStart::Even),
            _ => Some(PageStart::Next),
        };
        if let (Some(paragraph), Some(start)) = (previous_end, start) {
            if start != PageStart::Next || !manual_break_before_empty_section_end(paragraph) {
                starts.insert(paragraph.id(), start);
            }
        }
        previous_end = end;
    }
    starts
}

fn direction_attr(out: &mut String, rtl: Option<bool>) {
    if let Some(rtl) = rtl {
        out.push_str(if rtl {
            r#" dir="rtl""#
        } else {
            r#" dir="ltr""#
        });
    }
}

fn visual_rtl_table(node: Node<'_, '_>) -> bool {
    word(node, "tbl")
        && child(node, "tblPr").and_then(|properties| toggle(properties, "bidiVisual"))
            == Some(true)
}

#[derive(Default, Clone, Copy)]
struct RunStyle<'a> {
    fonts: fonts::Slots<'a>,
    bold: Option<bool>,
    italic: Option<bool>,
    strike: Option<bool>,
    underline: Option<bool>,
    vertical: Option<&'static str>,
    rtl: Option<bool>,
    uppercase: Option<bool>,
    small_caps: Option<bool>,
    /// The paragraph already runs right to left, so its runs need no mark.
    in_rtl_paragraph: bool,
}

impl<'a> RunStyle<'a> {
    fn from_xml(properties: Node<'a, '_>) -> Self {
        Self {
            fonts: fonts::Slots::read(properties),
            bold: toggle(properties, "b"),
            italic: toggle(properties, "i"),
            strike: toggle(properties, "strike"),
            underline: toggle(properties, "u"),
            rtl: toggle(properties, "rtl"),
            in_rtl_paragraph: false,
            uppercase: toggle(properties, "caps"),
            small_caps: toggle(properties, "smallCaps"),
            vertical: match value(properties, "vertAlign") {
                Some("superscript") => Some("sup"),
                Some("subscript") => Some("sub"),
                Some("baseline") => Some(""),
                _ => None,
            },
        }
    }

    fn overlay(self, next: Self) -> Self {
        Self {
            fonts: self.fonts.overlay(next.fonts),
            bold: next.bold.or(self.bold),
            italic: next.italic.or(self.italic),
            strike: next.strike.or(self.strike),
            underline: next.underline.or(self.underline),
            rtl: next.rtl.or(self.rtl),
            in_rtl_paragraph: self.in_rtl_paragraph,
            uppercase: next.uppercase.or(self.uppercase),
            small_caps: next.small_caps.or(self.small_caps),
            vertical: next.vertical.or(self.vertical),
        }
    }

    fn apply_style(self, next: Self) -> Self {
        // An enabled toggle in a named style flips the inherited value.
        // Direct run formatting uses overlay and sets the absolute value.
        let toggle_style = |inherited, next| {
            if next == Some(true) {
                Some(inherited != Some(true))
            } else {
                inherited
            }
        };
        Self {
            uppercase: toggle_style(self.uppercase, next.uppercase),
            small_caps: toggle_style(self.small_caps, next.small_caps),
            ..self.overlay(next)
        }
    }

    fn capitalization_class(self) -> Option<&'static str> {
        if self.uppercase == Some(true) {
            Some("bookconv-uppercase")
        } else if self.small_caps == Some(true) {
            Some("bookconv-small-caps")
        } else {
            None
        }
    }

    fn tags(self) -> impl DoubleEndedIterator<Item = &'static str> {
        [
            self.bold.unwrap_or(false).then_some("strong"),
            self.italic.unwrap_or(false).then_some("em"),
            self.strike.unwrap_or(false).then_some("s"),
            self.underline.unwrap_or(false).then_some("u"),
            self.vertical.filter(|tag| !tag.is_empty()),
        ]
        .into_iter()
        .flatten()
    }
}

#[derive(Clone, Copy, Default)]
struct ParagraphStyle {
    heading: Option<usize>,
    numbering: Option<u32>,
    level: Option<usize>,
    bidi: Option<bool>,
    page_break_before: Option<bool>,
}

impl ParagraphStyle {
    fn from_xml(properties: Node<'_, '_>) -> Self {
        let numbering = child(properties, "numPr");
        Self {
            bidi: toggle(properties, "bidi"),
            page_break_before: toggle(properties, "pageBreakBefore"),
            heading: value(properties, "outlineLvl").and_then(|x| x.parse::<usize>().ok()),
            numbering: numbering
                .and_then(|n| value(n, "numId"))
                .and_then(|x| x.parse().ok()),
            level: numbering
                .and_then(|n| value(n, "ilvl"))
                .and_then(|x| x.parse().ok())
                .filter(|level| *level < 9),
        }
    }

    fn overlay(self, next: Self) -> Self {
        Self {
            bidi: next.bidi.or(self.bidi),
            page_break_before: next.page_break_before.or(self.page_break_before),
            heading: next.heading.or(self.heading),
            numbering: next.numbering.or(self.numbering),
            level: next.level.or(self.level),
        }
    }
}

#[derive(Default)]
struct StyleDefinition<'a> {
    parent: Option<&'a str>,
    paragraph: ParagraphStyle,
    run: RunStyle<'a>,
}

struct WordStyles<'a> {
    styles: HashMap<&'a str, StyleDefinition<'a>>,
    default_paragraph_style: Option<&'a str>,
    paragraph_default: ParagraphStyle,
    run_default: RunStyle<'a>,
    language: Option<&'a str>,
}

impl<'a> WordStyles<'a> {
    fn read(doc: Option<&'a Document<'_>>) -> Self {
        let mut result = Self {
            styles: HashMap::new(),
            default_paragraph_style: None,
            paragraph_default: ParagraphStyle::default(),
            run_default: RunStyle::default(),
            language: None,
        };
        if let Some(doc) = doc {
            let root = doc.root_element();
            if let Some(defaults) = child(root, "docDefaults") {
                if let Some(run) = child(defaults, "rPrDefault").and_then(|node| child(node, "rPr"))
                {
                    result.run_default = RunStyle::from_xml(run);
                    result.language = child(run, "lang").and_then(|node| attr(node, "val"));
                }
                if let Some(para) =
                    child(defaults, "pPrDefault").and_then(|node| child(node, "pPr"))
                {
                    result.paragraph_default = ParagraphStyle::from_xml(para);
                }
            }
            for style in root.children().filter(|node| word(*node, "style")) {
                if let Some(id) = attr(style, "styleId") {
                    if attr(style, "type") == Some("paragraph")
                        && matches!(attr(style, "default"), Some("1" | "true" | "on"))
                    {
                        result.default_paragraph_style = Some(id);
                    }
                    let mut paragraph = child(style, "pPr")
                        .map(ParagraphStyle::from_xml)
                        .unwrap_or_default();
                    if paragraph.heading.is_none() {
                        paragraph.heading = heading_name(value(style, "name").unwrap_or(id));
                    }
                    result.styles.insert(
                        id,
                        StyleDefinition {
                            parent: value(style, "basedOn"),
                            paragraph,
                            run: child(style, "rPr")
                                .map(RunStyle::from_xml)
                                .unwrap_or_default(),
                        },
                    );
                }
            }
        }
        result
    }

    fn chain(&self, id: Option<&str>) -> Vec<&StyleDefinition<'a>> {
        let mut result = Vec::new();
        let mut current = id;
        // A bound also handles malformed style inheritance cycles.
        for _ in 0..32 {
            let Some(style) = current.and_then(|id| self.styles.get(id)) else {
                break;
            };
            result.push(style);
            current = style.parent;
        }
        result
    }

    fn paragraph(&self, node: Node<'_, '_>) -> (ParagraphStyle, RunStyle<'a>) {
        let mut paragraph = self.paragraph_default;
        let mut run = self.run_default;
        let properties = child(node, "pPr");
        let id = properties.and_then(|p| value(p, "pStyle"));
        let chain = self.chain(id.or(self.default_paragraph_style));
        if chain.is_empty() {
            paragraph.heading = id.and_then(heading_name).or(paragraph.heading);
        }
        for style in chain.into_iter().rev() {
            paragraph = paragraph.overlay(style.paragraph);
            run = run.apply_style(style.run);
        }
        if let Some(properties) = properties {
            paragraph = paragraph.overlay(ParagraphStyle::from_xml(properties));
        }
        (paragraph, run)
    }
}

fn heading_name(style: &str) -> Option<usize> {
    let style = style.to_ascii_lowercase();
    let number = style
        .strip_prefix("heading")?
        .trim()
        .parse::<usize>()
        .ok()?;
    (1..=9).contains(&number).then(|| number - 1)
}

#[derive(Clone, Copy)]
struct ListLevel {
    tag: &'static str,
    start: u32,
    marker: Option<char>,
}

type Numbering = HashMap<(u32, usize), ListLevel>;

fn list_level(node: Node<'_, '_>) -> Option<ListLevel> {
    let format = value(node, "numFmt")?;
    let marker = match format {
        "lowerLetter" => Some('a'),
        "upperLetter" => Some('A'),
        "lowerRoman" => Some('i'),
        "upperRoman" => Some('I'),
        _ => None,
    };
    Some(ListLevel {
        tag: if matches!(format, "bullet" | "none") {
            "ul"
        } else {
            "ol"
        },
        start: value(node, "start")
            .and_then(|x| x.parse().ok())
            .unwrap_or(1),
        marker,
    })
}

fn numbering(doc: Option<&Document<'_>>) -> Numbering {
    let Some(doc) = doc else {
        return Numbering::new();
    };
    let root = doc.root_element();
    let mut abstracts: HashMap<u32, HashMap<usize, ListLevel>> = HashMap::new();
    for abstract_num in root.children().filter(|n| word(*n, "abstractNum")) {
        let Some(id) = attr(abstract_num, "abstractNumId").and_then(|n| n.parse().ok()) else {
            continue;
        };
        let levels = abstract_num
            .children()
            .filter(|n| word(*n, "lvl"))
            .filter_map(|n| Some((attr(n, "ilvl")?.parse().ok()?, list_level(n)?)))
            .collect();
        abstracts.insert(id, levels);
    }
    let mut result = Numbering::new();
    for num in root.children().filter(|n| word(*n, "num")) {
        let Some(id) = attr(num, "numId").and_then(|n| n.parse().ok()) else {
            continue;
        };
        let Some(abstract_id) = value(num, "abstractNumId").and_then(|n| n.parse().ok()) else {
            continue;
        };
        let Some(levels) = abstracts.get(&abstract_id) else {
            continue;
        };
        for (&depth, &definition) in levels {
            result.insert((id, depth), definition);
        }
        for item in num.children().filter(|n| word(*n, "lvlOverride")) {
            let Some(level) = attr(item, "ilvl").and_then(|x| x.parse().ok()) else {
                continue;
            };
            if let Some(definition) = child(item, "lvl").and_then(list_level) {
                result.insert((id, level), definition);
            }
            if let Some(start) = value(item, "startOverride").and_then(|n| n.parse().ok()) {
                if let Some(definition) = result.get_mut(&(id, level)) {
                    definition.start = start;
                }
            }
        }
    }
    result
}

#[derive(Default)]
struct Lists {
    levels: Vec<(u32, ListLevel, bool)>,
    counts: HashMap<(u32, usize), u32>,
}

impl Lists {
    fn close_to(&mut self, out: &mut String, keep: usize) {
        while self.levels.len() > keep {
            let (_, level, _) = self.levels.pop().unwrap();
            write!(out, "</li></{}>", level.tag).unwrap();
        }
    }

    fn item(
        &mut self,
        out: &mut String,
        scheme: &Numbering,
        id: u32,
        depth: usize,
        bidi: Option<bool>,
        page_start: Option<PageStart>,
    ) {
        let depth = depth.min(self.levels.len());
        self.close_to(out, depth + 1);
        if self
            .levels
            .get(depth)
            .is_some_and(|(open_id, _, _)| *open_id != id)
        {
            self.close_to(out, depth);
        }
        let definition = scheme.get(&(id, depth)).copied().unwrap_or(ListLevel {
            tag: "ol",
            start: 1,
            marker: None,
        });
        let count = self.counts.entry((id, depth)).or_insert(definition.start);
        if self.levels.len() == depth {
            write!(out, "<{}", definition.tag).unwrap();
            if definition.tag == "ol" {
                if *count != 1 {
                    write!(out, " start=\"{count}\"").unwrap();
                }
                if let Some(marker) = definition.marker {
                    write!(out, " type=\"{marker}\"").unwrap();
                }
            }
            out.push('>');
            self.levels.push((id, definition, false));
        } else {
            out.push_str("</li>");
        }
        *count = count.saturating_add(1);
        self.counts
            .retain(|(list, level), _| *list != id || *level <= depth);
        let parent_rtl = depth > 0 && self.levels[depth - 1].2;
        self.levels[depth].2 = bidi.unwrap_or(false);
        out.push_str("<li");
        page_start_attr(out, page_start);
        direction_attr(out, bidi.or(parent_rtl.then_some(false)));
        out.push('>');
    }
}

struct TableCell<'a, 'input> {
    node: Node<'a, 'input>,
    columns: usize,
    rows: usize,
}

/// The language Word gives a run's text. A run can name one language each for
/// Latin, East Asian, and right-to-left text; the script decides which applies.
fn run_language<'a>(run: Node<'a, '_>) -> Option<&'a str> {
    let languages = child(child(run, "rPr")?, "lang")?;
    let letter = run
        .children()
        .filter(|node| word(*node, "t"))
        .filter_map(|node| node.text())
        .flat_map(str::chars)
        .find(|c| c.is_alphabetic())?;
    let name = match letter {
        '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}' => "bidi",
        '\u{1100}'..='\u{11ff}' | '\u{3040}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' => "eastAsia",
        _ => "val",
    };
    attr(languages, name).filter(|language| !language.is_empty())
}

struct Writer<'a> {
    language: String,
    zip: &'a mut ZipArchive<File>,
    links: Relations,
    styles: WordStyles<'a>,
    fonts: fonts::Embedded,
    numbering: Numbering,
    bookmarks: HashMap<String, (usize, Node<'a, 'a>)>,
    resources: Vec<Resource>,
    images: HashMap<String, Option<String>>,
    bytes: usize,
    toc: Vec<TocEntry>,
    heading_levels: Vec<usize>,
    section_page_starts: HashMap<NodeId, PageStart>,
    next_section_start: Option<PageStart>,
    notes: HashMap<(bool, i64), Node<'a, 'a>>,
    note_order: Vec<(bool, i64, Vec<usize>, bool)>,
    note_numbers: HashMap<(bool, i64), usize>,
    math_limits: math::Limits,
}

impl<'a> Writer<'a> {
    fn contents(
        &mut self,
        parent: Node<'a, '_>,
        out: &mut String,
        in_main: bool,
        depth: usize,
    ) -> Result<()> {
        ensure!(depth < 128, "DOCX block nesting exceeds its limit");
        let mut lists = Lists::default();
        self.blocks(parent, out, in_main, depth, &mut lists)?;
        lists.close_to(out, 0);
        Ok(())
    }

    fn blocks(
        &mut self,
        parent: Node<'a, '_>,
        out: &mut String,
        in_main: bool,
        depth: usize,
        lists: &mut Lists,
    ) -> Result<()> {
        ensure!(depth < 128, "DOCX block nesting exceeds its limit");
        for node in parent.children().filter(Node::is_element) {
            if word(node, "p") {
                let (mut style, run) = self.styles.paragraph(node);
                style.bidi = style
                    .bidi
                    .or_else(|| node.ancestors().any(visual_rtl_table).then_some(false));
                let section = in_main.then(|| self.next_section_start.take()).flatten();
                let mut page_start = section.or_else(|| {
                    (style.page_break_before == Some(true)
                        && !node.ancestors().any(|parent| word(parent, "tc")))
                    .then_some(PageStart::Next)
                });
                if let Some(id) = style.numbering.filter(|id| *id != 0) {
                    lists.item(
                        out,
                        &self.numbering,
                        id,
                        style.level.unwrap_or(0),
                        style.bidi,
                        page_start.take(),
                    );
                } else {
                    lists.close_to(out, 0);
                }
                self.paragraph(node, out, in_main, style, run, page_start)?;
                if in_main {
                    self.next_section_start = self.section_page_starts.get(&node.id()).copied();
                }
            } else if word(node, "bookmarkStart") {
                self.bookmark(node, out);
            } else if word(node, "tbl") {
                lists.close_to(out, 0);
                let page_start = in_main.then(|| self.next_section_start.take()).flatten();
                self.table(node, out, depth + 1, page_start)?;
            } else if math::is_equation(node) {
                lists.close_to(out, 0);
                let page_start = in_main.then(|| self.next_section_start.take()).flatten();
                if let Some(start) = page_start {
                    write!(out, "<div{}>", start.attr()).unwrap();
                }
                math::write(node, out, true, self.math_limits);
                if page_start.is_some() {
                    out.push_str("</div>");
                }
            } else if block_wrapper(node) {
                self.blocks(node, out, in_main, depth + 1, lists)?;
            }
        }
        Ok(())
    }

    fn paragraph(
        &mut self,
        node: Node<'a, '_>,
        out: &mut String,
        in_main: bool,
        style: ParagraphStyle,
        mut run: RunStyle<'a>,
        page_start: Option<PageStart>,
    ) -> Result<()> {
        run.in_rtl_paragraph = style.bidi == Some(true);
        let heading = style.heading.filter(|level| *level < 9);
        let mut heading_id = None;
        if let Some(depth) = heading.filter(|_| in_main) {
            let label = node
                .descendants()
                .filter(|node| {
                    word(*node, "t")
                        && !node.ancestors().any(|parent| {
                            word(parent, "del") || word(parent, "moveFrom") || word(parent, "rt")
                        })
                })
                .filter_map(|node| node.text())
                .collect::<String>();
            let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
            if !label.is_empty() {
                let id = format!("heading-{}", self.toc.len() + 1);
                while self
                    .heading_levels
                    .last()
                    .is_some_and(|level| *level >= depth)
                {
                    self.heading_levels.pop();
                }
                self.toc.push(TocEntry {
                    label,
                    href: format!("{PAGE}#{id}"),
                    depth: self.heading_levels.len(),
                });
                self.heading_levels.push(depth);
                heading_id = Some(id);
            }
        }
        let tag = heading.map_or_else(
            || "p".to_owned(),
            |level| format!("h{}", (level + 1).min(6)),
        );
        out.push('<');
        out.push_str(&tag);
        direction_attr(out, style.bidi);
        page_start_attr(out, page_start);
        if let Some(id) = heading_id {
            write!(out, " id=\"{id}\"").unwrap();
        }
        out.push('>');
        let start = out.len();
        self.inline(node, out, run, 0)?;
        if out.len() == start {
            out.push_str("<br/>");
        }
        writeln!(out, "</{tag}>").unwrap();
        Ok(())
    }

    fn inline(
        &mut self,
        parent: Node<'a, '_>,
        out: &mut String,
        style: RunStyle<'a>,
        depth: usize,
    ) -> Result<()> {
        ensure!(depth < 128, "DOCX inline nesting exceeds its limit");
        let mut consumed_mark = None;
        for node in parent.children().filter(Node::is_element) {
            if consumed_mark == Some(node) {
                continue;
            }
            if word(node, "r") {
                let mut run = style;
                if let Some(p) = child(node, "rPr") {
                    for s in self.styles.chain(value(p, "rStyle")).into_iter().rev() {
                        run = run.apply_style(s.run);
                    }
                    run = run.overlay(RunStyle::from_xml(p));
                }
                let right_to_left = run.rtl == Some(true) && !run.in_rtl_paragraph;
                let language = run_language(node)
                    .filter(|language| primary_language(language) != primary_language(&self.language));
                if right_to_left || language.is_some() {
                    out.push_str("<span");
                    direction_attr(out, right_to_left.then_some(true));
                    if let Some(language) = language {
                        let language = xml_escape(language);
                        write!(out, r#" lang="{language}" xml:lang="{language}""#).unwrap();
                    }
                    out.push('>');
                }
                let capitalization = run.capitalization_class();
                if let Some(class) = capitalization {
                    write!(out, r#"<span class="{class}">"#).unwrap();
                }
                for tag in run.tags() {
                    write!(out, "<{tag}>").unwrap();
                }
                self.inline(node, out, run, depth + 1)?;
                for tag in run.tags().rev() {
                    write!(out, "</{tag}>").unwrap();
                }
                if capitalization.is_some() {
                    out.push_str("</span>");
                }
                if right_to_left || language.is_some() {
                    out.push_str("</span>");
                }
            } else if word(node, "dir") || word(node, "bdo") {
                if let Some(direction @ ("ltr" | "rtl")) = attr(node, "val") {
                    let element = if word(node, "bdo") { "bdo" } else { "span" };
                    write!(out, r#"<{element} dir="{direction}">"#).unwrap();
                    self.inline(node, out, style, depth + 1)?;
                    write!(out, "</{element}>").unwrap();
                } else {
                    self.inline(node, out, style, depth + 1)?;
                }
            } else if math::is_equation(node) {
                math::write(node, out, false, self.math_limits);
            } else if word(node, "ruby") {
                let base = child(node, "rubyBase");
                let guide = child(node, "rt");
                match (base, guide) {
                    (Some(base), Some(guide)) => {
                        out.push_str("<ruby>");
                        self.inline(base, out, style, depth + 1)?;
                        out.push_str("<rt");
                        if let Some(language) = child(node, "rubyPr")
                            .and_then(|properties| value(properties, "lid"))
                            .filter(|language| !language.is_empty())
                        {
                            let language = xml_escape(language);
                            write!(out, r#" lang="{language}" xml:lang="{language}""#).unwrap();
                        }
                        out.push('>');
                        self.inline(guide, out, style, depth + 1)?;
                        out.push_str("</rt></ruby>");
                    }
                    (Some(base), None) => self.inline(base, out, style, depth + 1)?,
                    (None, Some(guide)) => self.inline(guide, out, style, depth + 1)?,
                    (None, None) => {}
                }
            } else if word(node, "t") {
                self.fonts.text(out, node.text().unwrap_or_default(), style);
            } else if word(node, "tab") {
                out.push('\t');
            } else if word(node, "br") && attr(node, "type") == Some("page") {
                out.push_str(r#"<span class="bookconv-page-inline"></span>"#);
            } else if word(node, "br") || word(node, "cr") {
                out.push_str("<br/>");
            } else if word(node, "noBreakHyphen") {
                out.push('‑');
            } else if word(node, "softHyphen") {
                out.push('\u{ad}');
            } else if word(node, "bookmarkStart") {
                self.bookmark(node, out);
            } else if word(node, "footnoteReference") || word(node, "endnoteReference") {
                if let Some(id) = attr(node, "id")
                    .and_then(|value| value.parse().ok())
                    .filter(|_| {
                        !node
                            .ancestors()
                            .any(|n| word(n, "footnote") || word(n, "endnote"))
                    })
                {
                    let key = (word(node, "endnoteReference"), id);
                    let mark = attr(node, "customMarkFollows")
                        .filter(|value| matches!(*value, "1" | "true" | "on"))
                        .and_then(|_| node.next_sibling_element())
                        .filter(|text| {
                            word(*text, "t") && text.text().is_some_and(|value| !value.is_empty())
                        });
                    if self.notes.contains_key(&key) {
                        self.note_reference(key, mark.and_then(|node| node.text()), out);
                        consumed_mark = mark;
                    }
                }
            } else if word(node, "hyperlink") {
                let link = relation_attr(node, "id")
                    .and_then(|id| self.links.get(id))
                    .filter(|rel| {
                        rel.kind == "hyperlink" && rel.external && allowed_link(&rel.target)
                    })
                    .map(|rel| rel.target.clone())
                    .or_else(|| {
                        let (index, _) = self.bookmarks.get(attr(node, "anchor")?)?;
                        Some(format!("#bookmark-{index}"))
                    });
                if let Some(url) = &link {
                    write!(out, "<a href=\"{}\">", xml_escape(url)).unwrap();
                }
                self.inline(node, out, style, depth + 1)?;
                if link.is_some() {
                    out.push_str("</a>");
                }
            } else if word(node, "drawing") || word(node, "pict") {
                self.drawing(node, out)?;
            } else if [
                "sdt",
                "sdtContent",
                "smartTag",
                "customXml",
                "ins",
                "moveTo",
                "fldSimple",
            ]
            .iter()
            .any(|tag| word(node, tag))
            {
                self.inline(node, out, style, depth + 1)?;
            }
        }
        Ok(())
    }

    fn bookmark(&self, node: Node<'_, '_>, out: &mut String) {
        if let Some((index, original)) =
            attr(node, "name").and_then(|name| self.bookmarks.get(name))
        {
            if node == *original {
                write!(out, "<span id=\"bookmark-{index}\"></span>").unwrap();
            }
        }
    }

    fn note_reference(&mut self, key: (bool, i64), label: Option<&str>, out: &mut String) {
        let index = *self.note_numbers.entry(key).or_insert_with(|| {
            let (endnote, id) = key;
            self.note_order
                .push((endnote, id, Vec::new(), label.is_some()));
            self.note_order.len() - 1
        });
        let references = &mut self.note_order[index].2;
        let reference = references.len() + 1;
        references.push(reference);
        let number = index + 1;
        let label = label.map_or_else(|| number.to_string(), xml_escape);
        write!(out, "<sup><a epub:type=\"noteref\" href=\"#note-{number}\" id=\"note-{number}-ref-{reference}\">{label}</a></sup>").unwrap();
    }

    fn render_notes(
        &mut self,
        out: &mut String,
        footnotes: Relations,
        endnotes: Relations,
    ) -> Result<()> {
        let references = std::mem::take(&mut self.note_order);
        let main_links = std::mem::take(&mut self.links);
        let mut by_kind = [(false, footnotes), (true, endnotes)];
        for (kind, relationships) in &mut by_kind {
            if !references.iter().any(|(endnote, _, _, _)| endnote == kind) {
                continue;
            }
            self.links = std::mem::take(relationships);
            let (label, semantic) = if *kind {
                ("Endnotes", "endnote")
            } else {
                ("Footnotes", "footnote")
            };
            write!(out, "<section><h2>{label}</h2>").unwrap();
            for (index, (_, id, backlinks, custom)) in references
                .iter()
                .enumerate()
                .filter(|(_, (endnote, _, _, _))| endnote == kind)
            {
                let number = index + 1;
                let note = self.notes[&(*kind, *id)];
                write!(out, "<aside epub:type=\"{semantic}\" id=\"note-{number}\">").unwrap();
                if !custom {
                    write!(out, "<p>{number}.</p>").unwrap();
                }
                self.contents(note, out, false, 0)?;
                out.push_str("<p>");
                for reference in backlinks {
                    write!(out, "<a href=\"#note-{number}-ref-{reference}\" aria-label=\"Back to reference {reference} for note {number}\">↩</a> ").unwrap();
                }
                out.push_str("</p></aside>");
            }
            out.push_str("</section>");
        }
        self.links = main_links;
        Ok(())
    }

    fn drawing(&mut self, drawing: Node<'_, '_>, out: &mut String) -> Result<()> {
        let description = drawing
            .descendants()
            .find(|n| n.has_tag_name("docPr"))
            .and_then(|n| {
                n.attribute("descr")
                    .filter(|s| !s.is_empty())
                    .or_else(|| n.attribute("title"))
            });
        let vector = drawing.descendants().find_map(|node| {
            node.has_tag_name((crate::docxexport::OFFICE_SVG, "svgBlip"))
                .then(|| relation_attr(node, "embed"))
                .flatten()
        });
        let raster = drawing.descendants().find_map(|n| {
            if n.has_tag_name("blip") {
                relation_attr(n, "embed")
            } else if n.has_tag_name("imagedata") {
                relation_attr(n, "id")
            } else {
                None
            }
        });
        for id in vector.into_iter().chain(raster) {
            if let Some(name) = self.image(id)? {
                write!(
                    out,
                    "<img src=\"{name}\" alt=\"{}\"/>",
                    xml_escape(description.unwrap_or_default())
                )
                .unwrap();
                return Ok(());
            }
        }
        // Text boxes can carry prose without a packaged picture.
        for box_content in drawing.descendants().filter(|n| word(*n, "txbxContent")) {
            for p in box_content.children().filter(|n| word(*n, "p")) {
                for text in p
                    .descendants()
                    .filter(|n| word(*n, "t"))
                    .filter_map(|n| n.text())
                {
                    out.push_str(&xml_escape(text));
                }
                out.push_str("<br/>");
            }
        }
        Ok(())
    }

    fn image(&mut self, id: &str) -> Result<Option<&str>> {
        let Some(relation) = self
            .links
            .get(id)
            .filter(|r| r.kind == "image" && !r.external)
        else {
            return Ok(None);
        };
        let path = &relation.target;
        if !self.images.contains_key(path) {
            let mut name = None;
            let ext = Path::new(path)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            if let Some(media_type) = crate::md2epub::media_type(&ext) {
                if let Some(data) = read_part(self.zip, path, MAX_IMAGE)? {
                    self.bytes += data.len();
                    ensure!(
                        self.bytes <= MAX_IMAGES,
                        "DOCX images exceed their total size limit"
                    );
                    let new_name = format!("images/image-{}.{ext}", self.resources.len() + 1);
                    self.resources.push(Resource {
                        name: new_name.clone(),
                        media_type,
                        data,
                        cover: false,
                    });
                    name = Some(new_name);
                }
            }
            self.images.insert(path.clone(), name);
        }
        Ok(self.images.get(path).and_then(|name| name.as_deref()))
    }

    // Word applies page-break-before on the leading paragraph to the row.
    fn row_starts_page(&self, row: Node<'_, '_>) -> Option<PageStart> {
        let cell = child(row, "tc")?;
        let first = cell.descendants().skip(1).find(|node| {
            (word(*node, "p") || word(*node, "tbl"))
                && node
                    .ancestors()
                    .skip(1)
                    .take_while(|ancestor| *ancestor != cell)
                    .all(block_wrapper)
        })?;
        (word(first, "p") && self.styles.paragraph(first).0.page_break_before == Some(true))
            .then_some(PageStart::Next)
    }

    fn table(
        &mut self,
        table: Node<'a, '_>,
        out: &mut String,
        depth: usize,
        page_start: Option<PageStart>,
    ) -> Result<()> {
        let rows: Vec<_> = table.children().filter(|n| word(*n, "tr")).collect();
        if rows.is_empty() {
            return Ok(());
        }
        let is_header = |row| {
            child(row, "trPr")
                .and_then(|p| child(p, "tblHeader"))
                .is_some_and(|n| !matches!(attr(n, "val"), Some("0" | "off" | "false")))
        };
        let header_count = rows.iter().take_while(|row| is_header(**row)).count();
        // Compute row spans before emitting their starting cells.
        let mut grid: Vec<Vec<TableCell<'_, '_>>> = Vec::new();
        let mut merging: HashMap<usize, (usize, usize)> = HashMap::new();
        for (row_index, row) in rows.iter().copied().enumerate() {
            if row_index == header_count {
                merging.clear();
            }
            let mut row_cells = Vec::new();
            let mut continued = HashMap::new();
            let mut column = usize::from(
                child(row, "trPr")
                    .and_then(|properties| value(properties, "gridBefore"))
                    .and_then(|value| value.parse::<u16>().ok())
                    .unwrap_or(0),
            );
            for cell in row.children().filter(|node| word(*node, "tc")) {
                let properties = child(cell, "tcPr");
                let columns = properties
                    .and_then(|p| value(p, "gridSpan"))
                    .and_then(|span| span.parse::<usize>().ok())
                    .filter(|span| (2..=1000).contains(span))
                    .unwrap_or(1);
                let vertical = properties.and_then(|p| child(p, "vMerge"));
                let starts_merge =
                    vertical.is_some_and(|node| attr(node, "val") == Some("restart"));
                let has_content = cell.descendants().any(|node| {
                    word(node, "t") && !node.text().unwrap_or_default().trim().is_empty()
                        || word(node, "drawing")
                        || word(node, "pict")
                        || word(node, "tbl")
                        || word(node, "bookmarkStart")
                        || word(node, "footnoteReference")
                        || math::is_equation(node)
                });
                let from = merging
                    .get(&column)
                    .copied()
                    .filter(|(r, c)| grid[*r][*c].columns == columns);
                if let Some((r, c)) =
                    from.filter(|_| vertical.is_some() && !starts_merge && !has_content)
                {
                    grid[r][c].rows += 1;
                    continued.insert(column, (r, c));
                } else {
                    if starts_merge {
                        continued.insert(column, (row_index, row_cells.len()));
                    }
                    row_cells.push(TableCell {
                        node: cell,
                        columns,
                        rows: 1,
                    });
                }
                column += columns;
            }
            merging = continued;
            grid.push(row_cells);
        }
        let all_headers = header_count == grid.len();
        out.push_str("<table");
        page_start_attr(out, page_start.or_else(|| self.row_starts_page(rows[0])));
        let rtl = visual_rtl_table(table);
        direction_attr(
            out,
            (rtl || table.ancestors().skip(1).any(visual_rtl_table)).then_some(rtl),
        );
        out.push('>');
        for (index, row) in grid.into_iter().enumerate() {
            if index == 0 && header_count > 0 {
                out.push_str("<thead>");
            }
            if index == header_count {
                if header_count > 0 {
                    out.push_str("</thead>");
                }
                out.push_str("<tbody>");
            }
            out.push_str("<tr");
            if index > 0 {
                page_start_attr(out, self.row_starts_page(rows[index]));
            }
            out.push('>');
            let tag = if index < header_count { "th" } else { "td" };
            for cell in row {
                write!(out, "<{tag}").unwrap();
                if cell.columns > 1 {
                    write!(out, " colspan=\"{}\"", cell.columns).unwrap();
                }
                if cell.rows > 1 {
                    write!(out, " rowspan=\"{}\"", cell.rows).unwrap();
                }
                out.push('>');
                self.contents(cell.node, out, false, depth)?;
                write!(out, "</{tag}>").unwrap();
            }
            out.push_str("</tr>");
        }
        out.push_str(if all_headers { "</thead>" } else { "</tbody>" });
        out.push_str("</table>");
        Ok(())
    }
}

fn allowed_link(url: &str) -> bool {
    !url.chars().any(char::is_whitespace)
        && url.split_once(':').is_some_and(|(scheme, _)| {
            ["http", "https", "mailto", "tel"]
                .iter()
                .any(|safe| scheme.eq_ignore_ascii_case(safe))
        })
}

fn parse<'a>(text: &'a Option<String>, name: &str) -> Result<Option<Document<'a>>> {
    text.as_deref()
        .map(|xml| Document::parse(xml).with_context(|| format!("invalid {name} XML in DOCX")))
        .transpose()
}

pub fn read(input: &Path, opts: &Options) -> Result<Publication> {
    let file = File::open(input).with_context(|| format!("cannot open {}", input.display()))?;
    let mut zip = ZipArchive::new(file).context("not a valid DOCX ZIP archive")?;
    let package = relations(&mut zip, "")?;
    let main = package
        .values()
        .find(|rel| rel.kind == "officeDocument" && !rel.external)
        .ok_or_else(|| anyhow!("DOCX has no main document relationship"))?;
    let main_xml =
        xml_part(&mut zip, &main.target)?.context("DOCX main document part is missing")?;
    let doc = Document::parse(&main_xml).context("invalid DOCX main document XML")?;
    ensure!(
        word(doc.root_element(), "document"),
        "package main part is not a WordprocessingML document"
    );
    let body = child(doc.root_element(), "body").context("DOCX main document has no body")?;
    let links = relations(&mut zip, &main.target)?;
    let styles_xml = related_xml(&mut zip, &links, "styles")?;
    let styles_doc = parse(&styles_xml, "styles")?;
    let numbering_xml = related_xml(&mut zip, &links, "numbering")?;
    let numbering_doc = parse(&numbering_xml, "numbering")?;
    let footnote_xml = related_xml(&mut zip, &links, "footnotes")?;
    let footnote_doc = parse(&footnote_xml, "footnotes")?;
    let endnote_xml = related_xml(&mut zip, &links, "endnotes")?;
    let endnote_doc = parse(&endnote_xml, "endnotes")?;
    let footnote_links = relationship_part(&links, "footnotes")
        .map(|path| relations(&mut zip, path))
        .transpose()?
        .unwrap_or_default();
    let endnote_links = relationship_part(&links, "endnotes")
        .map(|path| relations(&mut zip, path))
        .transpose()?
        .unwrap_or_default();
    let mut notes = HashMap::new();
    for (is_endnote, document, tag) in [
        (false, footnote_doc.as_ref(), "footnote"),
        (true, endnote_doc.as_ref(), "endnote"),
    ] {
        if let Some(document) = document {
            for node in document.root_element().children().filter(|n| word(*n, tag)) {
                if let Some(id) = attr(node, "id")
                    .and_then(|id| id.parse::<i64>().ok())
                    .filter(|id| *id >= 0)
                {
                    notes.entry((is_endnote, id)).or_insert(node);
                }
            }
        }
    }
    let core_xml = related_xml(&mut zip, &package, "core-properties")?;
    let core_doc = parse(&core_xml, "core properties")?;
    let core = |name| {
        core_doc
            .as_ref()?
            .root_element()
            .children()
            .find(|n| n.has_tag_name(("http://purl.org/dc/elements/1.1/", name)))?
            .text()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let styles = WordStyles::read(styles_doc.as_ref());
    let language = opts
        .language
        .as_deref()
        .or_else(|| core("language"))
        .or(styles.language)
        .filter(|s| !s.is_empty())
        .unwrap_or("en")
        .to_owned();
    let mut bookmarks = HashMap::new();
    for bookmark in body.descendants().filter(|node| {
        word(*node, "bookmarkStart")
            && !node
                .ancestors()
                .any(|parent| word(parent, "del") || word(parent, "moveFrom"))
    }) {
        if let Some(name) = attr(bookmark, "name") {
            let index = bookmarks.len() + 1;
            bookmarks
                .entry(name.to_owned())
                .or_insert((index, bookmark));
        }
    }
    let has_equations = relationship_part(&links, "settings").is_some()
        && (body.descendants().any(math::is_equation)
            || notes
                .values()
                .any(|note| note.descendants().any(math::is_equation)));
    let math_limits = if has_equations {
        let xml = related_xml(&mut zip, &links, "settings")?;
        let settings = parse(&xml, "settings")?;
        math::Limits::read(settings.as_ref().map(Document::root_element))
    } else {
        math::Limits::default()
    };
    let (fonts, resources) = fonts::Embedded::read(&mut zip, &links);
    let mut writer = Writer {
        zip: &mut zip,
        links,
        styles,
        fonts,
        numbering: numbering(numbering_doc.as_ref()),
        bookmarks,
        resources,
        images: HashMap::new(),
        bytes: 0,
        toc: Vec::new(),
        heading_levels: Vec::new(),
        section_page_starts: section_page_starts(body),
        language: language.clone(),
        next_section_start: None,
        notes,
        note_order: Vec::new(),
        note_numbers: HashMap::new(),
        math_limits,
    };
    let mut xhtml = String::new();
    writer.contents(body, &mut xhtml, true, 0)?;
    ensure!(!xhtml.is_empty(), "the DOCX has no readable body content");
    writer.render_notes(&mut xhtml, footnote_links, endnote_links)?;
    let title = opts
        .title
        .as_deref()
        .or_else(|| core("title"))
        .or_else(|| writer.toc.first().map(|entry| entry.label.as_str()))
        .or_else(|| input.file_stem().and_then(|stem| stem.to_str()))
        .unwrap_or("Untitled")
        .to_owned();
    let authors = opts
        .author
        .as_deref()
        .or_else(|| core("creator"))
        // Word separates the authors of a document with semicolons.
        .into_iter()
        .flat_map(|names| names.split(';'))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    let lang = xml_escape(&language);
    let escaped_title = xml_escape(&title);
    let xhtml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\" xml:lang=\"{lang}\"><head><title>{escaped_title}</title><link rel=\"stylesheet\" href=\"docx.css\"/></head><body>{xhtml}</body></html>");
    let mut css = CSS.to_owned();
    css.push_str(&writer.fonts.css);
    if xhtml.contains(r#"class="bookconv-small-caps""#)
        || xhtml.contains(r#"class="bookconv-uppercase""#)
    {
        css.push_str(CAPITALIZATION_CSS);
    }
    if xhtml.contains(r#"class="bookconv-page-"#) {
        css.push_str(PAGINATION_CSS);
    }
    Ok(Publication {
        metadata: Default::default(),
        title,
        authors,
        language,
        identifier: core("identifier").map(str::to_owned),
        parts: vec![Part {
            name: PAGE.to_owned(),
            xhtml,
        }],
        styles: vec![Style {
            name: "docx.css".to_owned(),
            content: css,
            media_type: "text/css",
        }],
        resources: writer.resources,
        toc: writer.toc,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_starts_follow_section_properties_and_share_adjacent_manual_breaks() {
        let xml = format!(
            r#"<w:body xmlns:w="{WORD}">
                <w:p><w:pPr><w:sectPr/></w:pPr></w:p>
                <w:p><w:pPr><w:sectPr><w:type w:val="continuous"/></w:sectPr></w:pPr></w:p>
                <w:p><w:r><w:br w:type="page"/></w:r></w:p>
                <w:p><w:pPr><w:sectPr><w:type w:val="oddPage"/></w:sectPr></w:pPr></w:p>
                <w:p><w:r><w:t>Next page</w:t></w:r></w:p>
                <w:sectPr/>
            </w:body>"#
        );
        let doc = Document::parse(&xml).unwrap();
        let body = doc.root_element();
        let starts = section_page_starts(body);
        let ends: Vec<_> = body.children().filter(|node| word(*node, "p")).collect();
        assert_eq!(starts.len(), 1);
        assert!(starts.get(&ends[1].id()) == Some(&PageStart::Odd));
    }

    #[test]
    fn word_direction_follows_style_inheritance_and_direct_overrides() {
        let styles = format!(
            r#"<w:styles xmlns:w="{WORD}">
                <w:style w:type="paragraph" w:styleId="Normal" w:default="1">
                    <w:pPr><w:bidi/></w:pPr>
                </w:style>
                <w:style w:type="paragraph" w:styleId="BookHeading">
                    <w:basedOn w:val="Normal"/>
                    <w:pPr><w:outlineLvl w:val="0"/></w:pPr>
                    <w:rPr><w:rtl/></w:rPr>
                </w:style>
            </w:styles>"#
        );
        let document = format!(
            r#"<w:body xmlns:w="{WORD}">
                <w:p/>
                <w:p><w:pPr><w:pStyle w:val="BookHeading"/></w:pPr></w:p>
                <w:p><w:pPr><w:pStyle w:val="BookHeading"/><w:bidi w:val="0"/></w:pPr></w:p>
                <w:rPr><w:rtl w:val="false"/></w:rPr>
            </w:body>"#
        );
        let styles = Document::parse(&styles).unwrap();
        let styles = WordStyles::read(Some(&styles));
        let document = Document::parse(&document).unwrap();
        let mut paragraphs = document.root_element().children().filter(Node::is_element);
        let (default, _) = styles.paragraph(paragraphs.next().unwrap());
        assert_eq!(default.bidi, Some(true));
        let (heading, run) = styles.paragraph(paragraphs.next().unwrap());
        assert_eq!(heading.bidi, Some(true));
        assert_eq!(heading.heading, Some(0));
        assert_eq!(run.rtl, Some(true));
        let (override_ltr, _) = styles.paragraph(paragraphs.next().unwrap());
        assert_eq!(override_ltr.bidi, Some(false));
        let direct_run = RunStyle::from_xml(paragraphs.next().unwrap());
        assert_eq!(run.overlay(direct_run).rtl, Some(false));
    }
}
