//! Kindle PAGE records shared by the MOBI and KF8 writers.

use std::fmt::Write;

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

pub(super) fn record(pages: &[(usize, String)]) -> Option<Vec<u8>> {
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
