//! Page labels and decompressed-text byte offsets from Kindle PAGE records.

use super::{u16be, u32be, Container, Header};
use crate::util::xml_escape;
use regex::bytes::Regex;
use serde_json::Value;
use std::{borrow::Cow, fmt::Write, sync::LazyLock};

pub(super) struct Page {
    pub offset: usize,
    pub label: String,
}

impl Page {
    pub(super) fn marker(&self) -> String {
        // The legacy and KF8 rewriters still run on this markup. Keep label
        // punctuation out of their patterns for filepos, aid and kindle: URLs.
        let mut label = String::new();
        for c in xml_escape(&self.label).chars() {
            if !c.is_ascii() || matches!(c, ':' | '=') {
                write!(label, "&#{};", u32::from(c)).unwrap();
            } else {
                label.push(c);
            }
        }
        format!(r#"<span role="doc-pagebreak" aria-label="{label}"></span>"#)
    }
}

pub(super) fn read(c: &Container, h: &Header) -> Vec<Page> {
    let first = h.start.saturating_add(h.text_records).saturating_add(1);
    (first..c.count())
        .map_while(|index| c.record(index).ok())
        .take_while(|record| !record.starts_with(b"BOUNDARY"))
        .filter(|record| record.starts_with(b"PAGE"))
        .find_map(parse)
        .unwrap_or_default()
}

fn parse(record: &[u8]) -> Option<Vec<Page>> {
    let revision_len = u32be(record, 16).ok()? as usize;
    let payload = record.get(20usize.checked_add(revision_len)?..)?;
    let map_len = u16be(payload, 2).ok()? as usize;
    let count = u16be(payload, 4).ok()? as usize;
    let width = match u16be(payload, 6).ok()? {
        16 => 2,
        32 => 4,
        _ => return None,
    };
    let metadata = std::str::from_utf8(payload.get(8..8 + map_len)?)
        .ok()?
        .trim();
    let offsets = payload.get(8 + map_len..8 + map_len + count * width)?;
    let json;
    let (map, escaped) = if metadata.starts_with('(') {
        (metadata, false)
    } else {
        json = serde_json::from_str::<Value>(metadata).ok()?;
        (
            json.get("pageMap")?.as_str()?,
            json.get("labelEncoding").and_then(Value::as_str) == Some("xml-entities"),
        )
    };
    let mut groups = Vec::new();
    for tuple in map.trim().strip_suffix(')')?.split(')') {
        let tuple = tuple
            .trim_matches(|c: char| c.is_whitespace() || c == ',')
            .strip_prefix('(')?;
        let mut fields = tuple.splitn(3, ',');
        let start = fields
            .next()?
            .trim()
            .parse::<usize>()
            .ok()?
            .checked_sub(1)?;
        let kind = fields.next()?.trim();
        let value = fields.next()?.trim();
        if start >= count || groups.last().is_some_and(|(last, _, _)| *last >= start) {
            return None;
        }
        groups.push((start, kind, value));
    }
    let mut pages = Vec::new();
    let mut previous = 0;
    for (group, &(start, kind, value)) in groups.iter().enumerate() {
        let end = groups.get(group + 1).map_or(count, |group| group.0);
        let mut custom = value.split('|');
        let mut last_label = Cow::Borrowed("");
        for i in start..end {
            let offset = match width {
                2 => u16be(offsets, i * width).ok()? as usize,
                _ => u32be(offsets, i * width).ok()? as usize,
            };
            if offset < previous {
                return None;
            }
            previous = offset;
            let label = match kind {
                "a" | "r" => {
                    let number = value.parse::<i64>().ok()?.checked_add((i - start) as i64)?;
                    if kind == "a" {
                        number.to_string()
                    } else {
                        roman(number)?
                    }
                }
                "c" => {
                    if let Some(label) = custom.next() {
                        let label = label.trim();
                        let label = if escaped {
                            decode_label(label)
                        } else {
                            Cow::Borrowed(label)
                        };
                        // A custom map can reuse a label at thousands of offsets.
                        last_label = if label.len() <= 512
                            && label.chars().all(|c| {
                                (c >= ' ' || matches!(c, '\t' | '\n' | '\r'))
                                    && !matches!(c, '\u{fffe}' | '\u{ffff}')
                            }) {
                            label
                        } else {
                            Cow::Borrowed("")
                        };
                    }
                    if last_label.is_empty() {
                        continue;
                    }
                    last_label.as_ref().to_owned()
                }
                _ => return None,
            };
            pages.push(Page { offset, label });
        }
    }
    (!pages.is_empty()).then_some(pages)
}

// Decode after splitting custom runs. Escaped punctuation must not be
// interpreted as a page-map separator, including when a label contains "&".
fn decode_label(label: &str) -> Cow<'_, str> {
    if !label.contains("&#") {
        return Cow::Borrowed(label);
    }
    let mut decoded = String::with_capacity(label.len());
    let mut rest = label;
    while let Some((text, tail)) = rest.split_once("&#") {
        decoded.push_str(text);
        if let Some((number, after)) = tail.split_once(';') {
            if let Some(c) = number.parse::<u32>().ok().and_then(char::from_u32) {
                decoded.push(c);
                rest = after;
                continue;
            }
        }
        decoded.push_str("&#");
        rest = tail;
    }
    decoded.push_str(rest);
    Cow::Owned(decoded)
}

fn roman(mut n: i64) -> Option<String> {
    if !(1..=3999).contains(&n) {
        return None;
    }
    let mut label = String::new();
    for (value, text) in [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ] {
        while n >= value {
            label.push_str(text);
            n -= value;
        }
    }
    Some(label)
}

