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
mod pages;
mod repair;
pub(crate) mod xhtml;

use crate::publication::{Publication, Resource};
use crate::util::page_progression;
use anyhow::{anyhow, bail, Context, Result};
use image::codecs::{bmp::BmpDecoder, png::PngEncoder};
use image::{ImageDecoder, ImageEncoder};
use std::io::Cursor;
use std::path::Path;

pub(crate) const NONE: u32 = 0xffff_ffff;
pub(crate) const EXTH_PAGE_PROGRESSION: u32 = 527;
const EXTH_PRIMARY_WRITING_MODE: u32 = 525;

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
        if ident != b"BOOKMOBI" && ident != b"TEXtREAd" {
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

    /// The database name from the file header, with underscores as spaces.
    fn name(&self) -> String {
        let raw = &self.data[..32];
        let end = raw.iter().position(|&b| b == 0).unwrap_or(32);
        decode(&raw[..end], 1252).replace('_', " ").trim().to_string()
    }

    /// True for plain PalmDoc text files, which have no MOBI header at all.
    fn is_plain_text(&self) -> bool {
        self.record(0).is_ok_and(|r| r.get(16..20) != Some(b"MOBI"))
            && &self.data[60..68] == b"TEXtREAd"
    }

    /// Size of the whole file in bytes.
    pub(crate) fn len(&self) -> usize {
        self.data.len()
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
    // How much text is plausible depends on the compression:
    // - none and PalmDOC cannot expand beyond about 5x the bytes in the file,
    //   so they need no budget (and odd but valid record sizes must not be refused);
    // - HUFF/CDIC can map one input byte to a whole dictionary phrase, so it is
    //   bounded both per record and for the whole book. Nothing here trusts a
    //   size stored in the file: real HUFF records hold 4096 bytes of text, and
    //   real books compress about 3x, so 4x per record and 16x overall is generous.
    const HUFF_RECORD_LIMIT: usize = 4 * 4096;
    // Only bytes that take part in the compression count: padding elsewhere in
    // the file must not buy a larger allowance.
    let mut compressed_bytes = 0usize;
    if huff.is_some() {
        // Counts come from the file, so never walk further than the records that exist.
        for i in 1..=h.text_records.min(c.count()) {
            compressed_bytes += c.record(h.start + i).map_or(0, |r| r.len());
        }
        for i in 0..(h.huff_count as usize).min(c.count()) {
            compressed_bytes += c.record(h.start + h.huff_offset as usize + i).map_or(0, |r| r.len());
        }
    }
    let huff_budget = compressed_bytes.saturating_mul(16).saturating_add(256 << 10);
    let mut out = Vec::with_capacity((h.text_records * 4096).min(c.len().saturating_mul(8)).min(64 << 20));
    for i in 1..=h.text_records {
        let rec = c.record(h.start + i)?;
        let body = &rec[..rec.len() - trailing_size(rec, h.extra_flags)];
        match (h.compression, huff.as_mut()) {
            (1, _) => out.extend_from_slice(body),
            (2, _) => decompress::palmdoc(body, &mut out),
            (_, Some(reader)) => {
                reader.unpack(body, &mut out, HUFF_RECORD_LIMIT)?;
                if out.len() > huff_budget {
                    bail!("compressed text expands far beyond the size of the file (corrupt or crafted)");
                }
            }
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

/// BMP is a Kindle resource but cannot be referenced directly in EPUB.
fn bitmap_png(record: &[u8], remaining: &mut u64) -> Option<Vec<u8>> {
    const MAX_BITMAP_BYTES: u64 = 64 << 20;
    let decoder = BmpDecoder::new(Cursor::new(record)).ok()?;
    let bytes = decoder.total_bytes();
    if bytes == 0 || bytes > MAX_BITMAP_BYTES || bytes > *remaining {
        return None;
    }
    *remaining -= bytes;

    let (width, height) = decoder.dimensions();
    let color = decoder.color_type();
    let mut pixels = vec![0; bytes as usize];
    decoder.read_image(&mut pixels).ok()?;
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&pixels, width, height, color.into())
        .ok()?;
    *remaining = remaining.checked_sub(png.len() as u64)?;
    Some(png)
}

fn ebml_vint(data: &[u8], keep_marker: bool) -> Option<(u64, &[u8])> {
    let first = *data.first()?;
    let length = first.leading_zeros() as usize + 1;
    if length > 8 {
        return None;
    }
    let (value, tail) = data.split_at_checked(length)?;
    let first = if keep_marker { first } else { first & ((0xffu16 >> length) as u8) };
    let value = value[1..].iter().fold(u64::from(first), |v, byte| (v << 8) | u64::from(*byte));
    Some((value, tail))
}

fn is_webm(data: &[u8]) -> Option<bool> {
    let header = data.strip_prefix(b"\x1a\x45\xdf\xa3")?;
    let (size, fields) = ebml_vint(header, false)?;
    let mut fields = fields.get(..usize::try_from(size).ok()?)?;
    while !fields.is_empty() {
        let (id, next) = ebml_vint(fields, true)?;
        let (size, next) = ebml_vint(next, false)?;
        let (content, rest) = next.split_at_checked(usize::try_from(size).ok()?)?;
        if id == 0x4282 {
            return Some(content == b"webm");
        }
        fields = rest;
    }
    Some(false)
}

pub(crate) fn embedded_media_type(video: bool, data: &[u8]) -> Option<(&'static str, &'static str)> {
    let kind = if data.get(4..8) == Some(b"ftyp") {
        if video { ("mp4", "video/mp4") } else { ("m4a", "audio/mp4") }
    } else if video && is_webm(data) == Some(true) {
        ("webm", "video/webm")
    } else if data.starts_with(b"ID3") || (data.len() > 2 && data[0] == 0xff && data[1] & 0xe0 == 0xe0) {
        ("mp3", "audio/mpeg")
    } else {
        return None;
    };
    Some(kind)
}

/// Embedded audio or video: an AUDI/VIDE record is a short header followed by the media file.
fn media(rec: &[u8], number: usize) -> Option<Resource> {
    let video = rec.starts_with(b"VIDE");
    if !video && !rec.starts_with(b"AUDI") {
        return None;
    }
    let start = u32be(rec, 4).ok()? as usize;
    let data = rec.get(start..)?;
    let (ext, media_type) = embedded_media_type(video, data)?;
    Some(Resource {
        name: format!("media/media{number:04}.{ext}"),
        media_type,
        data: data.to_vec(),
        cover: false,
    })
}

/// Image and font resources, indexed by offset from the first resource record.
pub(crate) struct Resources {
    /// `names[i]` is the file name for resource record `first + i`, when it is a supported resource.
    pub names: Vec<Option<String>>,
    pub items: Vec<Resource>,
}

/// Collect resources from one or more record ranges, numbered continuously.
/// Each range stops early at a BOUNDARY record. `cover` is a record number.
pub(crate) fn resources_in(c: &Container, ranges: &[(usize, usize)], cover: Option<usize>) -> Resources {
    const MAX_FONT_BYTES: usize = 256 << 20;
    let mut font_bytes = 0usize;
    // Limit cumulative bitmap decoding work and retained PNG data across both renditions.
    let mut bitmap_budget = 256 << 20;
    let mut names = Vec::new();
    let mut items = Vec::new();
    for &(first, end) in ranges {
        for i in first..end.min(c.count()) {
            let Ok(rec) = c.record(i) else { break };
            if rec.starts_with(b"BOUNDARY") {
                break;
            }
            let number = names.len() + 1;
            let resource = if let Some((ext, media_type)) = sniff(rec) {
                let (ext, media_type, data) = if ext == "bmp" {
                    ("png", "image/png", bitmap_png(rec, &mut bitmap_budget))
                } else {
                    (ext, media_type, Some(rec.to_vec()))
                };
                data.map(|data| Resource {
                    name: format!("images/img{number:04}.{ext}"),
                    media_type,
                    data,
                    cover: cover == Some(i),
                })
            } else if let Some(media) = media(rec, number) {
                Some(media)
            } else if font_bytes < MAX_FONT_BYTES {
                // Fonts are stored compressed, so their total size is capped.
                let font = font::read(rec, number);
                font_bytes += font.as_ref().map_or(0, |f| f.data.len());
                // The font that crosses the cap is not kept either.
                font.filter(|_| font_bytes <= MAX_FONT_BYTES)
            } else {
                None
            };
            names.push(resource.as_ref().map(|item| item.name.clone()));
            items.extend(resource);
        }
    }
    Resources { names, items }
}

pub(crate) fn resources(c: &Container, first: usize, cover_offset: Option<u32>) -> Resources {
    resources_in(c, &[(first, c.count())], cover_offset.map(|o| first + o as usize))
}

/// Resources for a KF8 book. In a combo file the numbering used by
/// `kindle:embed` links starts at the old MOBI's resources and continues
/// with the KF8 section's own, so both ranges are listed in that order.
pub(crate) fn kf8_resources(c: &Container, main: &Header, h: &Header) -> Resources {
    let cover_offset = h.exth_u32(201).or_else(|| main.exth_u32(201)).map(|o| o as usize);
    if h.start == 0 || main.first_resource == NONE {
        let first = first_resource(c, main, Some(h));
        return resources_in(c, &[(first, c.count())], cover_offset.map(|o| first + o));
    }
    let shared = main.first_resource as usize;
    let own = if h.first_resource == NONE { c.count() } else { h.start + h.first_resource as usize };
    let ranges = [(shared, h.start.saturating_sub(1)), (own, c.count())];
    // A cover candidate only counts if it is an image inside a range that is
    // actually listed (each range stops at its first BOUNDARY record).
    let listed = |i: usize| {
        ranges.iter().any(|&(first, end)| {
            i >= first
                && i < end.min(c.count())
                && (first..=i).all(|k| c.record(k).is_ok_and(|r| !r.starts_with(b"BOUNDARY")))
        }) && c.record(i).is_ok_and(|r| sniff(r).is_some())
    };
    let cover = cover_offset.and_then(|o| {
        [own.saturating_add(o), shared.saturating_add(o)].into_iter().find(|&i| listed(i))
    });
    resources_in(c, &ranges, cover)
}

struct Opened {
    container: Container,
    main: Header,
    kf8: Option<Header>,
}

fn read_headers(container: Container) -> Result<Opened> {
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
            "{} is DRM-protected; pagemink does not remove DRM",
            path.display()
        );
    }
    Ok(())
}

/// Old PalmDoc files have no MOBI header; describe them with a minimal one.
fn palmdoc_header(c: &Container) -> Result<Header> {
    let rec0 = c.record(0)?;
    let text_records = u16be(rec0, 8)? as usize;
    Ok(Header {
        start: 0,
        compression: u16be(rec0, 0)?,
        text_records,
        // Old Mobipocket files reuse this field for encryption. A true PalmDoc
        // header is exactly 16 bytes and stores the reading position here.
        encryption: if rec0.len() > 16 { u16be(rec0, 12)? } else { 0 },
        codepage: 1252,
        version: 1,
        language_code: NONE,
        first_resource: (text_records + 1) as u32,
        huff_offset: NONE,
        huff_count: 0,
        extra_flags: 0,
        ncx_index: NONE,
        fdst: NONE,
        fragment_index: NONE,
        skeleton_index: NONE,
        title: c.name(),
        exth: Vec::new(),
    })
}

/// PalmDoc: either old Mobipocket HTML or text with no markup at all.
fn palmdoc(c: &Container, path: &Path) -> Result<Publication> {
    let h = palmdoc_header(c)?;
    if h.encryption != 0 {
        bail!(
            "{} is DRM-protected; pagemink does not remove DRM",
            path.display()
        );
    }
    let raw = raw_text(c, &h)?;
    // Treat it as HTML only on real evidence of markup, not a passing mention of a tag.
    let head = String::from_utf8_lossy(&raw[..raw.len().min(65536)]).to_ascii_lowercase();
    // Closing tags are the best sign: prose that mentions "<br>" rarely closes anything.
    let count = |t: &str| head.matches(t).count();
    let closing = ["</p>", "</h1>", "</h2>", "</h3>", "</i>", "</b>", "</a>", "</div>", "</font>", "</em>"]
        .iter()
        .map(|t| count(t))
        .sum::<usize>();
    let is_html = head.contains("<html")
        || head.contains("<body")
        || closing >= 2
        || count("<p>") + count("<p ") + count("<br") + count("<div") >= 8;
    if is_html {
        return mobi6::build(c, &h);
    }
    // No markup: each line becomes a paragraph.
    let text = match String::from_utf8(raw) {
        Ok(s) => s,
        Err(e) => decode(e.as_bytes(), 1252),
    };
    let paragraphs: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let mut escaped = String::with_capacity(l.len() + 8);
            xhtml::push_escaped(&mut escaped, l, false);
            format!("<p>{escaped}</p>")
        })
        .collect();
    if paragraphs.is_empty() {
        bail!("{} contains no text", path.display());
    }
    let parts = paragraphs
        .chunks(400)
        .enumerate()
        .map(|(i, chunk)| crate::publication::Part {
            name: format!("part{:04}.xhtml", i + 1),
            xhtml: xhtml::wrap(&h.title, "en", &chunk.join("\n"), None),
        })
        .collect();
    Ok(Publication {
        metadata: Default::default(),
        title: h.title,
        authors: Vec::new(),
        language: "en".to_string(),
        identifier: None,
        parts,
        styles: Vec::new(),
        resources: Vec::new(),
        toc: Vec::new(),
    })
}

