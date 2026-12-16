//! `bookconv check`, `convert --report`, and round trips measured with them.

use bookconv::{check, convert_file, md2epub::Options, report};
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::process::Command;

const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0, 1, 0, 0, 0, 1,
    8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 13, b'I', b'D', b'A', b'T', 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0,
    0xf0, 0x1f, 0, 5, 0, 1, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
];

const PACKAGE: &str = r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:test:1</dc:identifier><dc:title>Test</dc:title><dc:language>en</dc:language><meta property="dcterms:modified">2026-01-01T00:00:00Z</meta></metadata>
<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/><item id="css" href="book.css" media-type="text/css"/><item id="png" href="dot.png" media-type="image/png"/></manifest>
<spine><itemref idref="a"/></spine></package>"#;

const NAV: &str = r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><ol><li><a href="a.xhtml#start">Start</a></li></ol></nav></body></html>"##;

/// Write a small valid EPUB whose chapter has this body, with some files replaced or removed.
fn book(path: &Path, body: &str, changes: &[(&str, Option<&[u8]>)]) {
    let chapter = format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>T</title><link rel="stylesheet" href="book.css"/></head><body><h1 id="start">Start</h1>{body}</body></html>"#
    );
    let files: [(&str, &[u8]); 7] = [
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#),
        ("book.opf", PACKAGE.as_bytes()),
        ("nav.xhtml", NAV.as_bytes()),
        ("a.xhtml", chapter.as_bytes()),
        ("book.css", b"p { margin: 0 }"),
        ("dot.png", PNG),
    ];
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in files {
        let bytes = match changes.iter().find(|(changed, _)| *changed == name) {
            Some((_, None)) => continue,
            Some((_, Some(bytes))) => bytes,
            None => bytes,
        };
        zip.start_file(name, stored).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

fn codes(body: &str, changes: &[(&str, Option<&[u8]>)]) -> HashSet<&'static str> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.epub");
    book(&path, body, changes);
    check::check(&path).unwrap().into_iter().map(|problem| problem.code).collect()
}

