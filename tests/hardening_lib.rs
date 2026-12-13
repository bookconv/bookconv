use bookconv::publication::{Part, Publication, TocEntry};
use bookconv::{convert_file, md2epub::Options};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The binary under test. `BOOKCONV_TEST_BIN` lets the same tests run against another build.
fn bin() -> PathBuf {
    std::env::var_os("BOOKCONV_TEST_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_bookconv")))
}

fn convert(input: &Path, output: &Path) -> std::process::Output {
    Command::new(bin()).arg("convert").arg(input).arg(output).output().unwrap()
}

fn epub(path: &Path, manifest: &str, body: &str, files: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let stored = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored);
    let mut add = |name: &str, bytes: &[u8]| {
        zip.start_file(name, stored).unwrap();
        zip.write_all(bytes).unwrap();
    };
    add("mimetype", b"application/epub+zip");
    add(
        "META-INF/container.xml",
        br#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/c.opf"/></rootfiles></container>"#,
    );
    add(
        "OEBPS/c.opf",
        format!(
            r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>T</dc:title></metadata><manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/>{manifest}</manifest><spine><itemref idref="c"/></spine></package>"#
        )
        .as_bytes(),
    );
    add(
        "OEBPS/c.xhtml",
        format!(r#"<html xmlns="http://www.w3.org/1999/xhtml"><body>{body}</body></html>"#).as_bytes(),
    );
    for (name, bytes) in files {
        add(&format!("OEBPS/{name}"), bytes);
    }
    zip.finish().unwrap();
}

fn zip_text(path: &Path, name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    zip.by_name(name).unwrap().read_to_string(&mut text).unwrap();
    text
}

fn xml_names(path: &Path) -> Vec<String> {
    let zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    zip.file_names()
        .filter(|name| [".opf", ".ncx", ".xhtml"].iter().any(|ext| name.ends_with(ext)))
        .map(str::to_string)
        .collect()
}

fn assert_well_formed(path: &Path) {
    let names = xml_names(path);
    assert!(names.iter().any(|name| name.ends_with(".opf")));
    for name in names {
        let text = zip_text(path, &name);
        let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
        if let Err(error) = roxmltree::Document::parse_with_options(&text, options) {
            panic!("{name} is not well-formed: {error}");
        }
    }
}

/// Every file the conversion wrote under the image folder, as (name, bytes).
fn written_images(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .map(|entry| {
            let entry = entry.unwrap();
            (entry.file_name().to_string_lossy().into_owned(), std::fs::read(entry.path()).unwrap())
        })
        .collect()
}

fn kindle_book(dir: &Path, stem: &str, marker: &str) -> PathBuf {
    let md = dir.join(format!("{stem}.md"));
    let epub = dir.join(format!("{stem}.epub"));
    let azw3 = dir.join(format!("{stem}.azw3"));
    std::fs::write(&md, format!("# Book {marker}\n\nText of {marker}.\n")).unwrap();
    convert_file(&md, &epub, &Options::default()).unwrap();
    convert_file(&epub, &azw3, &Options::default()).unwrap();
    azw3
}

#[test]
fn xml_escape_drops_characters_forbidden_in_xml() {
    let escaped = bookconv::util::xml_escape("a\u{0}b\u{1}c\u{8}d\u{b}e\u{c}f\u{e}g\u{1f}h\u{fffe}i\u{ffff}j");
    assert_eq!(escaped, "abcdefghij");
    assert_eq!(
        bookconv::util::xml_escape("tab\there\nline\r <&>\" \u{fffd} \u{10000} é"),
        "tab\there\nline\r &lt;&amp;&gt;&quot; \u{fffd} \u{10000} é"
    );
}

