//! INDX records: the tagged index tables used for skeletons, fragments and the TOC.

use super::{u16be, u32be, Container};
use anyhow::{bail, Result};
use std::collections::HashMap;

pub struct Entry {
    pub text: Vec<u8>,
    pub tags: HashMap<u8, Vec<u64>>,
}

impl Entry {
    pub fn tag(&self, tag: u8, i: usize) -> Option<usize> {
        self.tags.get(&tag)?.get(i).map(|v| *v as usize)
    }
}

pub struct Index {
    pub entries: Vec<Entry>,
    pub ctoc: HashMap<usize, Vec<u8>>,
}

/// Forward variable-width integer: 7 bits per byte, high bit marks the last byte.
fn vwi(data: &[u8], offset: usize) -> Result<(usize, u64)> {
    let mut value = 0u64;
    let mut consumed = 0;
    loop {
        let Some(&b) = data.get(offset + consumed) else {
            bail!("index table is truncated");
        };
        consumed += 1;
        value = (value << 7) | (b & 0x7f) as u64;
        if b & 0x80 != 0 || consumed >= 9 {
            return Ok((consumed, value));
        }
    }
}

struct IndxHeader {
    len: usize,
    start: usize,
    count: usize,
    nctoc: usize,
}

fn indx_header(data: &[u8]) -> Result<IndxHeader> {
    if data.get(0..4) != Some(b"INDX") {
        bail!("index table is missing");
    }
    Ok(IndxHeader {
        len: u32be(data, 4)? as usize,
        start: u32be(data, 20)? as usize,
        count: u32be(data, 24)? as usize,
        nctoc: u32be(data, 52)? as usize,
    })
}

fn read_ctoc(data: &[u8], base: usize, out: &mut HashMap<usize, Vec<u8>>) {
    let mut offset = 0;
    while offset < data.len() {
        if data[offset] == 0 {
            break;
        }
        let Ok((used, len)) = vwi(data, offset) else { break };
        let start = offset + used;
        let end = (start + len as usize).min(data.len());
        out.insert(base + offset, data[start..end].to_vec());
        offset = end;
    }
}

pub fn read_index(c: &Container, idx: usize) -> Result<Index> {
    let main = c.record(idx)?;
    let hdr = indx_header(main)?;
    if hdr.count > c.count() || hdr.nctoc > c.count() {
        bail!("index table is corrupt");
    }

    let mut ctoc = HashMap::new();
    for j in 0..hdr.nctoc {
        if let Ok(rec) = c.record(idx + hdr.count + 1 + j) {
            read_ctoc(rec, j * 0x10000, &mut ctoc);
        }
    }

    // TAGX section: (tag, values per entry, mask, end flag)
    let mut control_bytes = 0usize;
    let mut table: Vec<(u8, u8, u8, u8)> = Vec::new();
    let t = hdr.len;
    if main.get(t..t + 4) == Some(b"TAGX") {
        let first_entry = u32be(main, t + 4)? as usize;
        control_bytes = u32be(main, t + 8)? as usize;
        let mut i = 12;
        while i + 4 <= first_entry {
            let Some(b) = main.get(t + i..t + i + 4) else { break };
            table.push((b[0], b[1], b[2], b[3]));
            i += 4;
            // A tag is one byte, so a longer table cannot be genuine; every row is
            // looked at again for every entry.
            if table.len() > 512 {
                bail!("index table is corrupt");
            }
        }
    }

    let mut entries = Vec::new();
    for i in idx + 1..idx + 1 + hdr.count {
        let data = c.record(i)?;
        let h = indx_header(data)?;
        let idxt = h.start;
        // The count comes from the file, so never reserve more than the record could hold.
        let mut positions = Vec::with_capacity(h.count.min(data.len() / 2) + 1);
        for j in 0..h.count {
            positions.push(u16be(data, idxt + 4 + 2 * j)? as usize);
        }
        positions.push(idxt);
        // Entries follow one another. Offsets that repeat or go backwards would let
        // a few bytes of table re-read the same entry any number of times.
        if positions.windows(2).any(|w| w[0] >= w[1]) {
            bail!("index table is corrupt");
        }
        for j in 0..h.count {
            let (start, end) = (positions[j], positions[j + 1]);
            let Some(&tlen) = data.get(start) else {
                bail!("index table is truncated");
            };
            let text_end = start + 1 + tlen as usize;
            let Some(text) = data.get(start + 1..text_end) else {
                bail!("index table is truncated");
            };
            let tags = tag_map(control_bytes, &table, data, text_end, end)?;
            entries.push(Entry {
                text: text.to_vec(),
                tags,
            });
        }
    }
    Ok(Index { entries, ctoc })
}

