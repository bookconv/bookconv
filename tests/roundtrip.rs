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
    assert!(first.contains(r#"<a epub:type="noteref" role="doc-noteref" href="ch0002.xhtml#first">1</a>"#));
    assert!(first.contains(r#"<a epub:type="noteref" role="doc-noteref" href="ch0002.xhtml#second">2</a>"#));
    assert!(first.contains("# A code sample"));
    assert!(second.contains(r##"<a epub:type="noteref" role="doc-noteref" href="#second">2</a>"##));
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

    let err = convert_file(&dir.join("x.pdf"), &dir.join("x.epub"), &Options::default())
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
fn info_explains_that_markdown_is_unsupported() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.md");
    std::fs::write(&source, "# A\n\nOne.\n").unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_bookconv"))
        .arg("info")
        .arg(&source)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Markdown"), "{output:?}");
}

#[test]
fn markdown_omits_blank_front_matter_values() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.md");
    let epub = dir.path().join("book.epub");
    std::fs::write(
        &source,
        "---\ntitle: \"\"\nauthor: ''\nlanguage: \" \"\neditor: \"\"\n---\n\n# A chapter title\n\nText.\n",
    )
    .unwrap();
    convert_file(&source, &epub, &Options::default()).unwrap();

    let mut archive = zip::ZipArchive::new(std::fs::File::open(epub).unwrap()).unwrap();
    let opf = std::io::read_to_string(archive.by_name("OEBPS/content.opf").unwrap()).unwrap();
    assert!(opf.contains("<dc:title>A chapter title</dc:title>"), "{opf}");
    assert!(opf.contains("<dc:language>en</dc:language>"), "{opf}");
    assert!(opf.contains("xml:lang=\"en\""), "{opf}");
    assert!(!opf.contains("<dc:creator"), "{opf}");
    assert!(!opf.contains("<dc:contributor"), "{opf}");
}

#[test]
fn markdown_preserves_apostrophes_in_contributor_names() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.md");
    let epub = dir.path().join("book.epub");
    std::fs::write(
        &source,
        "---\nauthor:\n  - D'Angelo'\n  - 'O''Brien'\n  - \"\"\n---\n\n# A chapter\n\nText.\n",
    )
    .unwrap();
    convert_file(&source, &epub, &Options::default()).unwrap();

    let book = Book::open(&epub).unwrap();
    assert_eq!(book.authors, ["D'Angelo'", "O'Brien"]);
}

#[test]
fn epub_title_round_trips_through_markdown_quotes_and_line_breaks() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.md");
    let epub = dir.path().join("original.epub");
    let markdown = dir.path().join("exported.md");
    let rebuilt = dir.path().join("rebuilt.epub");
    std::fs::write(&source, "# Chapter\n\nText.\n").unwrap();
    let title = "An \"Illustrated\" Guide\nPaths like C:\\Books";
    let options = Options {
        title: Some(title.into()),
        ..Options::default()
    };
    convert_file(&source, &epub, &options).unwrap();
    convert_file(&epub, &markdown, &Options::default()).unwrap();
    convert_file(&markdown, &rebuilt, &Options::default()).unwrap();

    let book = Book::open(&rebuilt).unwrap();
    assert_eq!(
        book.title.as_deref(),
        Some("An \"Illustrated\" Guide Paths like C:\\Books")
    );
}

#[test]
fn image_spine_roundtrips_with_special_characters_in_paths() {
    use std::io::{Read, Write};
    use zip::write::SimpleFileOptions;

    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("source.epub");
    let output = dir.path().join("My book (v2).md");
    let rebuilt = dir.path().join("rebuilt.epub");
    let mut archive = zip::ZipWriter::new(std::fs::File::create(&input).unwrap());
    for (name, content) in [
        ("META-INF/container.xml", b"<container><rootfiles><rootfile full-path='book.opf'/></rootfiles></container>".as_slice()),
        ("book.opf", b"<package version='3.0'><metadata><title>Illustration</title></metadata><manifest><item id='cover' href='art%20%28cover%29.png' media-type='image/png'/></manifest><spine><itemref idref='cover'/></spine></package>".as_slice()),
        ("art (cover).png", PNG),
    ] {
        archive.start_file(name, SimpleFileOptions::default()).unwrap();
        archive.write_all(content).unwrap();
    }
    archive.finish().unwrap();

    convert_file(&input, &output, &Options::default()).unwrap();
    assert_eq!(
        std::fs::read(dir.path().join("My book (v2)_images/art (cover).png")).unwrap(),
        PNG
    );
    convert_file(&output, &rebuilt, &Options::default()).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(rebuilt).unwrap()).unwrap();
    let mut embedded = Vec::new();
    archive.by_name("OEBPS/images/img0001.png").unwrap().read_to_end(&mut embedded).unwrap();
    assert_eq!(embedded, PNG);
}

#[test]
fn generated_epub_metadata_omits_characters_forbidden_by_xml() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("draft.md");
    let output = dir.path().join("draft.epub");
    std::fs::write(&input, "# Heading\n\nBody.").unwrap();
    let options = Options {
        title: Some("One\u{000b} & Two".into()),
        author: Some("A\u{0008}uthor".into()),
        ..Options::default()
    };
    convert_file(&input, &output, &options).unwrap();
    let book = Book::open(&output).unwrap();
    assert_eq!(book.title.as_deref(), Some("One & Two"));
    assert_eq!(book.authors, ["Author"]);
}

