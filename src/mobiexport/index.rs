//! MOBI navigation records, with contiguous sibling ranges and UTF-8 labels.

use super::container::{put16, put32};
use anyhow::{ensure, Result};

const HEADER: usize = 192;
const RECORD_LIMIT: usize = 0x10000;
const TAGS: [u8; 32] = [
    1, 1, 1, 0, // text offset
    2, 1, 2, 0, // text length
    3, 1, 4, 0, // label in CTOC
    4, 1, 8, 0, // depth
    21, 1, 16, 0, // parent
    22, 1, 32, 0, // first child
    23, 1, 64, 0, // last child
    0, 0, 0, 1,
];

pub(super) struct Heading {
    pub label: String,
    pub offset: usize,
    pub depth: usize,
}

fn variable(mut value: usize, out: &mut Vec<u8>) {
    let mut digits = [0u8; 10];
    let mut start = digits.len() - 1;
    digits[start] = (value & 0x7f) as u8 | 0x80;
    value >>= 7;
    while value != 0 {
        start -= 1;
        digits[start] = (value & 0x7f) as u8;
        value >>= 7;
    }
    out.extend_from_slice(&digits[start..]);
}

fn pad(record: &mut Vec<u8>) {
    record.resize(record.len().next_multiple_of(4), 0);
}

fn header() -> Vec<u8> {
    let mut out = vec![0; HEADER];
    out[..4].copy_from_slice(b"INDX");
    put32(&mut out, 4, HEADER);
    out
}

fn idxt(mut record: Vec<u8>, positions: &[usize]) -> Vec<u8> {
    let offset = record.len();
    put32(&mut record, 20, offset);
    record.extend_from_slice(b"IDXT");
    for &position in positions {
        record.extend_from_slice(&(position as u16).to_be_bytes());
    }
    pad(&mut record);
    record
}

pub(super) fn records(headings: &[Heading], total: usize) -> Result<Vec<Vec<u8>>> {
    navigation(headings, total, None)
}

pub(super) fn navigation(
    headings: &[Heading],
    total: usize,
    fragments: Option<&[(usize, usize)]>,
) -> Result<Vec<Vec<u8>>> {
    if headings.is_empty() {
        return Ok(Vec::new());
    }
    ensure!(
        headings.len() <= u16::MAX as usize,
        "too many MOBI navigation entries"
    );
    let mut root = Vec::new();
    let mut children = vec![Vec::new(); headings.len()];
    let mut parents = vec![None; headings.len()];
    let mut path: Vec<usize> = Vec::new();
    for (i, heading) in headings.iter().enumerate() {
        path.truncate(heading.depth);
        if let Some(&parent) = path.last() {
            parents[i] = Some(parent);
            children[parent].push(i);
        } else {
            root.push(i);
        }
        path.push(i);
    }
    // Visit breadth first so each group of siblings occupies a continuous range.
    let mut order = root;
    let mut next = 0;
    while let Some(&node) = order.get(next) {
        order.extend_from_slice(&children[node]);
        next += 1;
    }
    let mut ids = vec![0; order.len()];
    for (i, &node) in order.iter().enumerate() {
        ids[node] = i;
    }
    let mut extents: Vec<_> = headings.iter().map(|heading| heading.offset).collect();
    extents.push(total);
    extents.sort_unstable();
    extents.dedup();

    let mut rows = Vec::new();
    let mut labels = vec![Vec::new()];
    for (i, &node) in order.iter().enumerate() {
        let heading = &headings[node];
        let label_offset = label(&mut labels, &heading.label)?;
        let key = format!("{i:04x}");
        let mut row = vec![key.len() as u8];
        row.extend_from_slice(key.as_bytes());
        let has_children = !children[node].is_empty();
        row.push(
            0x0f | (if parents[node].is_some() { 0x10 } else { 0 })
                | (if has_children { 0x60 } else { 0 })
                | if fragments.is_some() { 0x80 } else { 0 },
        );
        let end = extents[extents.partition_point(|&pos| pos <= heading.offset)];
        variable(heading.offset, &mut row);
        variable(end - heading.offset, &mut row);
        variable(label_offset, &mut row);
        variable(heading.depth, &mut row);
        if let Some(parent) = parents[node] {
            variable(ids[parent], &mut row);
        }
        if let [first, ..] = children[node].as_slice() {
            variable(ids[*first], &mut row);
            variable(ids[*children[node].last().unwrap()], &mut row);
        }

        if let Some(positions) = fragments {
            let (fragment, offset) = positions[node];
            variable(fragment, &mut row);
            variable(offset, &mut row);
        }
        rows.push((key, row));
    }
    let mut tags = TAGS.to_vec();
    if fragments.is_some() {
        tags.splice(28..28, [6, 2, 128, 0]);
    }
    Ok(table(&tags, rows, labels))
}

