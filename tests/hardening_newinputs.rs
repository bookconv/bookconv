//! Hostile DOCX, FB2, CBZ, HTML, HTMLZ, TXT and SVG inputs must end in a normal
//! result: an error exit or a complete book, never a crash, a hang or a bomb.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// The binary under test. `BOOKCONV_TEST_BIN` lets the same tests run against another build.
fn bin() -> PathBuf {
    std::env::var_os("BOOKCONV_TEST_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_bookconv")))
}

/// Exit code (`None` for a crash or a timeout) and the error output of one conversion.
fn convert(input: &Path, output: &Path) -> (Option<i32>, String) {
    let mut child = Command::new(bin())
        .arg("convert")
        .arg(input)
        .arg(output)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if started.elapsed() > Duration::from_secs(120) {
            child.kill().unwrap();
            child.wait().unwrap();
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let mut errors = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut errors)
        .unwrap();
    (status.and_then(|status| status.code()), errors)
}

fn archive(path: &Path, members: &[(&str, &[u8])]) {
    let mut zip = ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, data) in members {
        let method = if *name == "mimetype" {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        zip.start_file(*name, SimpleFileOptions::default().compression_method(method))
            .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

fn member(book: &Path, name: &str) -> String {
    let mut zip = ZipArchive::new(std::fs::File::open(book).unwrap()).unwrap();
    let mut text = String::new();
    zip.by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn nested(tag: &str, depth: usize) -> String {
    format!(
        "{}{}",
        format!("<{tag}>").repeat(depth),
        format!("</{tag}>").repeat(depth)
    )
}

fn png() -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0".to_vec();
    png.extend_from_slice(&[0x3a, 0x7e, 0x9b, 0x55]);
    png
}

const WORD: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
const PACKAGE_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><rect width="1" height="1"/></svg>"#;

fn epub(path: &Path, prolog: &str, body: &str, svg: Option<&str>) {
    let package = format!(
        r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">x</dc:identifier><dc:title>T</dc:title><dc:language>en</dc:language></metadata><manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/>{}</manifest><spine><itemref idref="c"/></spine></package>"#,
        if svg.is_some() {
            r#"<item id="a" href="a.svg" media-type="image/svg+xml"/>"#
        } else {
            ""
        }
    );
    let chapter = format!(
        r#"<?xml version="1.0"?>{prolog}<html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title></head><body>{body}</body></html>"#
    );
    let mut members: Vec<(&str, &[u8])> = vec![
        ("mimetype", b"application/epub+zip"),
        (
            "META-INF/container.xml",
            br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        ),
        ("content.opf", package.as_bytes()),
        ("c.xhtml", chapter.as_bytes()),
    ];
    if let Some(svg) = svg {
        members.push(("a.svg", svg.as_bytes()));
    }
    archive(path, &members);
}

#[test]
fn fb2_with_deeply_nested_xml_is_refused_without_a_stack_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("deep.fb2");
    std::fs::write(
        &input,
        format!(
            r#"<?xml version="1.0"?><FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0"><body>{}</body></FictionBook>"#,
            nested("section", 200_000)
        ),
    )
    .unwrap();
    let output = dir.path().join("deep.epub");
    let (code, errors) = convert(&input, &output);
    assert_eq!(code, Some(1), "{errors}");
    assert!(errors.contains("nesting exceeds 100 levels"), "{errors}");
    assert!(!output.exists());
}

#[test]
fn docx_with_deeply_nested_xml_is_refused_without_a_stack_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("deep.docx");
    let document = format!(
        "<w:document {WORD}><w:body>{}<w:p><w:r><w:t>x</w:t></w:r></w:p>{}</w:body></w:document>",
        "<w:sdt>".repeat(200_000),
        "</w:sdt>".repeat(200_000)
    );
    archive(
        &input,
        &[
            ("_rels/.rels", PACKAGE_RELS.as_bytes()),
            ("word/document.xml", document.as_bytes()),
        ],
    );
    let output = dir.path().join("deep.epub");
    let (code, errors) = convert(&input, &output);
    assert_eq!(code, Some(1), "{errors}");
    assert!(errors.contains("nests its XML too deeply"), "{errors}");
    assert!(!output.exists());
}

