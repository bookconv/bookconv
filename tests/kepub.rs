use bookconv::{convert_file, md2epub::Options, Format};
use roxmltree::Document;
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

const CONTAINER: &str = r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>"#;
const PACKAGE: &str = r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata/><manifest>
  <item id="chapter" href="chapter.xhtml" media-type="application/xhtml+xml"/>
  <item id="fixed" href="fixed.xhtml" media-type="application/xhtml+xml"/>
  <item id="style" href="book.css" media-type="text/css"/>
</manifest><spine><itemref idref="chapter"/><itemref idref="fixed" properties="rendition:layout-pre-paginated"/></spine></package>"#;
const OVERLAY: &str = r#"<smil xmlns="http://www.w3.org/ns/SMIL" version="3.0"><body><par>
  <text src="chapter.xhtml#kobo.1.1"/>
  <audio src="narration.mp3" clipBegin="0s" clipEnd="1s"/>
</par></body></smil>"#;
const AUDIO: &[u8] = b"opaque narration data";
const CHAPTER: &str = r##"<h:html xmlns:h="http://www.w3.org/1999/xhtml"><h:head><h:title>Journal</h:title></h:head><h:body>
  <h:p id="kobo.1.1">One. Two. 日本語。次。</h:p>
  <h:p>A &amp; B <h:em>stay</h:em><![CDATA[ <here>]]><!--annotation--><h:a href="#kobo.1.1">up</h:a></h:p>
  <svg xmlns="http://www.w3.org/2000/svg"><text>Vector</text></svg>
  <h:pre>line  one</h:pre>
</h:body></h:html>"##;

fn entry(book: &mut ZipArchive<File>, name: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    book.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
    bytes
}

