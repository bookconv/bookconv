//! Embedded OpenType faces and explicit font slots in WordprocessingML.

use super::{attr, child, read_part, relation_attr, relations, relationship_part, word};
use super::{xml_part, File, Node, Relations, Resource, RunStyle, ZipArchive};
use crate::util::xml_escape;
use roxmltree::Document;
use std::{collections::HashMap, fmt::Write as _};
use ttf_parser::{Face, Permissions};

const FONT_LIMIT: u64 = 16 << 20;
const FONTS_LIMIT: usize = 64 << 20;

#[derive(Clone, Copy, Default)]
pub(super) struct Slots<'a> {
    ascii: Option<&'a str>,
    ansi: Option<&'a str>,
    east_asia: Option<&'a str>,
    complex: Option<&'a str>,
    east_asian_hint: Option<bool>,
    force_complex: Option<bool>,
    complex_bold: Option<bool>,
    complex_italic: Option<bool>,
}

impl<'a> Slots<'a> {
    pub(super) fn read(properties: Node<'a, '_>) -> Self {
        let list = child(properties, "rFonts");
        let name = |explicit, theme| {
            let list = list?;
            if attr(list, theme).is_some() {
                Some("")
            } else {
                attr(list, explicit)
            }
        };
        Self {
            ascii: name("ascii", "asciiTheme"),
            ansi: name("hAnsi", "hAnsiTheme"),
            east_asia: name("eastAsia", "eastAsiaTheme"),
            complex: name("cs", "cstheme"),
            east_asian_hint: list
                .and_then(|node| attr(node, "hint"))
                .map(|hint| hint == "eastAsia"),
            force_complex: super::toggle(properties, "cs"),
            complex_bold: super::toggle(properties, "bCs"),
            complex_italic: super::toggle(properties, "iCs"),
        }
    }

    pub(super) fn overlay(self, direct: Self) -> Self {
        Self {
            ascii: direct.ascii.or(self.ascii),
            ansi: direct.ansi.or(self.ansi),
            east_asia: direct.east_asia.or(self.east_asia),
            complex: direct.complex.or(self.complex),
            east_asian_hint: direct.east_asian_hint.or(self.east_asian_hint),
            force_complex: direct.force_complex.or(self.force_complex),
            complex_bold: direct.complex_bold.or(self.complex_bold),
            complex_italic: direct.complex_italic.or(self.complex_italic),
        }
    }
}

#[derive(Default)]
pub(super) struct Embedded {
    families: HashMap<String, usize>,
    pub(super) css: String,
}

fn decode(font: &mut [u8], key: Option<&str>) -> Option<&'static str> {
    if let Some(key) = key {
        let key = key.strip_prefix('{')?.strip_suffix('}')?;
        let mut decoded = [0u8; 16];
        let mut digits = key.split('-');
        let mut index = 0;
        for length in [8, 4, 4, 4, 12] {
            let segment = digits.next()?.as_bytes();
            if segment.len() != length {
                return None;
            }
            for pair in segment.as_chunks::<2>().0 {
                let hex = |b: u8| (b as char).to_digit(16).map(|n| n as u8);
                decoded[index] = hex(pair[0])? * 16 + hex(pair[1])?;
                index += 1;
            }
        }
        if digits.next().is_some() {
            return None;
        }
        // Word uses the GUID bytes in reverse order, repeated twice.
        for (index, byte) in font.get_mut(..32)?.iter_mut().enumerate() {
            *byte ^= decoded[15 - index % 16];
        }
    }
    let format = match font.get(..4)? {
        b"OTTO" => "otf",
        b"\0\x01\0\0" | b"true" => "ttf",
        _ => return None,
    };
    let face = Face::parse(font, 0).ok()?;
    (face.is_outline_embedding_allowed()
        && matches!(
            face.permissions(),
            Some(Permissions::Installable | Permissions::Editable)
        ))
    .then_some(format)
}

