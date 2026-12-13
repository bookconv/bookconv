//! Standalone KF8 record zero, flow boundaries, and chapter index tables.

use super::container::{
    exth, locale, put16, put32, text_records, write_envelope, Metadata, FLIS, NONE,
};
use super::index::{self, Heading};
use anyhow::{ensure, Result};
use std::{fmt::Write, path::Path};

const HEADER: usize = 0x108;
// A skeleton declares one fragment and supplies the start/length pair twice.
const SKELETON_TAGS: [u8; 12] = [1, 1, 3, 0, 6, 2, 12, 0, 0, 0, 0, 1];
const FRAGMENT_TAGS: [u8; 20] = [2, 1, 1, 0, 3, 1, 2, 0, 4, 1, 4, 0, 6, 2, 8, 0, 0, 0, 0, 1];

pub(super) struct Chapter {
    pub start: usize,
    pub skeleton: usize,
    pub insert: usize,
    pub fragment: usize,
}

pub(super) fn base32(mut number: usize, digits: usize) -> String {
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV";
    let mut out = vec![b'0'; digits];
    for byte in out.iter_mut().rev() {
        *byte = DIGITS[number & 31];
        number >>= 5;
    }
    debug_assert_eq!(number, 0);
    String::from_utf8(out).unwrap()
}

pub(super) fn position(fragment: usize, offset: usize) -> String {
    format!(
        "kindle:pos:fid:{}:off:{}",
        base32(fragment, 4),
        base32(offset, 10)
    )
}

fn arabic_label(label: &str) -> Option<u32> {
    let number: u32 = label.parse().ok()?;
    (number.to_string() == label).then_some(number)
}

fn write_custom_label(map: &mut String, label: &str) -> bool {
    let mut escaped = false;
    for c in label.chars() {
        if matches!(c, ',' | ')' | '|' | '&' | '<' | '>' | '"' | '\'') {
            write!(map, "&#{};", u32::from(c)).unwrap();
            escaped = true;
        } else {
            map.push(c);
        }
    }
    escaped
}

fn page_record(pages: &[(usize, String)]) -> Option<Vec<u8>> {
    let pages: Vec<_> = pages
        .iter()
        .filter(|(_, label)| !label.is_empty() && label.len() <= 512)
        .collect();
    let (last, _) = pages.last()?;
    let count = u16::try_from(pages.len()).ok()?;
    let narrow = u16::try_from(*last).is_ok();
    let width: u16 = if narrow { 16 } else { 32 };
    let mut map = String::new();
    let mut next = 0;
    let mut escaped = false;
    while next < pages.len() {
        let label = &pages[next].1;
        if next != 0 {
            map.push(',');
        }
        let start = next + 1;
        next += 1;
        if let Some(mut number) = arabic_label(label) {
            write!(map, "({start},a,{number})").unwrap();
            while next < pages.len()
                && number
                    .checked_add(1)
                    .is_some_and(|expected| arabic_label(&pages[next].1) == Some(expected))
            {
                next += 1;
                number += 1;
            }
        } else {
            write!(map, "({start},c,").unwrap();
            escaped |= write_custom_label(&mut map, label);
            while next < pages.len() && arabic_label(&pages[next].1).is_none() {
                map.push('|');
                escaped |= write_custom_label(&mut map, &pages[next].1);
                next += 1;
            }
            map.push(')');
        }
    }
    let mut metadata = serde_json::json!({
        "description": "Page map from the source EPUB",
        "pageMap": map,
    });
    if escaped {
        metadata["labelEncoding"] = serde_json::json!("xml-entities");
    }
    let metadata = serde_json::to_vec(&metadata).ok()?;
    let length = u16::try_from(metadata.len()).ok()?;
    let revision = br#"{"fileRevisionId":"1"}"#;
    let mut record = b"PAGE".to_vec();
    record.extend_from_slice(&8u32.to_be_bytes());
    record.extend_from_slice(&1u16.to_be_bytes());
    record.extend_from_slice(&1u16.to_be_bytes());
    record.extend_from_slice(&(12 + revision.len() as u32).to_be_bytes());
    record.extend_from_slice(&(revision.len() as u32).to_be_bytes());
    record.extend_from_slice(revision);
    for value in [1, length, count, width] {
        record.extend_from_slice(&value.to_be_bytes());
    }
    record.extend_from_slice(&metadata);
    for (offset, _) in pages {
        if narrow {
            record.extend_from_slice(&(*offset as u16).to_be_bytes());
        } else {
            record.extend_from_slice(&(*offset as u32).to_be_bytes());
        }
    }
    Some(record)
}

pub(super) struct Content<'a> {
    pub text: &'a str,
    pub chapters: &'a [Chapter],
    pub flow_starts: &'a [usize],
    pub headings: &'a [Heading],
    pub destinations: &'a [(usize, usize)],
    pub pages: &'a [(usize, String)],
    pub resources: &'a [Vec<u8>],
}

