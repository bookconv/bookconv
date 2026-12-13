//! Folder conversion through the command line.

use std::fs;
use std::process::Command;

fn batch(dir: &std::path::Path, extra: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_bookconv"))
        .arg("batch")
        .arg(dir)
        .args(["--to", "epub"])
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn two_sources_with_one_output_name_do_not_overwrite_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let (one, two, out) = (dir.path().join("one"), dir.path().join("two"), dir.path().join("out"));
    fs::create_dir_all(&one).unwrap();
    fs::create_dir_all(&two).unwrap();
    fs::write(one.join("book.md"), "# One\n\nfirst words\n").unwrap();
    fs::write(two.join("Book.md"), "# Two\n\nsecond words\n").unwrap();
    fs::write(one.join("book.txt"), "third words\n").unwrap();

    let run = batch(dir.path(), &["--out", out.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(!run.status.success(), "a clash must not be reported as success");
    assert_eq!(stderr.matches("already taken by").count(), 2, "{stderr}");
    assert!(String::from_utf8_lossy(&run.stdout).contains("1 converted, 0 skipped, 2 failed"));

    // Exactly one book was written, and it is the first source.
    let written: Vec<_> = fs::read_dir(&out).unwrap().map(|e| e.unwrap().path()).collect();
    assert_eq!(written.len(), 1, "{written:?}");
    let info = Command::new(env!("CARGO_BIN_EXE_bookconv")).arg("info").arg(&written[0]).output().unwrap();
    assert!(String::from_utf8_lossy(&info.stdout).contains("One"), "{info:?}");
}

#[test]
fn a_failed_conversion_leaves_no_output_for_the_next_run_to_skip() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("broken.docx"), b"this is not a Word document").unwrap();
    let first = batch(dir.path(), &[]);
    assert!(!first.status.success());
    assert!(!dir.path().join("broken.epub").exists());
    let second = batch(dir.path(), &[]);
    assert!(String::from_utf8_lossy(&second.stdout).contains("0 converted, 0 skipped, 1 failed"), "{second:?}");
}

#[cfg(unix)]
#[test]
fn a_folder_link_back_up_the_tree_is_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let books = dir.path().join("books");
    fs::create_dir_all(&books).unwrap();
    fs::write(books.join("a.md"), "# A\n\ntext\n").unwrap();
    std::os::unix::fs::symlink(&books, books.join("again")).unwrap();
    let run = batch(&books, &[]);
    assert!(run.status.success(), "{run:?}");
    assert!(String::from_utf8_lossy(&run.stdout).contains("1 converted, 0 skipped, 0 failed"));
}
