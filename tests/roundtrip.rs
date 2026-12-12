use bookconv::{convert_file, epub::Book, md2epub::Options};
use std::path::PathBuf;

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bookconv-test-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// Smallest valid PNG (1x1).
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

#[test]
fn markdown_to_epub_and_back() {
    let dir = tmp("roundtrip");
    std::fs::write(dir.join("pic.png"), PNG).unwrap();
    let md = "---\ntitle: \"Test & Book\"\nauthor: Jane Doe\nlanguage: en\n---\n\n\
# Chapter One\n\nHello *world*. A <tag> & an ampersand.\n\n![a pic](pic.png)\n\n\
```\n# not a chapter\n```\n\n# Chapter Two\n\nSecond chapter text.\n\n- item one\n- item two\n";
    let src = dir.join("book.md");
    std::fs::write(&src, md).unwrap();

    let epub = dir.join("book.epub");
    convert_file(&src, &epub, &Options::default()).unwrap();

    let book = Book::open(&epub).unwrap();
    assert_eq!(book.title.as_deref(), Some("Test & Book"));
    assert_eq!(book.authors, vec!["Jane Doe".to_string()]);
    assert_eq!(book.spine.len(), 2);
    assert_eq!(book.image_count(), 1);

    let back = dir.join("back.md");
    convert_file(&epub, &back, &Options::default()).unwrap();
    let text = std::fs::read_to_string(&back).unwrap();
    assert!(text.contains("title: \"Test & Book\""));
    assert!(text.contains("# Chapter One"));
    assert!(text.contains("# Chapter Two"));
    assert!(text.contains("Second chapter text."));
    assert!(text.contains("not a chapter"));
    assert!(text.contains("back_images/img0001.png"));
    assert_eq!(std::fs::read(dir.join("back_images/img0001.png")).unwrap(), PNG);
}

#[test]
fn contributor_credits_round_trip_without_joining_names() {
    let dir = tmp("credits");
    let source = dir.join("credits.md");
    let epub = dir.join("credits.epub");
    let output = dir.join("output.md");
    let front = "---\nauthor:\n  - \"Doe, Jane\"\n  - \"Smith: Pat\"\ntranslator: \"Terry & Co.\"\neditor: \"Alex Smith\"\n";
    std::fs::write(&source, format!("{front}---\n\n# Chapter\n\nText.")).unwrap();
    convert_file(&source, &epub, &Options::default()).unwrap();
    let book = Book::open(&epub).unwrap();
    assert_eq!(book.authors, ["Doe, Jane", "Smith: Pat"]);
    assert_eq!(book.translators, ["Terry & Co."]);
    assert_eq!(book.editors, ["Alex Smith"]);
    convert_file(&epub, &output, &Options::default()).unwrap();
    assert!(std::fs::read_to_string(output).unwrap().contains(front.trim_start_matches("---\n")));
}

#[test]
fn garbage_input_gives_clear_error() {
    let dir = tmp("garbage");
    let bad = dir.join("bad.epub");
    std::fs::write(&bad, b"this is not a zip").unwrap();
    let err = Book::open(&bad).err().unwrap().to_string();
    assert!(err.contains("not a valid EPUB"), "{err}");

    let err = convert_file(&dir.join("x.pdf"), &dir.join("x.epub"), &Options::default())
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("unsupported input type"), "{err}");
}