#[test]
fn markdown_export_failure_does_not_publish_a_markdown_file() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("draft.md");
    let ebook = dir.path().join("draft.epub");
    let output = dir.path().join("export.md");
    std::fs::write(dir.path().join("image.png"), PNG).unwrap();
    std::fs::write(&input, "# Heading\n\n![Image](image.png)").unwrap();
    convert_file(&input, &ebook, &Options::default()).unwrap();
    std::fs::write(dir.path().join("export_images"), "keep this file").unwrap();

    assert!(convert_file(&ebook, &output, &Options::default()).is_err());
    assert!(!output.exists());
    assert_eq!(std::fs::read_to_string(dir.path().join("export_images")).unwrap(), "keep this file");
}

#[test]
fn markdown_preserves_an_opening_thematic_break_and_visible_prose() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("book.md");
    let output = dir.path().join("book.epub");
    std::fs::write(
        &input,
        "---\n\nOpening paragraph.\n\n---\n\nClosing paragraph.",
    )
    .unwrap();
    convert_file(&input, &output, &Options::default()).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let text = std::io::read_to_string(archive.by_name("OEBPS/ch0001.xhtml").unwrap()).unwrap();
    assert!(text.contains("Opening paragraph."), "{text}");
    assert!(text.contains("Closing paragraph."), "{text}");
    assert_eq!(text.matches("<hr").count(), 2, "{text}");
}

#[test]
fn markdown_fragment_prefers_the_matching_anchor_in_its_own_chapter() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("book.md");
    let output = dir.path().join("book.epub");
    std::fs::write(
        &input,
        "# First\n\n<p id=\"entry\">First entry</p>\n\n# Second\n\n<p id=\"entry\">Second entry</p>\n\n[Local entry](#entry)\n",
    )
    .unwrap();
    convert_file(&input, &output, &Options::default()).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let text = std::io::read_to_string(archive.by_name("OEBPS/ch0002.xhtml").unwrap()).unwrap();
    assert!(text.contains(r##"href="#entry""##), "{text}");
    assert!(!text.contains("ch0001.xhtml#entry"), "{text}");
}

#[test]
fn markdown_preserves_unlabelled_definition_descriptions() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("book.md");
    let output = dir.path().join("book.epub");
    std::fs::write(
        &input,
        "# Notes\n\n<dl><dd>First description.</dd><dd>Second description.</dd></dl>\n\n<dl><dt>Term</dt><dd>Defined.</dd></dl>\n",
    )
    .unwrap();
    convert_file(&input, &output, &Options::default()).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let text = std::io::read_to_string(archive.by_name("OEBPS/ch0001.xhtml").unwrap()).unwrap();
    assert!(text.contains(r#"<dl><dt hidden="hidden"></dt><dd>First description.</dd><dd>Second description.</dd></dl>"#), "{text}");
    assert!(text.contains("<dl><dt>Term</dt><dd>Defined.</dd></dl>"), "{text}");
}

#[test]
fn markdown_keeps_mathml_and_moves_rdfa_to_xhtml() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("book.md");
    let output = dir.path().join("book.epub");
    std::fs::write(
        &input,
        r##"# Formulas

<p>The variables are <math xmlns="http://www.w3.org/1998/Math/MathML" about="#first" typeof="mw:Extension/math"><mi>x</mi></math><math xmlns="http://www.w3.org/1998/Math/MathML" about="#second"><mi>y</mi></math>.</p>
"##,
    )
    .unwrap();
    convert_file(&input, &output, &Options::default()).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let text = std::io::read_to_string(archive.by_name("OEBPS/ch0001.xhtml").unwrap()).unwrap();
    let doc = roxmltree::Document::parse_with_options(
        &text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .unwrap();
    let math: Vec<_> = doc.descendants().filter(|node| {
        node.has_tag_name(("http://www.w3.org/1998/Math/MathML", "math"))
    }).collect();
    assert_eq!(math.len(), 2);
    for (node, variable, subject) in [(math[0], "x", "#first"), (math[1], "y", "#second")] {
        assert_eq!(node.first_element_child().unwrap().text(), Some(variable));
        assert_eq!(node.attribute("about"), None);
        assert_eq!(node.attribute("typeof"), None);
        let wrapper = node.parent_element().unwrap();
        assert!(wrapper.has_tag_name(("http://www.w3.org/1999/xhtml", "span")));
        assert_eq!(wrapper.attribute("about"), Some(subject));
    }
    assert_eq!(math[0].parent_element().unwrap().attribute("typeof"), Some("mw:Extension/math"));
}

#[test]
fn pictures_whose_names_differ_only_by_case_are_both_exported() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("book.epub");
    let second = [PNG, b"second"].concat();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&input).unwrap());
    for (name, bytes) in [
        ("META-INF/container.xml", b"<container><rootfiles><rootfile full-path='b.opf'/></rootfiles></container>".as_slice()),
        ("b.opf", b"<package version='3.0'><metadata/><manifest><item id='a' href='a.xhtml' media-type='application/xhtml+xml'/><item id='x' href='x/Cover.png' media-type='image/png'/><item id='y' href='y/cover.png' media-type='image/png'/></manifest><spine><itemref idref='a'/></spine></package>"),
        ("a.xhtml", b"<html><body><p><img src='x/Cover.png' alt='one'/><img src='y/cover.png' alt='two'/></p></body></html>"),
        ("x/Cover.png", PNG),
        ("y/cover.png", &second),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
    let output = dir.path().join("50% Off #1.md");
    convert_file(&input, &output, &Options::default()).unwrap();
    let images = dir.path().join("50% Off #1_images");
    assert_eq!(std::fs::read(images.join("Cover.png")).unwrap(), PNG);
    assert_eq!(std::fs::read(images.join("1-cover.png")).unwrap(), second);
    let rebuilt = dir.path().join("rebuilt.epub");
    convert_file(&output, &rebuilt, &Options::default()).unwrap();
    assert_eq!(Book::open(&rebuilt).unwrap().image_count(), 2);
}