pub(super) fn write(path: &Path, book: Content<'_>, mut metadata: Metadata<'_>) -> Result<()> {
    let text = text_records(book.text);
    let mut skeletons = Vec::new();
    let mut fragments = Vec::new();
    let mut labels = Vec::new();
    for (number, chapter) in book.chapters.iter().enumerate() {
        skeletons.push(index::row(
            format!("SKEL{number:010}"),
            0x0a,
            &[
                1,
                1,
                chapter.start,
                chapter.skeleton,
                chapter.start,
                chapter.skeleton,
            ],
        ));
        let label = index::label(&mut labels, &format!("P-//*[@aid='{}']", base32(number, 4)))?;
        fragments.push(index::row(
            format!("{:010}", chapter.insert),
            0x0f,
            &[label, number, number, 0, chapter.fragment],
        ));
    }
    let fragments = index::table(&FRAGMENT_TAGS, fragments, labels);
    let skeletons = index::table(&SKELETON_TAGS, skeletons, Vec::new());
    let nav = index::navigation(
        book.headings,
        book.flow_starts.get(1).copied().unwrap_or(book.text.len()),
        Some(book.destinations),
    )?;
    let fragment_index = 1 + text.len();
    let skeleton_index = fragment_index + fragments.len();
    let nav_index = skeleton_index + skeletons.len();
    let first_resource = nav_index + nav.len();
    let fdst_index = first_resource + book.resources.len();
    let page_map = page_record(book.pages);
    let flis = fdst_index + 1 + usize::from(page_map.is_some());
    let fcis = flis + 1;
    ensure!(
        fcis + 2 <= u16::MAX as usize,
        "book exceeds the AZW3 record limit"
    );

    let mut fdst = b"FDST".to_vec();
    fdst.extend_from_slice(&12u32.to_be_bytes());
    fdst.extend_from_slice(&(book.flow_starts.len() as u32).to_be_bytes());
    for (n, &start) in book.flow_starts.iter().enumerate() {
        let end = book
            .flow_starts
            .get(n + 1)
            .copied()
            .unwrap_or(book.text.len());
        fdst.extend_from_slice(&(start as u32).to_be_bytes());
        fdst.extend_from_slice(&(end as u32).to_be_bytes());
    }
    let mut fcis_data = b"FCIS".to_vec();
    for value in [
        20,
        16,
        2,
        0,
        book.text.len() as u32,
        0,
        40,
        0,
        40,
        8,
        0x00010001,
        0,
    ] {
        fcis_data.extend_from_slice(&value.to_be_bytes());
    }
    // The content key needs to distinguish editions even when titles coincide.
    let mut id = 0x811c9dc5u32;
    for byte in metadata.title.bytes().chain(book.text.bytes().take(65536)) {
        id = (id ^ u32::from(byte)).wrapping_mul(0x01000193);
    }
    metadata
        .entries
        .push((125, (book.resources.len() as u32).to_be_bytes().to_vec()));
    let additional = exth(&metadata.entries);
    let mut zero = vec![0; 16 + HEADER];
    put16(&mut zero, 0, 2);
    put32(&mut zero, 4, book.text.len());
    put16(&mut zero, 8, text.len());
    put16(&mut zero, 10, 4096);
    zero[16..20].copy_from_slice(b"MOBI");
    put32(&mut zero, 20, HEADER);
    for (offset, value) in [
        (0x18, 2),
        (0x1c, 65001),
        (0x20, id as usize),
        (0x24, 8),
        (0x50, fragment_index),
        (0x54, 16 + HEADER + additional.len()),
        (0x58, metadata.title.len()),
        (0x5c, locale(metadata.language)),
        (0x68, 8),
        (0x6c, first_resource),
        (0x80, 0x50),
        (0xc0, fdst_index),
        (0xc4, book.flow_starts.len()),
        (0xc8, fcis),
        (0xcc, 1),
        (0xd0, flis),
        (0xd4, 1),
        (0xf4, if nav.is_empty() { NONE } else { nav_index }),
        (0xf8, fragment_index),
        (0xfc, skeleton_index),
    ] {
        put32(&mut zero, offset, value);
    }
    for offset in (0x28..=0x4c)
        .step_by(4)
        .chain([0xa4, 0xa8, 0xe0, 0xe8, 0xec, 0x100, 0x104, 0x108, 0x110])
    {
        put32(&mut zero, offset, NONE);
    }
    put16(&mut zero, 0xf2, 1);
    zero.extend(additional);
    zero.extend_from_slice(metadata.title.as_bytes());
    zero.resize((zero.len() + 2).next_multiple_of(4), 0);

    let records: Vec<_> = std::iter::once(zero.as_slice())
        .chain(
            text.iter()
                .chain(&fragments)
                .chain(&skeletons)
                .chain(&nav)
                .chain(book.resources)
                .map(Vec::as_slice),
        )
        .chain([fdst.as_slice()])
        .chain(page_map.as_deref())
        .chain([FLIS.as_slice(), fcis_data.as_slice(), b"\xe9\x8e\x0d\x0a"])
        .collect();
    write_envelope(path, metadata.title, &records)
}