#[test]
#[cfg_attr(debug_assertions, ignore = "parses ten million XML nodes")]
fn docx_parts_share_one_xml_node_budget() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("nodes.docx");
    let filler = "<w:p/>".repeat(5_300_000);
    let document = format!(
        "<w:document {WORD}><w:body>{filler}<w:p><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"
    );
    let styles = format!("<w:styles {WORD}>{filler}</w:styles>");
    archive(
        &input,
        &[
            ("_rels/.rels", PACKAGE_RELS.as_bytes()),
            ("word/document.xml", document.as_bytes()),
            (
                "word/_rels/document.xml.rels",
                br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="s" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#,
            ),
            ("word/styles.xml", styles.as_bytes()),
        ],
    );
    let output = dir.path().join("nodes.epub");
    let (code, errors) = convert(&input, &output);
    assert_eq!(code, Some(1), "{errors}");
    assert!(errors.contains("nodes limit reached"), "{errors}");
    assert!(!output.exists());
}

#[test]
fn cbz_ignores_a_deeply_nested_comic_info_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("deep.cbz");
    let sidecar = format!("<ComicInfo>{}</ComicInfo>", nested("a", 140_000));
    archive(
        &input,
        &[("001.png", &png()), ("ComicInfo.xml", sidecar.as_bytes())],
    );
    let output = dir.path().join("deep.epub");
    let (code, errors) = convert(&input, &output);
    assert_eq!(code, Some(0), "{errors}");
    assert!(member(&output, "OEBPS/page-0001.xhtml").contains("image-0001.png"));
}

#[test]
fn htmlz_ignores_a_deeply_nested_metadata_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("deep.htmlz");
    let sidecar = format!("<package>{}</package>", nested("a", 140_000));
    archive(
        &input,
        &[
            ("index.html", b"<html><body><p>kept text</p></body></html>"),
            ("metadata.opf", sidecar.as_bytes()),
        ],
    );
    let output = dir.path().join("deep.epub");
    let (code, errors) = convert(&input, &output);
    assert_eq!(code, Some(0), "{errors}");
    assert!(member(&output, "OEBPS/part-1.xhtml").contains("kept text"));
}

#[test]
fn html_drops_deeply_nested_svg_artwork_without_a_stack_overflow() {
    use base64::prelude::{Engine, BASE64_STANDARD};
    let dir = tempfile::tempdir().unwrap();
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg">{}</svg>"#,
        nested("g", 200_000)
    );
    std::fs::write(dir.path().join("deep.svg"), &svg).unwrap();
    for (name, source) in [
        ("file.html", "deep.svg".to_owned()),
        (
            "embedded.html",
            format!("data:image/svg+xml;base64,{}", BASE64_STANDARD.encode(&svg)),
        ),
    ] {
        let input = dir.path().join(name);
        std::fs::write(
            &input,
            format!(r#"<html><body><p>kept text<img src="{source}" alt="art"></p></body></html>"#),
        )
        .unwrap();
        let output = input.with_extension("epub");
        let (code, errors) = convert(&input, &output);
        assert_eq!(code, Some(0), "{name}: {errors}");
        let page = member(&output, "OEBPS/part-1.xhtml");
        assert!(page.contains("kept text") && !page.contains("<img"), "{page}");
    }
}

#[test]
fn html_with_deeply_nested_markup_is_refused_before_parsing_slows_down() {
    let dir = tempfile::tempdir().unwrap();
    for (name, markup) in [
        ("blocks.html", "<div>".repeat(3_000)),
        ("fostered.html", format!("<table>{}", "<div>".repeat(3_000))),
        ("template.html", format!("<template>{}", "<div>".repeat(3_000))),
        ("headings.html", "<h1>t<div>".repeat(3_000)),
    ] {
        let input = dir.path().join(name);
        std::fs::write(&input, format!("<html><body>{markup}x")).unwrap();
        let output = input.with_extension("epub");
        let (code, errors) = convert(&input, &output);
        assert_eq!(code, Some(1), "{name}: {errors}");
        assert!(
            errors.contains("nests its markup too deeply"),
            "{name}: {errors}"
        );
        assert!(!output.exists());
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "parses four million HTML elements")]
fn htmlz_pages_share_one_element_budget() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("elements.htmlz");
    let filler = "<p>".repeat(2_600_000);
    let index = format!(r#"<html><body><a href="next.html">next</a>{filler}"#);
    let next = format!("<html><body>{filler}");
    archive(
        &input,
        &[
            ("index.html", index.as_bytes()),
            ("next.html", next.as_bytes()),
        ],
    );
    let output = dir.path().join("elements.epub");
    let (code, errors) = convert(&input, &output);
    assert_eq!(code, Some(1), "{errors}");
    assert!(errors.contains("too many elements"), "{errors}");
    assert!(!output.exists());
}

