//! Old MOBI (version 6 and earlier): one long HTML stream with byte-offset
//! links (`filepos`) and numbered image references (`recindex`).

use super::index::{read_index, toc_order};
use super::xhtml::{body_xhtml_in, wrap, Budget, IMAGE_ATTR};
use super::{decode, first_resource, metadata, raw_text, resources, Container, Header, NONE};
use crate::publication::{Part, Publication, Style, TocEntry};
use anyhow::Result;
use regex::{bytes, Captures, Regex};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

/// Page-break pages are grouped into larger files only above this count.
/// The rest of a tag after its name, up to the first `>` outside a quoted value,
/// so `alt=">"` does not end it early. As in HTML, a quote only opens a value
/// directly after `=`; a stray one is an ordinary character.
const TAG_REST: &str = r#"(?:=\s*"[^"]*"|=\s*'[^']*'|[^<>])*>"#;

const GROUP_ABOVE: usize = 2000;

const CSS: &str = "body{line-height:1.4;margin:1em}img{max-width:100%;height:auto}";

/// A link target that sits at the very end of a page, with nothing visible
/// after it, means "the start of the next page": the position pointed at the
/// page break itself. Move such anchors to the top of the following page so
/// links and contents entries open where the reader expects.
fn move_trailing_anchors(bodies: &mut [String]) {
    static TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>|[^<]+").unwrap());
    let token_re = &*TOKEN_RE;
    for i in 0..bodies.len().saturating_sub(1) {
        let body = &bodies[i];
        // Only the tail matters; start it on a tag so no tag is cut in half.
        let mut from = body.len().saturating_sub(8192);
        while !body.is_char_boundary(from) {
            from += 1;
        }
        let Some(lt) = body[from..].find('<') else { continue };
        let from = from + lt;
        let tail = &body[from..];
        let tokens: Vec<&str> = token_re.find_iter(tail).map(|m| m.as_str()).collect();
        let mut moved: Vec<usize> = Vec::new();
        for (k, tok) in tokens.iter().enumerate().rev() {
            if !tok.starts_with('<') {
                if tok.trim().is_empty() {
                    continue;
                }
                break;
            }
            if tok.starts_with("</") {
                continue;
            }
            let is_anchor = tok.starts_with("<span id=\"filepos")
                && tok.ends_with("\">")
                && tokens.get(k + 1) == Some(&"</span>");
            if is_anchor {
                moved.push(k);
                continue;
            }
            let name: String = tok[1..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            // Line breaks and rules after the anchor are only spacing before the
            // page break; pictures and media are content.
            if matches!(name.as_str(), "img" | "svg" | "video" | "audio") {
                break;
            }
        }
        if moved.is_empty() {
            continue;
        }
        moved.reverse();
        let mut kept = String::with_capacity(tail.len());
        let mut carried = String::new();
        let mut skip_next = false;
        for (k, tok) in tokens.iter().enumerate() {
            if skip_next {
                skip_next = false;
                continue;
            }
            if moved.contains(&k) {
                carried.push_str(tok);
                carried.push_str("</span>");
                skip_next = true;
            } else {
                kept.push_str(tok);
            }
        }
        let head = body[..from].to_string();
        bodies[i] = head + &kept;
        bodies[i + 1].insert_str(0, &carried);
    }
}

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
    assert!(super::xhtml::body_xhtml(&body).contains(r#"<td><span id="target"></span>second</td>"#));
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

    // Every position something links to gets an anchor. `filepos` is only an
    // attribute inside a tag; the same letters in the book's prose are left alone.
    static TAG_BYTES_RE: LazyLock<bytes::Regex> =
        LazyLock::new(|| {
            bytes::Regex::new(&format!("<[A-Za-z/]{TAG_REST}")).unwrap()
        });
    static FILEPOS_RE: LazyLock<bytes::Regex> =
        LazyLock::new(|| bytes::Regex::new(r#"(?i)\bfilepos\s*=\s*["']?(\d+)["']?"#).unwrap());
    let tag_bytes_re = &*TAG_BYTES_RE;
    let filepos_re = &*FILEPOS_RE;
    let mut targets: BTreeSet<usize> = toc_raw.iter().map(|t| t.1).collect();
    for tag in tag_bytes_re.find_iter(&raw) {
        for m in filepos_re.captures_iter(tag.as_bytes()) {
            if let Some(n) = std::str::from_utf8(&m[1]).ok().and_then(|s| s.parse().ok()) {
                targets.insert(n);
            }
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
    let pages = super::pages::read(c, h);
    let mut page_inserts = super::pages::positions(&raw, &pages, 0, h.codepage == 65001)
        .into_iter()
        .peekable();
    let mut marked = Vec::with_capacity(raw.len() + inserts.len() * 28);
    let mut last = 0;
    for (at, target) in inserts {
        while page_inserts.peek().is_some_and(|point| point.0 <= at) {
            let (page_at, page) = page_inserts.next().unwrap();
            marked.extend_from_slice(&raw[last..page_at]);
            marked.extend_from_slice(page.marker().as_bytes());
            last = page_at;
        }
        marked.extend_from_slice(&raw[last..at]);
        marked.extend_from_slice(format!("<span id=\"filepos{target}\"></span>").as_bytes());
        last = at;
    }
    for (at, page) in page_inserts {
        marked.extend_from_slice(&raw[last..at]);
        marked.extend_from_slice(page.marker().as_bytes());
        last = at;
    }
    marked.extend_from_slice(&raw[last..]);
    // In a tag that has `filepos`, that is the link: any `href` beside it is a
    // leftover file name, and the parser would keep whichever comes first.
    static STALE_HREF_RE: LazyLock<bytes::Regex> = LazyLock::new(|| {
        bytes::Regex::new(r#"(?i)\shref\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)"#).unwrap()
    });
    let stale_href_re = &*STALE_HREF_RE;
    let marked = tag_bytes_re.replace_all(&marked, |t: &bytes::Captures| {
        let tag = &t[0];
        if !filepos_re.is_match(tag) {
            return tag.to_vec();
        }
        let tag = stale_href_re.replace_all(tag, &b""[..]);
        filepos_re
            .replace_all(&tag, |m: &bytes::Captures| {
                let n: u64 = std::str::from_utf8(&m[1])
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                format!("href=\"#filepos{n}\"").into_bytes()
            })
            .into_owned()
    });

    let res = resources(c, first_resource(c, h, None), h.exth_u32(201));
    static HIRES_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)\s(?:hi|lo|low)recindex\s*=\s*["']?\d+["']?"#).unwrap());
    static RECINDEX_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)\brecindex\s*=\s*["']?(\d+)["']?"#).unwrap());
    static IMG_TAG_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"(?i)<img\b{TAG_REST}")).unwrap());
    static FORGED_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r#"(?i)\s{IMAGE_ATTR}\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)"#
        ))
        .unwrap()
    });
    static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
    static BREAK_RE: LazyLock<bytes::Regex> =
        LazyLock::new(|| bytes::Regex::new(r"(?i)<\s*/?\s*mbp:pagebreak[^>]*>").unwrap());
    let hires_re = &*HIRES_RE;
    let recindex_re = &*RECINDEX_RE;
    let img_tag_re = &*IMG_TAG_RE;
    let forged_re = &*FORGED_RE;
    let tag_re = &*TAG_RE;
    let break_re = &*BREAK_RE;

    // Split into pages at page breaks; pages with nothing visible join the next one.
    let mut bodies: Vec<String> = Vec::new();
    let mut carry = String::new();
    // One allowance for the whole book: many pages cannot each claim a fresh one.
    let budget = Budget::new();
    for chunk in break_re.split(&marked) {
        let html = decode(chunk, h.codepage);
        // `recindex` is an attribute of an image tag; the same letters in prose are left alone.
        let html = img_tag_re.replace_all(&html, |t: &Captures| {
            // Our own marker attribute is never taken from the book.
            let tag = forged_re.replace_all(&t[0], "");
            let tag = hires_re.replace_all(&tag, "");
            recindex_re
                .replace_all(&tag, |m: &Captures| {
                    let name = m[1]
                        .parse::<usize>()
                        .ok()
                        .and_then(|n| n.checked_sub(1))
                        .and_then(|i| res.names.get(i).cloned().flatten())
                        .unwrap_or_default();
                    format!("{IMAGE_ATTR}=\"{name}\"")
                })
                .into_owned()
        });
        let body = body_xhtml_in(&html, &budget);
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

    move_trailing_anchors(&mut bodies);

    // Dictionaries break the page after every entry, which would mean many
    // thousands of tiny files. Only at that scale are pages grouped (each break
    // is kept as CSS); a book with a few hundred short chapters is left alone.
    if bodies.len() > GROUP_ABOVE {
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

    // Point each link at the page that now holds its target. Every id counts,
    // not only the anchors this reader inserted: a book may link to its own
    // `<a name>` on another page. A repeated id keeps its first occurrence.
    let part_name = |i: usize| format!("part{:04}.xhtml", i + 1);
    static ID_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\sid="([^"]*)""#).unwrap());
    let id_re = &*ID_RE;
    let mut home: HashMap<String, usize> = HashMap::new();
    let mut local_ids: Vec<HashSet<String>> = Vec::with_capacity(bodies.len());
    for (i, b) in bodies.iter_mut().enumerate() {
        let mut seen: HashSet<String> = HashSet::new();
        let deduped = id_re.replace_all(b, |m: &Captures| {
            if seen.insert(m[1].to_string()) {
                home.entry(m[1].to_string()).or_insert(i);
                m[0].to_string()
            } else {
                String::new()
            }
        });
        if let std::borrow::Cow::Owned(text) = deduped {
            *b = text;
        }
        local_ids.push(seen);
    }
    static HREF_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r##"\shref="#([^"]*)""##).unwrap());
    let href_re = &*HREF_RE;
    static IMG_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<img((?:\s+[^\s=>/]+="[^"]*")*)\s*/>"#).unwrap());
    static ATTR_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\s+([^\s=>/]+)="([^"]*)""#).unwrap());
    // An image must name a picture that is actually packaged.
    let packaged: HashSet<&str> = res.items.iter().map(|r| r.name.as_str()).collect();
    // Serialised attributes are always name="value", so they can be read exactly:
    // an alt text that happens to end in " src=" is not mistaken for the source.
    let img_re = &*IMG_RE;
    let attr_re = &*ATTR_RE;
    let parts: Vec<Part> = bodies
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let b = img_re.replace_all(b, |m: &Captures| {
                let src = attr_re.captures_iter(&m[1]).find(|a| &a[1] == "src").map(|a| a[2].to_string());
                match src {
                    Some(src) if packaged.contains(src.as_str()) => m[0].to_string(),
                    _ => String::new(),
                }
            });
            let b = href_re.replace_all(&b, |m: &Captures| match home.get(&m[1]) {
                // An id on the same page wins, even if an earlier page has it too.
                _ if local_ids[i].contains(&m[1]) => m[0].to_string(),
                Some(&p) if p == i => m[0].to_string(),
                Some(&p) => format!(" href=\"{}#{}\"", part_name(p), &m[1]),
                // A position link whose target fell outside the text goes to the start.
                None if m[1].starts_with("filepos") => format!(" href=\"{}\"", part_name(0)),
                // Any other link to an id the book does not have is not a link.
                None => String::new(),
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
            let p = *home.get(&format!("filepos{pos}"))?;
            Some(TocEntry {
                label,
                href: format!("{}#filepos{}", part_name(p), pos),
                depth,
            })
        })
        .collect();

    Ok(Publication {
        metadata: crate::publication::PublicationMetadata {
            page_progression: super::kindle_page_progression(h, h),
            ..Default::default()
        },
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

#[cfg(test)]
mod tag_tests {
    use super::*;

    #[test]
    fn stray_quotes_do_not_hide_a_tag_and_quoted_brackets_do_not_end_it() {
        let image = Regex::new(&format!(r"(?i)<img\b{TAG_REST}")).unwrap();
        for tag in [
            r#"<img recindex="00001" align="left"">"#,
            r#"<img alt=Don't recindex="00001">"#,
            r#"<img alt="a>b" recindex="00001">"#,
            r#"<img alt = 'a>"b' recindex=00001>"#,
        ] {
            let page = format!("<p>It's {tag} and \"more\"</p>");
            assert_eq!(image.find(&page).map(|found| found.as_str()), Some(tag));
        }
    }
}