/// Resolve raw byte offsets before any markup or character encoding is rewritten.
pub(super) fn positions<'a>(
    raw: &[u8],
    pages: &'a [Page],
    base: usize,
    utf8: bool,
) -> Vec<(usize, &'a Page)> {
    if pages.is_empty() {
        return Vec::new();
    }
    static BODY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i-u)</?body\b(?:[^>"']|"[^"]*"|'[^']*')*>"#).unwrap());
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?is-u)<!--.*?-->|<!\[CDATA\[.*?\]\]>|<script\b[^>]*>.*?</script\s*>|<style\b[^>]*>.*?</style\s*>|<([a-z][a-z0-9]*)\b(?:[^>"']|"[^"]*"|'[^']*')*>|</?[a-z!?](?:[^>"']|"[^"]*"|'[^']*')*>|&(?:#[xX][a-f0-9]+|#[0-9]+|[a-z][a-z0-9]*);"#
    ).unwrap()
    });
    let mut body = BODY.find_iter(raw);
    let opening = body
        .next()
        .filter(|tag| raw.get(tag.start() + 1) != Some(&b'/'));
    let ending = body.find(|tag| raw.get(tag.start() + 1) == Some(&b'/'));
    let begin = opening.map_or(0, |tag| tag.start());
    let from = opening.map_or(0, |tag| tag.end());
    let end = ending.map_or(raw.len(), |tag| tag.start());
    if from > end {
        return Vec::new();
    }
    let mut tokens = TOKENS.captures_iter(&raw[from..end]).peekable();
    let mut points = Vec::with_capacity(pages.len());
    for page in pages {
        let Some(at) = page
            .offset
            .checked_sub(base)
            .filter(|&at| at >= begin && at <= end)
        else {
            continue;
        };
        let mut at = at.max(from);
        while tokens
            .peek()
            .is_some_and(|t| t.get(0).unwrap().end() + from <= at)
        {
            tokens.next();
        }
        if let Some(token) = tokens.peek() {
            let whole = token.get(0).unwrap();
            if whole.start() + from <= at {
                // These opening tags can hold inline content. Empty tags,
                // closing tags, entities and comments take the marker before them.
                let inner = token.get(1).is_some_and(|tag| {
                    [
                        b"p".as_slice(),
                        b"li",
                        b"td",
                        b"th",
                        b"dd",
                        b"dt",
                        b"div",
                        b"span",
                        b"h1",
                        b"h2",
                        b"h3",
                        b"h4",
                        b"h5",
                        b"h6",
                    ]
                    .iter()
                    .any(|name| tag.as_bytes().eq_ignore_ascii_case(name))
                }) && !whole.as_bytes().ends_with(b"/>");
                let kindle_break = whole
                    .as_bytes()
                    .get(..14)
                    .is_some_and(|name| name.eq_ignore_ascii_case(b"<mbp:pagebreak"));
                at = from
                    + if inner || kindle_break {
                        whole.end()
                    } else {
                        whole.start()
                    };
            }
        }
        if utf8 {
            while at > from && raw.get(at).is_some_and(|byte| byte & 0xc0 == 0x80) {
                at -= 1;
            }
        }
        points.push((at, page));
    }
    points.sort_by_key(|point| point.0);
    keep_inside_flow(&raw[..end], from, &mut points);
    points
}

/// A marker between cells or list items belongs to the next content container.
fn keep_inside_flow(raw: &[u8], from: usize, points: &mut [(usize, &Page)]) {
    static STRUCTURE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?i-u)<(/?)(table|colgroup|thead|tbody|tfoot|tr|ul|ol|dl|menu|dir|td|th|caption|li|dd|dt)\b(?:[^>"']|"[^"]*"|'[^']*')*>"#
    ).unwrap()
    });
    let mut stack: Vec<(&[u8], bool)> = Vec::new();
    let mut cursor = 0;
    let mut pending = None;
    let mut last_safe = from;
    for tag in STRUCTURE.captures_iter(&raw[from..]) {
        let matched = tag.get(0).unwrap();
        let start_tag = matched.start() + from;
        let end_tag = matched.end() + from;
        let restricted = stack.last().is_some_and(|&(_, restricted)| restricted);
        let start = cursor;
        while cursor < points.len() && points[cursor].0 < end_tag {
            cursor += 1;
        }
        if restricted && start < cursor && pending.is_none() {
            pending = Some(start);
        }
        let name = tag.get(2).unwrap().as_bytes();
        if &tag[1] == b"/" {
            if let Some(index) = stack
                .iter()
                .rposition(|&(open, _)| open.eq_ignore_ascii_case(name))
            {
                stack.truncate(index);
            }
        } else {
            let content = [b"td".as_slice(), b"th", b"caption", b"li", b"dd", b"dt"]
                .iter()
                .any(|tag| name.eq_ignore_ascii_case(tag));
            if restricted
                && stack.len() > 1
                && stack
                    .last()
                    .is_some_and(|&(open, _)| open.eq_ignore_ascii_case(name))
            {
                stack.pop();
            }
            if !restricted && !content {
                last_safe = start_tag;
            }
            stack.push((name, !content));
        }
        if !stack.last().is_some_and(|&(_, restricted)| restricted) {
            if let Some(start) = pending.take() {
                for point in &mut points[start..cursor] {
                    point.0 = end_tag;
                }
            }
            last_safe = end_tag;
        }
        if cursor == points.len() && pending.is_none() {
            break;
        }
    }
    if stack.last().is_some_and(|&(_, restricted)| restricted) {
        for point in &mut points[pending.unwrap_or(cursor)..] {
            point.0 = last_safe;
        }
    }
    points.sort_by_key(|point| point.0);
}
