//! The batch command: every input keeps its own output, whatever the names are.

use std::path::Path;
use std::process::{Command, Output};

fn batch(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pagemink")).arg("batch").arg(dir).args(args).output().unwrap()
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn title(path: &Path) -> String {
    pagemink::epub::Book::open(path).unwrap().title.unwrap()
}

#[test]
fn same_names_in_different_folders_stay_separate_even_when_only_case_differs() {
    let temp = tempfile::tempdir().unwrap();
    let (source, out) = (temp.path().join("in"), temp.path().join("out"));
    write(&source.join("one/Book.md"), "# First");
    write(&source.join("two/book.md"), "# Second");
    let result = batch(&source, &["--to", "epub", "--out", out.to_str().unwrap()]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(title(&out.join("one/Book.epub")), "First");
    assert_eq!(title(&out.join("two/book.epub")), "Second");
}

#[test]
fn two_formats_of_one_name_are_both_converted() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    write(&dir.join("Book.html"), "<title>From HTML</title><p>Text</p>");
    write(&dir.join("book.md"), "# From Markdown");
    write(&dir.join("other.md"), "# Other");
    let result = batch(dir, &["--to", "epub"]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(title(&dir.join("Book.epub")), "From HTML");
    assert_eq!(title(&dir.join("book (md).epub")), "From Markdown");
    assert_eq!(title(&dir.join("other.epub")), "Other");
    // Running again finds the same names and leaves them alone.
    let again = batch(dir, &["--to", "epub"]);
    assert!(String::from_utf8_lossy(&again.stdout).contains("0 converted, 3 skipped, 0 failed"), "{again:?}");
}

#[test]
fn a_hostile_book_fails_alone() {
    use std::io::Write;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let depth = 20_000;
    let chapter = format!("<html><body>{}deep{}</body></html>", "<div>".repeat(depth), "</div>".repeat(depth));
    let mut zip = zip::ZipWriter::new(std::fs::File::create(dir.join("bad.epub")).unwrap());
    for (name, text) in [
        ("META-INF/container.xml", "<container><rootfiles><rootfile full-path='b.opf'/></rootfiles></container>"),
        ("b.opf", "<package version='3.0'><metadata/><manifest><item id='a' href='a.xhtml' media-type='application/xhtml+xml'/></manifest><spine><itemref idref='a'/></spine></package>"),
        ("a.xhtml", &chapter),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    for name in ["a", "c", "d"] {
        write(&dir.join(format!("{name}.md")), "# Fine");
        pagemink::convert_file(&dir.join(format!("{name}.md")), &dir.join(format!("{name}.epub")), &Default::default()).unwrap();
        std::fs::remove_file(dir.join(format!("{name}.md"))).unwrap();
    }
    let result = batch(dir, &["--to", "md"]);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout).contains("3 converted, 0 skipped, 1 failed"), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("nested too deeply"), "{result:?}");
}

#[cfg(unix)]
#[test]
fn linked_folders_are_not_walked_and_outputs_get_ordinary_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let (source, out) = (temp.path().join("in"), temp.path().join("out"));
    write(&source.join("original/book.txt"), "Some text");
    std::os::unix::fs::symlink("original", source.join("alias")).unwrap();
    let result = batch(&source, &["--to", "epub", "--out", out.to_str().unwrap()]);
    assert!(result.status.success(), "{result:?}");
    assert!(!out.join("alias").exists());
    let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&out.join("original/book.epub")), mode(&source.join("original/book.txt")));
}

#[test]
fn names_that_differ_only_in_accent_encoding_do_not_overwrite_each_other() {
    let temp = tempfile::tempdir().unwrap();
    let (source, out) = (temp.path().join("in"), temp.path().join("out"));
    write(&source.join("Caf\u{e9}.txt"), "Plain text");
    write(&source.join("Cafe\u{301}.md"), "# Markdown");
    let result = batch(&source, &["--to", "epub", "--out", out.to_str().unwrap()]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 2);
}
