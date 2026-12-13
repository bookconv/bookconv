//! Hostile and unusual Kindle input: the repair pass, FONT records and metadata strings.

use bookconv::{mobi, publication::Publication};
use std::io::Write;
use std::time::Duration;

const HEAD: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>T</title></head><body>"#;
const TAIL: &str = "</body></html>";
const NONE: u32 = 0xffff_ffff;

fn put32(v: &mut [u8], o: usize, x: u32) {
    v[o..o + 4].copy_from_slice(&x.to_be_bytes());
}

fn pdb(records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0u8; 78];
    out[..4].copy_from_slice(b"book");
    out[60..68].copy_from_slice(b"BOOKMOBI");
    out[76..78].copy_from_slice(&(records.len() as u16).to_be_bytes());
    let mut offset = 78 + 8 * records.len() + 2;
    for (i, record) in records.iter().enumerate() {
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(2 * i as u32).to_be_bytes());
        offset += record.len();
    }
    out.extend_from_slice(&[0, 0]);
    for record in records {
        out.extend_from_slice(record);
    }
    out
}

#[derive(Default)]
struct Kf8<'a> {
    xhtml: &'a str,
    css: Option<&'a str>,
    fonts: Vec<Vec<u8>>,
    exth: Vec<(u32, &'a [u8])>,
    language_code: u32,
}

impl Kf8<'_> {
    /// A KF8 book with uncompressed text and no skeleton table: one part, optionally one CSS flow.
    fn build(&self) -> Vec<u8> {
        let mut text = self.xhtml.as_bytes().to_vec();
        let mut records = vec![Vec::new()];
        let mut fdst = NONE;
        if let Some(css) = self.css {
            let split = text.len() as u32;
            text.extend_from_slice(css.as_bytes());
            let mut record = b"FDST".to_vec();
            for value in [12, 2, 0, split, split, text.len() as u32] {
                record.extend_from_slice(&value.to_be_bytes());
            }
            fdst = 2;
            records.push(text);
            records.push(record);
        } else {
            records.push(text);
        }
        let first_resource = if self.fonts.is_empty() { NONE } else { records.len() as u32 };
        records.extend(self.fonts.iter().cloned());

        let mut header = vec![0u8; 16 + 0xe8];
        header[..2].copy_from_slice(&1u16.to_be_bytes());
        header[8..10].copy_from_slice(&1u16.to_be_bytes());
        header[10..12].copy_from_slice(&4096u16.to_be_bytes());
        header[16..20].copy_from_slice(b"MOBI");
        put32(&mut header, 20, 0xe8);
        put32(&mut header, 0x1c, 65001);
        put32(&mut header, 0x24, 8);
        put32(&mut header, 0x5c, self.language_code);
        put32(&mut header, 0x6c, first_resource);
        put32(&mut header, 0x70, NONE);
        put32(&mut header, 0xf4, NONE);
        put32(&mut header, 0xc0, fdst);
        if !self.exth.is_empty() {
            put32(&mut header, 0x80, 0x40);
            let mut entries = Vec::new();
            for (kind, value) in &self.exth {
                entries.extend_from_slice(&kind.to_be_bytes());
                entries.extend_from_slice(&(8 + value.len() as u32).to_be_bytes());
                entries.extend_from_slice(value);
            }
            header.extend_from_slice(b"EXTH");
            header.extend_from_slice(&(12 + entries.len() as u32).to_be_bytes());
            header.extend_from_slice(&(self.exth.len() as u32).to_be_bytes());
            header.extend_from_slice(&entries);
        }
        let title = b"Book";
        let title_offset = header.len() as u32;
        put32(&mut header, 0x54, title_offset);
        put32(&mut header, 0x58, title.len() as u32);
        header.extend_from_slice(title);
        header.extend_from_slice(&[0; 8]);
        records[0] = header;
        pdb(&records)
    }

    fn read(&self) -> Publication {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.azw3");
        std::fs::write(&path, self.build()).unwrap();
        mobi::read(&path).unwrap()
    }
}

fn part(xhtml: &str) -> String {
    let book = Kf8 { xhtml, language_code: 9, ..Default::default() }.read();
    assert_eq!(book.parts.len(), 1);
    book.parts[0].xhtml.clone()
}

