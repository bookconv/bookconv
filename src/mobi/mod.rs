//! Kindle reader: MOBI, AZW and AZW3 (KF8) files.
//!
//! The container is a PalmDB file. Record 0 holds the PalmDOC and MOBI
//! headers; text records follow, then images and other resources. A file may
//! hold an old MOBI book, a KF8 book, or both (a "combo" file).

mod decompress;
mod font;
mod index;
mod kf8;
mod mobi6;
mod xhtml;

use crate::publication::{Publication, Resource};
use anyhow::{anyhow, bail, Context, Result};
use std::path::Path;

pub(crate) const NONE: u32 = 0xffff_ffff;

pub(crate) fn u16be(d: &[u8], o: usize) -> Result<u16> {
    d.get(o..o.wrapping_add(2))
        .map(|b| u16::from_be_bytes([b[0], b[1]]))
        .ok_or_else(|| anyhow!("file is truncated or corrupt"))
}

pub(crate) fn u32be(d: &[u8], o: usize) -> Result<u32> {
    d.get(o..o.wrapping_add(4))
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| anyhow!("file is truncated or corrupt"))
}

pub(crate) struct Container {
    data: Vec<u8>,
    offsets: Vec<usize>,
}

impl Container {
    fn parse(data: Vec<u8>) -> Result<Self> {
        if data.len() < 78 {
            bail!("not a Kindle book (file is too small)");
        }
        let ident = &data[60..68];
        if ident != b"BOOKMOBI" {
            if data.starts_with(b"\xeaDRMION") || data.starts_with(b"CONT") {
                bail!("this is a KFX book; KFX is not supported yet");
            }
            if data.starts_with(b"PK") {
                bail!("this file is a zip archive, not a Kindle book (is it really an EPUB?)");
            }
            bail!("not a Kindle book (MOBI/AZW/AZW3 signature is missing)");
        }
        let n = u16be(&data, 76)? as usize;
        if n == 0 {
            bail!("Kindle book has no records");
        }
        let mut offsets = Vec::with_capacity(n + 1);
        for i in 0..n {
            offsets.push(u32be(&data, 78 + 8 * i)? as usize);
        }
        offsets.push(data.len());
        if offsets.windows(2).any(|w| w[0] > w[1]) {
            bail!("Kindle book is corrupt (record table is out of order)");
        }
        Ok(Container { data, offsets })
    }

    pub(crate) fn count(&self) -> usize {
        self.offsets.len() - 1
    }

    pub(crate) fn record(&self, i: usize) -> Result<&[u8]> {
        if i >= self.count() {
            bail!("Kindle book is corrupt (record {i} is missing)");
        }
        Ok(&self.data[self.offsets[i]..self.offsets[i + 1]])
    }
}

#[derive(Clone)]
pub(crate) struct Header {
    /// Record number of this header (0, or the KF8 boundary in a combo file).
    pub start: usize,
    pub compression: u16,
    pub text_records: usize,
    pub encryption: u16,
    pub codepage: u32,
    pub version: u32,
    pub language_code: u32,
    pub first_resource: u32,
    pub huff_offset: u32,
    pub huff_count: u32,
    pub extra_flags: u32,
    pub ncx_index: u32,
    pub fdst: u32,
    pub fragment_index: u32,
    pub skeleton_index: u32,
    pub title: String,
    pub exth: Vec<(u32, Vec<u8>)>,
}

