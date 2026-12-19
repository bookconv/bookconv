use super::notes::{self, Kind, Reference};
use super::styles::{PageStyles, Stylesheets};
use super::{anchor, body, Content, Export, Page, SVG};
use crate::epub::{destination, parse_xml, Destination};
use crate::mdexport::{capitalization::Capitalization, list_style::Marker, pagination::Break};
use crate::util::{primary_language, text_direction, xml_escape};
use anyhow::{ensure, Context, Result};
use roxmltree::Node;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use unicode_bidi::{bidi_class, BidiClass};

const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
pub(super) const DRAW: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

fn tag<'a>(node: Node<'a, '_>) -> &'a str {
    node.tag_name().name()
}

fn hidden(node: Node<'_, '_>) -> bool {
    matches!(tag(node), "script" | "style" | "template" | "head")
        || node.attribute("hidden").is_some()
        || node.attribute("style").is_some_and(|styles| {
            styles
                .split(';')
                .filter_map(|rule| rule.split_once(':'))
                .any(|(key, value)| {
                    key.trim().eq_ignore_ascii_case("display")
                        && value
                            .trim()
                            .trim_end_matches("!important")
                            .trim()
                            .eq_ignore_ascii_case("none")
                })
        })
}

pub(super) fn visible(node: Node<'_, '_>) -> bool {
    !node.ancestors().any(hidden)
}

fn authored_direction(node: Node<'_, '_>) -> Option<&'static str> {
    node.attribute("dir")
        .and_then(text_direction)
        .or_else(|| node.has_tag_name("bdi").then_some("auto"))
}

fn first_strong(node: Node<'_, '_>) -> Option<bool> {
    if node.is_text() {
        return node.text()?.chars().find_map(|ch| match bidi_class(ch) {
            BidiClass::L => Some(false),
            BidiClass::R | BidiClass::AL => Some(true),
            _ => None,
        });
    }
    if !node.is_element()
        || authored_direction(node).is_some()
        || matches!(tag(node), "script" | "style" | "textarea")
    {
        return None;
    }
    node.children().find_map(first_strong)
}

fn direction(node: Node<'_, '_>) -> Option<bool> {
    match authored_direction(node)? {
        "rtl" => Some(true),
        "auto" => Some(node.children().find_map(first_strong).unwrap_or(false)),
        _ => Some(false),
    }
}

fn inherited_direction(node: Node<'_, '_>) -> bool {
    node.ancestors().find_map(direction).unwrap_or(false)
}

#[derive(Clone, Copy, Default)]
struct Font {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    mono: bool,
    hidden: bool,
    vertical: Option<&'static str>,
    right_to_left: bool,
    capitalization: Capitalization,
    language: Option<Language>,
}

/// A language tag such as `pt-BR`, kept inline so that `Font` can be copied.
#[derive(Clone, Copy)]
struct Language {
    tag: [u8; 16],
    length: u8,
}

impl Language {
    fn new(tag: &str) -> Option<Self> {
        let valid = tag.len() <= 16 && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !valid || tag.is_empty() || primary_language(tag) == "und" {
            return None;
        }
        let mut bytes = [0; 16];
        bytes[..tag.len()].copy_from_slice(tag.as_bytes());
        Some(Self { tag: bytes, length: tag.len() as u8 })
    }

    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.tag[..self.length.into()]).unwrap_or_default()
    }

    /// Word keeps separate languages for Latin, East Asian and right-to-left text.
    fn attribute(&self) -> &'static str {
        match primary_language(self.as_str()).as_str() {
            "ar" | "ckb" | "dv" | "fa" | "he" | "iw" | "ps" | "sd" | "syr" | "ug" | "ur" | "yi" => "bidi",
            "ja" | "ko" | "zh" => "eastAsia",
            _ => "val",
        }
    }
}

impl Font {
    /// The formatting of an element inside text formatted as `self`.
    fn inside(self, node: Node<'_, '_>, styles: &PageStyles, book_language: &str) -> Self {
        let mut font = self.with_tag(tag(node));
        let [bold, italic] = styles.emphasis(node);
        font.bold = bold.unwrap_or(font.bold);
        font.italic = italic.unwrap_or(font.italic);
        font.capitalization = styles.capitalization(node, font.capitalization);
        if let Some(language) = node.attribute((XML, "lang")).or_else(|| node.attribute("lang")) {
            font.language = (primary_language(language) != primary_language(book_language))
                .then(|| Language::new(language.trim()))
                .flatten();
        }
        font
    }

    fn with_tag(mut self, name: &str) -> Self {
        match name {
            "b" | "strong" => self.bold = true,
            "i" | "em" | "cite" | "var" | "dfn" => self.italic = true,
            "u" | "ins" | "a" => self.underline = true,
            "s" | "strike" | "del" => self.strike = true,
            "code" | "kbd" | "samp" | "tt" | "pre" => self.mono = true,
            "sup" => self.vertical = Some("superscript"),
            "sub" => self.vertical = Some("subscript"),
            _ => {}
        }
        self
    }

    fn run(self, out: &mut String) {
        self.run_with(out, false);
    }