fn load(path: &Path) -> Result<Container> {
    let data = std::fs::read(path).with_context(|| format!("cannot open {}", path.display()))?;
    Container::parse(data).with_context(|| path.display().to_string())
}

/// Read a Kindle book into the format-neutral model.
pub fn read(path: &Path) -> Result<Publication> {
    let c = load(path)?;
    if c.is_plain_text() {
        let mut book = palmdoc(&c, path)?;
        if book.title.is_empty() {
            book.title = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Untitled")
                .to_string();
        }
        return Ok(book);
    }
    let o = read_headers(c)?;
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
    let c = load(path)?;
    if c.is_plain_text() {
        let rec0 = c.record(0)?;
        return Ok(Info {
            title: c.name(),
            authors: Vec::new(),
            language: "en".to_string(),
            kind: "PalmDoc (old Mobipocket)",
            compression: match u16be(rec0, 0)? {
                1 => "none",
                2 => "PalmDOC",
                _ => "unknown",
            },
            drm: palmdoc_header(&c)?.encryption != 0,
            text_records: u16be(rec0, 8)? as usize,
            images: 0,
        });
    }
    let o = read_headers(c)?;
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
        c.record(i).is_ok_and(|r| {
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

fn kindle_page_progression(main: &Header, selected: &Header) -> Option<&'static str> {
    [selected, main]
        .into_iter()
        .flat_map(|header| header.exth_strings(EXTH_PAGE_PROGRESSION))
        .find_map(|value| page_progression(&value))
        .or_else(|| {
            // Older files can signal right-to-left page turns with a writing mode.
            [selected, main]
                .into_iter()
                .flat_map(|header| header.exth_strings(EXTH_PRIMARY_WRITING_MODE))
                .any(|mode| matches!(mode.as_str(), "horizontal-rl" | "vertical-rl"))
                .then_some("rtl")
        })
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

#[cfg(test)]
mod resource_tests {
    use super::*;

    const JPG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 0, 0, 0];

    fn container(records: &[&[u8]]) -> Container {
        let mut out = vec![0u8; 78];
        out[60..68].copy_from_slice(b"BOOKMOBI");
        out[76..78].copy_from_slice(&(records.len() as u16).to_be_bytes());
        let mut offset = 78 + 8 * records.len();
        for r in records {
            out.extend_from_slice(&(offset as u32).to_be_bytes());
            out.extend_from_slice(&[0; 4]);
            offset += r.len();
        }
        for r in records {
            out.extend_from_slice(r);
        }
        Container::parse(out).unwrap()
    }

    fn header(start: usize, first_resource: u32, cover: Option<u32>) -> Header {
        Header {
            start,
            compression: 1,
            text_records: 1,
            encryption: 0,
            codepage: 65001,
            version: if start == 0 { 6 } else { 8 },
            language_code: 9,
            first_resource,
            huff_offset: NONE,
            huff_count: 0,
            extra_flags: 0,
            ncx_index: NONE,
            fdst: NONE,
            fragment_index: NONE,
            skeleton_index: NONE,
            title: String::new(),
            exth: cover.map(|c| (201, c.to_be_bytes().to_vec())).into_iter().collect(),
        }
    }

    #[test]
    fn explicit_kindle_spine_direction_takes_precedence_over_writing_mode() {
        let mut main = header(0, 2, None);
        let mut selected = header(8, 2, None);
        assert_eq!(kindle_page_progression(&main, &selected), None);
        selected.exth.push((EXTH_PRIMARY_WRITING_MODE, b"vertical-rl".to_vec()));
        assert_eq!(kindle_page_progression(&main, &selected), Some("rtl"));
        main.exth.push((EXTH_PAGE_PROGRESSION, b"ltr".to_vec()));
        assert_eq!(kindle_page_progression(&main, &selected), Some("ltr"));
        selected.exth.push((EXTH_PAGE_PROGRESSION, b"unknown".to_vec()));
        assert_eq!(kindle_page_progression(&main, &selected), Some("ltr"));
        selected.exth.last_mut().unwrap().1 = b"default".to_vec();
        assert_eq!(kindle_page_progression(&main, &selected), Some("default"));
    }

    fn media_record(magic: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut r = magic.to_vec();
        r.extend_from_slice(&12u32.to_be_bytes());
        r.extend_from_slice(&[0; 4]);
        r.extend_from_slice(payload);
        r
    }

    /// Record layout of a combo file:
    /// 0 MOBI header | 1 text | 2 jpg | 3 video | 4 audio | 5 not a resource |
    /// 6 jpg | 7 BOUNDARY | 8 KF8 header | 9 KF8 text | 10 jpg (KF8-only) | 11 BOUNDARY | 12 jpg
    fn combo() -> Container {
        let video = media_record(b"VIDE", b"\0\0\0\x18ftypisom");
        let audio = media_record(b"AUDI", b"ID3\x04tag");
        container(&[
            b"header", b"text", JPG, &video, &audio, b"RESC....", JPG, b"BOUNDARY", b"kf8 header",
            b"kf8 text", JPG, b"BOUNDARY", JPG,
        ])
    }

    #[test]
    fn combo_numbering_runs_through_both_ranges() {
        let c = combo();
        let res = kf8_resources(&c, &header(0, 2, None), &header(8, 2, None));
        // kindle:embed numbers are 1-based positions in this list.
        let names: Vec<Option<&str>> = res.names.iter().map(|n| n.as_deref()).collect();
        assert_eq!(
            names,
            vec![
                Some("images/img0001.jpg"),
                Some("media/media0002.mp4"),
                Some("media/media0003.mp3"),
                None, // a record that is not a resource still takes a number
                Some("images/img0005.jpg"),
                Some("images/img0006.jpg"), // the KF8 section's own resource continues the count
            ]
        );
        // The second range stops at its BOUNDARY: record 12 is not listed.
        assert_eq!(res.items.len(), 5);
        let video = res.items.iter().find(|i| i.name.ends_with(".mp4")).unwrap();
        assert_eq!(video.media_type, "video/mp4");
        assert!(video.data.ends_with(b"ftypisom") && video.data.len() == 12);
        assert_eq!(res.items.iter().find(|i| i.name.ends_with(".mp3")).unwrap().media_type, "audio/mpeg");
    }

    #[test]
    fn combo_cover_must_be_a_listed_image() {
        let c = combo();
        // Offset 0 from the KF8 section's own resources: record 10.
        let res = kf8_resources(&c, &header(0, 2, None), &header(8, 2, Some(0)));
        let covers: Vec<&str> = res.items.iter().filter(|i| i.cover).map(|i| i.name.as_str()).collect();
        assert_eq!(covers, vec!["images/img0006.jpg"]);
        // Offset 2 from the KF8 section points past its BOUNDARY (record 12), so
        // the shared range is used instead: record 4 is audio, not an image, so no cover.
        let res = kf8_resources(&c, &header(0, 2, None), &header(8, 2, Some(2)));
        assert!(res.items.iter().all(|i| !i.cover));
        // Offset 4 from the shared range: record 6, an image.
        let res = kf8_resources(&c, &header(0, 2, None), &header(8, 2, Some(4)));
        let covers: Vec<&str> = res.items.iter().filter(|i| i.cover).map(|i| i.name.as_str()).collect();
        assert_eq!(covers, vec!["images/img0005.jpg"]);
    }

    #[test]
    fn pure_kf8_and_old_mobi_number_from_their_first_resource() {
        let c = container(&[b"header", b"text", JPG, b"FLIS....", JPG]);
        let h = header(0, 2, Some(2));
        let res = resources(&c, 2, h.exth_u32(201));
        let names: Vec<Option<&str>> = res.names.iter().map(|n| n.as_deref()).collect();
        assert_eq!(names, vec![Some("images/img0001.jpg"), None, Some("images/img0003.jpg")]);
        assert!(res.items[1].cover && !res.items[0].cover);
    }

    fn huff_book(records: usize, phrases: &[(Vec<u8>, bool)]) -> (Container, Header) {
        use super::decompress::tests::{byte_coded_huff, cdic};
        let huff = byte_coded_huff();
        let dictionary = cdic(phrases);
        let rec0 = [0u8; 16];
        let mut all: Vec<&[u8]> = vec![&rec0];
        for _ in 0..records {
            all.push(&[255u8]); // one byte: the code for phrase 0
        }
        all.push(&huff);
        all.push(&dictionary);
        let mut h = header(0, NONE, None);
        h.compression = 17480;
        h.text_records = records;
        h.huff_offset = (records + 1) as u32;
        h.huff_count = 2;
        (container(&all), h)
    }

    #[test]
    fn huffman_text_is_bounded_per_record_and_per_book() {
        // An ordinary book: 10 records of 4,000 bytes each.
        let (c, h) = huff_book(10, &[(vec![b'a'; 4000], true)]);
        assert_eq!(raw_text(&c, &h).unwrap().len(), 40_000);

        // One record that expands to 960,000 bytes: over the per-record limit.
        let (c, h) = huff_book(1, &[(vec![254u8; 30], false), (vec![b'x'; 32_000], true)]);
        assert!(raw_text(&c, &h).is_err());

        // 3,000 one-byte records of 16,000 bytes each (48 MB) from a file of about
        // 60 KB: each record is within its limit, the book as a whole is not.
        let (c, h) = huff_book(3000, &[(vec![b'a'; 16_000], true)]);
        assert!(c.len() < 100_000);
        let err = raw_text(&c, &h).unwrap_err().to_string();
        assert!(err.contains("far beyond the size of the file"), "{err}");
    }

    #[test]
    fn large_uncompressed_records_are_not_refused() {
        // A valid file whose text records are far larger than the usual 4096 bytes.
        let big = vec![b'p'; 60_000];
        let rec0 = [0u8; 16];
        let c = container(&[&rec0, &big, &big, &big]);
        let mut h = header(0, NONE, None);
        h.text_records = 3;
        assert_eq!(raw_text(&c, &h).unwrap().len(), 180_000);
    }

    #[test]
    fn unknown_media_payloads_are_skipped() {
        assert!(media(&media_record(b"VIDE", b"not a known container"), 1).is_none());
        assert!(media(b"VIDE", 1).is_none()); // truncated header
        assert!(media(&media_record(b"VIDE", b"")[..8], 1).is_none());
    }
}
