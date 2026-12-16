use bookconv::{convert_file, epub::Book, md2epub::Options};
use std::io::Write;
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
fn markdown_chapters_share_references_and_footnotes() {
    use std::io::Read;

    let dir = tmp("chapter-references");
    let source = dir.join("chapters.md");
    let output = dir.join("chapters.epub");
    std::fs::write(&source, include_str!("fixtures/cross-chapter.md")).unwrap();
    convert_file(&source, &output, &Options::default()).unwrap();
    let book = Book::open(&output).unwrap();
    assert_eq!(book.title.as_deref(), Some("Opening chapter"));
    assert_eq!(book.spine.len(), 2);

    let mut zip = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let mut read = |name| {
        let mut text = String::new();
        zip.by_name(name).unwrap().read_to_string(&mut text).unwrap();
        text
    };
    let first = read("OEBPS/ch0001.xhtml");
    let second = read("OEBPS/ch0002.xhtml");
    assert!(first.contains(r#"<a href="ch0002.xhtml#evidence">the evidence</a>"#));
    assert!(first.contains(r#"<a href="ch0002.xhtml#r%C3%A9sum%C3%A9">appendix</a>"#));
    assert!(first.contains(r#"<a href="ch0002.xhtml#first">1</a>"#));
    assert!(first.contains(r#"<a href="ch0002.xhtml#second">2</a>"#));
    assert!(first.contains("# A code sample"));
    assert!(second.contains(r##"<a href="#second">2</a>"##));
    assert!(second.contains(r##"<a href="#opening">opening</a>"##));
    assert!(second.contains(r#"<h1 id="evidence">Evidence &amp; appendix</h1>"#));
    let note = roxmltree::Document::parse_with_options(
        &second,
        roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
    ).unwrap();
    for (id, number) in [("first", "1"), ("second", "2")] {
        let target = note.descendants().find(|node| node.attribute("id") == Some(id)).unwrap();
        assert_eq!(target.first_element_child().unwrap().text(), Some(number));
    }
}

#[test]
fn markdown_mathml_and_svg_declare_manifest_properties() {
    use std::io::Read;

    let dir = tmp("mathml-svg-manifest");
    let source = dir.join("math.md");
    let output = dir.join("math.epub");
    std::fs::write(
        &source,
        "# Math\n\n<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mi>x</mi></math>\n\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><circle cx=\"5\" cy=\"5\" r=\"3\"/></svg>\n",
    )
    .unwrap();
    convert_file(&source, &output, &Options::default()).unwrap();

    let mut zip = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let mut opf = String::new();
    zip.by_name("OEBPS/content.opf")
        .unwrap()
        .read_to_string(&mut opf)
        .unwrap();
    assert!(
        opf.contains(
            "href=\"ch0001.xhtml\" media-type=\"application/xhtml+xml\" properties=\"mathml svg\""
        ),
        "{opf}"
    );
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
fn epub_exports_local_backgrounds_in_the_linked_chapter() {
    let dir = tmp("css-backgrounds");
    let epub = dir.join("backgrounds.epub");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&epub).unwrap());
    let container = br#"<container><rootfiles><rootfile full-path="book/content.opf"/></rootfiles></container>"#;
    let package = br#"<package xmlns="http://www.idpf.org/2007/opf"><manifest>
        <item id="one" href="chapters/one.xhtml" media-type="application/xhtml+xml"/>
        <item id="two" href="chapters/two.xhtml" media-type="application/xhtml+xml"/>
        <item id="css" href="styles/book.css" media-type="text/css"/>
        <item id="image" href="art/Drop Cap.png" media-type="image/png"/>
        </manifest><spine><itemref idref="one"/><itemref idref="two"/></spine></package>"#;
    let chapter = br#"<html><head><link href="../styles/book.css" rel="stylesheet"/></head><body>
        <p><span class="drop">M</span>ost people</p>
        <p><span class="drop" style="background-image: none">M</span>ore people</p></body></html>"#;
    let unlinked = br#"<html><body><p><span class="drop">O</span>ther people</p></body></html>"#;
    let stylesheet = br#"span.drop { background: url("../art/Drop%20Cap.png") no-repeat; }"#;
    for (name, bytes) in [
        ("META-INF/container.xml", container.as_slice()),
        ("book/content.opf", package.as_slice()),
        ("book/chapters/one.xhtml", chapter.as_slice()),
        ("book/chapters/two.xhtml", unlinked.as_slice()),
        ("book/styles/book.css", stylesheet.as_slice()),
        ("book/art/Drop Cap.png", PNG),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();

    let output = dir.join("book.md");
    convert_file(&epub, &output, &Options::default()).unwrap();
    let markdown = std::fs::read_to_string(output).unwrap();
    assert_eq!(markdown.matches("book_images/").count(), 1, "{markdown}");
    assert!(markdown.contains(")Most people"), "{markdown}");
    assert!(markdown.contains("\nMore people\n"), "{markdown}");
    assert!(markdown.contains("\nOther people\n"), "{markdown}");
    assert_eq!(std::fs::read(dir.join("book_images/Drop Cap.png")).unwrap(), PNG);
}

#[test]
fn garbage_input_gives_clear_error() {
    let dir = tmp("garbage");
    let bad = dir.join("bad.epub");
    std::fs::write(&bad, b"this is not a zip").unwrap();
    let err = Book::open(&bad).err().unwrap().to_string();
    assert!(err.contains("not a valid EPUB"), "{err}");

    let err = convert_file(&dir.join("x.unknown"), &dir.join("x.epub"), &Options::default())
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("unsupported input type"), "{err}");
}

#[test]
fn markdown_repairs_legacy_table_attributes_and_duplicate_ids() {
    use std::io::Read;

    let dir = tmp("legacy-markdown-table");
    let source = dir.join("chapters.md");
    let output = dir.join("chapters.epub");
    let markdown = r##"# First

[table entry](#entry)

# Table

<table summary="Column values" cellpadding="2" cellspacing="1">
<tr><td align="right" id="entry">First</td><td id="entry">Second</td></tr>
</table>
"##;
    std::fs::write(&source, markdown).unwrap();
    convert_file(&source, &output, &Options::default()).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let mut read = |name| {
        let mut text = String::new();
        zip.by_name(name).unwrap().read_to_string(&mut text).unwrap();
        text
    };
    assert!(read("OEBPS/ch0001.xhtml").contains("ch0002.xhtml#entry"));
    let table = read("OEBPS/ch0002.xhtml");
    for expected in [
        "aria-label=\"Column values\"",
        "--bookconv-cell-padding:2px",
        "border-spacing:1px",
        "text-align:right",
        ">Second</td>",
    ] {
        assert!(table.contains(expected), "{table}");
    }
    assert_eq!(table.matches(r#"id="entry""#).count(), 1, "{table}");
    for removed in ["summary=", "cellpadding=", "cellspacing=", " align="] {
        assert!(!table.contains(removed), "{table}");
    }
}

#[test]
fn epubwrite_preserves_existing_output_on_failure() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("existing.epub");
    std::fs::write(&out, b"keep-me").unwrap();
    let empty = bookconv::publication::Publication {
        title: String::new(),
        authors: Vec::new(),
        language: "en".to_string(),
        identifier: None,
        metadata: Default::default(),
        parts: Vec::new(),
        styles: Vec::new(),
        resources: Vec::new(),
        toc: Vec::new(),
    };
    assert!(bookconv::epubwrite::write(&empty, &out).is_err());
    assert_eq!(std::fs::read(&out).unwrap(), b"keep-me");
}

#[test]
fn cli_batch_rejects_colliding_outputs_and_info_rejects_markdown() {
    let bin = env!("CARGO_BIN_EXE_bookconv");
    let dir = tempfile::tempdir().unwrap();
    let sub1 = dir.path().join("a");
    let sub2 = dir.path().join("b");
    let out = dir.path().join("out");
    std::fs::create_dir_all(&sub1).unwrap();
    std::fs::create_dir_all(&sub2).unwrap();
    std::fs::write(sub1.join("same.md"), "# A\n\nOne.\n").unwrap();
    std::fs::write(sub2.join("same.md"), "# B\n\nTwo.\n").unwrap();

    let batch_out = std::process::Command::new(bin)
        .args(["batch", dir.path().to_str().unwrap(), "--to", "epub", "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!batch_out.status.success());
    let stderr = String::from_utf8_lossy(&batch_out.stderr);
    assert!(stderr.contains("output path collision"), "{stderr}");

    let info_out = std::process::Command::new(bin)
        .args(["info", sub1.join("same.md").to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!info_out.status.success());
    let info_err = String::from_utf8_lossy(&info_out.stderr);
    assert!(info_err.contains("Markdown"), "{info_err}");
}