#[test]
fn markdown_title_with_control_characters_gives_well_formed_epub() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("ctl.md");
    let output = dir.path().join("ctl.epub");
    std::fs::write(&source, "---\ntitle: \"Bad\u{b}Title \u{1} x\"\n---\n\n# One\u{c}\n\nhello\n").unwrap();
    assert!(convert(&source, &output).status.success());
    assert_well_formed(&output);

    let back = dir.path().join("back.md");
    let read = convert(&output, &back);
    assert!(read.status.success(), "{}", String::from_utf8_lossy(&read.stderr));
    assert!(std::fs::read_to_string(&back).unwrap().contains("hello"));
}

#[test]
fn publication_metadata_with_control_characters_gives_well_formed_epub() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("book.epub");
    let book = Publication {
        title: "Ti\u{c}tle\u{0}\u{ffff}".to_string(),
        authors: vec!["Au\u{1}thor".to_string()],
        language: "en".to_string(),
        identifier: Some("id\u{b}1".to_string()),
        metadata: Default::default(),
        parts: vec![Part {
            name: "part0001.xhtml".to_string(),
            xhtml: r#"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title></head><body><p>text</p></body></html>"#.to_string(),
        }],
        styles: Vec::new(),
        resources: Vec::new(),
        toc: vec![TocEntry {
            label: "Chap\u{1f}ter\u{fffe}".to_string(),
            href: "part0001.xhtml".to_string(),
            depth: 0,
        }],
    };
    bookconv::epubwrite::write(&book, &output).unwrap();
    assert_well_formed(&output);
}

#[test]
fn images_with_colliding_generated_names_are_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("coll.epub");
    epub(
        &source,
        r#"<item id="i0" href="a/x.png" media-type="image/png"/><item id="i1" href="d/2-x.png" media-type="image/png"/><item id="i2" href="b/x.png" media-type="image/png"/>"#,
        r#"<p>one <img src="a/x.png"/></p><p>two <img src="d/2-x.png"/></p><p>three <img src="b/x.png"/></p>"#,
        &[("a/x.png", b"AAAA"), ("d/2-x.png", b"BBBB"), ("b/x.png", b"CCCC")],
    );
    let output = dir.path().join("out.md");
    // Either every picture survives under its own name or the conversion fails; never a silent loss.
    if convert(&source, &output).status.success() {
        let mut contents: Vec<_> =
            written_images(&dir.path().join("out_images")).into_iter().map(|(_, bytes)| bytes).collect();
        contents.sort();
        assert_eq!(contents, vec![b"AAAA".to_vec(), b"BBBB".to_vec(), b"CCCC".to_vec()]);
    }
}

#[test]
fn images_whose_names_differ_only_in_case_are_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("case.epub");
    epub(
        &source,
        r#"<item id="i0" href="a/Fig.png" media-type="image/png"/><item id="i1" href="b/fig.png" media-type="image/png"/>"#,
        r#"<p><img src="a/Fig.png"/></p><p><img src="b/fig.png"/></p>"#,
        &[("a/Fig.png", b"AAAA"), ("b/fig.png", b"BBBB")],
    );
    let output = dir.path().join("out.md");
    if convert(&source, &output).status.success() {
        let images = written_images(&dir.path().join("out_images"));
        let mut names: Vec<_> = images.iter().map(|(name, _)| name.to_lowercase()).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 2, "names must stay distinct on case-insensitive file systems");
        let mut contents: Vec<_> = images.into_iter().map(|(_, bytes)| bytes).collect();
        contents.sort();
        assert_eq!(contents, vec![b"AAAA".to_vec(), b"BBBB".to_vec()]);
    }
}

#[test]
fn image_names_with_a_backslash_are_never_written() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("bs.epub");
    epub(
        &source,
        r#"<item id="i0" href="a/..\..\esc.png" media-type="image/png"/>"#,
        r#"<p><img src="a/..%5C..%5Cesc.png"/></p>"#,
        &[("a/..\\..\\esc.png", b"AAAA")],
    );
    let nested = dir.path().join("one").join("two");
    std::fs::create_dir_all(&nested).unwrap();
    assert!(convert(&source, &nested.join("out.md")).status.code().is_some());
    for (name, _) in written_images(&nested.join("out_images")) {
        assert!(!name.contains('\\'), "wrote an image named {name:?}");
    }
    assert!(!dir.path().join("esc.png").exists() && !nested.join("esc.png").exists());
}

