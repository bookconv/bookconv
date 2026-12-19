use base64::prelude::{Engine, BASE64_STANDARD};
use pagemink::{convert_file, fb2, md2epub::Options, Format};
use roxmltree::Document;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

const FIXTURE: &str = include_str!("fixtures/fb2-field-notes.fb2");

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("pagemink-fb2-{}-{id}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        Self(directory)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn zip_fixture(path: &Path, inputs: &[(&str, &[u8])]) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name, data) in inputs {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap();
}

fn member(zip: &mut ZipArchive<File>, relative: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    zip.by_name(&format!("OEBPS/{relative}"))
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

#[test]
fn fb2_to_epub_keeps_structure_links_metadata_and_original_images() {
    let scratch = Scratch::new();
    let source_path = Path::new("tests/fixtures/fb2-field-notes.fb2");
    let output = scratch.0.join("field.epub");
    convert_file(source_path, &output, &Options::default()).unwrap();
    let mut zip = ZipArchive::new(File::open(output).unwrap()).unwrap();
    let source = Document::parse(FIXTURE).unwrap();
    for (index, binary) in source
        .descendants()
        .filter(|node| node.has_tag_name("binary"))
        .enumerate()
    {
        assert_eq!(
            member(&mut zip, &format!("image-{}.png", index + 1)),
            BASE64_STANDARD.decode(binary.text().unwrap()).unwrap()
        );
    }

    let opf = String::from_utf8(member(&mut zip, "content.opf")).unwrap();
    assert!(opf.contains("<dc:creator>Анна Река</dc:creator>"));
    assert!(opf.contains("<dc:creator>Смотритель</dc:creator>"));
    assert!(opf.contains("<dc:contributor id=\"translator-1\">Ирина Лес</dc:contributor>"));
    assert!(opf.contains("scheme=\"marc:relators\">trl</meta>"));
    assert!(opf.contains("<dc:publisher>Речная мастерская</dc:publisher>"));
    assert!(opf.contains("<dc:description>Полевой дневник о весенней реке.</dc:description>"));
    assert!(opf.contains("<dc:subject>птицы</dc:subject>"));
    assert!(
        opf.contains("href=\"image-1.png\" media-type=\"image/png\" properties=\"cover-image\"")
    );

    let nav = String::from_utf8(member(&mut zip, "nav.xhtml")).unwrap();
    let nav = Document::parse_with_options(
        &nav,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .unwrap();
    let links: Vec<_> = nav
        .descendants()
        .filter(|node| node.has_tag_name("a"))
        .collect();
    assert_eq!(
        links.iter().map(|a| a.text().unwrap()).collect::<Vec<_>>(),
        ["Река и берег", "На рассвете", "Птицы"]
    );
    assert_eq!(
        links[1]
            .ancestors()
            .filter(|node| node.has_tag_name("ol"))
            .count(),
        2
    );

    let river = String::from_utf8(member(&mut zip, "part-2.xhtml")).unwrap();
    let birds = String::from_utf8(member(&mut zip, "part-3.xhtml")).unwrap();
    let notes = String::from_utf8(member(&mut zip, "part-5.xhtml")).unwrap();
    assert!(river.contains("<em>берег</em>"));
    assert!(river.contains("alt=\"Карта берега\""));
    assert!(river.contains("class=\"verse\">Быстрая вода."));
    assert!(river.contains("href=\"part-3.xhtml#"));
    assert!(river.contains("href=\"part-5.xhtml#"));
    assert!(birds.contains("<th colspan=\"2\">Наблюдения</th>"));
    assert!(birds.contains("epub:type=\"noteref\""));
    assert!(notes.contains("epub:type=\"footnote\""));
    assert!(notes.contains("href=\"part-2.xhtml#"));
    assert!(notes.contains("href=\"part-3.xhtml#"));
}

#[test]
fn zipped_and_legacy_encoded_fb2_match_utf8() {
    let scratch = Scratch::new();
    let legacy = FIXTURE.replace("utf-8", "windows-1251");
    let (encoded, _, errors) = encoding_rs::WINDOWS_1251.encode(&legacy);
    assert!(!errors);
    let archive = scratch.0.join("book.FB2.ZIP");
    let path = scratch.0.join("utf16.fb2");
    let mut utf16 = vec![0xff, 0xfe];
    for code in FIXTURE.replace("utf-8", "UTF-16").encode_utf16() {
        utf16.extend(code.to_le_bytes());
    }
    std::fs::write(&path, utf16).unwrap();
    zip_fixture(
        &archive,
        &[("sub/book.FB2", &encoded), ("readme.txt", b"test")],
    );
    assert_eq!(Format::from_path(&archive), Some(Format::Fb2));
    assert_eq!(Format::from_path(Path::new("book.zip")), None);
    let opts = Options::default();
    let packed = fb2::read(&archive, &opts).unwrap();
    let unpacked = fb2::read(&path, &opts).unwrap();
    assert_eq!(packed.title, "Записки у реки");
    assert_eq!(packed.authors, unpacked.authors);
    assert_eq!(packed.resources[0].data, unpacked.resources[0].data);
    assert_eq!(packed.parts[1].xhtml, unpacked.parts[1].xhtml);

    let ambiguous = scratch.0.join("ambiguous.fb2.zip");
    zip_fixture(&ambiguous, &[("one.fb2", &encoded), ("two.fb2", &encoded)]);
    let error = fb2::read(&ambiguous, &opts).err().unwrap();
    assert!(error.to_string().contains("more than one .fb2"));
}