#[test]
fn front_matter_allows_yaml_blocks_but_prose_between_rules_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let (input, output) = (dir.path().join("book.md"), dir.path().join("book.epub"));
    let chapter = |markdown: &str| {
        std::fs::write(&input, markdown).unwrap();
        convert_file(&input, &output, &Options::default()).unwrap();
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
        let text = std::io::read_to_string(zip.by_name("OEBPS/ch0001.xhtml").unwrap()).unwrap();
        text
    };
    let text = chapter("---\ntitle: Kept\ndescription: |\n  Two lines\n  of text\ntags: [a,\n  b]\n---\n\nBody.\n");
    assert!(text.contains("Body.") && !text.contains("Two lines"), "{text}");
    assert_eq!(Book::open(&output).unwrap().title.as_deref(), Some("Kept"));
    for extra in ["date created: 2024-01-01", "作者: 王", "dc.date: 2024", "og/image: a.png", "\"quoted key\": x"] {
        let text = chapter(&format!("---\ntitle: Kept\nauthor: Ann\n{extra}\n---\n\nBody.\n"));
        assert!(text.contains("Body.") && !text.contains("Kept</h"), "{extra}: {text}");
        let book = Book::open(&output).unwrap();
        assert_eq!(book.title.as_deref(), Some("Kept"), "{extra}");
    }
    let text = chapter("---\n\nShe said: stay here.\n\n---\n\nBody.\n");
    assert!(text.contains("She said: stay here."), "{text}");
}

#[test]
fn many_self_closed_sections_are_not_mistaken_for_deep_nesting() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("book.epub");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&input).unwrap());
    let body: String = (0..3000).map(|i| format!("<p><section class='pb'/> text{i}</p>")).collect();
    let page = format!("<html><body>{body}</body></html>");
    for (name, text) in [
        ("META-INF/container.xml", "<container><rootfiles><rootfile full-path='b.opf'/></rootfiles></container>"),
        ("b.opf", "<package version='3.0'><metadata/><manifest><item id='a' href='a.xhtml' media-type='application/xhtml+xml'/></manifest><spine><itemref idref='a'/></spine></package>"),
        ("a.xhtml", page.as_str()),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let output = dir.path().join("book.md");
    convert_file(&input, &output, &Options::default()).unwrap();
    assert!(std::fs::read_to_string(&output).unwrap().contains("text2999"));
}

#[cfg(unix)]
#[test]
fn replacing_an_output_keeps_its_link_and_permissions() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    let (source, real, link) =
        (dir.path().join("book.md"), dir.path().join("real.epub"), dir.path().join("link.epub"));
    std::fs::write(&source, "# New").unwrap();
    std::fs::write(&real, "old").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
    symlink(&real, &link).unwrap();
    convert_file(&source, &link, &Options::default()).unwrap();
    assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(real.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(Book::open(&real).unwrap().title.as_deref(), Some("New"));
}