pub(super) fn label(labels: &mut Vec<Vec<u8>>, text: &str) -> Result<usize> {
    let mut item = Vec::new();
    variable(text.len(), &mut item);
    item.extend_from_slice(text.as_bytes());
    ensure!(item.len() < RECORD_LIMIT, "Kindle index label is too long");
    if labels
        .last()
        .is_none_or(|record| record.len() + item.len() >= RECORD_LIMIT)
    {
        labels.push(Vec::new());
    }
    let offset = (labels.len() - 1) * RECORD_LIMIT + labels.last().unwrap().len();
    labels.last_mut().unwrap().extend_from_slice(&item);
    Ok(offset)
}

pub(super) fn row(key: String, control: u8, values: &[usize]) -> (String, Vec<u8>) {
    let mut data = vec![key.len() as u8];
    data.extend_from_slice(key.as_bytes());
    data.push(control);
    for &value in values {
        variable(value, &mut data);
    }
    (key, data)
}

pub(super) fn table(
    tags: &[u8],
    rows: Vec<(String, Vec<u8>)>,
    labels: Vec<Vec<u8>>,
) -> Vec<Vec<u8>> {
    let count = rows.len();
    let mut data = header();
    let mut blocks = Vec::new();
    let mut summaries = Vec::new();
    let mut positions = Vec::new();
    let mut previous_key = String::new();
    for (key, row) in rows {
        if data.len() + row.len() + 8 + (positions.len() + 1) * 2 >= RECORD_LIMIT {
            summaries.push((std::mem::take(&mut previous_key), positions.len()));
            blocks.push(finish_data(data, &positions));
            data = header();
            positions.clear();
        }
        positions.push(data.len());
        data.extend(row);
        previous_key = key;
    }
    summaries.push((previous_key, positions.len()));
    blocks.push(finish_data(data, &positions));

    let mut main = header();
    put32(&mut main, 16, 2);
    put32(&mut main, 24, blocks.len());
    put32(&mut main, 28, 65001);
    put32(&mut main, 32, u32::MAX as usize);
    put32(&mut main, 36, count);
    put32(&mut main, 52, labels.len());
    main.extend_from_slice(b"TAGX");
    main.extend_from_slice(&(12 + tags.len() as u32).to_be_bytes());
    main.extend_from_slice(&1u32.to_be_bytes());
    main.extend_from_slice(tags);
    let mut descriptors = Vec::new();
    for (last, count) in summaries {
        descriptors.push(main.len());
        main.push(last.len() as u8);
        main.extend_from_slice(last.as_bytes());
        let count_offset = main.len();
        main.extend_from_slice(&[0; 2]);
        put16(&mut main, count_offset, count);
    }
    pad(&mut main);
    let mut records = vec![idxt(main, &descriptors)];
    records.extend(blocks);
    records.extend(labels.into_iter().map(|mut labels| {
        pad(&mut labels);
        labels
    }));
    records
}

fn finish_data(mut record: Vec<u8>, positions: &[usize]) -> Vec<u8> {
    put32(&mut record, 8, 1);
    put32(&mut record, 24, positions.len());
    put32(&mut record, 28, u32::MAX as usize);
    put32(&mut record, 32, u32::MAX as usize);
    pad(&mut record);
    idxt(record, positions)
}