impl Embedded {
    pub(super) fn read(zip: &mut ZipArchive<File>, links: &Relations) -> (Self, Vec<Resource>) {
        let mut result = Self::default();
        let mut resources = Vec::new();
        let Some(path) = relationship_part(links, "fontTable") else {
            return (result, resources);
        };
        let (Ok(Some(xml)), Ok(links)) = (xml_part(zip, path), relations(zip, path)) else {
            return (result, resources);
        };
        let Ok(table) = Document::parse(&xml) else {
            return (result, resources);
        };
        let mut remaining = FONTS_LIMIT;
        let root = table.root_element();
        if !word(root, "fonts") {
            return (result, resources);
        }

        // A relationship may deliberately reuse the same face for multiple styles.
        let mut loaded = HashMap::new();
        for entry in root.children().filter(|node| word(*node, "font")) {
            let Some(name) = attr(entry, "name").filter(|name| !name.is_empty()) else {
                continue;
            };
            let name = name.to_lowercase();
            for (tag, weight, style) in [
                ("embedRegular", "normal", "normal"),
                ("embedBold", "bold", "normal"),
                ("embedItalic", "normal", "italic"),
                ("embedBoldItalic", "bold", "italic"),
            ] {
                let Some(node) = child(entry, tag) else {
                    continue;
                };
                let Some(rel) = relation_attr(node, "id")
                    .and_then(|id| links.get(id))
                    .filter(|rel| !rel.external && rel.kind == "font")
                else {
                    continue;
                };
                let key = attr(node, "fontKey");
                let resource = loaded.entry((rel.target.as_str(), key)).or_insert_with(|| {
                    let mut bytes =
                        read_part(zip, &rel.target, FONT_LIMIT.min(remaining as u64)).ok()??;
                    remaining -= bytes.len();
                    let extension = decode(&mut bytes, key)?;
                    let name = format!("fonts/face-{}.{extension}", resources.len() + 1);
                    resources.push(Resource {
                        name,
                        media_type: if extension == "otf" {
                            "font/otf"
                        } else {
                            "font/ttf"
                        },
                        data: bytes,
                        cover: false,
                    });
                    Some(resources.len() - 1)
                });
                let Some(index) = resource else { continue };
                let next_family = result.families.len() + 1;
                let family = result.families.entry(name.clone()).or_insert(next_family);
                let url = &resources[*index].name;
                writeln!(result.css, "@font-face{{font-family:pagemink-word-{family};font-weight:{weight};font-style:{style};src:url({url})}}").unwrap();
            }
        }
        (result, resources)
    }

    pub(super) fn text(&self, out: &mut String, text: &str, style: RunStyle<'_>) {
        if self.families.is_empty() {
            out.push_str(&xml_escape(text));
            return;
        }
        let slots = style.fonts;
        let family = |name: Option<&str>| self.families.get(&name?.to_lowercase()).copied();
        let ascii = family(slots.ascii);
        let ansi = family(slots.ansi);
        let east_asia = family(slots.east_asia);
        let complex = family(slots.complex);
        let force_complex = slots.force_complex == Some(true) || style.rtl == Some(true);
        let (bold, italic) = if force_complex {
            (slots.complex_bold, slots.complex_italic)
        } else {
            (style.bold, style.italic)
        };
        let weight = if bold == Some(true) { "bold" } else { "normal" };
        let slant = if italic == Some(true) {
            "italic"
        } else {
            "normal"
        };
        let write = |out: &mut String, text, face| {
            if let Some(face) = face {
                write!(out, r#"<span style="font-family:pagemink-word-{face};font-weight:{weight};font-style:{slant}">"#).unwrap();
            }
            out.push_str(&xml_escape(text));
            if face.is_some() {
                out.push_str("</span>");
            }
        };
        if force_complex {
            write(out, text, complex);
            return;
        }
        if [ascii, ansi, east_asia]
            .into_iter()
            .all(|face| face == ascii)
        {
            write(out, text, ascii);
            return;
        }
        let mut start = 0;
        let mut current = None;
        let hint = slots.east_asian_hint == Some(true);
        let prefer_ascii = slots
            .east_asia
            .is_some_and(|name| name.eq_ignore_ascii_case("Times New Roman"))
            && slots
                .ascii
                .zip(slots.ansi)
                .is_some_and(|(ascii, ansi)| ascii.eq_ignore_ascii_case(ansi));
        // Select the explicit Word font slot for each Unicode range.
        for (index, c) in text.char_indices() {
            let next = if prefer_ascii {
                ascii
            } else {
                match c as u32 {
                    0..=0x7f | 0x590..=0x7bf | 0xfb1d..=0xfdff | 0xfe70..=0xfefe => ascii,
                    0x1100..=0x11ff
                    | 0x2f00..=0x2fdf
                    | 0x2ff0..=0x9faf
                    | 0xa000..=0xa4cf
                    | 0xac00..=0xd7af
                    | 0xf900..=0xfaff
                    | 0xfe30..=0xfe6f
                    | 0xff00..=0xffef
                    | 0x10000..=0x10ffff => east_asia,
                    0xa1
                    | 0xa4
                    | 0xa7..=0xa8
                    | 0xaa
                    | 0xad
                    | 0xaf
                    | 0xb0..=0xb4
                    | 0xb6..=0xba
                    | 0xbc..=0xbf
                    | 0xd7
                    | 0xf7
                    | 0x2b0..=0x3cf
                    | 0x400..=0x4ff
                    | 0x2000..=0x27bf
                    | 0x2e80..=0x2eff
                    | 0xe000..=0xf8ff
                    | 0xfb00..=0xfb1c
                        if hint =>
                    {
                        east_asia
                    }
                    _ => ansi,
                }
            };
            if next != current {
                if index > start {
                    write(out, &text[start..index], current);
                }
                start = index;
                current = next;
            }
        }
        if start < text.len() {
            write(out, &text[start..], current);
        }
    }
}
