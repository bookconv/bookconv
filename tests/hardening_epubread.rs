use bookconv::{convert_file, epub::Book, md2epub::Options};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::{write::SimpleFileOptions, ZipWriter};

const CONTAINER: &str = r#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
const XHTML: &str = "application/xhtml+xml";

// Smallest valid PNG (1x1).
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

fn opf(items: &[(&str, &str, &str)], spine: &[&str]) -> String {
    let manifest: String = items
        .iter()
        .map(|(id, href, kind)| format!(r#"<item id="{id}" href="{href}" media-type="{kind}"/>"#))
        .collect();
    let spine: String = spine.iter().map(|id| format!(r#"<itemref idref="{id}"/>"#)).collect();
    format!(
        r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>T</dc:title><dc:language>en</dc:language></metadata><manifest>{manifest}</manifest><spine>{spine}</spine></package>"#
    )
}

fn page(body: &str) -> Vec<u8> {
    format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Head</title></head><body>{body}</body></html>"#
    )
    .into_bytes()
}

fn write_zip(path: &Path, files: &[(&str, Vec<u8>)]) {
    let mut zip = ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, bytes) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

/// An EPUB whose package lists `items`; `files` are stored under `OEBPS/`.
fn epub(dir: &Path, items: &[(&str, &str, &str)], spine: &[&str], files: &[(&str, Vec<u8>)]) -> PathBuf {
    let path = dir.join("book.epub");
    let mut all = vec![
        ("META-INF/container.xml".to_owned(), CONTAINER.as_bytes().to_vec()),
        ("OEBPS/content.opf".to_owned(), opf(items, spine).into_bytes()),
    ];
    all.extend(files.iter().map(|(name, bytes)| (format!("OEBPS/{name}"), bytes.clone())));
    let all: Vec<_> = all.iter().map(|(name, bytes)| (name.as_str(), bytes.clone())).collect();
    write_zip(&path, &all);
    path
}

fn one_chapter(dir: &Path, chapter: Vec<u8>) -> PathBuf {
    epub(dir, &[("c", "c.xhtml", XHTML)], &["c"], &[("c.xhtml", chapter)])
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// A stored zip whose last entry claims `declared` uncompressed bytes in a zip64 field.
fn zip_with_forged_size(files: &[(&str, &[u8])], declared: u64) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for (index, (name, data)) in files.iter().enumerate() {
        let forged = index + 1 == files.len();
        let offset = out.len() as u32;
        let size = data.len() as u32;
        let (local_extra, central_extra, compressed, uncompressed) = if forged {
            let mut local = vec![1, 0, 16, 0];
            local.extend(declared.to_le_bytes());
            local.extend(u64::from(size).to_le_bytes());
            let mut central = vec![1, 0, 8, 0];
            central.extend(declared.to_le_bytes());
            (local, central, u32::MAX, u32::MAX)
        } else {
            (Vec::new(), Vec::new(), size, size)
        };
        out.extend(0x0403_4b50u32.to_le_bytes());
        out.extend([45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend(crc32(data).to_le_bytes());
        out.extend(compressed.to_le_bytes());
        out.extend(uncompressed.to_le_bytes());
        out.extend((name.len() as u16).to_le_bytes());
        out.extend((local_extra.len() as u16).to_le_bytes());
        out.extend(name.as_bytes());
        out.extend(&local_extra);
        out.extend(*data);

        directory.extend(0x0201_4b50u32.to_le_bytes());
        directory.extend([45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        directory.extend(crc32(data).to_le_bytes());
        directory.extend(size.to_le_bytes());
        directory.extend(uncompressed.to_le_bytes());
        directory.extend((name.len() as u16).to_le_bytes());
        directory.extend((central_extra.len() as u16).to_le_bytes());
        directory.extend([0u8; 10]);
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
        directory.extend(&central_extra);
    }
    let start = out.len() as u32;
    out.extend(&directory);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((directory.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0u8; 2]);
    out
}

fn run(args: &[&Path]) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_bookconv"))
        .arg("convert")
        .args(args)
        .output()
        .unwrap();
    (output.status.code(), String::from_utf8_lossy(&output.stderr).into_owned())
}

fn nested(open: &str, close: &str, depth: usize) -> Vec<u8> {
    page(&format!("{}deep text{}", open.repeat(depth), close.repeat(depth)))
}

#[test]
fn entry_declaring_a_huge_size_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let package = opf(&[("c", "c.xhtml", XHTML)], &["c"]);
    let container = CONTAINER.replace("OEBPS/content.opf", "content.opf");
    let chapter = page("<p>text</p>");
    for declared in [(1u64 << 63) + 5, 1 << 46, 1 << 33] {
        let source = dir.path().join("forged.epub");
        std::fs::write(
            &source,
            zip_with_forged_size(
                &[
                    ("META-INF/container.xml", container.as_bytes()),
                    ("content.opf", package.as_bytes()),
                    ("c.xhtml", &chapter),
                ],
                declared,
            ),
        )
        .unwrap();
        for target in ["out.md", "out.txt"] {
            let (code, stderr) = run(&[&source, &dir.path().join(target)]);
            assert_eq!(code, Some(1), "{declared} {target}: {stderr}");
            assert!(stderr.contains("too large"), "{stderr}");
            assert!(!dir.path().join(target).exists());
        }
    }
}

#[test]
fn chapter_that_inflates_past_the_limit_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut chapter = page("<p>text</p>");
    chapter.resize(chapter.len() + (64 << 20), b' ');
    let source = one_chapter(dir.path(), chapter);
    assert!(std::fs::metadata(&source).unwrap().len() < 1 << 20);

    let error = Book::open(&source).unwrap().to_markdown("images").err().unwrap();
    assert!(error.to_string().contains("too large"), "{error}");
    let error = Book::open(&source).unwrap().write_plain_text(std::io::sink()).unwrap_err();
    assert!(error.to_string().contains("too large"), "{error}");
}

#[test]
fn oversized_package_document_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut package = opf(&[("c", "c.xhtml", XHTML)], &["c"]).into_bytes();
    package.resize(package.len() + (16 << 20), b' ');
    let source = dir.path().join("book.epub");
    write_zip(
        &source,
        &[
            ("META-INF/container.xml", CONTAINER.as_bytes().to_vec()),
            ("OEBPS/content.opf", package),
            ("OEBPS/c.xhtml", page("<p>text</p>")),
        ],
    );
    assert!(Book::open(&source).is_err());
}

#[test]
fn exported_image_names_never_collide() {
    let dir = tempfile::tempdir().unwrap();
    let image = |tag: u8| [PNG, &[tag]].concat();
    let source = epub(
        dir.path(),
        &[
            ("c", "c.xhtml", XHTML),
            ("i1", "r/2-a.png", "image/png"),
            ("i2", "p/a.png", "image/png"),
            ("i3", "q/a.png", "image/png"),
            ("i4", "s/Cover.png", "image/png"),
            ("i5", "t/cover.png", "image/png"),
        ],
        &["c"],
        &[
            (
                "c.xhtml",
                page(r#"<p><img src="r/2-a.png" alt="1"/><img src="p/a.png" alt="2"/><img src="q/a.png" alt="3"/><img src="s/Cover.png" alt="4"/><img src="t/cover.png" alt="5"/></p>"#),
            ),
            ("r/2-a.png", image(1)),
            ("p/a.png", image(2)),
            ("q/a.png", image(3)),
            ("s/Cover.png", image(4)),
            ("t/cover.png", image(5)),
        ],
    );
    let export = Book::open(&source).unwrap().to_markdown("images").unwrap();
    assert_eq!(export.images.len(), 5);
    let names: HashSet<_> = export.images.iter().map(|(name, _)| name.to_lowercase()).collect();
    assert_eq!(names.len(), 5, "{:?}", export.images.iter().map(|(name, _)| name).collect::<Vec<_>>());
    for (name, bytes) in &export.images {
        assert!(export.markdown.contains(&format!("](images/{name})")), "{name}");
        assert_eq!(&bytes[..PNG.len()], PNG);
    }

    let output = dir.path().join("out.md");
    convert_file(&source, &output, &Options::default()).unwrap();
    let written: HashSet<_> = std::fs::read_dir(dir.path().join("out_images"))
        .unwrap()
        .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect();
    assert_eq!(written.len(), 5);
}

#[test]
fn image_names_cannot_carry_path_separators() {
    let dir = tempfile::tempdir().unwrap();
    let source = epub(
        dir.path(),
        &[
            ("c", "c.xhtml", XHTML),
            ("i", "img/..%5C..%5Cevil.png", "image/png"),
            ("j", "img/a%3Ab.png", "image/png"),
        ],
        &["c"],
        &[
            (
                "c.xhtml",
                page(r#"<p><img src="img/..%5C..%5Cevil.png" alt="1"/><img src="img/a%3Ab.png" alt="2"/></p>"#),
            ),
            ("img/..\\..\\evil.png", PNG.to_vec()),
            ("img/a:b.png", PNG.to_vec()),
        ],
    );
    let export = Book::open(&source).unwrap().to_markdown("images").unwrap();
    assert_eq!(export.images.len(), 2);
    for (name, _) in &export.images {
        assert!(!name.contains(['\\', ':', '/']), "{name}");
    }
}

#[test]
fn image_pages_survive_a_round_trip_through_an_awkward_file_name() {
    let dir = tempfile::tempdir().unwrap();
    let source = epub(
        dir.path(),
        &[
            ("c", "c.xhtml", XHTML),
            ("i", "img/my%20pic.png", "image/png"),
            ("j", "img/a(1).png", "image/png"),
            ("k", "img/plain.png", "image/png"),
        ],
        &["c", "i", "j", "k"],
        &[
            ("c.xhtml", page("<p>text</p>")),
            ("img/my pic.png", PNG.to_vec()),
            ("img/a(1).png", PNG.to_vec()),
            ("img/plain.png", PNG.to_vec()),
        ],
    );
    for stem in ["my book (1)", "a&b", "plain"] {
        let markdown = dir.path().join(format!("{stem}.md"));
        convert_file(&source, &markdown, &Options::default()).unwrap();
        let text = std::fs::read_to_string(&markdown).unwrap();
        assert!(!text.contains(&format!("![]({stem}_images/my pic.png)")), "{text}");

        let back = dir.path().join(format!("{stem} back.epub"));
        convert_file(&markdown, &back, &Options::default()).unwrap();
        assert_eq!(Book::open(&back).unwrap().image_count(), 3, "{stem}: {text}");
    }
    let plain = std::fs::read_to_string(dir.path().join("plain.md")).unwrap();
    assert!(plain.contains("![](plain_images/plain.png)"), "{plain}");
}

#[test]
fn deeply_nested_chapter_is_an_error_not_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    for (open, close, depth) in [
        ("<span>", "</span>", 20_000),
        ("<div>", "</div>", 5_000),
        ("<ul><li>", "</li></ul>", 3_000),
        ("<table><tr><td>", "</td></tr></table>", 12),
    ] {
        let source = one_chapter(dir.path(), nested(open, close, depth));
        // Plain text has no trouble with nested tables, only with depth.
        let targets: &[&str] = if depth > 100 { &["out.md", "out.txt"] } else { &["out.md"] };
        for target in targets {
            let (code, stderr) = run(&[&source, &dir.path().join(target)]);
            assert_eq!(code, Some(1), "{open} {target}: {stderr}");
            assert!(stderr.contains("nests its markup too deeply"), "{stderr}");
            assert!(!dir.path().join(target).exists());
        }
    }
}

#[test]
fn nesting_that_only_an_html_parser_sees_never_crashes() {
    const DEPTH: usize = 20_000;
    let dir = tempfile::tempdir().unwrap();
    let numbered = |count: usize, tag: &dyn Fn(usize) -> String| (0..count).map(tag).collect::<String>();
    for body in [
        numbered(DEPTH / 4, &|i| format!(r#"<p><b class="c{i}">x"#)),
        numbered(DEPTH / 4, &|i| format!(r#"<div><i class="c{i}"></div>"#)),
        numbered(DEPTH, &|_| r#"<div title="</div>">"#.to_owned()),
        numbered(DEPTH, &|_| r#"<div title='>'><!-- </div> -->"#.to_owned()),
        numbered(DEPTH, &|_| "<div><?</div>".to_owned()),
        numbered(DEPTH, &|_| "<div><![CDATA[></div>]]>".to_owned()),
        format!("<svg><desc>{}</desc></svg>", "<section>".repeat(DEPTH)),
        format!("<math><mi><p>{}", "<span>".repeat(DEPTH)),
        format!("<div><!--></div>{}<!-- -->", "<div>".repeat(DEPTH)),
        format!("<table><tr><td>{}", "<table><tr><td>".repeat(11)),
    ] {
        let source = one_chapter(dir.path(), page(&body));
        let output = dir.path().join("out.md");
        let _ = std::fs::remove_file(&output);
        let (code, stderr) = run(&[&source, &output]);
        // Whether the markup is repaired or refused, the converter must not die on it.
        match code {
            Some(0) => assert!(output.exists()),
            Some(1) => assert!(stderr.contains("nests its markup too deeply"), "{stderr}"),
            _ => panic!("{}: {code:?} {stderr}", &body[..60]),
        }
    }
}

#[test]
fn ordinary_nesting_still_converts() {
    let dir = tempfile::tempdir().unwrap();
    let mut body = String::from_utf8(nested("<div><span>", "</span></div>", 60)).unwrap();
    // Unclosed HTML paragraphs, list items and anchors are siblings, not nesting.
    body.push_str(&"<p>para <a name=\"x\">anchor".repeat(2_000));
    body.push_str("<ul>");
    body.push_str(&"<li>item<br>".repeat(2_000));
    body.push_str("</ul><script>if (a<b && c<d) {}</script><!-- <div> --><?pi <div> ?>");
    body.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg"><title>t</title><g><path d="M0 0"/></g></svg>"#);
    body.push_str(&"<p>A<br/>B <a id=\"x\"/><img src=\"none.png\" alt=\"\"/></p>".repeat(1_000));
    body.push_str(&String::from_utf8(nested("<table><tr><td>", "</td></tr></table>", 4)).unwrap());
    let source = one_chapter(dir.path(), body.into_bytes());
    let export = Book::open(&source).unwrap().to_markdown("images").unwrap();
    assert!(export.markdown.contains("deep text"));
    assert!(export.markdown.contains("item"));
    let mut text = Vec::new();
    Book::open(&source).unwrap().write_plain_text(&mut text).unwrap();
    assert!(String::from_utf8(text).unwrap().contains("deep text"));
}

#[test]
fn utf16_documents_are_decoded() {
    fn utf16(text: &str, big_endian: bool, bom: bool) -> Vec<u8> {
        let units = bom.then_some(0xFEFF).into_iter().chain(text.encode_utf16());
        units
            .flat_map(|unit| if big_endian { unit.to_be_bytes() } else { unit.to_le_bytes() })
            .collect()
    }
    let chapter = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>{}"#,
        String::from_utf8(page("<p>Hello wörld</p>")).unwrap()
    );
    let package = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>{}"#,
        opf(&[("c", "c.xhtml", XHTML)], &["c"]).split_once("?>").unwrap().1
    );
    for (big_endian, bom) in [(false, true), (true, true), (false, false), (true, false)] {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("book.epub");
        write_zip(
            &source,
            &[
                ("META-INF/container.xml", CONTAINER.as_bytes().to_vec()),
                ("OEBPS/content.opf", utf16(&package, big_endian, bom)),
                ("OEBPS/c.xhtml", utf16(&chapter, big_endian, bom)),
            ],
        );
        let mut book = Book::open(&source).unwrap();
        assert_eq!(book.title.as_deref(), Some("T"));
        let markdown = book.to_markdown("images").unwrap().markdown;
        assert!(markdown.ends_with("---\n\nHello wörld\n\n"), "{markdown:?}");
        let mut text = Vec::new();
        Book::open(&source).unwrap().write_plain_text(&mut text).unwrap();
        assert_eq!(String::from_utf8(text).unwrap(), "Hello wörld\n");
    }
}

#[test]
fn body_is_found_by_its_tag_not_by_a_substring() {
    let dir = tempfile::tempdir().unwrap();
    for chapter in [
        r#"<html><head><title>Head</title><!-- <body> --><meta name="x" content="y"/></head><Body><p>real</p></Body></html>"#,
        r#"<html><head><title>Head</title></head><bOdY class="a"><p>real</p></bOdY ></html>"#,
        r#"<html><head><title>Head</title></head><body><p>real</p><!-- </body> --></body><!-- </body> trailing --></html>"#,
        r#"<html><head><title>Head</title><bodyguard/></head><body><p>real</p></body></html>"#,
    ] {
        let source = one_chapter(dir.path(), chapter.as_bytes().to_vec());
        let markdown = Book::open(&source).unwrap().to_markdown("images").unwrap().markdown;
        assert!(markdown.ends_with("---\n\nreal\n\n"), "{chapter}: {markdown:?}");
    }
}