    /// Start a run. Word orders and shapes Arabic or Hebrew punctuation correctly,
    /// and applies bold and italics to the letters, only in a right-to-left run.
    fn run_with(self, out: &mut String, right_to_left: bool) {
        out.push_str("<w:r><w:rPr>");
        if self.mono {
            out.push_str(r#"<w:rFonts w:ascii="Courier New" w:hAnsi="Courier New"/>"#);
        }
        if self.bold {
            out.push_str(if right_to_left { "<w:b/><w:bCs/>" } else { "<w:b/>" });
        }
        if self.italic {
            out.push_str(if right_to_left { "<w:i/><w:iCs/>" } else { "<w:i/>" });
        }
        if self.capitalization.uppercase {
            out.push_str("<w:caps/>");
        } else if self.capitalization.small_caps {
            out.push_str("<w:smallCaps/>");
        }
        if self.strike {
            out.push_str("<w:strike/>");
        }
        if self.hidden {
            out.push_str("<w:vanish/>");
        }
        if self.underline {
            out.push_str(r#"<w:u w:val="single"/>"#);
        }
        if let Some(value) = self.vertical {
            write!(out, r#"<w:vertAlign w:val="{value}"/>"#).unwrap();
        }
        if right_to_left {
            out.push_str("<w:rtl/>");
        }
        if let Some(language) = self.language {
            write!(out, r#"<w:lang w:{}="{}"/>"#, language.attribute(), language.as_str()).unwrap();
        }
        out.push_str("</w:rPr>");
    }
}

#[derive(Default)]
struct Paragraph {
    runs: String,
    style: Option<&'static str>,
    number: Option<usize>,
    right_to_left: bool,
    page_break_before: bool,
    alignment: Option<&'static str>,
    pre: bool,
    pending_space: bool,
    started: bool,
    serial: usize,
    inside_link: bool,
}

impl Paragraph {
    fn text(&mut self, value: &str, font: Font) {
        let mut text = String::with_capacity(value.len());
        for c in value.chars() {
            if !self.pre && matches!(c, ' ' | '\n' | '\t' | '\r') {
                self.pending_space |= self.started;
                continue;
            }
            if self.pending_space {
                text.push(' ');
                self.pending_space = false;
            }
            text.push(c);
            self.started = true;
        }
        if text.is_empty() {
            return;
        }
        let right_to_left = font.right_to_left
            && text.chars().any(|c| matches!(bidi_class(c), BidiClass::R | BidiClass::AL));
        font.run_with(&mut self.runs, right_to_left);
        self.runs.push_str(r#"<w:t xml:space="preserve">"#);
        if self.pre {
            for word in text.split_inclusive(['\n', '\t']) {
                let line = word.strip_suffix(['\n', '\t']).unwrap_or(word);
                self.runs.push_str(&xml_escape(line));
                match word.as_bytes().last() {
                    Some(b'\n') => self
                        .runs
                        .push_str(r#"</w:t><w:br/><w:t xml:space="preserve">"#),
                    Some(b'\t') => self
                        .runs
                        .push_str(r#"</w:t><w:tab/><w:t xml:space="preserve">"#),
                    _ => {}
                }
            }
        } else {
            self.runs.push_str(&xml_escape(&text));
        }
        self.runs.push_str("</w:t></w:r>");
    }

    fn write_pending_space(&mut self, font: Font) {
        if std::mem::take(&mut self.pending_space) {
            font.run(&mut self.runs);
            self.runs
                .push_str(r#"<w:t xml:space="preserve"> </w:t></w:r>"#);
        }
    }

    fn line(&mut self) {
        self.runs.push_str("<w:r><w:br/></w:r>");
        self.pending_space = false;
        self.started = false;
    }

    fn page_break(&mut self) {
        self.runs.push_str(r#"<w:r><w:br w:type="page"/></w:r>"#);
        self.pending_space = false;
        self.started = false;
    }

    fn flush(&mut self, out: &mut String, empty: bool) {
        if self.runs.is_empty() && !empty && self.number.is_none() {
            return;
        }
        out.push_str("<w:p><w:pPr>");
        if let Some(style) = self.style {
            write!(out, r#"<w:pStyle w:val="{style}"/>"#).unwrap();
        }
        if std::mem::take(&mut self.page_break_before) {
            out.push_str("<w:pageBreakBefore/>");
        }
        if let Some(number) = self.number.take() {
            write!(
                out,
                r#"<w:numPr><w:ilvl w:val="0"/><w:numId w:val="{number}"/></w:numPr>"#
            )
            .unwrap();
        }
        if self.right_to_left {
            out.push_str("<w:bidi/>");
        }
        if let Some(align) = self.alignment {
            write!(out, r#"<w:jc w:val="{align}"/>"#).unwrap();
        }
        out.push_str("</w:pPr>");
        out.push_str(&self.runs);
        out.push_str("</w:p>");
        self.serial += 1;
        self.runs.clear();
        self.started = false;
        self.pending_space = false;
    }
}

pub(super) struct List {
    pub marker: Marker,
    pub start: i32,
    pub depth: usize,
}

impl List {
    pub(super) fn word_marker(&self) -> (&str, String) {
        let decimal = ("decimal", "%1.".to_owned());
        let format = match self.marker {
            Marker::Decimal => return decimal,
            Marker::LowerLetter | Marker::UpperLetter if self.start > 26 => {
                // Word repeats letters after Z. HTML uses a positional alphabet.
                let first = if self.marker == Marker::LowerLetter {
                    b'a'
                } else {
                    b'A'
                };
                let mut value = self.start;
                let mut letters = Vec::new();
                while value > 0 {
                    value -= 1;
                    letters.push(char::from(first + (value % 26) as u8));
                    value /= 26;
                }
                let mut label: String = letters.into_iter().rev().collect();
                label.push('.');
                return ("decimal", label);
            }
            Marker::LowerLetter if self.start > 0 => "lowerLetter",
            Marker::UpperLetter if self.start > 0 => "upperLetter",
            Marker::LowerRoman if (1..=3999).contains(&self.start) => "lowerRoman",
            Marker::UpperRoman if (1..=3999).contains(&self.start) => "upperRoman",
            Marker::Disc => return ("bullet", "•".to_owned()),
            Marker::Circle => return ("bullet", "◦".to_owned()),
            Marker::Square => return ("bullet", "▪".to_owned()),
            Marker::None => return ("none", String::new()),
            _ => return decimal,
        };
        (format, "%1.".to_owned())
    }
}

struct Renderer<'a, 'b> {
    export: &'a mut Export<'b>,
    emitted: HashSet<usize>,
    path: &'a str,
    styles: PageStyles,
    in_note: bool,
    table_depth: usize,
    pending_break: Option<Break>,
    section_start: Option<&'static str>,
    has_content: bool,
    right_to_left_pages: bool,
    references: HashMap<Destination, Vec<Reference>>,
    next_note_id: usize,
}

fn section_properties(out: &mut String, start: Option<&str>) {
    out.push_str("<w:sectPr>");
    if let Some(start) = start {
        write!(out, r#"<w:type w:val="{start}"/>"#).unwrap();
    }
    out.push_str(r#"<w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>"#);
}

impl Renderer<'_, '_> {
    fn queue_break(&mut self, kind: Option<Break>) {
        let Some(kind) = kind else { return };
        // At adjoining boundaries a side-specific break takes precedence.
        if kind == Break::Page && self.pending_break.is_some() {
            return;
        }
        self.pending_break = Some(match kind {
            Break::Left if self.right_to_left_pages => Break::Recto,
            Break::Right if self.right_to_left_pages => Break::Verso,
            Break::Left => Break::Verso,
            Break::Right => Break::Recto,
            other => other,
        });
    }

    fn start_section(&mut self, out: &mut String) {
        let start = match self.pending_break {
            Some(Break::Recto) => "oddPage",
            Some(Break::Verso) => "evenPage",
            _ => return,
        };
        self.pending_break = None;
        if !self.has_content && start == "oddPage" {
            return;
        }
        out.push_str("<w:p><w:pPr>");
        section_properties(out, self.section_start.replace(start));
        out.push_str("</w:pPr></w:p>");
    }

    fn flush(&mut self, p: &mut Paragraph, out: &mut String, empty: bool) {
        let content = empty || p.started || p.number.is_some() || p.runs.contains("<w:r");
        if !self.in_note && content {
            if self.table_depth == 0 {
                self.start_section(out);
            }
            let page = self.pending_break.take().is_some();
            p.page_break_before |= page && self.has_content;
            self.has_content = true;
        }
        p.flush(out, empty);
    }

    fn block_font(&self, node: Node<'_, '_>, font: Font) -> Font {
        let language = self.export.book.language.as_deref().unwrap_or("");
        let mut font = font.inside(node, &self.styles, language);
        font.right_to_left = direction(node).unwrap_or(font.right_to_left);
        font
    }

    fn inherited_capitalization(&self, node: Node<'_, '_>) -> Capitalization {
        let ancestors: Vec<_> = node.ancestors().filter(Node::is_element).collect();
        ancestors
            .into_iter()
            .rev()
            .fold(Capitalization::default(), |inherited, ancestor| {
                self.styles.capitalization(ancestor, inherited)
            })
    }

    fn mark(&mut self, fragment: &str, p: &mut Paragraph) {
        let key = Destination {
            path: self.path.to_owned(),
            fragment: fragment.to_owned(),
        };
        let Some(&id) = self.export.bookmarks.get(&key) else {
            return;
        };
        if self.emitted.insert(id) {
            write!(p.runs, r#"<w:bookmarkStart w:id="{id}" w:name="PageMink{id}"/><w:bookmarkEnd w:id="{id}"/>"#).unwrap();
        }
    }

    fn anchor(&mut self, node: Node<'_, '_>, p: &mut Paragraph) {
        if let Some(fragment) = anchor(node) {
            self.mark(fragment, p);
        }
    }

    fn note_reference(&mut self, node: Node<'_, '_>, p: &mut Paragraph, font: Font) -> bool {
        if self.in_note {
            return false;
        }
        let Some(target) = notes::target(node, self.path) else {
            return false;
        };
        let Some(&kind) = self.export.notes.get(&target) else {
            return false;
        };
        let id = self.next_note_id;
        self.next_note_id += 1;
        let label = notes::label(node);
        if std::mem::take(&mut p.pending_space) {
            p.runs
                .push_str(r#"<w:r><w:t xml:space="preserve"> </w:t></w:r>"#);
        }
        font.with_tag("sup").run(&mut p.runs);
        let tag = kind.tag();
        write!(p.runs, r#"<w:{tag}Reference w:id="{id}""#).unwrap();
        if label.is_empty() {
            p.runs.push_str("/>");
        } else {
            write!(
                p.runs,
                r#" w:customMarkFollows="1"/><w:t>{}</w:t>"#,
                xml_escape(&label)
            )
            .unwrap();
        }
        p.runs.push_str("</w:r>");
        p.started = true;
        self.references
            .entry(target)
            .or_default()
            .push(Reference { id, kind, label });
        true
    }

    fn note(&mut self, node: Node<'_, '_>, reference: &Reference) -> Result<String> {
        let mut mark = Paragraph::default();
        self.anchor(node, &mut mark);
        let label_in_text = !reference.label.is_empty()
            && node
                .descendants()
                .filter(Node::is_text)
                .find_map(|node| node.text()?.split_whitespace().next())
                .is_some_and(|first| first == reference.label);
        if !label_in_text {
            Font::default().with_tag("sup").run(&mut mark.runs);
            if reference.label.is_empty() {
                write!(mark.runs, "<w:{}Ref/>", reference.kind.tag()).unwrap();
            } else {
                write!(mark.runs, "<w:t>{}</w:t>", xml_escape(&reference.label)).unwrap();
            }
            mark.runs
                .push_str(r#"</w:r><w:r><w:t xml:space="preserve"> </w:t></w:r>"#);
        }

        let mut text = String::new();
        let font = Font {
            right_to_left: inherited_direction(node),
            capitalization: self.inherited_capitalization(node),
            ..Font::default()
        };
        let mut paragraph = Paragraph {
            right_to_left: font.right_to_left,
            ..Paragraph::default()
        };
        for child in node.children() {
            self.walk(child, &mut paragraph, &mut text, font, 0)?;
        }
        paragraph.flush(&mut text, false);
        if let Some(end) = text
            .strip_prefix("<w:p>")
            .and_then(|body| body.find("</w:pPr>"))
        {
            text.insert_str("<w:p>".len() + end + "</w:pPr>".len(), &mark.runs);
        } else {
            let mut first = String::new();
            mark.flush(&mut first, true);
            text.insert_str(0, &first);
        }
        let tag = reference.kind.tag();
        Ok(format!(
            r#"<w:{tag} w:id="{}">{text}</w:{tag}>"#,
            reference.id
        ))
    }

    fn href(&mut self, href: &str) -> Option<String> {
        let href = href.trim();
        if let Some(id) = self.export.external_link(href) {
            return Some(format!(r#"r:id="link{id}""#));
        }
        let target = destination(self.path, href)?;
        let id = self.export.bookmarks.get(&target)?;
        Some(format!(r#"w:anchor="PageMink{id}""#))
    }

    fn asset(
        &mut self,
        path: &str,
        source: &str,
        alt: &str,
        p: &mut Paragraph,
        font: Font,
    ) -> Result<()> {
        let Some(target) = destination(path, source).filter(|_| !source.is_empty()) else {
            p.text(alt, font);
            return Ok(());
        };
        if let Some(id) = self.export.image(target.path.clone())? {
            self.drawing(id, alt, p, 864.0);
        } else if self
            .export
            .book
            .manifest
            .iter()
            .any(|item| item.path == target.path && item.media_type == "image/svg+xml")
        {
            let bytes = self
                .export
                .book
                .read_bytes_limited(&target.path, super::IMAGE_LIMIT)?;
            let text = crate::plain::decode(&bytes)?;
            if let Ok(tree) = parse_xml(&text) {
                self.svg(tree.root_element(), &target.path, alt, p, font)?;
            }
        } else {
            p.text(alt, font);
        }
        Ok(())
    }

    fn drawing(&mut self, id: usize, alt: &str, p: &mut Paragraph, max_height: f64) {
        self.export.drawings += 1;
        let occurrence = self.export.drawings;
        let image = &self.export.images[id - 1];
        let scale = (1.0f64)
            .min(624.0 / image.width as f64)
            .min(max_height / image.height as f64);
        let width = (image.width as f64 * scale * 9525.0).round() as u64;
        let height = (image.height as f64 * scale * 9525.0).round() as u64;
        let alt = xml_escape(alt);
        let blip = if image.svg.is_some() {
            let namespace = super::vector::OFFICE_SVG;
            format!(
                concat!(
                    r#"<a:blip r:embed="image{0}"><a:extLst>"#,
                    r#"<a:ext uri="{{96DAC541-7B7A-43D3-8B79-37D633B846F1}}">"#,
                    r#"<asvg:svgBlip xmlns:asvg="{1}" r:embed="vector{0}"/>"#,
                    "</a:ext></a:extLst></a:blip>",
                ),
                id, namespace
            )
        } else {
            format!(r#"<a:blip r:embed="image{id}"/>"#)
        };
        write!(p.runs, concat!(
            r#"<w:r><w:drawing><wp:inline><wp:extent cx="{width}" cy="{height}"/>"#,
            r#"<wp:docPr id="{occurrence}" name="Image {occurrence}" descr="{alt}"/><a:graphic>"#,
            r#"<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
            r#"<pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="Image {id}" descr="{alt}"/><pic:cNvPicPr/></pic:nvPicPr>"#,
            r#"<pic:blipFill>{blip}<a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
            r#"<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{width}" cy="{height}"/></a:xfrm>"#,
            r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>"#,
            "</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
        ), width=width, height=height, occurrence=occurrence, alt=alt, id=id, blip=blip).unwrap();
        p.started = true;
    }

    fn drop_cap(&mut self, node: Node<'_, '_>, p: &mut Paragraph, font: Font) -> Result<bool> {
        let Some((path, initial, fallback)) = self.styles.drop_cap(node, self.path) else {
            return Ok(false);
        };
        let image = if self.export.book.archive.index_for_name(&path).is_some() {
            self.export.image(path)?
        } else {
            None
        };
        self.anchor(node, p);
        for span in initial.ancestors().take_while(|span| *span != node) {
            self.anchor(span, p);
        }
        if let Some(id) = image {
            let (prefix, letter) =
                fallback.split_at(fallback.char_indices().next_back().unwrap().0);
            p.text(prefix, font);
            // The picture supplies the displayed initial. Retain the native
            // character as hidden text for text extraction and editing.
            p.text(
                letter,
                Font {
                    hidden: true,
                    ..font
                },
            );
            self.drawing(id, letter, p, 864.0);
        } else {
            p.text(fallback, font);
        }
        Ok(true)
    }

    fn svg(
        &mut self,
        node: Node<'_, '_>,
        path: &str,
        fallback: &str,
        p: &mut Paragraph,
        font: Font,
    ) -> Result<()> {
        let alt = node
            .attribute("aria-label")
            .or_else(|| {
                node.children()
                    .find(|n| n.has_tag_name("title"))
                    .and_then(|n| n.text())
            })
            .unwrap_or(fallback);
        let spine_page = path == self.path && node == node.document().root_element();
        let vector = crate::svg_bundle::vector_content(node);
        let allow_blank = spine_page
            && !vector
            && !node
                .descendants()
                .any(|node| node.has_tag_name((SVG, "image")));
        if spine_page || vector {
            if let Some(id) = self.export.vector_image(node, path, allow_blank)? {
                self.drawing(id, alt, p, if spine_page { 832.0 } else { 864.0 });
                return Ok(());
            }
        }
        if let Some(source) = node
            .descendants()
            .find(|n| n.has_tag_name((SVG, "image")))
            .and_then(image_href)
        {
            // SVG wrappers commonly carry a raster cover. Embed that raster
            // directly, rejecting SVG-to-SVG recursion.
            let raster = destination(path, source).is_some_and(|dest| {
                self.export
                    .book
                    .manifest
                    .iter()
                    .any(|item| item.path == dest.path && item.media_type != "image/svg+xml")
            });
            if raster {
                return self.asset(path, source, alt, p, font);
            }
        }
        p.text(alt, font);
        Ok(())
    }

    fn walk(
        &mut self,
        node: Node<'_, '_>,
        p: &mut Paragraph,
        out: &mut String,
        font: Font,
        depth: usize,
    ) -> Result<()> {
        if node.is_text() {
            p.text(node.text().unwrap_or_default(), font);
            return Ok(());
        }
        if !node.is_element() || hidden(node) {
            return Ok(());
        }
        if !self.in_note
            && !self.export.notes.is_empty()
            && anchor(node).is_some_and(|id| {
                self.export.notes.contains_key(&Destination {
                    path: self.path.to_owned(),
                    fragment: id.to_owned(),
                })
            })
        {
            return Ok(());
        }
        let name = tag(node);
        let block =
            is_block(name) || matches!(name, "html" | "body" | "ul" | "ol" | "table" | "dl");
        let pagination = if self.in_note {
            [None; 2]
        } else {
            self.styles.page_breaks(node, block)
        };
        if pagination[0].is_some() {
            if block {
                self.flush(p, out, false);
                self.queue_break(pagination[0]);
            } else {
                p.page_break();
            }
        }
        let explicit_direction = direction(node);
        let parent_font = font;
        let font = self.block_font(node, parent_font);
        let inline_direction = explicit_direction.filter(|_| {
            !is_block(name) && !matches!(name, "html" | "body" | "ul" | "ol" | "table")
        });
        let serial = p.serial;
        if inline_direction.is_some() {
            p.write_pending_space(parent_font);
        }
        let from = p.runs.len();
        if self.drop_cap(node, p, font)? {
            return Ok(());
        }
        match name {
            "br" => {
                self.anchor(node, p);
                p.line();
            }
            "img" => {
                self.anchor(node, p);
                self.asset(
                    self.path,
                    node.attribute("src").unwrap_or_default(),
                    node.attribute("alt").unwrap_or_default(),
                    p,
                    font,
                )?;
            }
            "ruby" if is_ruby_tag(node, "ruby") => {
                self.anchor(node, p);
                let language = self.export.book.language.as_deref().unwrap_or("und");
                render_ruby(node, p, font, language, &self.styles);
            }
            "math" if super::math::is_equation(node) => {
                self.anchor(node, p);
                let block = node.attribute("display") == Some("block") && !p.inside_link;
                if block {
                    p.pending_space = false;
                } else {
                    p.write_pending_space(font);
                }
                super::math::write(node, &mut p.runs, block);
                p.started = true;
            }
            "svg" if node.tag_name().namespace() == Some(SVG) => {
                self.anchor(node, p);
                self.svg(node, self.path, "", p, font)?;
            }
            "a" => {
                self.anchor(node, p);
                if self.note_reference(node, p, font) {
                    return Ok(());
                }
                let link = (!p.inside_link)
                    .then(|| node.attribute("href").and_then(|href| self.href(href)))
                    .flatten();
                let serial = p.serial;
                let prev = p.inside_link;
                p.inside_link = true;
                let from = p.runs.len();
                for child in node.children() {
                    self.walk(child, p, out, font, depth)?;
                }
                p.inside_link = prev;
                // HTML permits a block inside an anchor. Only wrap intact
                // inline runs, since Word links belong inside a paragraph.
                if let Some(link) = link.filter(|_| p.serial == serial && p.runs.len() > from) {
                    p.runs
                        .insert_str(from, &format!(r#"<w:hyperlink {link} w:history="1">"#));
                    p.runs.push_str("</w:hyperlink>");
                }
            }
            "ul" | "ol" => {
                self.flush(p, out, false);
                self.anchor(node, p);
                self.flush(p, out, false);
                self.list(node, out, font, depth)?;
            }
            "table" => {
                self.flush(p, out, false);
                self.anchor(node, p);
                self.flush(p, out, false);
                self.table(node, out, font, depth)?;
            }
            _ if is_block(name) => {
                let number = if p.started { None } else { p.number.take() };
                self.flush(p, out, false);
                let mut block = Paragraph {
                    style: paragraph_style(name),
                    number,
                    right_to_left: font.right_to_left,
                    alignment: alignment(node),
                    pre: p.pre || name == "pre",
                    inside_link: p.inside_link,
                    ..Paragraph::default()
                };
                self.anchor(node, &mut block);
                for child in node.children() {
                    self.walk(child, &mut block, out, font, depth)?;
                }
                self.flush(&mut block, out, name == "hr");
            }
            _ => {
                self.anchor(node, p);
                for child in node.children() {
                    self.walk(child, p, out, font, depth)?;
                }
            }
        }
        if let Some(rtl) = inline_direction.filter(|_| p.serial == serial && p.runs.len() > from) {
            let element = if name == "bdo" { "bdo" } else { "dir" };
            let value = if rtl { "rtl" } else { "ltr" };
            p.runs
                .insert_str(from, &format!(r#"<w:{element} w:val="{value}">"#));
            write!(p.runs, "</w:{element}>").unwrap();
        }
        if pagination[1].is_some() {
            if block {
                self.flush(p, out, false);
                self.queue_break(pagination[1]);
            } else {
                p.page_break();
            }
        }
        Ok(())
    }

    fn list(
        &mut self,
        node: Node<'_, '_>,
        out: &mut String,
        font: Font,
        depth: usize,
    ) -> Result<()> {
        let ordered = tag(node) == "ol";
        let reversed = ordered && node.has_attribute("reversed");
        let default_marker = if ordered {
            Marker::Decimal
        } else {
            Marker::Disc
        };
        let marker = self.styles.marker(node).unwrap_or(default_marker);
        let items = node
            .children()
            .filter(|child| child.has_tag_name("li") && !hidden(*child));
        let mut start = node
            .attribute("start")
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or_else(|| {
                if reversed {
                    items.clone().count() as i32
                } else {
                    1
                }
            });
        let mut previous = marker;
        let mut number = None;
        for child in items {
            let breaks = if self.in_note {
                [None; 2]
            } else {
                self.styles.page_breaks(child, true)
            };
            self.queue_break(breaks[0]);
            if let Some(value) = ordered
                .then(|| child.attribute("value")?.trim().parse::<i32>().ok())
                .flatten()
            {
                start = value;
                number = None;
            }
            let item_marker = self.styles.marker(child).unwrap_or(marker);
            let one_item = match item_marker {
                Marker::LowerLetter | Marker::UpperLetter => start <= 0 || start > 26,
                Marker::LowerRoman | Marker::UpperRoman => !(1..=3999).contains(&start),
                _ => false,
            };
            if reversed || item_marker != previous || one_item {
                number = None;
            }
            let id = *number.get_or_insert_with(|| {
                self.export.lists.push(List {
                    marker: item_marker,
                    start,
                    depth: depth.min(8),
                });
                self.export.lists.len()
            });
            if one_item {
                number = None;
            }
            previous = item_marker;
            start = start.saturating_add(if reversed { -1 } else { 1 });
            let font = self.block_font(child, font);
            let mut paragraph = Paragraph {
                number: Some(id),
                right_to_left: font.right_to_left,
                ..Paragraph::default()
            };
            self.anchor(child, &mut paragraph);
            for desc in child.children() {
                self.walk(desc, &mut paragraph, out, font, depth + 1)?;
            }
            self.flush(&mut paragraph, out, false);
            self.queue_break(breaks[1]);
        }
        Ok(())
    }

    fn table(
        &mut self,
        node: Node<'_, '_>,
        out: &mut String,
        font: Font,
        depth: usize,
    ) -> Result<()> {
        if let Some(caption) = node
            .children()
            .find(|n| n.has_tag_name("caption") && !hidden(*n))
        {
            let font = self.block_font(caption, font);
            let mut paragraph = Paragraph {
                style: Some("Caption"),
                right_to_left: font.right_to_left,
                ..Paragraph::default()
            };
            self.anchor(caption, &mut paragraph);
            for child in caption.children() {
                self.walk(child, &mut paragraph, out, font, depth)?;
            }
            self.flush(&mut paragraph, out, false);
        }
        let rows: Vec<_> = node
            .descendants()
            .filter(|row| {
                row.has_tag_name("tr")
                    && row.ancestors().skip(1).find(|n| n.has_tag_name("table")) == Some(node)
                    && visible(*row)
            })
            .collect();
        if rows.is_empty() {
            return Ok(());
        }
        if self.table_depth == 0 && !self.in_note {
            self.start_section(out);
        }
        self.table_depth += 1;
        let mut xml = String::new();
        let mut columns = 0;
        // Track each continuing merge by its first grid column.
        let mut merges: Vec<Option<(usize, usize)>> = vec![None; 256];
        for (row_index, row) in rows.iter().copied().enumerate() {
            let group = row.parent().unwrap();
            let breaks = if self.in_note {
                [None; 2]
            } else {
                self.styles.page_breaks(row, true)
            };
            self.queue_break(breaks[0]);
            let group_caps = if group == node {
                font.capitalization
            } else {
                self.styles.capitalization(group, font.capitalization)
            };
            let row_caps = self.styles.capitalization(row, group_caps);
            let group_font = if group == node { font } else { self.block_font(group, font) };
            let row_font = self.block_font(row, group_font);
            let row_rtl = direction(row)
                .or_else(|| (group != node).then(|| direction(group)).flatten())
                .unwrap_or(font.right_to_left);
            let remaining = || {
                rows[row_index..]
                    .iter()
                    .take_while(|r| r.parent() == Some(group))
                    .count()
            };
            let mut column = 0;
            let mut cells = row
                .children()
                .filter(|n| matches!(tag(*n), "td" | "th") && !hidden(*n))
                .peekable();
            xml.push_str("<w:tr>");
            if group.has_tag_name("thead") {
                xml.push_str("<w:trPr><w:tblHeader/></w:trPr>");
            }
            let mut first = true;
            let mut row_marks = Paragraph::default();
            if row_index == 0 || rows[row_index - 1].parent() != Some(group) {
                self.anchor(group, &mut row_marks);
            }
            self.anchor(row, &mut row_marks);
            while column < merges.len() {
                if let Some((width, count)) = merges[column] {
                    cell_start(&mut xml, width, Some("continue"));
                    self.flush(&mut row_marks, &mut xml, true);
                    xml.push_str("</w:tc>");
                    merges[column] = (count > 1).then(|| (width, count - 1));
                    column += width;
                } else if let Some(cell) = cells.next() {
                    let width = span(cell, "colspan").clamp(1, merges.len() - column);
                    let free = merges[column..column + width]
                        .iter()
                        .position(Option::is_some)
                        .unwrap_or(width);
                    let height = match span(cell, "rowspan") {
                        1 => 1,
                        0 => remaining(),
                        value => value.min(remaining()),
                    };
                    cell_start(&mut xml, free, (height > 1).then_some("restart"));
                    merges[column] = (height > 1).then(|| (free, height - 1));
                    let row_font = Font {
                        right_to_left: row_rtl,
                        capitalization: row_caps,
                        ..row_font
                    };
                    let cell_font = self.block_font(cell, row_font);
                    let mut paragraph = Paragraph {
                        alignment: alignment(cell),
                        right_to_left: cell_font.right_to_left,
                        ..Paragraph::default()
                    };
                    if first {
                        std::mem::swap(&mut paragraph.runs, &mut row_marks.runs);
                    }
                    self.anchor(cell, &mut paragraph);
                    let from = xml.len();
                    let cell_font = if cell.has_tag_name("th") {
                        cell_font.with_tag("strong")
                    } else {
                        cell_font
                    };
                    for child in cell.children() {
                        self.walk(child, &mut paragraph, &mut xml, cell_font, depth)?;
                    }
                    let need_paragraph = xml.len() == from || xml.ends_with("</w:tbl>");
                    self.flush(&mut paragraph, &mut xml, need_paragraph);
                    xml.push_str("</w:tc>");
                    column += free;
                } else if merges[column..].iter().any(Option::is_some) {
                    xml.push_str("<w:tc><w:p/></w:tc>");
                    column += 1;
                } else {
                    break;
                }
                first = false;
            }
            ensure!(
                cells.peek().is_none(),
                "DOCX table has more than 256 columns"
            );
            if first {
                xml.push_str("<w:tc>");
                self.flush(&mut row_marks, &mut xml, true);
                xml.push_str("</w:tc>");
                column = 1;
            }
            columns = columns.max(column);
            xml.push_str("</w:tr>");
            self.queue_break(breaks[1]);
        }
        self.table_depth -= 1;
        out.push_str(r#"<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/>"#);
        if font.right_to_left {
            out.push_str("<w:bidiVisual/>");
        }
        out.push_str(r#"<w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid>"#);
        for _ in 0..columns {
            write!(out, r#"<w:gridCol w:w="{}"/>"#, 9360 / columns).unwrap();
        }
        out.push_str("</w:tblGrid>");
        out.push_str(&xml);
        out.push_str("</w:tbl>");
        Ok(())
    }
}

fn is_ruby_tag(node: Node<'_, '_>, name: &str) -> bool {
    node.has_tag_name(("http://www.w3.org/1999/xhtml", name))
}

fn render_ruby(
    node: Node<'_, '_>,
    paragraph: &mut Paragraph,
    font: Font,
    fallback_lang: &str,
    styles: &PageStyles,
) {
    let nodes = node.children().filter(|node| {
        (node.is_text() || node.is_element()) && !hidden(*node) && !is_ruby_tag(*node, "rp")
    });
    let mut children = nodes.peekable();
    while children.peek().is_some() {
        let mut bases = Vec::new();
        let mut guides = Vec::new();
        while let Some(base) = children.next_if(|child| !is_ruby_tag(*child, "rt")) {
            bases.push(base);
        }
        while let Some(guide) = children.next_if(|child| {
            is_ruby_tag(*child, "rt")
                || (child.is_text() && child.text().is_some_and(|text| text.trim().is_empty()))
        }) {
            if guide.is_element() {
                guides.push(guide);
            }
        }
        // Older XHTML can group explicit rb elements before their corresponding rt elements.
        let explicit: Vec<_> = bases
            .iter()
            .copied()
            .filter(|base| base.is_element())
            .collect();
        if explicit.len() > 1
            && explicit.len() == guides.len()
            && explicit.iter().all(|base| is_ruby_tag(*base, "rb"))
            && bases.iter().all(|base| {
                base.is_element() || base.text().is_none_or(|text| text.trim().is_empty())
            })
        {
            for (base, guide) in explicit.into_iter().zip(guides) {
                ruby_pair(&[base], &[guide], paragraph, font, fallback_lang, styles);
            }
        } else {
            ruby_pair(&bases, &guides, paragraph, font, fallback_lang, styles);
        }
    }
}

fn ruby_pair(
    bases: &[Node<'_, '_>],
    guides: &[Node<'_, '_>],
    paragraph: &mut Paragraph,
    font: Font,
    fallback_lang: &str,
    styles: &PageStyles,
) {
    if guides.is_empty() {
        for &base in bases {
            ruby_runs(base, paragraph, font, styles, 0);
        }
        return;
    }
    let mut base = Paragraph::default();
    let mut guide = Paragraph::default();
    for &node in bases {
        ruby_runs(node, &mut base, font, styles, 0);
    }
    for &node in guides {
        guide.pending_space |= guide.started;
        ruby_runs(node, &mut guide, font, styles, 0);
    }
    if base.runs.is_empty() || guide.runs.is_empty() {
        if base.started || guide.started {
            paragraph.write_pending_space(font);
            paragraph.runs.push_str(&base.runs);
            paragraph.runs.push_str(&guide.runs);
            paragraph.started = true;
        }
        return;
    }
    let language = guides[0]
        .ancestors()
        .find_map(|node| {
            node.attribute(("http://www.w3.org/XML/1998/namespace", "lang"))
                .or_else(|| node.attribute("lang"))
        })
        .filter(|language| !language.is_empty())
        .unwrap_or(fallback_lang);
    paragraph.write_pending_space(font);
    font.run(&mut paragraph.runs);
    write!(
        paragraph.runs,
        concat!(
            r#"<w:ruby><w:rubyPr><w:rubyAlign w:val="center"/>"#,
            r#"<w:hps w:val="12"/><w:hpsRaise w:val="20"/><w:hpsBaseText w:val="22"/>"#,
            r#"<w:lid w:val="{}"/></w:rubyPr><w:rt>{}</w:rt><w:rubyBase>{}</w:rubyBase></w:ruby></w:r>"#
        ),
        xml_escape(language), guide.runs, base.runs
    ).unwrap();
    paragraph.started = true;
}

fn ruby_runs(
    node: Node<'_, '_>,
    paragraph: &mut Paragraph,
    font: Font,
    styles: &PageStyles,
    depth: usize,
) {
    if depth >= 96 || hidden(node) || is_ruby_tag(node, "rp") {
        return;
    }
    if let Some(text) = node.text().filter(|_| node.is_text()) {
        paragraph.text(text, font);
    } else if tag(node) == "img" {
        paragraph.text(node.attribute("alt").unwrap_or_default(), font);
    } else {
        let font = font.inside(node, styles, "");
        for child in node.children() {
            ruby_runs(child, paragraph, font, styles, depth + 1);
        }
    }
}

fn image_href<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    node.attribute("href")
        .or_else(|| node.attribute(("http://www.w3.org/1999/xlink", "href")))
}

fn span(node: Node<'_, '_>, name: &str) -> usize {
    node.attribute(name)
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(1)
}

fn cell_start(out: &mut String, width: usize, merge: Option<&str>) {
    out.push_str("<w:tc><w:tcPr>");
    if width > 1 {
        write!(out, r#"<w:gridSpan w:val="{width}"/>"#).unwrap();
    }
    if let Some(value) = merge {
        write!(out, r#"<w:vMerge w:val="{value}"/>"#).unwrap();
    }
    out.push_str("</w:tcPr>");
}

fn alignment(node: Node<'_, '_>) -> Option<&'static str> {
    let style = node.attribute("style").and_then(|styles| {
        styles
            .split(';')
            .filter_map(|rule| rule.split_once(':'))
            .filter_map(|(key, value)| {
                key.trim()
                    .eq_ignore_ascii_case("text-align")
                    .then_some(value.trim())
            })
            .next_back()
    });
    match style.or_else(|| node.attribute("align"))? {
        "left" | "start" => Some("left"),
        "right" | "end" => Some("right"),
        "center" => Some("center"),
        "justify" => Some("both"),
        _ => None,
    }
}

fn paragraph_style(tag: &str) -> Option<&'static str> {
    Some(match tag {
        "h1" => "Heading1",
        "h2" => "Heading2",
        "h3" => "Heading3",
        "h4" => "Heading4",
        "h5" => "Heading5",
        "h6" => "Heading6",
        "blockquote" => "Quote",
        "figcaption" => "Caption",
        _ => return None,
    })
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "section"
            | "article"
            | "blockquote"
            | "header"
            | "footer"
            | "aside"
            | "nav"
            | "main"
            | "pre"
            | "figure"
            | "figcaption"
            | "address"
            | "dt"
            | "dd"
            | "hr"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
    )
}

pub(super) struct Document {
    pub(super) main: String,
    pub(super) notes: Vec<(Kind, String)>,
}

pub(super) fn document(pages: &[Page], export: &mut Export<'_>) -> Result<Document> {
    let mut out = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<w:document xmlns:w="{}" xmlns:a="{}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#,
            r#" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing""#,
            r#" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>"#,
        ),
        WORD, DRAW
    );
    let mut sheets = Stylesheets::new(export.book);
    let mut renderer = Renderer {
        export,
        emitted: HashSet::new(),
        path: "",
        styles: PageStyles::default(),
        in_note: false,
        table_depth: 0,
        pending_break: None,
        section_start: None,
        has_content: false,
        right_to_left_pages: false,
        references: HashMap::new(),
        next_note_id: 1,
    };
    let mut previous_image = false;
    for (index, page) in pages.iter().enumerate() {
        renderer.path = &page.path;
        let mut paragraph = Paragraph {
            page_break_before: previous_image,
            ..Paragraph::default()
        };
        renderer.mark("", &mut paragraph);
        match &page.content {
            Content::Markup(text) => {
                let tree = parse_xml(text).with_context(|| format!("cannot read {}", page.path))?;
                let root = body(&tree).context("missing chapter body")?;
                renderer.styles =
                    sheets.page(tree.root_element(), &page.path, renderer.export.book);
                // The page element can set a language, weight or slant for the whole chapter.
                let page_font = root
                    .parent_element()
                    .map_or_else(Font::default, |page| renderer.block_font(page, Font::default()));
                let font = Font {
                    right_to_left: inherited_direction(root),
                    capitalization: root
                        .parent_element()
                        .map(|parent| renderer.inherited_capitalization(parent))
                        .unwrap_or_default(),
                    ..page_font
                };
                paragraph.right_to_left = font.right_to_left;
                renderer.right_to_left_pages = renderer
                    .export
                    .book
                    .page_progression
                    .map_or(font.right_to_left, |direction| direction == "rtl");
                let svg_page = root.has_tag_name((SVG, "svg"));
                if svg_page {
                    paragraph.page_break_before = index > 0;
                    paragraph.alignment = Some("center");
                }
                renderer.walk(root, &mut paragraph, &mut out, font, 0)?;
                previous_image = svg_page;
            }
            Content::Raster => {
                let image = renderer
                    .export
                    .image(page.path.clone())?
                    .with_context(|| format!("cannot embed spine image {}", page.path))?;
                paragraph.page_break_before = index > 0;
                paragraph.alignment = Some("center");
                // Reserve room for line spacing within the printable page.
                renderer.drawing(image, "", &mut paragraph, 832.0);
                previous_image = true;
            }
        }
        renderer.flush(&mut paragraph, &mut out, false);
        ensure!(
            out.len() <= 256 << 20,
            "DOCX document markup exceeds the size limit"
        );
    }
    section_properties(&mut out, renderer.section_start);
    out.push_str("</w:body></w:document>");
    let mut notes = Vec::new();
    let mut note_bytes = 0usize;
    let mut paths: HashSet<_> = renderer
        .references
        .keys()
        .map(|target| target.path.clone())
        .collect();
    renderer.in_note = true;
    for page in pages {
        if !paths.remove(&page.path) {
            continue;
        }
        let Content::Markup(text) = &page.content else {
            continue;
        };
        let tree = parse_xml(text)?;
        let root = body(&tree).context("missing chapter body")?;
        renderer.path = &page.path;
        renderer.styles = sheets.page(tree.root_element(), &page.path, renderer.export.book);
        for node in root.descendants().filter(Node::is_element) {
            let Some(id) = anchor(node) else { continue };
            let target = Destination {
                path: page.path.clone(),
                fragment: id.to_owned(),
            };
            if let Some(references) = renderer.references.remove(&target) {
                for reference in references {
                    let text = renderer.note(node, &reference)?;
                    note_bytes += text.len();
                    ensure!(
                        note_bytes <= 256 << 20,
                        "DOCX note markup exceeds the size limit"
                    );
                    notes.push((reference.kind, reference.id, text));
                }
            }
        }
    }
    notes.sort_by_key(|(kind, id, _)| (*kind, *id));
    let mut parts = Vec::new();
    for (kind, _, text) in notes {
        if parts.last().is_none_or(|(previous, _)| *previous != kind) {
            parts.push((kind, String::new()));
        }
        parts.last_mut().unwrap().1.push_str(&text);
    }
    Ok(Document {
        main: out,
        notes: parts,
    })
}
