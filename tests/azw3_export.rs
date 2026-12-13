use bookconv::{convert_file, md2epub::Options, mobi};
use std::io::Write;
use std::path::Path;
use zip::{write::SimpleFileOptions, ZipWriter};

const PNG: &[u8] = include_bytes!("fixtures/html-survey/illustrations/river.png");
const FONT: &[u8] = include_bytes!("fixtures/bookconv-fixture.ttf");

fn fixture(path: &Path, obfuscate_font: bool) {
    let mut zip = ZipWriter::new(std::fs::File::create(path).unwrap());
    let opts = SimpleFileOptions::default();
    zip.start_file("mimetype", opts).unwrap();
    zip.write_all(b"application/epub+zip").unwrap();
    let container = br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
    let package = br#"<package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/" version="3.0" unique-identifier="id"><metadata><dc:title>River survey</dc:title><dc:creator>Mae Reed</dc:creator><dc:creator>Ivo Gale</dc:creator><dc:language>fr-CA</dc:language><dc:identifier id="id">urn:bookconv:fixture</dc:identifier><meta property="dcterms:modified">2026-01-01T00:00:00Z</meta></metadata><manifest>
        <item id="p1" href="chapters/one.xhtml" media-type="application/xhtml+xml"/>
        <item id="p2" href="chapters/caf%C3%A9.xhtml" media-type="application/xhtml+xml"/>
        <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
        <item id="css" href="styles/base.css" media-type="text/css"/>
        <item id="extra" href="styles/extra.css" media-type="text/css"/>
        <item id="art" href="art/river.png" media-type="image/png" properties="cover-image"/>
        <item id="svg" href="art/map.svg" media-type="image/svg+xml"/>
        <item id="font" href="art/fixture.ttf" media-type="font/ttf"/>
        </manifest><spine><itemref idref="p1"/><itemref idref="p2"/></spine></package>"#;
    let first = r##"<html xmlns="http://www.w3.org/1999/xhtml" lang="fr-CA"><head><title>First</title><link rel="stylesheet" href="../styles/base.css"/></head><body><h1 id="quay" role="doc-pagebreak" aria-label="iv">From the quay</h1><p class="art">A <a href="caf%C3%A9.xhtml#%C3%A9tage">follow the trail</a>.</p><img src="../art/map.svg" alt="Map"/></body></html>"##;
    let second = r##"<html xmlns="http://www.w3.org/1999/xhtml" lang="fr-CA"><head><title>Second</title></head><body><h2 id="étage">Café notes</h2><p id="trail">The next page.</p><p><a href="one.xhtml#quay">Return</a></p></body></html>"##;
    let nav = r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><ol><li><a href="chapters/one.xhtml#quay">Quay</a><ol><li><a href="chapters/caf%C3%A9.xhtml#%C3%A9tage">Café notes</a></li></ol></li></ol></nav><nav epub:type="page-list"><ol><li><a href="chapters/one.xhtml#quay">iv</a></li><li><a href="chapters/caf%C3%A9.xhtml#%C3%A9tage">1</a></li><li><a href="chapters/caf%C3%A9.xhtml#trail">Appendix Ω (A|B), &amp; &quot;notes&quot;</a></li></ol></nav></body></html>"##;
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="50" height="50"><rect width="50" height="50" fill="#47a"/><path d="M4 8 L10 20 L36 30" stroke="white"/></svg>"##;
    let mut package = String::from_utf8(package.to_vec()).unwrap();
    let mut font = FONT.to_vec();
    if obfuscate_font {
        package = package.replace(
            "<dc:identifier id=\"id\">urn:bookconv:fixture</dc:identifier>",
            "<dc:identifier>other</dc:identifier><dc:identifier id=\"id\"> urn:bookconv:\nfixture </dc:identifier>",
        );
        let key = b"\x55\x69\x34\x0c\xa1\xed\x28\x2f\xa2\x84\x99\x79\x9f\xd8\xe9\x17\x31\x0f\x30\x2e";
        for (byte, mask) in font.iter_mut().take(1040).zip(key.iter().cycle()) {
            *byte ^= mask;
        }
        zip.start_file("META-INF/encryption.xml", opts).unwrap();
        zip.write_all(br#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><EncryptedData xmlns="http://www.w3.org/2001/04/xmlenc#"><EncryptionMethod Algorithm="http://www.idpf.org/2008/embedding"/><CipherData><CipherReference URI="art/%66ixture.ttf"/></CipherData></EncryptedData></encryption>"#).unwrap();
    }
    for (name, bytes) in [
        ("META-INF/container.xml", container.as_slice()),
        ("book.opf", package.as_bytes()),
        ("chapters/one.xhtml", first.as_bytes()),
        ("chapters/café.xhtml", second.as_bytes()),
        ("nav.xhtml", nav.as_bytes()),
        ("art/river.png", PNG),
        ("art/map.svg", svg.as_slice()),
        ("art/fixture.ttf", font.as_slice()),
        ("styles/base.css", br#"@import "extra.css"; @font-face { font-family: Fixture; src: url("../art/fixture.ttf"); } .art { background-image: url("../art/river.png"); font-family: Fixture }"#.as_slice()),
        ("styles/extra.css", b".art { color: navy }".as_slice()),
    ] {
        zip.start_file(name, opts).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn azw3_keeps_chapters_links_styles_fonts_and_artwork() {
    let tmp = tempfile::tempdir().unwrap();
    let epub = tmp.path().join("from.epub");
    let azw3 = tmp.path().join("out.AZW3");
    fixture(&epub, false);
    convert_file(&epub, &azw3, &Options::default()).unwrap();
    let info = mobi::info(&azw3).unwrap();
    assert!(!info.drm);
    assert_eq!(info.kind, "AZW3 (KF8)");
    let book = mobi::read(&azw3).unwrap();
    assert_eq!(book.parts.len(), 2);
    assert_eq!(book.authors, ["Mae Reed", "Ivo Gale"]);
    assert_eq!(book.language, "fr-CA");
    assert!(book.parts[0]
        .xhtml
        .contains("href=\"part0002.xhtml#étage\""));
    assert!(book.parts[1].xhtml.contains("href=\"part0001.xhtml#quay\""));
    assert!(book.parts[0].xhtml.contains("src=\"flow0003.svg\""));
    let bytes = std::fs::read(&azw3).unwrap();
    let records = u16::from_be_bytes(bytes[76..78].try_into().unwrap()) as usize;
    let page_record = (0..records)
        .map(|record| {
            let at = 78 + 8 * record;
            u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
        })
        .find(|&at| bytes[at..].starts_with(b"PAGE"))
        .expect("AZW3 should contain a native page map");
    let revision_length = u32::from_be_bytes(
        bytes[page_record + 16..page_record + 20]
            .try_into()
            .unwrap(),
    ) as usize;
    let map = page_record + 20 + revision_length;
    assert_eq!(&bytes[map + 4..map + 8], &[0, 3, 0, 16]);
    assert_eq!(book.parts[0].xhtml.matches("doc-pagebreak").count(), 1);
    let chapter = roxmltree::Document::parse(&book.parts[1].xhtml).unwrap();
    for (page, text) in [
        ("1", "Café notes"),
        ("Appendix Ω (A|B), & \"notes\"", "The next page."),
    ] {
        let marker = chapter
            .descendants()
            .find(|node| node.attribute("aria-label") == Some(page))
            .expect("the PAGE offset should have a semantic marker");
        assert_eq!(marker.attribute("role"), Some("doc-pagebreak"));
        assert_eq!(
            marker.next_sibling().and_then(|node| node.text()),
            Some(text)
        );
    }

    let toc: Vec<_> = book
        .toc
        .iter()
        .map(|entry| (entry.label.as_str(), entry.href.as_str(), entry.depth))
        .collect();
    assert_eq!(
        toc,
        [
            ("Quay", "part0001.xhtml#quay", 0),
            ("Café notes", "part0002.xhtml#étage", 1)
        ]
    );
    let image = book.resources.iter().find(|item| item.cover).unwrap();
    assert_eq!(image.data, PNG);
    let font = book
        .resources
        .iter()
        .find(|item| item.media_type == "font/ttf")
        .unwrap();
    assert_eq!(font.data, FONT);
    let rules = &book.styles[0].content;
    assert!(rules.contains("@import url(\"flow0002.css\")"));
    assert!(rules.contains(&format!("url(\"{}\")", font.name)));
    assert!(rules.contains(&format!("url(\"{}\")", image.name)));
    assert_eq!(book.styles[2].media_type, "image/svg+xml");
    assert!(book.styles[2].content.contains("<path"));
}

#[test]
fn azw3_restores_idpf_fonts_using_the_declared_unique_identifier() {
    let tmp = tempfile::tempdir().unwrap();
    let epub = tmp.path().join("obfuscated.epub");
    let azw3 = tmp.path().join("out.azw3");
    fixture(&epub, true);
    convert_file(&epub, &azw3, &Options::default()).unwrap();
    let book = mobi::read(&azw3).unwrap();
    let font = book.resources.iter().find(|font| font.media_type == "font/ttf").unwrap();
    assert_eq!(font.data, FONT);
    assert!(book.styles[0].content.contains(&format!("url(\"{}\")", font.name)));
}
