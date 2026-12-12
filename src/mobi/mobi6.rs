//! Old MOBI (version 6 and earlier): one long HTML stream with byte-offset
//! links (`filepos`) and numbered image references (`recindex`).

use super::index::{read_index, toc_order};
use super::xhtml::{body_xhtml, wrap};
use super::{decode, first_resource, metadata, raw_text, resources, Container, Header, NONE};
use crate::publication::{Part, Publication, Style, TocEntry};
use anyhow::Result;
use regex::{bytes, Captures, Regex};
use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

const CSS: &str = "body{line-height:1.4;margin:1em}img{max-width:100%;height:auto}";

/// Move a link target out of the middle of a tag, to the tag's start.
fn tag_safe(raw: &[u8], pos: usize) -> usize {
    let pos = pos.min(raw.len());
    let mut i = pos;
    let mut steps = 0;
    while i > 0 && steps < 8192 {
        i -= 1;
        steps += 1;
        match raw[i] {
            b'>' => return pos,
            b'<' => return i,
            _ => {}
        }
    }
    pos
}

/// HTML parsers move inline elements outside a table when they occur between
/// rows or cells. Put those targets inside the next cell before parsing.
fn keep_table_anchors(raw: &[u8], inserts: &mut [(usize, usize)]) {
    static TABLE_TAG: LazyLock<bytes::Regex> = LazyLock::new(|| {
        bytes::Regex::new(r#"(?i-u)<(/?)(table|thead|tbody|tfoot|tr|td|th|caption)\b(?:[^>"']|"[^"]*"|'[^']*')*>"#).unwrap()
    });
    let mut tables = Vec::new();
    let mut seen = 0;
    let mut pending = None;
    for tag in TABLE_TAG.captures_iter(raw) {
        let whole = tag.get(0).unwrap();
        let cell_open = tables.last() == Some(&true);
        let before = seen;
        while seen < inserts.len() && inserts[seen].0 <= whole.start() {
            seen += 1;
        }
        if !tables.is_empty() && !cell_open && seen > before && pending.is_none() {
            pending = Some(before);
        }
        let closing = &tag[1] == b"/";
        let name = &tag[2];
        if name.eq_ignore_ascii_case(b"table") {
            if closing {
                tables.pop();
            } else {
                tables.push(false);
            }
        } else if let Some(cell) = tables.last_mut() {
            *cell = !closing && [b"td".as_slice(), b"th", b"caption"]
                .iter()
                .any(|part| name.eq_ignore_ascii_case(part));
        }
        if (tables.is_empty() || tables.last() == Some(&true)) && pending.is_some() {
            let start = pending.take().unwrap();
            for insert in &mut inserts[start..seen] {
                insert.0 = whole.end();
            }
        }
    }
}

#[test]
fn a_table_row_target_stays_with_its_cell_after_html_parsing() {
    let raw = b"<table><tr><td>first</td></tr><tr><td>second</td></tr></table>";
    let offset = raw.windows(b"<tr><td>second".len()).position(|s| s == b"<tr><td>second").unwrap();
    let mut inserts = [(offset, offset)];
    keep_table_anchors(raw, &mut inserts);
    let at = inserts[0].0;
    let body = format!("{}<span id=\"target\"></span>{}", std::str::from_utf8(&raw[..at]).unwrap(),
        std::str::from_utf8(&raw[at..]).unwrap());
    assert!(body_xhtml(&body).contains(r#"<td><span id="target"></span>second</td>"#));
}

pub(super) fn build(c: &Container, h: &Header) -> Result<Publication> {
    let raw = raw_text(c, h)?;
    let (title, authors, language, identifier) = metadata(h, h);

    // Table of contents entries (label, byte position) from the NCX index.
    let mut toc_raw: Vec<(String, usize, usize)> = Vec::new();
    if h.ncx_index != NONE {
        if let Ok(ncx) = read_index(c, h.ncx_index as usize) {
            for (i, depth) in toc_order(&ncx.entries) {
                let e = &ncx.entries[i];
                let label = e
                    .tag(3, 0)
                    .and_then(|o| ncx.ctoc.get(&o))
                    .map(|b| decode(b, h.codepage).trim().to_string())
                    .unwrap_or_default();
                if let (false, Some(pos)) = (label.is_empty(), e.tag(1, 0)) {
                    toc_raw.push((label, pos, depth));
                }
            }
        }
    }

    // Every position something links to gets an anchor.
    let filepos_re = bytes::Regex::new(r#"(?i)\bfilepos\s*=\s*["']?(\d+)["']?"#).unwrap();
    let mut targets: BTreeSet<usize> = toc_raw.iter().map(|t| t.1).collect();
    for m in filepos_re.captures_iter(&raw) {
        if let Some(n) = std::str::from_utf8(&m[1]).ok().and_then(|s| s.parse().ok()) {
            targets.insert(n);
        }
    }
    let mut inserts: Vec<(usize, usize)> = targets
        .iter()
        .filter(|&&t| t <= raw.len())
        .map(|&t| (tag_safe(&raw, t), t))
        .collect();
    inserts.sort();
    keep_table_anchors(&raw, &mut inserts);
    inserts.sort();
    let mut marked = Vec::with_capacity(raw.len() + inserts.len() * 28);
    let mut last = 0;
    for (at, target) in inserts {
        marked.extend_from_slice(&raw[last..at]);
        marked.extend_from_slice(format!("<span id=\"filepos{target}\"></span>").as_bytes());
        last = at;
    }
    marked.extend_from_slice(&raw[last..]);
    let marked = filepos_re.replace_all(&marked, |m: &bytes::Captures| {
        let n: u64 = std::str::from_utf8(&m[1])
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        format!("href=\"#filepos{n}\"").into_bytes()
    });

    let res = resources(c, first_resource(c, h, None), h.exth_u32(201));
    let hires_re = Regex::new(r#"(?i)\s(?:hi|lo|low)recindex\s*=\s*["']?\d+["']?"#).unwrap();
    let recindex_re = Regex::new(r#"(?i)\brecindex\s*=\s*["']?(\d+)["']?"#).unwrap();
    let tag_re = Regex::new(r"<[^>]*>").unwrap();
    let break_re = bytes::Regex::new(r"(?i)<\s*/?\s*mbp:pagebreak[^>]*>").unwrap();

    // Split into pages at page breaks; pages with nothing visible join the next one.
    let mut bodies: Vec<String> = Vec::new();
    let mut carry = String::new();
    for chunk in break_re.split(&marked) {
        let html = decode(chunk, h.codepage);
        let html = hires_re.replace_all(&html, "");
        let html = recindex_re.replace_all(&html, |m: &Captures| {
            let name = m[1]
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|i| res.names.get(i).cloned().flatten())
                .unwrap_or_default();
            format!("src=\"{name}\"")
        });
        let body = body_xhtml(&html);
        let visible = body.contains("<img") || !tag_re.replace_all(&body, "").trim().is_empty();
        if visible {
            bodies.push(format!("{carry}{body}"));
            carry.clear();
        } else {
            carry.push_str(&body);
        }
    }
    if !carry.is_empty() {
        match bodies.last_mut() {
            Some(b) => b.push_str(&carry),
            None => bodies.push(carry),
        }
    }

    // Dictionaries and similar files break the page after every entry, which
    // would mean thousands of tiny files. Group them, keeping each break as CSS.
    if bodies.len() > 500 {
        let mut grouped: Vec<String> = Vec::new();
        let mut current = String::new();
        for b in bodies {
            if !current.is_empty() {
                current.push_str("\n<div style=\"page-break-before:always\"></div>\n");
            }
            current.push_str(&b);
            if current.len() >= 48 * 1024 {
                grouped.push(std::mem::take(&mut current));
            }
        }
        if !current.is_empty() {
            grouped.push(current);
        }
        bodies = grouped;
    }

    // Point each link at the page that now holds its anchor.
    let part_name = |i: usize| format!("part{:04}.xhtml", i + 1);
    let id_re = Regex::new(r#"<span id="filepos(\d+)""#).unwrap();
    let mut home: HashMap<String, usize> = HashMap::new();
    for (i, b) in bodies.iter().enumerate() {
        for m in id_re.captures_iter(b) {
            home.entry(m[1].to_string()).or_insert(i);
        }
    }
    // Links and images that point at files the book does not contain are removed.
    let local = |v: &str| {
        let part = v.strip_prefix("part").map_or(false, |r| r.starts_with(|c: char| c.is_ascii_digit()));
        part || v.starts_with('#') || v.starts_with("images/") || v.contains(':')
    };
    let dead_img_re = Regex::new(r#"<img\b[^>]*\bsrc="([^"]*)"[^>]*/>"#).unwrap();
    let dead_href_re = Regex::new(r##"\shref="([^"#][^"]*)""##).unwrap();
    let href_re = Regex::new(r##"href="#filepos(\d+)""##).unwrap();
    let parts: Vec<Part> = bodies
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let b = href_re.replace_all(b, |m: &Captures| match home.get(&m[1]) {
                Some(&p) => format!("href=\"{}#filepos{}\"", part_name(p), &m[1]),
                None => format!("href=\"{}\"", part_name(0)),
            });
            let b = dead_img_re.replace_all(&b, |m: &Captures| {
                if m[1].starts_with("images/") { m[0].to_string() } else { String::new() }
            });
            let b = dead_href_re.replace_all(&b, |m: &Captures| {
                if local(&m[1]) { m[0].to_string() } else { String::new() }
            });
            Part {
                name: part_name(i),
                xhtml: wrap(&title, &language, &b, Some("style.css")),
            }
        })
        .collect();

    let toc = toc_raw
        .into_iter()
        .filter_map(|(label, pos, depth)| {
            let p = *home.get(&pos.to_string())?;
            Some(TocEntry {
                label,
                href: format!("{}#filepos{}", part_name(p), pos),
                depth,
            })
        })
        .collect();

    Ok(Publication {
        title,
        authors,
        language,
        identifier,
        parts,
        styles: vec![Style {
            name: "style.css".to_string(),
            content: CSS.to_string(),
            media_type: "text/css",
        }],
        resources: res.items,
        toc,
    })
}