impl Header {
    fn parse(c: &Container, start: usize) -> Result<Header> {
        let rec = c.record(start)?;
        if rec.get(16..20) != Some(b"MOBI") {
            bail!("Kindle book is corrupt (MOBI header is missing)");
        }
        let header_len = u32be(rec, 20)? as usize;
        let field = |o: usize| -> u32 {
            if o + 4 <= 16 + header_len {
                u32be(rec, o).unwrap_or(NONE)
            } else {
                NONE
            }
        };
        let version = u32be(rec, 0x24)?;
        let codepage = u32be(rec, 0x1c)?;
        let extra_flags = if header_len >= 0xe4 && version >= 5 {
            u16be(rec, 0xf2).unwrap_or(0) as u32
        } else {
            0
        };

        let mut exth = Vec::new();
        let exth_flags = field(0x80);
        if exth_flags != NONE && exth_flags & 0x40 != 0 {
            let base = 16 + header_len;
            if rec.get(base..base + 4) == Some(b"EXTH") {
                let count = u32be(rec, base + 8)? as usize;
                let mut pos = base + 12;
                for _ in 0..count {
                    let (Ok(kind), Ok(len)) = (u32be(rec, pos), u32be(rec, pos + 4)) else {
                        break;
                    };
                    let len = len as usize;
                    if len < 8 {
                        break;
                    }
                    let Some(data) = rec.get(pos + 8..pos + len) else { break };
                    exth.push((kind, data.to_vec()));
                    pos += len;
                }
            }
        }

        let title_off = u32be(rec, 0x54)? as usize;
        let title_len = u32be(rec, 0x58)? as usize;
        let mut title = rec
            .get(title_off..title_off.saturating_add(title_len))
            .map(|b| decode(b, codepage))
            .unwrap_or_default();
        if let Some((_, t)) = exth.iter().find(|(k, _)| *k == 503) {
            title = decode(t, codepage);
        }

        Ok(Header {
            start,
            compression: u16be(rec, 0)?,
            text_records: u16be(rec, 8)? as usize,
            encryption: u16be(rec, 12)?,
            codepage,
            version,
            language_code: field(0x5c),
            first_resource: field(0x6c),
            huff_offset: field(0x70),
            huff_count: field(0x74),
            extra_flags,
            ncx_index: field(0xf4),
            fdst: if version >= 8 { field(0xc0) } else { NONE },
            fragment_index: if version >= 8 { field(0xf8) } else { NONE },
            skeleton_index: if version >= 8 { field(0xfc) } else { NONE },
            title: title.trim().to_string(),
            exth,
        })
    }

    pub(crate) fn exth_u32(&self, kind: u32) -> Option<u32> {
        let (_, d) = self.exth.iter().find(|(k, _)| *k == kind)?;
        (d.len() >= 4).then(|| u32::from_be_bytes([d[0], d[1], d[2], d[3]]))
    }

    pub(crate) fn exth_strings(&self, kind: u32) -> Vec<String> {
        self.exth
            .iter()
            .filter(|(k, _)| *k == kind)
            .map(|(_, d)| decode(d, self.codepage).trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub(crate) fn language(&self) -> String {
        if let Some(l) = self.exth_strings(524).into_iter().next() {
            return l;
        }
        match self.language_code & 0xff {
            1 => "ar",
            4 => "zh",
            7 => "de",
            9 => "en",
            10 => "es",
            12 => "fr",
            16 => "it",
            17 => "ja",
            19 => "nl",
            22 => "pt",
            25 => "ru",
            32 => "ur",
            57 => "hi",
            _ => "en",
        }
        .to_string()
    }
}

const CP1252_HIGH: [char; 32] = [
    '\u{20ac}', '\u{fffd}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{fffd}', '\u{17d}', '\u{fffd}',
    '\u{fffd}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{fffd}', '\u{17e}', '\u{178}',
];

/// Decode book text: UTF-8 when the codepage says so, Windows-1252 otherwise.
pub(crate) fn decode(bytes: &[u8], codepage: u32) -> String {
    if codepage == 65001 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9f => CP1252_HIGH[(b - 0x80) as usize],
            _ => b as char,
        })
        .collect()
}

/// Size of the trailing entries appended to a text record.
fn trailing_size(rec: &[u8], flags: u32) -> usize {
    let entry = |size: usize| -> usize {
        let (mut bitpos, mut result, mut size) = (0u32, 0usize, size);
        if size == 0 {
            return 0;
        }
        loop {
            let v = rec[size - 1];
            result |= ((v & 0x7f) as usize) << bitpos;
            bitpos += 7;
            size -= 1;
            if v & 0x80 != 0 || bitpos >= 28 || size == 0 {
                return result;
            }
        }
    };
    let mut num = 0usize;
    let mut test = flags >> 1;
    while test != 0 {
        if test & 1 != 0 {
            num += entry(rec.len().saturating_sub(num));
        }
        test >>= 1;
    }
    if flags & 1 != 0 && num < rec.len() {
        num += (rec[rec.len() - num - 1] & 3) as usize + 1;
    }
    num.min(rec.len())
}