/// The single part of a book that must be read within `limit`.
fn part_within(xhtml: &str, limit: Duration) -> String {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.azw3");
    std::fs::write(&path, Kf8 { xhtml, language_code: 9, ..Default::default() }.build()).unwrap();
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(mobi::read(&path).map(|mut book| book.parts.remove(0).xhtml).map_err(|e| e.to_string()));
    });
    finished
        .recv_timeout(limit)
        .expect("reading the book should not take this long")
        .unwrap()
}

fn well_formed(xhtml: &str) {
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    if let Err(error) = roxmltree::Document::parse_with_options(xhtml, options) {
        panic!("not well-formed ({error}): {xhtml}");
    }
}

#[test]
fn an_entity_used_twice_does_not_duplicate_repairs() {
    // On a multi-byte boundary the second copy of the edit used to panic. A page
    // that declares its own entities is now rebuilt by the bounded HTML cleaner
    // instead of being repaired in place, so the declarations never reach the EPUB.
    for cell in ["ééééééééé", "x"] {
        let source = format!(
            "<!DOCTYPE html [<!ENTITY e \"<td nowrap='nowrap'>{cell}</td>\">]>{HEAD}<table><tr>&e;&e;</tr></table><p>after</p>{TAIL}"
        );
        let xhtml = part(&source);
        well_formed(&xhtml);
        assert!(xhtml.contains(r#"<html xmlns="http://www.w3.org/1999/xhtml""#), "{xhtml}");
        assert!(!xhtml.contains("<!ENTITY") && !xhtml.contains("nowrap"), "{xhtml}");
        assert!(xhtml.contains("after"), "{xhtml}");
    }
}

#[test]
fn repeated_references_to_a_large_entity_are_not_expanded() {
    let source = format!(
        "<!DOCTYPE html [<!ENTITY e \"{}\">]>{HEAD}<p>{}</p>{TAIL}",
        "A".repeat(1000),
        "&e;".repeat(20_000)
    );
    // 61 KB of markup; expanding it to 20 MB took over a minute.
    let xhtml = part_within(&source, Duration::from_secs(60));
    well_formed(&xhtml);
    assert!(!xhtml.contains("<!ENTITY") && !xhtml.contains(&"A".repeat(1000)), "{}", &xhtml[..xhtml.len().min(2000)]);
    assert!(xhtml.len() < 1 << 20, "the entity was expanded: {} bytes", xhtml.len());
}

#[test]
fn many_removed_elements_are_repaired_in_linear_time() {
    // 1.4 MB of markup; comparing every removal with every other took about a minute.
    let source = format!("{HEAD}<p>x</p>{}<p>y</p>{TAIL}", "<base/>".repeat(200_000));
    let xhtml = part_within(&source, Duration::from_secs(60));
    assert!(xhtml.contains("<p>x</p><p>y</p>") && !xhtml.contains("<base"), "{}", &xhtml[..xhtml.len().min(2000)]);
}

#[test]
fn prefixed_or_declared_math_is_not_broken_by_the_namespace_repair() {
    let xhtml = part(
        r#"<h:html xmlns:h="http://www.w3.org/1999/xhtml"><h:head><h:title>T</h:title></h:head><h:body><h:p>a</h:p><h:math><h:mi>x</h:mi></h:math></h:body></h:html>"#,
    );
    well_formed(&xhtml);
    assert!(xhtml.contains("<h:math><h:mi>x</h:mi></h:math>"), "{xhtml}");

    // The end of a prefixed name is not where the local name's length says it is.
    let xhtml = part(
        r#"<数学:html xmlns:数学="http://www.w3.org/1999/xhtml"><数学:head><数学:title>T</数学:title></数学:head><数学:body><数学:math><数学:mi>x</数学:mi></数学:math></数学:body></数学:html>"#,
    );
    well_formed(&xhtml);
    assert!(xhtml.contains("<数学:math><数学:mi>x</数学:mi></数学:math>"), "{xhtml}");

    let xhtml = part(&format!(
        r#"{HEAD}<p><math xmlns="http://www.w3.org/1999/xhtml"><mi>x</mi></math> <math alttext="y"><mi>y</mi></math></p>{TAIL}"#
    ));
    assert!(xhtml.contains(r#"<math xmlns="http://www.w3.org/1999/xhtml"><mi>x</mi></math>"#), "{xhtml}");
    assert!(xhtml.contains(r#"<math xmlns="http://www.w3.org/1998/Math/MathML" alttext="y">"#), "{xhtml}");
}

#[test]
fn restored_prefixes_do_not_collide_with_existing_names() {
    let xhtml = part(&format!(
        r#"{HEAD}<p><span xmlns:ssml="http://www.w3.org/2001/10/synthesis" ssml:ph="a" ph="b">w</span></p><p xmlns:epub="urn:x" epub:type="a" type="b">q</p><p type="footnote" ph="c">r</p>{TAIL}"#
    ));
    well_formed(&xhtml);
    assert!(xhtml.contains(r#"ssml:ph="a">w</span>"#), "{xhtml}");
    assert!(xhtml.contains(r#"<p xmlns:epub="urn:x" epub:type="a" type="b">q</p>"#), "{xhtml}");
    assert!(xhtml.contains(r#"<p epub:type="footnote" ssml:ph="c">r</p>"#), "{xhtml}");

    // A prefix the root already binds elsewhere is not declared a second time.
    let xhtml = part(
        r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="urn:other"><head><title>T</title></head><body><p xmlns:epub="http://www.idpf.org/2007/ops" type="footnote">x</p><p type="footnote">y</p></body></html>"#,
    );
    well_formed(&xhtml);
    assert_eq!(xhtml.matches("xmlns:epub=").count(), 2, "{xhtml}");
    assert!(xhtml.contains(r#"<p type="footnote">y</p>"#), "{xhtml}");
}

#[test]
fn a_replaced_object_keeps_its_link_target() {
    let xhtml = part(&format!(
        r##"{HEAD}<p><a href="#fig1">Figure 1</a> <a href="#sw">Switch</a></p><p><object id="fig1" data="missing.svg">Fallback</object></p><switch id="sw"><case required-namespace="n"><i>c</i></case><default><p>Plain</p></default></switch><p><object id="fig2" data="gone.svg"/></p>{TAIL}"##
    ));
    well_formed(&xhtml);
    assert!(xhtml.contains(r#"<p><span id="fig1"></span>Fallback</p>"#), "{xhtml}");
    assert!(xhtml.contains(r#"<span id="sw"></span><p>Plain</p><p><span id="fig2"></span></p>"#), "{xhtml}");
    assert!(!xhtml.contains("<object") && !xhtml.contains("<switch") && !xhtml.contains("<case"), "{xhtml}");
}

#[test]
fn fallback_content_kept_from_an_object_is_still_repaired() {
    let xhtml = part(&format!(
        r#"{HEAD}<object data="widget.swf"><param name="a" value="b"/><object data="other.swf"><p type="footnote">x <math><mi>y</mi></math></p></object></object><switch><case required-namespace="n"><p type="skipped">c</p></case><default><table><tr><td nowrap="nowrap" type="bridgehead">d</td></tr></table></default></switch>{TAIL}"#
    ));
    well_formed(&xhtml);
    assert!(
        xhtml.contains(
            r#"<body><p epub:type="footnote">x <math xmlns="http://www.w3.org/1998/Math/MathML"><mi>y</mi></math></p><table><tr><td epub:type="bridgehead">d</td></tr></table></body>"#
        ),
        "{xhtml}"
    );
    assert!(xhtml.contains(r#"xmlns:epub="http://www.idpf.org/2007/ops""#), "{xhtml}");
}

fn font_record(font: &[u8]) -> Vec<u8> {
    let mut record = b"FONT".to_vec();
    for value in [font.len() as u32, 0, 24, 0, 0] {
        record.extend_from_slice(&value.to_be_bytes());
    }
    record.extend_from_slice(font);
    record
}

#[test]
fn a_font_face_with_a_remaining_source_is_kept() {
    let mut font = vec![0, 1, 0, 0];
    font.extend_from_slice(&[b'F'; 600]);
    let linked = HEAD.replace(
        "</head>",
        r#"<link rel="stylesheet" type="text/css" href="kindle:flow:0001?mime=text/css"/></head>"#,
    );
    let book = Kf8 {
        xhtml: &format!("{linked}<p>x</p>{TAIL}"),
        css: Some(
            "@font-face{font-family:X;src:url(kindle:embed:0009?mime=font/ttf) format(\"woff\"),url(kindle:embed:0001?mime=font/ttf) format(\"truetype\")}\n\
@font-face{font-family:Y;src:url(kindle:embed:0001?mime=font/ttf),url(kindle:embed:0009?mime=font/ttf)}\n\
@font-face{font-family:Z;src:url(kindle:embed:0009?mime=font/ttf)}\np{font-family:X}",
        ),
        fonts: vec![font_record(&font)],
        language_code: 9,
        ..Default::default()
    }
    .read();
    assert_eq!(book.resources.len(), 1);
    let css = &book.styles[0].content;
    assert_eq!(css.matches("@font-face").count(), 2, "{css}");
    assert!(css.contains("font-family:X;src:url(") && css.contains("font-family:Y;src:url("), "{css}");
    assert!(!css.contains("url()") && !css.contains("font-family:Z"), "{css}");
    assert_eq!(css.matches(".ttf").count(), 2, "{css}");
}

#[test]
fn a_masked_font_is_restored_whatever_the_key_length() {
    let mut font = vec![0, 1, 0, 0];
    font.extend((0..3000u32).map(|i| (i * 7 % 251) as u8));
    for key in [&b"\x11\x22\x33\x44\x55\x66\x77\x88"[..], &[0xa5u8; 20][..], &[0x3cu8; 64][..]] {
        let start = 24 + key.len() as u32;
        let mut record = b"FONT".to_vec();
        for value in [font.len() as u32, 2, start, key.len() as u32, 24] {
            record.extend_from_slice(&value.to_be_bytes());
        }
        record.extend_from_slice(key);
        record.extend(font.iter().enumerate().map(|(i, byte)| {
            if i < 1040 { byte ^ key[i % key.len()] } else { *byte }
        }));
        let book = Kf8 {
            xhtml: &format!("{HEAD}<p>x</p>{TAIL}"),
            fonts: vec![record],
            language_code: 9,
            ..Default::default()
        }
        .read();
        assert_eq!(book.resources.len(), 1, "key of {} bytes", key.len());
        assert!(book.resources[0].data == font, "key of {} bytes", key.len());
    }
}

#[test]
fn inflated_fonts_stay_within_the_total_budget() {
    let size = 50usize << 20;
    let mut font = vec![0u8; size];
    font[1] = 1;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&font).unwrap();
    drop(font);
    let packed = encoder.finish().unwrap();
    let mut record = b"FONT".to_vec();
    for value in [size as u32, 1, 24, 0, 0] {
        record.extend_from_slice(&value.to_be_bytes());
    }
    record.extend_from_slice(&packed);
    let book = Kf8 {
        xhtml: &format!("{HEAD}<p>x</p>{TAIL}"),
        fonts: vec![record; 6],
        language_code: 9,
        ..Default::default()
    }
    .read();
    let total: usize = book.resources.iter().map(|font| font.data.len()).sum();
    assert_eq!(total, 5 * size);
}

#[test]
fn control_characters_in_metadata_do_not_reach_the_book() {
    let book = Kf8 {
        xhtml: &format!("{HEAD}<p>x</p>{TAIL}"),
        exth: vec![(100, b"Au\x01thor\x0b"), (503, b"Ti\x02tle\x1f"), (524, b"e\x00n")],
        language_code: 9,
        ..Default::default()
    }
    .read();
    assert_eq!(book.title, "Title");
    assert_eq!(book.authors, ["Author"]);
    assert_eq!(book.language, "en");
}

#[test]
fn an_unknown_language_code_is_not_reported_as_english() {
    let polish = Kf8 { xhtml: &format!("{HEAD}<p>x</p>{TAIL}"), language_code: 0x15, ..Default::default() };
    assert_eq!(polish.read().language, "und");
    let english = Kf8 { xhtml: &format!("{HEAD}<p>x</p>{TAIL}"), language_code: 0x409, ..Default::default() };
    assert_eq!(english.read().language, "en");
}