#[test]
fn kepub_spans_preserve_text_links_and_fixed_layout() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("manuscript.epub");
    let output = dir.path().join("manuscript.KEPUB.EPUB");
    assert_eq!(Format::from_path(&output), Some(Format::Kepub));

    let package = PACKAGE
        .replace(
            "<metadata/>",
            r##"<metadata>
                <meta property="media:duration">0:00:01.000</meta>
                <meta refines="#overlay" property="media:duration">0:00:01.000</meta>
            </metadata>"##,
        )
        .replace(
            r#"<item id="chapter" href="chapter.xhtml" media-type="application/xhtml+xml"/>"#,
            r#"<item id="chapter" href="chapter.xhtml" media-type="application/xhtml+xml" media-overlay="overlay"/>
                <item id="overlay" href="narration.smil" media-type="application/smil+xml"/>
                <item id="audio" href="narration.mp3" media-type="audio/mpeg"/>"#,
        );
    // Exercise UTF-16 encoding and a non-default XHTML namespace prefix.
    let mut chapter = vec![0xff, 0xfe];
    chapter.extend(CHAPTER.encode_utf16().flat_map(u16::to_le_bytes));
    let mut zip = ZipWriter::new(File::create(&source).unwrap());
    for (name, bytes) in [
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("book.opf", package.as_bytes()),
        ("chapter.xhtml", &chapter),
        ("fixed.xhtml", CHAPTER.as_bytes()),
        ("book.css", b"p { color: #112233; }"),
        ("narration.smil", OVERLAY.as_bytes()),
        ("narration.mp3", AUDIO),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();

    convert_file(&source, &output, &Options::default()).unwrap();
    let mut book = ZipArchive::new(File::open(&output).unwrap()).unwrap();
    {
        let first = book.by_index(0).unwrap();
        assert_eq!(first.name(), "mimetype");
        assert_eq!(first.compression(), CompressionMethod::Stored);
    }
    assert_eq!(entry(&mut book, "book.opf"), package.as_bytes());
    assert_eq!(entry(&mut book, "fixed.xhtml"), CHAPTER.as_bytes());
    assert_eq!(entry(&mut book, "book.css"), b"p { color: #112233; }");

    assert_eq!(entry(&mut book, "narration.smil"), OVERLAY.as_bytes());
    assert_eq!(entry(&mut book, "narration.mp3"), AUDIO);

    let chapter = entry(&mut book, "chapter.xhtml");
    assert_eq!(chapter[..2], [0xff, 0xfe]);
    let text = String::from_utf16(
        &chapter[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&chunk| u16::from_le_bytes(chunk))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let doc = Document::parse(&text).unwrap();
    let original = Document::parse(CHAPTER).unwrap();
    let all_text = |tree: &Document| {
        let body = tree.descendants().find(|n| n.has_tag_name("body")).unwrap();
        body.descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .collect::<String>()
    };
    assert_eq!(all_text(&doc), all_text(&original));
    let synchronized = doc
        .descendants()
        .find(|n| n.attribute("id") == Some("kobo.1.1"))
        .unwrap();
    assert_eq!(
        synchronized
            .descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .collect::<String>(),
        "One. Two. 日本語。次。"
    );
    let inner = doc
        .descendants()
        .find(|n| n.attribute("id") == Some("book-inner"))
        .unwrap();
    assert_eq!(
        inner.parent().unwrap().attribute("id"),
        Some("book-columns")
    );
    let spans: Vec<_> = inner
        .descendants()
        .filter(|n| n.attribute("class") == Some("koboSpan"))
        .collect();
    assert!(spans.len() >= 7);
    assert!(spans
        .iter()
        .all(|n| n.has_tag_name(("http://www.w3.org/1999/xhtml", "span"))));
    let ids: Vec<_> = doc
        .descendants()
        .filter_map(|n| n.attribute("id"))
        .collect();
    assert_eq!(ids.len(), ids.iter().collect::<HashSet<_>>().len());
    assert!(text.contains(r##"href="#kobo.1.1""##));
    assert!(text.contains("<text>Vector</text>"));
    assert!(text.contains("<h:pre>line  one</h:pre>"));

    let reread = dir.path().join("again.epub");
    let reexport = dir.path().join("again.kepub");
    std::fs::copy(&output, &reread).unwrap();
    convert_file(&reread, &reexport, &Options::default()).unwrap();
    let mut book = ZipArchive::new(File::open(reexport).unwrap()).unwrap();
    assert_eq!(entry(&mut book, "chapter.xhtml"), chapter);
}

#[test]
fn kepub_resolves_aliases_for_fixed_layout_and_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("manuscript.epub");
    let output = dir.path().join("manuscript.kepub.epub");
    let package = PACKAGE
        .replace(
            r#"version="3.0""#,
            r#"version="3.0" prefix="page: http://www.idpf.org/vocab/rendition/#""#,
        )
        .replace(
            "<metadata/>",
            r#"<metadata><meta property="page:layout">pre-paginated</meta></metadata>"#,
        )
        .replace(
            r#"<itemref idref="chapter"/>"#,
            r#"<itemref idref="chapter" properties="page:layout-reflowable"/>"#,
        )
        .replace(
            "rendition:layout-pre-paginated",
            "page:layout-pre-paginated",
        );
    let mut zip = ZipWriter::new(File::create(&source).unwrap());
    for (name, bytes) in [
        ("META-INF/container.xml", CONTAINER.as_bytes()),
        ("book.opf", package.as_bytes()),
        ("chapter.xhtml", CHAPTER.as_bytes()),
        ("fixed.xhtml", CHAPTER.as_bytes()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();

    convert_file(&source, &output, &Options::default()).unwrap();
    let mut book = ZipArchive::new(File::open(&output).unwrap()).unwrap();
    assert_eq!(entry(&mut book, "book.opf"), package.as_bytes());
    assert_eq!(entry(&mut book, "fixed.xhtml"), CHAPTER.as_bytes());
    let chapter = String::from_utf8(entry(&mut book, "chapter.xhtml")).unwrap();
    assert!(chapter.contains("koboSpan"));
}
