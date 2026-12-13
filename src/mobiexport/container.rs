//! Write the Palm database envelope and MOBI 6 record zero.

use super::{index, palmdoc};
use anyhow::{ensure, Context, Result};
use std::io::Write;
use std::path::Path;

const TEXT_RECORD: usize = 4096;
const MOBI_HEADER: usize = 0xe8;
pub(super) const NONE: usize = u32::MAX as usize;
pub(super) const FLIS: [u8; 36] = [
    b'F', b'L', b'I', b'S', 0, 0, 0, 8, 0, 65, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 0, 1, 0, 3, 0,
    0, 0, 3, 0, 0, 0, 1, 255, 255, 255, 255,
];

pub(super) fn put16(out: &mut [u8], at: usize, value: usize) {
    out[at..at + 2].copy_from_slice(&(value as u16).to_be_bytes());
}

pub(super) fn put32(out: &mut [u8], at: usize, value: usize) {
    out[at..at + 4].copy_from_slice(&(value as u32).to_be_bytes());
}

pub(super) struct Metadata<'a> {
    pub title: &'a str,
    pub language: &'a str,
    pub entries: Vec<(usize, Vec<u8>)>,
}

pub(super) fn locale(language: &str) -> usize {
    let primary = language.split('-').next().unwrap_or_default();
    let code = match primary {
        "ar" => 1,
        "zh" => 4,
        "cs" => 5,
        "da" => 6,
        "de" => 7,
        "el" => 8,
        "en" => 9,
        "es" => 10,
        "fi" => 11,
        "fr" => 12,
        "he" => 13,
        "hu" => 14,
        "is" => 15,
        "it" => 16,
        "ja" => 17,
        "ko" => 18,
        "nl" => 19,
        "no" => 20,
        "pl" => 21,
        "pt" => 22,
        "ro" => 24,
        "ru" => 25,
        "hr" => 26,
        "sk" => 27,
        "sv" => 29,
        "th" => 30,
        "tr" => 31,
        "ur" => 32,
        "id" => 33,
        "uk" => 34,
        "sl" => 36,
        "et" => 37,
        "lv" => 38,
        "lt" => 39,
        "fa" => 41,
        "vi" => 42,
        "hy" => 43,
        "eu" => 45,
        "af" => 54,
        "hi" => 57,
        "ms" => 62,
        _ => 0,
    };
    if language.eq_ignore_ascii_case("en-gb") {
        code | 0x800
    } else {
        code
    }
}

