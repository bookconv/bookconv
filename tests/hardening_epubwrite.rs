use bookconv::epubwrite;
use bookconv::publication::{Part, Publication, PublicationMetadata, Resource, TocEntry};
use std::io::Read;
use std::path::Path;

fn part(name: &str) -> Part {
    Part {
        name: name.to_string(),
        xhtml: "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>T</title></head><body><p>text</p></body></html>".to_string(),
    }
}

fn entry(label: &str, href: &str, depth: usize) -> TocEntry {
    TocEntry {
        label: label.to_string(),
        href: href.to_string(),
        depth,
    }
}

fn image(name: &str, cover: bool) -> Resource {
    Resource {
        name: name.to_string(),
        media_type: "image/png",
        data: vec![0x89, b'P', b'N', b'G'],
        cover,
    }
}

fn book() -> Publication {
    Publication {
        title: "Title".to_string(),
        authors: vec!["Author".to_string()],
        language: "en".to_string(),
        identifier: None,
        metadata: PublicationMetadata::default(),
        parts: vec![part("part0001.xhtml"), part("part0002.xhtml")],
        styles: Vec::new(),
        resources: Vec::new(),
        toc: Vec::new(),
    }
}

fn member(path: &Path, name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    zip.by_name(name).unwrap().read_to_string(&mut text).unwrap();
    text
}

/// The nesting of the table of contents as `label(child child ...)`.
fn outline(nav: &str) -> String {
    fn list(ol: roxmltree::Node<'_, '_>, out: &mut String) {
        for li in ol.children().filter(|n| n.has_tag_name("li")) {
            let a = li.children().find(|n| n.has_tag_name("a")).unwrap();
            out.push_str(a.text().unwrap_or(""));
            if let Some(ol) = li.children().find(|n| n.has_tag_name("ol")) {
                out.push('(');
                list(ol, out);
                out.push(')');
            }
            out.push(' ');
        }
    }
    let nav = nav.replace("<!DOCTYPE html>", "");
    let tree = roxmltree::Document::parse(&nav).unwrap();
    let ol = tree
        .descendants()
        .find(|n| n.has_tag_name("nav"))
        .and_then(|n| n.children().find(|n| n.has_tag_name("ol")))
        .unwrap();
    let mut out = String::new();
    list(ol, &mut out);
    out.replace(" )", ")").trim().to_string()
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn control_characters_in_metadata_and_labels_keep_the_package_well_formed() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.epub");
    let mut book = book();
    book.title = "Ti\u{b}tle\u{0}".to_string();
    book.authors = vec!["Au\u{1}thor".to_string()];
    book.identifier = Some("id\u{1f}1".to_string());
    book.metadata = PublicationMetadata {
        translators: vec!["Tr\u{c}ans".to_string()],
        publisher: Some("Pub\u{ffff}lisher".to_string()),
        description: Some("De\u{fffe}scription".to_string()),
        subjects: vec!["Sub\u{8}ject".to_string()],
        page_progression: None,
    };
    book.toc = vec![
        entry("\u{1}First", "part0001.xhtml", 0),
        entry("\u{2}", "part0002.xhtml", 0),
    ];
    epubwrite::write(&book, &out).unwrap();

    let opf = member(&out, "OEBPS/content.opf");
    let nav = member(&out, "OEBPS/nav.xhtml").replace("<!DOCTYPE html>", "");
    let ncx = member(&out, "OEBPS/toc.ncx");
    for (name, text) in [("opf", &opf), ("nav", &nav), ("ncx", &ncx)] {
        if let Err(error) = roxmltree::Document::parse(text) {
            panic!("{name} is not well-formed: {error}");
        }
    }
    for kept in [
        "<dc:title>Title</dc:title>",
        "<dc:creator>Author</dc:creator>",
        "<dc:identifier>id1</dc:identifier>",
        ">Trans</dc:contributor>",
        "<dc:publisher>Publisher</dc:publisher>",
        "<dc:description>Description</dc:description>",
        "<dc:subject>Subject</dc:subject>",
    ] {
        assert!(opf.contains(kept), "{kept} missing from {opf}");
    }
    assert!(nav.contains(">First</a>"), "{nav}");
    assert!(!nav.contains("\"></a>"), "empty navigation label: {nav}");
    assert!(!ncx.contains("<text></text>"), "empty navigation label: {ncx}");
}

#[test]
fn a_title_of_only_control_characters_is_not_written_empty() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.epub");
    let mut book = book();
    book.title = "\u{1}\u{2}".to_string();
    epubwrite::write(&book, &out).unwrap();
    let opf = member(&out, "OEBPS/content.opf");
    roxmltree::Document::parse(&opf).unwrap();
    assert!(!opf.contains("<dc:title></dc:title>"), "{opf}");
}

