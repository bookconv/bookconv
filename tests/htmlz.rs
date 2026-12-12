use bookconv::{convert_file, md2epub::Options};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

const CONTAINER: &str = r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#;
const FIRST: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>First</title><link rel="stylesheet" href="../style.css"/></head><body><p>First chapter <img src="../images/cover.png" alt="Color circle"/></p><p><a href="Caf%C3%A9%20Second.xhtml#%C3%A9">Continue</a></p></body></html>"#;
const SECOND: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Second</title></head><body><p id="é">Second chapter.</p></body></html>"#;
const NAV: &str = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>TOC</title></head><body><nav epub:type="toc"><ol><li><a href="../text/first.xhtml">Part &amp; one</a><ol><li><a href="../text/Caf%C3%A9%20Second.xhtml#%C3%A9">Section two</a></li></ol></li></ol></nav></body></html>"#;
const NCX: &str = r#"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/"><navMap><navPoint><navLabel><text>NCX Chapter</text></navLabel><content src="../text/first.xhtml"/><navPoint><navLabel><text>NCX Section</text></navLabel><content src="../text/Caf%C3%A9%20Second.xhtml#é"/></navPoint></navPoint></navMap></ncx>"#;
const PNG: &[u8] = include_bytes!("fixtures/html-survey/illustrations/river.png");
const CSS: &str = r#"@font-face { font-family: Sample; src: url("fonts/source.woff"); } p { font-family: Sample; color: navy; }"#;
const FONT: &[u8] = b"woff-test-data";

fn fixture(file: &Path, toc: (&str, &str, &str), include_image: bool) {
    let (toc_item, toc_path, contents) = toc;
    let package = format!(
        r#"<package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/" unique-identifier="book-id" version="3.0">
        <metadata><dc:title>Test &amp; Read</dc:title><dc:creator>One Author</dc:creator><dc:language>en</dc:language><dc:identifier id="book-id">test-id</dc:identifier><dc:subject>Fixture</dc:subject></metadata>
        <manifest>
            <item id="second" href="text/Caf%C3%A9%20Second.xhtml" media-type="application/xhtml+xml"/>
            <item id="first" href="text/first.xhtml" media-type="application/xhtml+xml"/>
            {toc_item}
            <item id="style" href="style.css" media-type="text/css"/>
            <item id="file" href="images/cover.png" media-type="image/png" properties="cover-image"/>
            <item id="font" href="fonts/source.woff" media-type="font/woff"/>
            <item id="remote" href="https://example.invalid/a.png" media-type="image/png"/>
        </manifest><spine toc="navigation"><itemref idref="first"/><itemref idref="second"/></spine>
        </package>"#
    );
    let mut zip = ZipWriter::new(File::create(file).unwrap());
    for (name, bytes) in [
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("OPS/book.opf", package.as_bytes()),
        (toc_path, contents.as_bytes()),
        ("OPS/text/first.xhtml", FIRST.as_bytes()),
        ("OPS/text/Café Second.xhtml", SECOND.as_bytes()),
        ("OPS/style.css", CSS.as_bytes()),
        ("OPS/fonts/source.woff", FONT),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    if include_image {
        zip.start_file("OPS/images/cover.png", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(PNG).unwrap();
    }
    zip.finish().unwrap();
}

const EPUB3_NAV: (&str, &str, &str) = (
    r#"<item id="navigation" href="nav/nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#,
    "OPS/nav/nav.xhtml",
    NAV,
);

fn member(zip: &mut ZipArchive<File>, name: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
    bytes
}

#[test]
fn preserves_spine_navigation_chapter_bytes_and_local_resources() {
    let directory = tempfile::tempdir().unwrap();
    let epub = directory.path().join("input.epub");
    let htmlz = directory.path().join("output.HTMLZ");
    fixture(&epub, EPUB3_NAV, true);
    convert_file(&epub, &htmlz, &Options::default()).unwrap();
    let mut archive = ZipArchive::new(File::open(&htmlz).unwrap()).unwrap();
    let index = String::from_utf8(member(&mut archive, "index.html")).unwrap();
    let start = index.find("book/OPS/text/first.xhtml").unwrap();
    let second = index
        .find("book/OPS/text/Caf%C3%A9%20Second.xhtml")
        .unwrap();
    assert!(start < second);
    assert!(index.contains("Part &amp; one</a><ol>"));
    assert!(index.contains("book/OPS/text/Caf%C3%A9%20Second.xhtml#%C3%A9"));
    assert_eq!(
        member(&mut archive, "book/OPS/text/first.xhtml"),
        FIRST.as_bytes()
    );
    assert_eq!(
        member(&mut archive, "book/OPS/text/Café Second.xhtml"),
        SECOND.as_bytes()
    );
    assert_eq!(member(&mut archive, "book/OPS/images/cover.png"), PNG);
    assert_eq!(member(&mut archive, "book/OPS/style.css"), CSS.as_bytes());
    assert_eq!(member(&mut archive, "book/OPS/fonts/source.woff"), FONT);
    assert!(archive.file_names().all(|name| !name.contains("https:")));
    let metadata = String::from_utf8(member(&mut archive, "metadata.opf")).unwrap();
    assert!(metadata.contains("<dc:title>Test &amp; Read</dc:title>"));
    assert!(metadata.contains("<dc:identifier id=\"source-id\">test-id</dc:identifier>"));
    assert!(metadata.contains("book/OPS/images/cover.png"));
    assert!(metadata.contains("<dc:subject>Fixture</dc:subject>"));

    let rebuilt = directory.path().join("rebuilt.epub");
    convert_file(&htmlz, &rebuilt, &Options::default()).unwrap();
    let mut archive = ZipArchive::new(File::open(rebuilt).unwrap()).unwrap();
    let nav = String::from_utf8(member(&mut archive, "OEBPS/nav.xhtml")).unwrap();
    assert!(nav.contains("Part &amp; one"));
    assert!(nav.contains("Section two"));
    assert!(nav.contains("#%C3%A9"));
}

#[test]
fn preserves_legacy_ncx_and_keeps_existing_output_on_failure() {
    let directory = tempfile::tempdir().unwrap();
    let epub = directory.path().join("input.epub");
    let htmlz = directory.path().join("output.htmlz");
    let ncx = (
        r#"<item id="navigation" href="nav/toc.ncx" media-type="application/x-dtbncx+xml"/>"#,
        "OPS/nav/toc.ncx",
        NCX,
    );
    fixture(&epub, ncx, true);
    convert_file(&epub, &htmlz, &Options::default()).unwrap();
    let mut archive = ZipArchive::new(File::open(&htmlz).unwrap()).unwrap();
    let index = String::from_utf8(member(&mut archive, "index.html")).unwrap();
    assert!(index.contains("NCX Chapter</a><ol>"));
    assert!(index.contains("#%C3%A9\">NCX Section"));
    drop(archive);

    let saved = fs::read(&htmlz).unwrap();
    fixture(&epub, ncx, false);
    assert!(convert_file(&epub, &htmlz, &Options::default()).is_err());
    assert_eq!(fs::read(htmlz).unwrap(), saved);
}
