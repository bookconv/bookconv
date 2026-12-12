use bookconv::{convert_file, md2epub::Options, mobi};
use std::io::Write;
use std::path::Path;
use zip::{write::SimpleFileOptions, ZipWriter};

const PNG: &[u8] = include_bytes!("fixtures/html-survey/illustrations/river.png");

fn fixture(path: &Path, missing_chapter: bool) {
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
    let nav = r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
      <body><nav epub:type="toc"><ol><li><a href="text/first.xhtml#quay">The quay</a>
      <ol><li><a href="text/caf%C3%A9.xhtml#%C3%A9tage">Café notes</a></li></ol></li>
      <li><a href="text/caf%C3%A9.xhtml#return">Return</a></li></ol></nav></body></html>"##;
    let second = r##"<html xmlns="http://www.w3.org/1999/xhtml"><body><h2 id="étage">Café notes</h2>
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
    fixture(&epub, false);
    let opts = Options::default();
    convert_file(&epub, &output, &opts).unwrap();
    let other = dir.path().join("other.mobi");
    convert_file(&epub, &other, &opts).unwrap();
    let bytes = std::fs::read(&output).unwrap();
    assert_eq!(&bytes[60..68], b"BOOKMOBI");
    assert_eq!(bytes, std::fs::read(other).unwrap());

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
fn missing_spine_file_keeps_existing_output_and_azw3_stays_read_only() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("input.epub");
    let output = dir.path().join("output.mobi");
    fixture(&epub, true);
    std::fs::write(&output, b"previous book").unwrap();
    assert!(convert_file(&epub, &output, &Options::default()).is_err());
    assert_eq!(std::fs::read(&output).unwrap(), b"previous book");
    let azw3 = dir.path().join("output.azw3");
    assert!(convert_file(&epub, &azw3, &Options::default()).is_err());
    assert!(!azw3.exists());
}
