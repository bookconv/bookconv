use pagemink::{convert_file, md2epub::Options, mobi};
use roxmltree::{Document, ParsingOptions};
use std::io::{Read, Write};
use std::path::Path;
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

const PNG: &[u8] = include_bytes!("fixtures/html-survey/illustrations/river.png");

fn parse_chapter(chapter: &str) -> Document<'_> {
    Document::parse_with_options(
        chapter,
        ParsingOptions {
            allow_dtd: true,
            ..ParsingOptions::default()
        },
    )
    .unwrap()
}

#[test]
fn azw3_round_trip_keeps_media_sources_and_caption_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("media.epub");
    let kindle = dir.path().join("media.azw3");
    let output = dir.path().join("rebuilt.epub");
    let mut zip = ZipWriter::new(std::fs::File::create(&input).unwrap());
    let container = br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
      <rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#;
    let package = br#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0">
      <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Media</dc:title></metadata>
      <manifest><item id="chapter" href="text/page.xhtml" media-type="application/xhtml+xml"/>
      <item id="mp3" href="media/music.mp3" media-type="audio/mpeg"/>
      <item id="mp4" href="media/film.mp4" media-type="video/mp4"/>
      <item id="webm" href="media/film.webm" media-type="video/webm"/>
      <item id="vtt" href="media/English%20CC.vtt" media-type="text/vtt"/>
      <item id="ttml" href="media/French.xml" media-type="application/ttml+xml"/>
      </manifest><spine><itemref idref="chapter"/></spine></package>"#;
    let chapter = br#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Media</title></head><body>
      <audio controls="controls" src="../media/music.mp3"/>
      <video controls="controls"><source src="../media/film.mp4" type="video/mp4"/>
      <source src="../media/film.webm" type="video/webm"/>
      <track kind="captions" srclang="en" src="../media/English%20CC.vtt"/>
      <track kind="captions" srclang="fr" src="../media/French.xml"/></video></body></html>"#;
    let mp3 = b"ID3\x04\0\0\0\0\0\0";
    let mp4 = b"\0\0\0\x18ftypisom";
    let webm = b"\x1a\x45\xdf\xa3\x01\0\0\0\0\0\0\x07\x42\x82\x84webm";
    let captions = b"\xef\xbb\xbfWEBVTT\r\n\r\n00:00:01.000 --> 00:00:03.000\r\nLiteral kindle:embed:0001 and kindle:flow:0001?mime=image/svg+xml\r\n";
    let ttml = br#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="0s">Bonjour</p></div></body></tt>"#;
    for (name, bytes) in [
        ("META-INF/container.xml", container.as_slice()),
        ("OPS/book.opf", package.as_slice()),
        ("OPS/text/page.xhtml", chapter.as_slice()),
        ("OPS/media/music.mp3", mp3.as_slice()),
        ("OPS/media/film.mp4", mp4.as_slice()),
        ("OPS/media/film.webm", webm.as_slice()),
        ("OPS/media/English CC.vtt", captions.as_slice()),
        ("OPS/media/French.xml", ttml.as_slice()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();

    let options = Options::default();
    convert_file(&input, &kindle, &options).unwrap();
    convert_file(&kindle, &output, &options).unwrap();
    let mut epub = ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let mut markup = String::new();
    epub.by_name("OEBPS/part0001.xhtml").unwrap().read_to_string(&mut markup).unwrap();
    let xml = parse_chapter(&markup);
    let sources: Vec<_> = xml.descendants()
        .filter(|node| matches!(node.tag_name().name(), "audio" | "source" | "track"))
        .filter_map(|node| node.attribute("src"))
        .collect();
    assert_eq!(sources.len(), 5);
    for (source, expected) in sources.into_iter().zip([mp3.as_slice(), mp4, webm, captions, ttml]) {
        let mut actual = Vec::new();
        epub.by_name(&format!("OEBPS/{source}")).unwrap().read_to_end(&mut actual).unwrap();
        assert_eq!(actual, expected, "{source}");
    }
}

fn fixture(path: &Path, missing_chapter: bool, page_list: bool) {
    let file = std::fs::File::create(path).unwrap();
    let mut zip = ZipWriter::new(file);
    let container = br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
      <rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#;
    let package = r#"<package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/" version="3.0">
      <metadata><dc:title>River &amp; café</dc:title><dc:creator>Mae Reed</dc:creator><dc:creator>Ivo Gale</dc:creator>
      <dc:language>fr-CA</dc:language></metadata><manifest>
      <item id="first" href="text/first.xhtml" media-type="application/xhtml+xml"/>
      <item id="second" href="text/caf%C3%A9.xhtml" media-type="application/xhtml+xml"/>
      <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
      <item id="cover" href="river.png" media-type="image/png" properties="cover-image"/>
      <item id="css" href="styles.css" media-type="text/css"/>
      </manifest><spine><itemref idref="first"/><itemref idref="second"/></spine></package>"#;
    let first = format!(
        r##"<html xmlns="http://www.w3.org/1999/xhtml"><head><link rel="stylesheet" href="../styles.css"/></head>
        <body><h1 id="quay">The quay</h1><img src="../river.png" alt="River map"/>
        <p><span class="emphasis">Quoted</span> <a href="caf%C3%A9.xhtml#%C3%A9tage">Continue</a>
        <a href="missing.xhtml#lost">Unlinked</a></p>
        <p>{}</p></body></html>"##,
        "Étage • café ".repeat(460)
    );
    let page_nav = if page_list {
        r##"<nav epub:type="page-list"><ol>
        <li><a href="text/first.xhtml#quay">iv</a></li>
        <li><a href="text/caf%C3%A9.xhtml#%C3%A9tage">12</a></li>
        <li><a href="text/caf%C3%A9.xhtml#missing">13</a></li>
        <li><a href="text/caf%C3%A9.xhtml#return">Appendix (A|B), Ω</a></li></ol></nav>"##
    } else {
        ""
    };
    let nav = format!(
        r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
      <body><nav epub:type="toc"><ol><li><a href="text/first.xhtml#quay">The quay</a>
      <ol><li><a href="text/caf%C3%A9.xhtml#%C3%A9tage">Café notes</a></li></ol></li>
      <li><a href="text/caf%C3%A9.xhtml#return">Return</a></li></ol></nav>{page_nav}</body></html>"##
    );
    let second = r##"<html xmlns="http://www.w3.org/1999/xhtml"><body><h2 id="étage">Café notes</h2><span role="doc-pagebreak" aria-label="23"/>
      <p id="return"><a href="first.xhtml#quay">Return</a></p></body></html>"##;
    for (name, content) in [
        ("META-INF/container.xml", container.as_slice()),
        ("OPS/book.opf", package.as_bytes()),
        ("OPS/text/first.xhtml", first.as_bytes()),
        ("OPS/nav.xhtml", nav.as_bytes()),
        ("OPS/river.png", PNG),
        (
            "OPS/styles.css",
            b".emphasis {font-style: italic}".as_slice(),
        ),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content).unwrap();
    }
    if !missing_chapter {
        zip.start_file("OPS/text/café.xhtml", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(second.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn mobi_round_trip_keeps_bytes_links_and_nested_navigation() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("input.epub");
    let output = dir.path().join("output.MOBI");
    fixture(&epub, false, true);
    let opts = Options::default();
    convert_file(&epub, &output, &opts).unwrap();
    let other = dir.path().join("other.mobi");
    convert_file(&epub, &other, &opts).unwrap();
    let bytes = std::fs::read(&output).unwrap();
    assert_eq!(&bytes[60..68], b"BOOKMOBI");
    assert_eq!(bytes, std::fs::read(other).unwrap());

    let directory = u16::from_be_bytes(bytes[76..78].try_into().unwrap()) as usize;
    assert!((0..directory).any(|i| {
        let position = 78 + i * 8;
        let offset = u32::from_be_bytes(bytes[position..position + 4].try_into().unwrap());
        bytes[offset as usize..].starts_with(b"PAGE")
    }));

    let info = mobi::info(&output).unwrap();
    assert!(!info.drm);
    assert_eq!(info.compression, "PalmDOC");
    assert!(info.text_records > 1);
    let book = mobi::read(&output).unwrap();
    assert_eq!(book.title, "River & café");
    assert_eq!(book.authors, ["Mae Reed", "Ivo Gale"]);
    assert_eq!(book.language, "fr-CA");
    assert_eq!(book.resources.len(), 1);
    assert_eq!(book.resources[0].data, PNG);
    assert!(book.resources[0].cover);

    let toc: Vec<_> = book
        .toc
        .iter()
        .map(|e| (e.label.as_str(), e.depth))
        .collect();
    assert_eq!(toc, [("The quay", 0), ("Café notes", 1), ("Return", 0)]);
    let first = &book.parts[0].xhtml;
    let second = &book.parts[1].xhtml;
    let labels = |chapter: &str| -> Vec<String> {
        let doc = parse_chapter(chapter);
        doc.descendants()
            .filter(|node| node.attribute("role") == Some("doc-pagebreak"))
            .filter_map(|node| node.attribute("aria-label").map(str::to_owned))
            .collect()
    };
    assert_eq!(labels(first), ["iv"]);
    assert_eq!(labels(second), ["12", "Appendix (A|B), Ω"]);
    assert_eq!(first.matches("Étage • café").count(), 460);
    assert!(first.contains("<i>Quoted</i>"));
    assert!(first.contains("alt=\"River map\""));
    assert!(first.contains("<a>Unlinked</a>"));
    assert!(first.contains(&format!("href=\"{}\">Continue", book.toc[1].href)));
    let (second_part, second_id) = book.toc[1].href.split_once('#').unwrap();
    assert_eq!(book.parts[1].name, second_part);
    assert!(second.contains(&format!("id=\"{second_id}\"")));
    assert!(second.contains(&format!("href=\"{}\">Return", book.toc[0].href)));
}

#[test]
fn legacy_mobi_uses_a_chapter_page_marker_when_the_epub_has_no_page_list() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("input.epub");
    let output = dir.path().join("output.mobi");
    fixture(&epub, false, false);
    convert_file(&epub, &output, &Options::default()).unwrap();

    let book = mobi::read(&output).unwrap();
    let chapter = parse_chapter(&book.parts[1].xhtml);
    let marker = chapter
        .descendants()
        .find(|node| node.attribute("role") == Some("doc-pagebreak"))
        .expect("the chapter marker should survive in the binary page map");
    assert_eq!(marker.attribute("aria-label"), Some("23"));
    assert!(book.parts[0].xhtml.contains("The quay"));
}

#[test]
fn missing_spine_file_keeps_existing_output_and_azw_stays_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("input.epub");
    let output = dir.path().join("output.mobi");
    fixture(&epub, true, false);
    std::fs::write(&output, b"previous book").unwrap();
    assert!(convert_file(&epub, &output, &Options::default()).is_err());
    assert_eq!(std::fs::read(&output).unwrap(), b"previous book");
    let azw = dir.path().join("output.azw");
    assert!(convert_file(&epub, &azw, &Options::default()).is_err());
    assert!(!azw.exists());
}

#[test]
fn kindle_exports_keep_raster_spine_pages_and_their_navigation() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("input.epub");
    let mut zip = ZipWriter::new(std::fs::File::create(&epub).unwrap());
    let container = br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#;
    let package = br#"<package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/"><metadata><dc:title>Image sequence</dc:title><dc:language>en</dc:language></metadata><manifest>
      <item id="image" href="art/caf%C3%A9%20map.png" media-type="image/png" properties="cover-image"/>
      <item id="text" href="text.xhtml" media-type="application/xhtml+xml"/>
      <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
      </manifest><spine page-progression-direction="rtl"><itemref idref="image"/><itemref idref="text"/><itemref idref="image"/></spine></package>"#;
    let text = br#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Caption</title></head><body><p><a href="art/caf%C3%A9%20map.png">See the original image</a></p></body></html>"#;
    let nav = br#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body>
      <nav epub:type="toc"><ol><li><a href="art/caf%C3%A9%20map.png">Map</a></li><li><a href="text.xhtml">Caption</a></li></ol></nav>
      <nav epub:type="page-list"><ol><li><a href="art/caf%C3%A9%20map.png">1</a></li></ol></nav></body></html>"#;
    for (name, bytes) in [
        ("META-INF/container.xml", container.as_slice()),
        ("OPS/book.opf", package.as_slice()),
        ("OPS/text.xhtml", text.as_slice()),
        ("OPS/nav.xhtml", nav.as_slice()),
        ("OPS/art/café map.png", PNG),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();

    for extension in ["mobi", "azw3"] {
        let output = dir.path().join("kindle").with_extension(extension);
        convert_file(&epub, &output, &Options::default()).unwrap();
        let book = mobi::read(&output).unwrap();
        assert_eq!(book.parts.len(), 3, "{extension}");
        assert_eq!(book.resources.len(), 1, "{extension}");
        assert_eq!(book.resources[0].data, PNG, "{extension}");
        assert!(book.resources[0].cover, "{extension}");
        for i in [0, 2] {
            let doc = parse_chapter(&book.parts[i].xhtml);
            let image = doc.descendants().find(|node| node.has_tag_name("img")).unwrap();
            assert_eq!(image.attribute("src"), Some(book.resources[0].name.as_str()));
        }
        for (i, label) in ["Map", "Caption"].iter().enumerate() {
            assert_eq!(&book.toc[i].label, label);
            let href = &book.toc[i].href;
            assert_eq!(href.split('#').next(), Some(book.parts[i].name.as_str()));
        }
        let caption = parse_chapter(&book.parts[1].xhtml);
        let link = caption.descendants().find(|node| node.text() == Some("See the original image")).unwrap();
        assert_eq!(link.attribute("href"), Some(book.toc[0].href.as_str()));
        assert!(parse_chapter(&book.parts[0].xhtml).descendants().any(|node| {
            node.attribute("role") == Some("doc-pagebreak") && node.attribute("aria-label") == Some("1")
        }), "{extension}");
        let rebuilt = dir.path().join(format!("rebuilt-{extension}.epub"));
        convert_file(&output, &rebuilt, &Options::default()).unwrap();
        let mut package = String::new();
        ZipArchive::new(std::fs::File::open(rebuilt).unwrap()).unwrap()
            .by_name("OEBPS/content.opf").unwrap().read_to_string(&mut package).unwrap();
        let opf = Document::parse(&package).unwrap();
        let spine = opf.descendants().find(|node| node.has_tag_name("spine")).unwrap();
        assert_eq!(spine.attribute("page-progression-direction"), Some("rtl"), "{extension}");
    }
}