#[test]
fn parallel_kindle_to_markdown_conversions_do_not_share_a_temporary_file() {
    const WORKERS: usize = 12;
    const ROUNDS: usize = 25;
    let dir = tempfile::tempdir().unwrap();
    let books: Vec<PathBuf> = (0..WORKERS)
        .map(|i| kindle_book(dir.path(), &format!("book{i}"), &format!("marker{i}x")))
        .collect();
    let barrier = std::sync::Barrier::new(WORKERS);
    std::thread::scope(|scope| {
        for (i, book) in books.iter().enumerate() {
            let (barrier, dir) = (&barrier, dir.path());
            scope.spawn(move || {
                for round in 0..ROUNDS {
                    barrier.wait();
                    let output = dir.join(format!("out{i}-{round}.md"));
                    convert_file(book, &output, &Options::default())
                        .unwrap_or_else(|error| panic!("worker {i} round {round}: {error:#}"));
                    let text = std::fs::read_to_string(&output).unwrap();
                    assert!(text.contains(&format!("marker{i}x")), "worker {i} got another book: {text}");
                }
            });
        }
    });
}

#[cfg(unix)]
#[test]
fn temporary_epub_is_removed_when_writing_it_fails() {
    let dir = tempfile::tempdir().unwrap();
    let book = kindle_book(dir.path(), "book", "marker");
    let temp = dir.path().join("tmp");
    std::fs::create_dir(&temp).unwrap();
    // A 512-byte file size limit makes the write of the intermediate EPUB fail part way.
    let output = Command::new("sh")
        .arg("-c")
        .arg(r#"trap '' XFSZ; ulimit -f 1; exec "$0" convert "$1" "$2""#)
        .arg(bin())
        .arg(&book)
        .arg(dir.path().join("out.md"))
        .env("TMPDIR", &temp)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", String::from_utf8_lossy(&output.stderr));
    let left: Vec<_> = std::fs::read_dir(&temp).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert!(left.is_empty(), "left behind in the temporary folder: {left:?}");
}

fn deeply_nested_markdown() -> String {
    format!("# T\n\n{} x\n", ">".repeat(20_000))
}

#[test]
fn deeply_nested_markdown_does_not_abort_the_process() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("deep.md");
    std::fs::write(&source, deeply_nested_markdown()).unwrap();
    let output = convert(&source, &dir.path().join("deep.epub"));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(matches!(output.status.code(), Some(0 | 1)), "killed: {:?} {stderr}", output.status);
    assert!(!stderr.contains("overflowed its stack"), "{stderr}");
    if output.status.success() {
        assert_well_formed(&dir.path().join("deep.epub"));
    } else {
        assert!(stderr.contains("error:"), "{stderr}");
    }
}

#[test]
fn deeply_nested_file_does_not_kill_a_batch() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("in");
    let out = dir.path().join("out");
    std::fs::create_dir(&input).unwrap();
    std::fs::write(input.join("deep.md"), deeply_nested_markdown()).unwrap();
    for i in 0..4 {
        std::fs::write(input.join(format!("good{i}.md")), format!("# Good {i}\n\nfine\n")).unwrap();
    }
    let output = Command::new(bin())
        .arg("batch")
        .arg(&input)
        .args(["--to", "epub", "--out"])
        .arg(&out)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.code().is_some(), "batch was killed: {:?} {stderr}", output.status);
    assert!(!stderr.contains("overflowed its stack"), "{stderr}");
    for i in 0..4 {
        assert_well_formed(&out.join(format!("good{i}.epub")));
    }
}