#[test]
fn a_sound_book_has_no_problems_and_each_fault_is_named() {
    let picture = r##"<p><img src="dot.png" alt="A dot"/> <a href="#start">up</a></p>"##;
    assert_eq!(codes(picture, &[]), HashSet::new());

    type Case<'a> = (&'a str, &'a str, &'a [(&'a str, Option<&'a [u8]>)]);
    let package = |from: &str, to: &str| {
        assert!(PACKAGE.contains(from));
        PACKAGE.replace(from, to)
    };
    let untitled = package("<dc:title>Test</dc:title>", "");
    let unlisted = package(r#"<item id="png" href="dot.png" media-type="image/png"/>"#, "");
    let wrong_type = package("image/png", "image/jpeg");
    let no_spine_item = package(r#"idref="a""#, r#"idref="gone""#);
    let cases: &[Case] = &[
        ("missing-image", r#"<p><img src="gone.png" alt=""/></p>"#, &[]),
        ("missing-image", r#"<p><img src="Dot.PNG" alt=""/></p>"#, &[]),
        ("missing-image", picture, &[("dot.png", None)]),
        ("broken-image", picture, &[("dot.png", Some(b"not a picture"))]),
        ("broken-image", picture, &[("dot.png", Some(&PNG[..40]))]),
        ("missing-alt", r#"<p><img src="dot.png"/></p>"#, &[]),
        ("broken-link", r#"<p><a href="gone.xhtml">x</a></p>"#, &[]),
        ("broken-link", r##"<p><a href="#gone">x</a></p>"##, &[]),
        ("missing-font", "<p>x</p>", &[("book.css", Some(b"@font-face{font-family:X;src:url(x.otf)}"))]),
        ("missing-image", "<p>x</p>", &[("book.css", Some(b"p{background:url('gone.png')}"))]),
        ("missing-stylesheet", "<p>x</p>", &[("book.css", None)]),
        ("duplicate-id", r#"<p id="x">a</p><p id="x">b</p>"#, &[]),
        ("invalid-xhtml", "<p>unclosed", &[]),
        ("undeclared-entity", "<p>a&nbsp;b</p>", &[]),
        ("remote-resource", r#"<p><img src="https://example.com/a.png" alt=""/></p>"#, &[]),
        ("missing-metadata", picture, &[("book.opf", Some(untitled.as_bytes()))]),
        ("unlisted-file", picture, &[("book.opf", Some(unlisted.as_bytes()))]),
        ("wrong-type", picture, &[("book.opf", Some(wrong_type.as_bytes()))]),
        ("invalid-spine", picture, &[("book.opf", Some(no_spine_item.as_bytes()))]),
        ("missing-contents", picture, &[("nav.xhtml", Some(b"<html xmlns='http://www.w3.org/1999/xhtml'><body/></html>"))]),
        ("not-epub", picture, &[("META-INF/container.xml", None)]),
        ("mimetype", picture, &[("mimetype", None)]),
    ];
    for (code, body, changes) in cases {
        let found = codes(body, changes);
        assert!(found.contains(code), "{code} for {body}: {found:?}");
    }
}

#[test]
fn check_command_fails_on_errors_and_prints_json() {
    let dir = tempfile::tempdir().unwrap();
    book(&dir.path().join("good.epub"), "<p>Fine</p>", &[]);
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_bookconv")).arg("check").arg(dir.path()).args(args).output().unwrap()
    };
    assert!(run(&[]).status.success());
    book(&dir.path().join("plain.epub"), r#"<p><img src="dot.png"/></p>"#, &[]);
    assert!(run(&[]).status.success(), "warnings alone do not fail");
    assert!(!run(&["--strict"]).status.success());
    book(&dir.path().join("bad.epub"), r#"<p><img src="gone.png" alt=""/></p>"#, &[]);
    let output = run(&["--json"]);
    assert!(!output.status.success());
    let books: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(books.as_array().unwrap().len(), 3);
    assert_eq!(books[0]["problems"][0]["code"], "missing-image");
}

/// Lines of the report that lost something, as `kind: kept/original`.
fn losses(source: &Path, target: &str) -> Vec<String> {
    let output = source.with_file_name(format!("result.{target}"));
    convert_file(source, &output, &Options::default()).unwrap();
    report::compare(source, &output)
        .unwrap()
        .into_iter()
        .filter(|line| line.kept < line.original)
        .map(|line| format!("{}: {}/{} {:?}", line.kind, line.kept, line.original, line.lost))
        .collect()
}

#[test]
fn report_names_what_plain_text_loses() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.epub");
    book(&source, r#"<p>Some <i>slanted</i> words.</p><p><img src="dot.png" alt="A dot"/></p>"#, &[]);
    let output = Command::new(env!("CARGO_BIN_EXE_bookconv"))
        .args(["convert", "--report=json"])
        .arg(&source)
        .arg(dir.path().join("book.txt"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let line = |kind: &str| report["items"].as_array().unwrap().iter().find(|line| line["kind"] == kind).unwrap().clone();
    assert_eq!((line("Words")["original"].as_u64(), line("Words")["kept"].as_u64()), (Some(4), Some(4)));
    assert_eq!((line("Italic words")["kept"].as_u64(), line("Pictures")["kept"].as_u64()), (Some(0), Some(0)));
    assert_eq!(line("Italic words")["lost_examples"][0], "slanted");
}

const RICH: &str = r##"
<p>Plain, <i>italic</i>, <b>bold</b>, <span class="slant">styled</span> and <a href="https://example.com/a">a site</a>.<a epub:type="noteref" href="#n1">1</a> See <a href="#end">the end</a>.<a epub:type="noteref" href="#e1">2</a></p>
<table><tr><th>Key</th><th>Value</th></tr><tr><td>one</td><td><table><tr><td>inner a</td><td>inner b</td></tr><tr><td>inner c</td><td>inner d</td></tr></table></td></tr><tr><td colspan="2">wide</td></tr></table>
<ol><li>First<ul><li>Nested</li></ul></li><li>Second</li></ol>
<p dir="rtl" lang="ar" xml:lang="ar">مرحبا بالعالم <b>العربي</b></p>
<p dir="rtl" lang="ur" xml:lang="ur">یہ ایک اُردو جملہ ہے، اور یہ دوسرا۔</p>
<p lang="ja" xml:lang="ja"><ruby>漢字<rt>かんじ</rt></ruby>を読む。</p>
<p lang="hi" xml:lang="hi">यह हिन्दी में है।</p>
<p><img src="dot.png" alt="A dot"/></p>
<p><math xmlns="http://www.w3.org/1998/Math/MathML"><mi>x</mi><mo>+</mo><mn>1</mn></math></p>
<aside epub:type="footnote" id="n1"><p>A footnote with <i>style</i>.</p></aside>
<aside epub:type="endnote" id="e1"><p>An endnote.</p></aside>
<h2 id="end">The end</h2><p>Last words.</p>"##;

#[test]
fn rich_book_survives_every_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.epub");
    book(&source, RICH, &[("book.css", Some(b".slant { font-style: italic }"))]);
    assert!(check::check(&source).unwrap().is_empty());
    let failures: Vec<_> = ["md", "docx", "kepub.epub", "azw3", "htmlz"]
        .into_iter()
        .flat_map(|target| losses(&source, target).into_iter().map(move |loss| format!("{target}: {loss}")))
        .collect();
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn markdown_headings_make_a_nested_table_of_contents() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.md");
    let output = dir.path().join("book.epub");
    std::fs::write(&source, "# A\n\n## B & c\n\n### C\n\n## D[^1]\n\n# E\n\n### F\n\n[^1]: Note\n").unwrap();
    convert_file(&source, &output, &Options::default()).unwrap();
    let problems = check::check(&output).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
    let nav = std::io::read_to_string(zip.by_name("OEBPS/nav.xhtml").unwrap()).unwrap();
    let compact = nav.replace('\n', "");
    assert!(compact.contains(concat!(
        r##"<li><a href="ch0001.xhtml">A</a><ol><li><a href="ch0001.xhtml#section-1">B &amp; c</a><ol>"##,
        r##"<li><a href="ch0001.xhtml#section-2">C</a></li></ol></li>"##,
        r##"<li><a href="ch0001.xhtml#section-3">D</a></li></ol></li>"##,
        r##"<li><a href="ch0002.xhtml">E</a><ol><li><a href="ch0002.xhtml#section-1">F</a></li></ol></li>"##,
    )), "{nav}");
}

#[test]
fn notes_that_markdown_cannot_point_to_are_still_there() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.epub");
    book(&source, r##"<p dir="rtl">سلام<a epub:type="noteref" href="#n1">1</a></p>
<p>Word<sup><a id="r2" epub:type="noteref" href="#n2">2</a></sup></p>
<aside epub:type="footnote" id="n1"><p>Only HTML points here.</p></aside>
<ol><li epub:type="footnote" id="n2"><p><a href="#r2">2</a>. First.</p><p>Second.</p></li></ol>"##, &[]);
    let output = dir.path().join("book.md");
    convert_file(&source, &output, &Options::default()).unwrap();
    let text = std::fs::read_to_string(&output).unwrap();
    assert!(text.contains("[^1]: First.\n\n    Second."), "{text}");
    assert!(text.contains("<aside epub:type=\"footnote\">"), "{text}");
    assert!(text.contains("Only HTML points here."), "{text}");
    // The note's own number is left out, because Markdown numbers the notes.
    let lost = losses(&source, "md");
    assert!(!lost.iter().any(|line| line.starts_with("Footnotes")), "{lost:?}");
}

#[test]
fn links_to_websites_and_picture_regions_are_not_broken() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.epub");
    book(&source, r##"<p><a href="#xywh=percent:0,0,50,50">Corner</a> <a href="#gone">Gone</a></p>"##, &[]);
    let problems = check::check(&source).unwrap();
    let codes: Vec<_> = problems.iter().map(|problem| (problem.code, problem.message.as_str())).collect();
    assert_eq!(codes.len(), 1, "{codes:?}");
    assert!(codes[0].0 == "broken-link" && codes[0].1.contains("#gone"), "{codes:?}");
}