/// Decompress and join all text records of one book.
pub(crate) fn raw_text(c: &Container, h: &Header) -> Result<Vec<u8>> {
    let mut huff = match h.compression {
        1 | 2 => None,
        17480 => {
            if h.huff_offset == NONE || h.huff_count == 0 || h.huff_count as usize > c.count() {
                bail!("compressed text dictionary (HUFF) is missing");
            }
            let first = h.start + h.huff_offset as usize;
            let mut reader = decompress::HuffCdic::new(c.record(first)?)?;
            for i in 1..h.huff_count as usize {
                reader.add_cdic(c.record(first + i)?)?;
            }
            Some(reader)
        }
        other => bail!("unknown text compression type {other}"),
    };
    let mut out = Vec::with_capacity(h.text_records * 4096);
    for i in 1..=h.text_records {
        let rec = c.record(h.start + i)?;
        let body = &rec[..rec.len() - trailing_size(rec, h.extra_flags)];
        match (h.compression, huff.as_mut()) {
            (1, _) => out.extend_from_slice(body),
            (2, _) => decompress::palmdoc(body, &mut out),
            (_, Some(reader)) => reader.unpack(body, &mut out)?,
            _ => unreachable!(),
        }
    }
    Ok(out)
}

fn sniff(data: &[u8]) -> Option<(&'static str, &'static str)> {
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(("jpg", "image/jpeg"))
    } else if data.starts_with(b"\x89PNG") {
        Some(("png", "image/png"))
    } else if data.starts_with(b"GIF8") {
        Some(("gif", "image/gif"))
    } else if data.len() > 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some(("webp", "image/webp"))
    } else if data.len() > 14 && data.starts_with(b"BM") && data[6..10] == [0, 0, 0, 0] {
        Some(("bmp", "image/bmp"))
    } else {
        None
    }
}

/// Image and font resources, indexed by offset from the first resource record.
pub(crate) struct Resources {
    /// `names[i]` is the file name for resource record `first + i`, when it is a supported resource.
    pub names: Vec<Option<String>>,
    pub items: Vec<Resource>,
}

pub(crate) fn resources(c: &Container, first: usize, cover_offset: Option<u32>) -> Resources {
    let mut names = Vec::new();
    let mut items = Vec::new();
    for i in first..c.count() {
        let Ok(rec) = c.record(i) else { break };
        if rec.starts_with(b"BOUNDARY") {
            break;
        }
        let offset = i - first;
        let resource = if let Some((ext, media_type)) = sniff(rec) {
            Some(Resource {
                name: format!("images/img{:04}.{ext}", offset + 1),
                media_type,
                data: rec.to_vec(),
                cover: cover_offset == Some(offset as u32),
            })
        } else {
            font::read(rec, offset + 1)
        };
        names.push(resource.as_ref().map(|item| item.name.clone()));
        items.extend(resource);
    }
    Resources { names, items }
}

struct Opened {
    container: Container,
    main: Header,
    kf8: Option<Header>,
}

fn open(path: &Path) -> Result<Opened> {
    let data = std::fs::read(path).with_context(|| format!("cannot open {}", path.display()))?;
    let container = Container::parse(data).with_context(|| path.display().to_string())?;
    let main = Header::parse(&container, 0)?;
    let kf8 = if main.version >= 8 {
        Some(main.clone())
    } else {
        match main.exth_u32(121) {
            Some(b) if b != NONE && (b as usize) < container.count() && b > 0 => {
                let boundary = container.record(b as usize - 1)?;
                if boundary.starts_with(b"BOUNDARY") {
                    Header::parse(&container, b as usize).ok()
                } else {
                    None
                }
            }
            _ => None,
        }
    };
    Ok(Opened {
        container,
        main,
        kf8,
    })
}

