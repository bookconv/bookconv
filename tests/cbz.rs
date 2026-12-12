use bookconv::{convert_file, md2epub::Options};
use std::fs::{self, File};
use std::io::{Read, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const FIRST: &[u8] = include_bytes!("fixtures/cbz/page1.png");
const SPREAD: &[u8] = include_bytes!("fixtures/cbz/page2.png");
const LAST: &[u8] = include_bytes!("fixtures/cbz/page10.png");
const COMIC_INFO: &[u8] = include_bytes!("fixtures/cbz/ComicInfo.xml");

fn make_comic(path: &std::path::Path, metadata: &[u8]) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name, data) in [
        ("pages/Page10.PNG", LAST),
        ("__MACOSX/pages/junk.jpg", b"ignored"),
        ("ComicInfo.xml", metadata),
        ("pages/Page2.png", SPREAD),
        ("pages/Page1.png", FIRST),
    ] {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

fn entry(zip: &mut ZipArchive<File>, name: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    zip.by_name(&format!("OEBPS/{name}"))
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

fn text(zip: &mut ZipArchive<File>, name: &str) -> String {
    String::from_utf8(entry(zip, name)).unwrap()
}

#[test]
fn preserves_natural_order_original_artwork_spread_and_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let cbz = dir.path().join("comic.CBZ");
    let epub = dir.path().join("comic.epub");
    make_comic(&cbz, COMIC_INFO);
    assert_eq!(
        convert_file(&cbz, &epub, &Options::default()).unwrap(),
        "3 comic pages"
    );

    let mut zip = ZipArchive::new(File::open(epub).unwrap()).unwrap();
    assert_eq!(entry(&mut zip, "image-0001.png"), FIRST);
    assert_eq!(entry(&mut zip, "image-0002.png"), SPREAD);
    assert_eq!(entry(&mut zip, "image-0003.png"), LAST);
    assert!(text(&mut zip, "page-0002.xhtml").contains("width=120, height=72"));
    let package = text(&mut zip, "content.opf");
    assert!(package.contains("rendition:layout\">pre-paginated"));
    assert!(package.contains("rendition:spread\">none"));
    assert!(package.contains("page-progression-direction=\"rtl\""));
    assert!(
        package.contains("image-0002.png\" media-type=\"image/png\" properties=\"cover-image\"")
    );
    assert!(package.contains("<dc:creator>Ada Tester</dc:creator>"));
    assert!(package.contains("<dc:creator>Sol Reader</dc:creator>"));
    assert!(package.contains(">Em Story</dc:contributor>"));
    assert!(package.contains(">Lin Voice</dc:contributor>"));
    let nav = text(&mut zip, "nav.xhtml");
    assert!(nav.contains("page-0002.xhtml\">Night sky"));
    assert!(nav.contains("epub:type=\"page-list\""));
    assert!(nav.contains("epub:type=\"cover\" href=\"page-0002.xhtml\""));
    assert!(!nav.contains("Invalid"));
}

#[test]
fn corrupt_page_does_not_replace_existing_output() {
    let dir = tempfile::tempdir().unwrap();
    let cbz = dir.path().join("comic.cbz");
    let epub = dir.path().join("comic.epub");
    make_comic(&cbz, b"<broken");
    fs::write(&epub, b"existing output").unwrap();

    let mut bytes = fs::read(&cbz).unwrap();
    let page = bytes
        .windows(LAST.len())
        .position(|window| window == LAST)
        .unwrap();
    bytes[page + LAST.len() - 1] ^= 1;
    fs::write(&cbz, bytes).unwrap();
    assert!(convert_file(&cbz, &epub, &Options::default()).is_err());
    assert_eq!(fs::read(epub).unwrap(), b"existing output");
}