#[test]
fn a_missing_toc_level_keeps_siblings_as_siblings() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.epub");
    let nest = |depths: &[usize]| {
        let mut book = book();
        book.toc = depths
            .iter()
            .enumerate()
            .map(|(i, &depth)| entry(&format!("e{i}"), "part0001.xhtml", depth))
            .collect();
        epubwrite::write(&book, &out).unwrap();
        let ncx = member(&out, "OEBPS/toc.ncx");
        roxmltree::Document::parse(&ncx).unwrap();
        outline(&member(&out, "OEBPS/nav.xhtml"))
    };
    assert_eq!(nest(&[0, 2, 2]), "e0(e1 e2)");
    assert_eq!(nest(&[1, 1, 0]), "e0 e1 e2");
    assert_eq!(nest(&[0, 2, 3, 2, 0]), "e0(e1(e2) e3) e4");
    assert_eq!(nest(&[0, 1, 2, 1, 0, 1]), "e0(e1(e2) e3) e4(e5)");
    assert_eq!(nest(&[usize::MAX, 5, usize::MAX]), "e0 e1(e2)");
}

#[test]
fn unsafe_file_names_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let inner = dir.path().join("inner");
    std::fs::create_dir(&inner).unwrap();
    let out = inner.join("out.epub");
    for name in [
        "../evil.xhtml",
        "a/../../evil.xhtml",
        "/abs.xhtml",
        "a\\b.xhtml",
        "a//b.xhtml",
        "./a.xhtml",
        "",
        "a\u{0}b.xhtml",
        "C:evil.xhtml",
    ] {
        let mut book = book();
        book.parts[1].name = name.to_string();
        assert!(epubwrite::write(&book, &out).is_err(), "part {name:?} accepted");
        let mut book = book_with_resource(name);
        book.resources[0].name = name.to_string();
        assert!(epubwrite::write(&book, &out).is_err(), "resource {name:?} accepted");
        assert_eq!(files(&inner), Vec::<String>::new(), "after {name:?}");
    }
    assert_eq!(files(dir.path()), ["inner"]);
}

fn book_with_resource(name: &str) -> Publication {
    let mut book = book();
    book.resources.push(image(name, false));
    book
}

#[test]
fn duplicate_and_reserved_names_fail_without_leaving_an_output() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.epub");

    let mut same_resource = book();
    same_resource.resources = vec![image("images/a.png", false), image("images/a.png", false)];
    let mut same_part = book();
    same_part.parts[1].name = "part0001.xhtml".to_string();
    let mut part_and_resource = book();
    part_and_resource.resources = vec![image("part0001.xhtml", false)];
    let mut nav = book();
    nav.parts[1].name = "nav.xhtml".to_string();
    let mut ncx = book();
    ncx.resources = vec![image("toc.ncx", false)];
    let mut opf = book();
    opf.resources = vec![image("content.opf", false)];

    for (what, book) in [
        ("same resource twice", same_resource),
        ("same part twice", same_part),
        ("part and resource", part_and_resource),
        ("nav.xhtml", nav),
        ("toc.ncx", ncx),
        ("content.opf", opf),
    ] {
        assert!(epubwrite::write(&book, &out).is_err(), "{what} accepted");
        assert_eq!(files(dir.path()), Vec::<String>::new(), "{what} left files behind");
    }
}

#[test]
fn a_failed_write_keeps_the_previous_output() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.epub");
    std::fs::write(&out, b"previous good book").unwrap();
    let mut book = book();
    book.resources = vec![image("images/a.png", false), image("images/a.png", false)];
    assert!(epubwrite::write(&book, &out).is_err());
    assert_eq!(std::fs::read(&out).unwrap(), b"previous good book");
    assert_eq!(files(dir.path()), ["out.epub"]);
}

#[test]
fn the_output_is_replaced_in_one_step_not_rewritten_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.epub");
    let old = dir.path().join("old.epub");
    std::fs::write(&out, b"previous good book").unwrap();
    std::fs::hard_link(&out, &old).unwrap();
    epubwrite::write(&book(), &out).unwrap();
    assert_eq!(
        std::fs::read(&old).unwrap(),
        b"previous good book",
        "the existing file was truncated and rewritten in place"
    );
    assert!(member(&out, "OEBPS/content.opf").contains("<dc:title>Title</dc:title>"));
    assert_eq!(files(dir.path()), ["old.epub", "out.epub"]);
}

#[cfg(unix)]
#[test]
fn a_new_output_gets_ordinary_file_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.epub");
    let plain = dir.path().join("plain");
    std::fs::write(&plain, b"x").unwrap();
    epubwrite::write(&book(), &out).unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&out), mode(&plain));
}

#[cfg(unix)]
#[test]
fn a_new_kepub_gets_ordinary_file_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("book.epub");
    let kepub = dir.path().join("book.kepub.epub");
    epubwrite::write(&book(), &epub).unwrap();
    bookconv::convert_file(&epub, &kepub, &Default::default()).unwrap();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&kepub), mode(&epub));
    assert_eq!(files(dir.path()), ["book.epub", "book.kepub.epub"]);
}

#[test]
fn only_one_resource_is_declared_as_the_cover_image() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.epub");
    let mut book = book();
    book.resources = vec![
        image("images/a.png", false),
        image("images/b.png", true),
        image("images/c.png", true),
    ];
    epubwrite::write(&book, &out).unwrap();
    let opf = member(&out, "OEBPS/content.opf");
    assert_eq!(opf.matches("cover-image").count(), 1, "{opf}");
    assert!(opf.contains("href=\"images/b.png\" media-type=\"image/png\" properties=\"cover-image\""));
}