fn tag_map(
    control_bytes: usize,
    table: &[(u8, u8, u8, u8)],
    data: &[u8],
    start: usize,
    end: usize,
) -> Result<HashMap<u8, Vec<u64>>> {
    // (tag, value count, value bytes, values per entry)
    let mut pending: Vec<(u8, Option<u64>, Option<u64>, u8)> = Vec::new();
    let mut control_index = 0;
    let mut pos = start + control_bytes;
    for &(tag, per_entry, mask, end_flag) in table {
        if end_flag == 1 {
            control_index += 1;
            continue;
        }
        let Some(&cbyte) = data.get(start + control_index) else {
            bail!("index table is truncated");
        };
        let mut value = cbyte & mask;
        if value == 0 {
            continue;
        }
        if value == mask {
            if mask.count_ones() > 1 {
                let (used, v) = vwi(data, pos)?;
                pos += used;
                pending.push((tag, None, Some(v), per_entry));
            } else {
                pending.push((tag, Some(1), None, per_entry));
            }
        } else {
            let mut m = mask;
            while m & 1 == 0 {
                m >>= 1;
                value >>= 1;
            }
            pending.push((tag, Some(value as u64), None, per_entry));
        }
    }

    let mut map = HashMap::new();
    let limit = end.max(start) + 64;
    for (tag, count, bytes, per_entry) in pending {
        let mut values = Vec::new();
        if let Some(count) = count {
            for _ in 0..count * per_entry as u64 {
                if pos >= limit {
                    break;
                }
                let (used, v) = vwi(data, pos)?;
                pos += used;
                values.push(v);
            }
        } else if let Some(bytes) = bytes {
            if bytes > limit.saturating_sub(pos) as u64 {
                bail!("index table is corrupt");
            }
            let mut consumed = 0u64;
            while consumed < bytes {
                let (used, v) = vwi(data, pos)?;
                pos += used;
                consumed += used as u64;
                values.push(v);
            }
        }
        map.insert(tag, values);
    }
    Ok(map)
}

/// Reading order for a table-of-contents index.
///
/// Kindle stores the entries level by level (all top-level entries first, then
/// their children), linked by parent (tag 21) and first/last child (tags 22, 23).
/// Returns `(entry number, depth)` pairs in the order a reader expects.
pub fn toc_order(entries: &[Entry]) -> Vec<(usize, usize)> {
    let n = entries.len();
    let mut seen = vec![false; n];
    let mut out = Vec::with_capacity(n);
    let mut by_parent: Vec<Vec<usize>> = vec![Vec::new(); n];
    // Child ranges of different entries never overlap, so together they hold fewer
    // than `n` entries. Past that the ranges are bogus and parent links take over.
    let mut range_budget = n;
    for (i, entry) in entries.iter().enumerate() {
        if let Some(parent) = entry.tag(21, 0).filter(|&parent| parent < n && parent != i) {
            by_parent[parent].push(i);
        }
    }
    // Visit one subtree at a time with an explicit stack.
    let mut visit = |root: usize, seen: &mut Vec<bool>, out: &mut Vec<(usize, usize)>| {
        let mut stack = vec![(root, 0usize)];
        while let Some((i, depth)) = stack.pop() {
            if i >= n || seen[i] {
                continue;
            }
            seen[i] = true;
            out.push((i, depth));
            match (entries[i].tag(22, 0), entries[i].tag(23, 0)) {
                (Some(first), Some(last))
                    if first <= last && last < n && last - first < range_budget =>
                {
                    range_budget -= last - first + 1;
                    for child in (first..=last).rev() {
                        stack.push((child, depth + 1));
                    }
                }
                // No usable child range (Calibre can write first > last): follow parent links.
                _ => {
                    for &child in by_parent[i].iter().rev() {
                        stack.push((child, depth + 1));
                    }
                }
            }
        }
    };
    for i in 0..n {
        let top = entries[i].tag(21, 0).is_none() && entries[i].tag(4, 0).unwrap_or(0) == 0;
        if top {
            visit(i, &mut seen, &mut out);
        }
    }
    // Anything unreachable (a damaged index) keeps its stored depth.
    for i in 0..n {
        if !seen[i] {
            seen[i] = true;
            out.push((i, entries[i].tag(4, 0).unwrap_or(0).min(n - 1)));
        }
    }
    out
}

