use std::fs;
use std::process::Command;

#[test]
fn batch_keeps_separate_books_with_the_same_name_in_subfolders() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    let output = temp.path().join("output");
    for folder in ["first", "second"] {
        fs::create_dir_all(source.join(folder)).unwrap();
        fs::write(
            source.join(folder).join("book.md"),
            format!("# {folder}\n\nExample"),
        )
        .unwrap();
    }

    let result = Command::new(env!("CARGO_BIN_EXE_bookconv"))
        .arg("batch")
        .arg(source)
        .args(["--to", "epub", "--out"])
        .arg(&output)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    for folder in ["first", "second"] {
        let book = bookconv::epub::Book::open(&output.join(folder).join("book.epub")).unwrap();
        assert_eq!(book.title.as_deref(), Some(folder));
    }
}

#[test]
fn batch_rejects_ambiguous_output_before_writing_with_force() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path();
    fs::write(source.join("same.md"), "# Markdown").unwrap();
    fs::write(source.join("same.txt"), "Plain text").unwrap();
    fs::write(source.join("same.epub"), "keep existing output").unwrap();

    let result = Command::new(env!("CARGO_BIN_EXE_bookconv"))
        .arg("batch")
        .arg(source)
        .args(["--to", "epub", "--force"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("batch output collision"));
    assert_eq!(
        fs::read_to_string(source.join("same.epub")).unwrap(),
        "keep existing output"
    );
}

#[cfg(unix)]
#[test]
fn batch_does_not_walk_directory_aliases() {
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("books");
    let output = temp.path().join("output");
    fs::create_dir_all(input.join("original")).unwrap();
    fs::write(input.join("original/book.md"), "# Book").unwrap();
    std::os::unix::fs::symlink("original", input.join("alias")).unwrap();

    let result = Command::new(env!("CARGO_BIN_EXE_bookconv"))
        .arg("batch")
        .arg(input)
        .args(["--to", "epub", "--out"])
        .arg(&output)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(output.join("original/book.epub").is_file());
    assert!(!output.join("alias").exists());
}