fn check_drm(path: &Path, o: &Opened) -> Result<()> {
    let enc = o.kf8.as_ref().map(|h| h.encryption).unwrap_or(0) | o.main.encryption;
    if enc != 0 {
        bail!(
            "{} is DRM-protected; bookconv does not remove DRM",
            path.display()
        );
    }
    Ok(())
}

/// Read a Kindle book into the format-neutral model.
pub fn read(path: &Path) -> Result<Publication> {
    let o = open(path)?;
    check_drm(path, &o)?;
    let mut book = match &o.kf8 {
        Some(h8) => kf8::build(&o.container, &o.main, h8)?,
        None => mobi6::build(&o.container, &o.main)?,
    };
    if book.title.is_empty() {
        book.title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Untitled")
            .to_string();
    }
    Ok(book)
}

pub struct Info {
    pub title: String,
    pub authors: Vec<String>,
    pub language: String,
    pub kind: &'static str,
    pub compression: &'static str,
    pub drm: bool,
    pub text_records: usize,
    pub images: usize,
}

pub fn info(path: &Path) -> Result<Info> {
    let o = open(path)?;
    let h = o.kf8.as_ref().unwrap_or(&o.main);
    let first = first_resource(&o.container, &o.main, o.kf8.as_ref());
    let kind = match (&o.kf8, o.main.version >= 8) {
        (Some(_), true) => "AZW3 (KF8)",
        (Some(_), false) => "MOBI + KF8 (combo)",
        (None, _) => "MOBI (old format)",
    };
    let mut authors = h.exth_strings(100);
    if authors.is_empty() {
        authors = o.main.exth_strings(100);
    }
    Ok(Info {
        title: if h.title.is_empty() { o.main.title.clone() } else { h.title.clone() },
        authors,
        language: h.language(),
        kind,
        compression: match h.compression {
            1 => "none",
            2 => "PalmDOC",
            17480 => "HUFF/CDIC",
            _ => "unknown",
        },
        drm: h.encryption != 0 || o.main.encryption != 0,
        text_records: h.text_records,
        images: (first..o.container.count())
            .map_while(|i| o.container.record(i).ok())
            .take_while(|record| !record.starts_with(b"BOUNDARY"))
            .filter(|record| sniff(record).is_some())
            .count(),
    })
}

/// Combo files share the resources addressed by the first (MOBI) header.
pub(crate) fn first_resource(c: &Container, main: &Header, kf8: Option<&Header>) -> usize {
    let shared_start = main.first_resource as usize;
    if kf8.is_some_and(|header| shared_start > 0 && shared_start < header.start) {
        return shared_start;
    }
    let looks_right = |i: usize| -> bool {
        c.record(i).map_or(false, |r| {
            sniff(r).is_some()
                || [&b"FONT"[..], b"RESC", b"FLIS", b"FCIS", b"DATP", b"SRCS", b"CMET"]
                    .iter()
                    .any(|m| r.starts_with(m))
        })
    };
    let mut candidates = Vec::new();
    if let Some(h) = kf8 {
        if h.first_resource != NONE {
            candidates.push(h.first_resource as usize);
            candidates.push(h.start + h.first_resource as usize);
        }
    }
    if main.first_resource != NONE {
        candidates.push(main.first_resource as usize);
    }
    candidates
        .iter()
        .copied()
        .find(|&i| looks_right(i))
        .or(candidates.first().copied())
        .unwrap_or(c.count())
}

pub(crate) fn metadata(main: &Header, h: &Header) -> (String, Vec<String>, String, Option<String>) {
    let title = if h.title.is_empty() { main.title.clone() } else { h.title.clone() };
    let mut authors = h.exth_strings(100);
    if authors.is_empty() {
        authors = main.exth_strings(100);
    }
    let identifier = h
        .exth_strings(113)
        .into_iter()
        .chain(h.exth_strings(104))
        .next();
    (title, authors, h.language(), identifier)
}