/// Give contents labels that have no target of their own a place in reading order.
///
/// `order` is `toc_order` output and `positions` each entry's stored position.
/// Calibre stores an unlinked label as a nested entry at position zero, ahead of
/// its linked siblings. Such a label takes the position of its first linked
/// descendant, and siblings are put back in position order. A label without
/// descendants gets `None`, meaning "same target as its parent".
pub fn place_unlinked<P: Copy + Ord + Default>(
    order: &[(usize, usize)],
    positions: &[Option<P>],
) -> Vec<(usize, usize, Option<P>)> {
    let n = order.len();
    let unlinked = |k: usize| order[k].1 > 0 && positions[order[k].0] == Some(P::default());
    let mut placed: Vec<Option<P>> = order.iter().map(|&(i, _)| positions[i]).collect();
    if !(0..n).any(unlinked) {
        return order.iter().zip(placed).map(|(&(i, depth), p)| (i, depth, p)).collect();
    }
    // The nearest later placement, with the least depth between here and there.
    let mut next: Option<(P, usize)> = None;
    for k in (0..n).rev() {
        if unlinked(k) {
            placed[k] = next.filter(|&(_, depth)| depth > order[k].1).map(|(p, _)| p);
        }
        next = match placed[k] {
            Some(p) => Some((p, order[k].1)),
            None => next.map(|(p, depth)| (p, depth.min(order[k].1))),
        };
    }
    // Children of each entry (and of the root, slot n), then a stable sort by position.
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n + 1];
    let mut open: Vec<usize> = Vec::new();
    for k in 0..n {
        open.truncate(order[k].1.min(open.len()));
        children[open.last().copied().unwrap_or(n)].push(k);
        open.push(k);
    }
    for list in &mut children {
        if list.iter().any(|&k| unlinked(k)) {
            // Labels without a position stay where they were, ahead of their siblings.
            list.sort_by_key(|&k| placed[k]);
        }
    }
    let mut out = Vec::with_capacity(n);
    let mut stack: Vec<usize> = children[n].iter().rev().copied().collect();
    while let Some(k) = stack.pop() {
        out.push((order[k].0, order[k].1, placed[k]));
        stack.extend(children[k].iter().rev().copied());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlinked_labels_follow_parent_links_and_sort_into_reading_order() {
        // Calibre: a section whose child range is unusable, two unlinked author labels
        // stored first, one linked sibling, then the authors' chapters.
        let entries = vec![
            entry(&[(4, 0), (22, 3), (23, 2)]),
            entry(&[(4, 1), (21, 0), (22, 4), (23, 4)]),
            entry(&[(4, 1), (21, 0)]),
            entry(&[(4, 1), (21, 0)]),
            entry(&[(4, 2), (21, 1)]),
        ];
        let order = toc_order(&entries);
        assert_eq!(order, vec![(0, 0), (1, 1), (4, 2), (2, 1), (3, 1)]);
        let positions = [Some(7), Some(0), Some(0), Some(8), Some(12)];
        assert_eq!(
            place_unlinked(&order, &positions),
            vec![(0, 0, Some(7)), (2, 1, None), (3, 1, Some(8)), (1, 1, Some(12)), (4, 2, Some(12))]
        );
        // Without unlinked labels nothing moves, even when positions go backwards.
        let plain = [(0, 0), (1, 1), (2, 1)];
        assert_eq!(
            place_unlinked(&plain, &[Some(5), Some(9), Some(6)]),
            vec![(0, 0, Some(5)), (1, 1, Some(9)), (2, 1, Some(6))]
        );
    }

    fn entry(tags: &[(u8, u64)]) -> Entry {
        Entry {
            text: Vec::new(),
            tags: tags.iter().map(|&(k, v)| (k, vec![v])).collect(),
        }
    }

    #[test]
    fn level_order_index_becomes_reading_order() {
        // Stored: A, B, then A's children a1 a2, then B's child b1, then a1's child x.
        let entries = vec![
            entry(&[(4, 0), (22, 2), (23, 3)]),
            entry(&[(4, 0), (22, 4), (23, 4)]),
            entry(&[(4, 1), (21, 0), (22, 5), (23, 5)]),
            entry(&[(4, 1), (21, 0)]),
            entry(&[(4, 1), (21, 1)]),
            entry(&[(4, 2), (21, 2)]),
        ];
        assert_eq!(
            toc_order(&entries),
            vec![(0, 0), (2, 1), (5, 2), (3, 1), (1, 0), (4, 1)]
        );
    }

    #[test]
    fn damaged_links_never_loop_or_drop_entries() {
        let entries = vec![
            entry(&[(4, 0), (22, 0), (23, 9)]),
            entry(&[(4, 1), (21, 0), (22, 0), (23, 1)]),
        ];
        let order = toc_order(&entries);
        assert_eq!(order.len(), 2);
    }
}