#[test]
fn text_with_thousands_of_page_breaks_keeps_its_content_in_a_bounded_number_of_sections() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("pages.txt");
    let mut text = "line\u{c}".repeat(6_000);
    text.push_str("Chapter 1\n\nlast line\n");
    std::fs::write(&input, text).unwrap();
    let output = dir.path().join("pages.epub");
    let (code, errors) = convert(&input, &output);
    assert_eq!(code, Some(0), "{errors}");
    let mut book = ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
    let names: Vec<String> = book
        .file_names()
        .filter(|name| name.contains("text-"))
        .map(str::to_owned)
        .collect();
    assert_eq!(names.len(), 4_096);
    let mut paragraphs = 0;
    let mut headings = 0;
    for name in names {
        let mut page = String::new();
        book.by_name(&name)
            .unwrap()
            .read_to_string(&mut page)
            .unwrap();
        paragraphs += page.matches("<p ").count();
        headings += page.matches("<h1>Chapter 1</h1>").count();
    }
    assert_eq!((paragraphs, headings), (6_001, 1));
}

#[test]
fn markdown_export_survives_svg_figures_that_come_from_entities() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("entity.epub");
    epub(
        &input,
        &format!("<!DOCTYPE html [<!ENTITY fig '{SVG}'>]>"),
        &format!("<p>one</p>{SVG}<p>two</p>&fig;<p>three</p>&fig;<p>four</p>"),
        None,
    );
    let output = dir.path().join("entity.md");
    let (code, errors) = convert(&input, &output);
    assert_eq!(code, Some(0), "{errors}");
    let markdown = std::fs::read_to_string(&output).unwrap();
    for word in ["one", "two", "three", "four"] {
        assert!(markdown.contains(word), "{markdown}");
    }
}

#[test]
fn markdown_export_keeps_svg_images_it_cannot_safely_parse() {
    let dir = tempfile::tempdir().unwrap();
    let deep = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg">{}</svg>"#,
        nested("g", 200_000)
    );
    let stylesheet = format!("<?xml-stylesheet >{}<b?>{SVG}", nested("a", 200_000));
    for (name, svg) in [("deep", deep), ("stylesheet", stylesheet)] {
        let input = dir.path().join(format!("{name}.epub"));
        epub(
            &input,
            "",
            r#"<p>kept text <img src="a.svg" alt="art"/></p>"#,
            Some(&svg),
        );
        let output = dir.path().join(format!("{name}.md"));
        let (code, errors) = convert(&input, &output);
        assert_eq!(code, Some(0), "{name}: {errors}");
        let markdown = std::fs::read_to_string(&output).unwrap();
        assert!(markdown.contains("kept text"), "{markdown}");
        let image = dir.path().join(format!("{name}_images/a.svg"));
        assert_eq!(std::fs::read(image).unwrap(), svg.as_bytes());
    }
}

#[test]
fn htmlz_export_does_not_parse_deeply_nested_navigation_or_package_xml() {
    const CONTAINER: &[u8] = br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
    const CHAPTER: &[u8] = br#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title></head><body><p>kept text</p></body></html>"#;
    let dir = tempfile::tempdir().unwrap();
    let package = |metadata: &str| {
        format!(
            r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">x</dc:identifier><dc:title>T</dc:title><dc:language>en</dc:language>{metadata}</metadata><manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/><item id="nav" href="nav.xhtml" properties="nav" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c"/></spine></package>"#
        )
    };
    let nav = |list: &str| {
        format!(
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc">{list}</nav></body></html>"#
        )
    };

    let input = dir.path().join("nav.epub");
    archive(
        &input,
        &[
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", CONTAINER),
            ("content.opf", package("").as_bytes()),
            ("c.xhtml", CHAPTER),
            ("nav.xhtml", nav(&nested("ol", 200_000)).as_bytes()),
        ],
    );
    let output = dir.path().join("nav.htmlz");
    let (code, errors) = convert(&input, &output);
    assert_eq!(code, Some(0), "{errors}");
    assert!(member(&output, "index.html").contains(r#"<a href="book/c.xhtml">Part 1</a>"#));
    assert!(member(&output, "book/c.xhtml").contains("kept text"));

    let input = dir.path().join("package.epub");
    archive(
        &input,
        &[
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", CONTAINER),
            ("content.opf", package(&nested("meta", 2_000)).as_bytes()),
            ("c.xhtml", CHAPTER),
            (
                "nav.xhtml",
                nav(r#"<ol><li><a href="c.xhtml">One</a></li></ol>"#).as_bytes(),
            ),
        ],
    );
    let output = dir.path().join("package.htmlz");
    let (code, errors) = convert(&input, &output);
    assert_eq!(code, Some(1), "{errors}");
    assert!(errors.contains("nests too deeply for HTMLZ"), "{errors}");
    assert!(!output.exists());
}