pub(super) fn exth(entries: &[(usize, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"EXTH".to_vec();
    out.extend_from_slice(&[0; 8]);
    put32(&mut out, 8, entries.len());
    for (kind, value) in entries {
        out.extend_from_slice(&(*kind as u32).to_be_bytes());
        out.extend_from_slice(&(8 + value.len() as u32).to_be_bytes());
        out.extend_from_slice(value);
    }
    let length = out.len();
    put32(&mut out, 4, length);
    out.resize(length.next_multiple_of(4), 0);
    out
}

pub(super) fn write(
    path: &Path,
    text: &str,
    headings: &[index::Heading],
    images: &[Vec<u8>],
    pages: &[(usize, String)],
    metadata: Metadata<'_>,
) -> Result<()> {
    let content = text_records(text);
    let nav = index::records(headings, text.len())?;
    let ncx = if nav.is_empty() {
        NONE
    } else {
        content.len() + 2
    };
    let first_image = content.len() + 2 + nav.len();
    let last_content = first_image + images.len();
    let page_map = super::pages::record(pages);
    let flis = last_content + usize::from(page_map.is_some());
    let fcis = flis + 1;
    let record_count = fcis + 2;
    ensure!(
        record_count <= u16::MAX as usize,
        "book exceeds the MOBI record limit"
    );

    let mut zero = vec![0; 16 + MOBI_HEADER];
    put16(&mut zero, 0, 2);
    put32(&mut zero, 4, text.len());
    put16(&mut zero, 8, content.len());
    put16(&mut zero, 10, TEXT_RECORD);
    zero[16..20].copy_from_slice(b"MOBI");
    put32(&mut zero, 20, MOBI_HEADER);
    put32(&mut zero, 0x18, 2);
    put32(&mut zero, 0x1c, 65001);
    // A deterministic identifier independent of the destination filename.
    let mut id = 0x811c9dc5u32;
    for byte in metadata.title.bytes().chain(text.bytes().take(65536)) {
        id = (id ^ u32::from(byte)).wrapping_mul(0x01000193);
    }
    put32(&mut zero, 0x20, id as usize);
    put32(&mut zero, 0x24, 6);
    for off in (0x28..=0x4c)
        .step_by(4)
        .chain([0xa4, 0xa8, 0xe0, 0xe8, 0xec])
    {
        put32(&mut zero, off, NONE);
    }
    put32(&mut zero, 0x50, content.len() + 1);
    let additional = exth(&metadata.entries);
    put32(&mut zero, 0x54, 16 + MOBI_HEADER + additional.len());
    put32(&mut zero, 0x58, metadata.title.len());
    put32(&mut zero, 0x5c, locale(metadata.language));
    put32(&mut zero, 0x68, 6);
    put32(
        &mut zero,
        0x6c,
        if images.is_empty() { NONE } else { first_image },
    );
    put32(&mut zero, 0x80, 0x50);
    put16(&mut zero, 0xc0, 1);
    put16(&mut zero, 0xc2, last_content - 1);
    put32(&mut zero, 0xc4, 1);
    put32(&mut zero, 0xc8, fcis);
    put32(&mut zero, 0xcc, 1);
    put32(&mut zero, 0xd0, flis);
    put32(&mut zero, 0xd4, 1);
    put16(&mut zero, 0xf2, 1);
    put32(&mut zero, 0xf4, ncx);
    zero.extend_from_slice(&additional);
    zero.extend_from_slice(metadata.title.as_bytes());
    zero.resize((zero.len() + 2).next_multiple_of(4), 0);

    let mut fcis_data = b"FCIS".to_vec();
    for value in [20, 16, 1, 0, text.len() as u32, 0, 32, 8, 0x00010001, 0] {
        fcis_data.extend_from_slice(&value.to_be_bytes());
    }
    let records: Vec<&[u8]> = std::iter::once(zero.as_slice())
        .chain(content.iter().map(Vec::as_slice))
        .chain([&[0, 0][..]])
        .chain(nav.iter().map(Vec::as_slice))
        .chain(images.iter().map(Vec::as_slice))
        .chain(page_map.as_deref())
        .chain([FLIS.as_slice(), fcis_data.as_slice(), b"\xe9\x8e\x0d\x0a"])
        .collect();
    debug_assert_eq!(records.len(), record_count);
    write_envelope(path, metadata.title, &records)
}

pub(super) fn text_records(text: &str) -> Vec<Vec<u8>> {
    let mut content = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let mut end = (start + TEXT_RECORD).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let mut record = palmdoc::compress(&text.as_bytes()[start..end]);
        record.push(0); // zero UTF-8 overlap bytes (all records end on character boundaries)
        content.push(record);
        start = end;
    }
    content
}

pub(super) fn write_envelope(path: &Path, title: &str, records: &[&[u8]]) -> Result<()> {
    let record_count = records.len();
    ensure!(
        record_count <= u16::MAX as usize,
        "book exceeds the Kindle record limit"
    );
    let mut header = vec![0; 78 + record_count * 8 + 2];
    let mut name_len = title.len().min(31);
    while !title.is_char_boundary(name_len) {
        name_len -= 1;
    }
    header[..name_len].copy_from_slice(&title.as_bytes()[..name_len]);
    header[60..68].copy_from_slice(b"BOOKMOBI");
    put32(&mut header, 68, record_count * 2 + 1);
    put16(&mut header, 76, record_count);
    let mut offset = header.len();
    for (i, record) in records.iter().enumerate() {
        put32(&mut header, 78 + i * 8, offset);
        put32(&mut header, 82 + i * 8, i * 2);
        offset = offset
            .checked_add(record.len())
            .context("MOBI size overflow")?;
        ensure!(offset <= NONE, "book exceeds the MOBI size limit");
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("cannot create MOBI beside {}", path.display()))?;
    {
        let mut out = std::io::BufWriter::new(temporary.as_file_mut());
        out.write_all(&header)?;
        for &record in records {
            out.write_all(record)?;
        }
        out.flush()?;
    }
    temporary
        .persist(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}
