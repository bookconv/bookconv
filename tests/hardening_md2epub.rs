use bookconv::md2epub::{convert, Options, Stats};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

// Smallest valid PNG (1x1).
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

type Files = HashMap<String, Vec<u8>>;

fn build_with(base: &Path, md: &str, opts: &Options) -> anyhow::Result<(Stats, Files)> {
    let out = tempfile::Builder::new().suffix(".epub").tempfile()?;
    let stats = convert(md, base, "fallback", opts, out.path())?;
    let mut zip = zip::ZipArchive::new(std::fs::File::open(out.path())?)?;
    let mut files = Files::new();
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        files.insert(entry.name().to_string(), bytes);
    }
    Ok((stats, files))
}

fn build(base: &Path, md: &str) -> anyhow::Result<(Stats, Files)> {
    build_with(base, md, &Options::default())
}

fn text(files: &Files, name: &str) -> String {
    String::from_utf8(files[name].clone()).unwrap()
}

fn images(files: &Files) -> Vec<&String> {
    files.keys().filter(|name| name.starts_with("OEBPS/images/")).collect()
}

#[test]
fn images_outside_the_markdown_folder_are_not_read() {
    let root = tempfile::tempdir().unwrap();
    let book = root.path().join("book");
    let outside = root.path().join("outside");
    std::fs::create_dir_all(book.join("sub")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("private.png"), PNG).unwrap();
    std::fs::write(book.join("sub/inside.png"), PNG).unwrap();

    let absolute = outside.join("private.png");
    let md = format!(
        "# One\n\n![a]({})\n\n![b](../outside/private.png)\n\n![c](%2e%2e/outside/private.png)\n\n\
![d](sub/../../outside/private.png)\n\n![ok](sub/../sub/inside.png)\n",
        absolute.display()
    );
    let (stats, files) = build(&book, &md).unwrap();
    assert_eq!(stats.images, 1, "only the image inside the folder is packaged");
    assert_eq!(images(&files).len(), 1);
    assert_eq!(stats.missing_images.len(), 4, "{:?}", stats.missing_images);
}

#[cfg(unix)]
#[test]
fn image_symlink_leaving_the_markdown_folder_is_not_followed() {
    let root = tempfile::tempdir().unwrap();
    let book = root.path().join("book");
    let outside = root.path().join("outside");
    std::fs::create_dir_all(&book).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("private.png"), PNG).unwrap();
    std::fs::write(book.join("real.png"), PNG).unwrap();
    std::os::unix::fs::symlink(outside.join("private.png"), book.join("escape.png")).unwrap();
    std::os::unix::fs::symlink(&outside, book.join("dir")).unwrap();
    std::os::unix::fs::symlink(book.join("real.png"), book.join("alias.png")).unwrap();

    let md = "# One\n\n![a](escape.png)\n\n![b](dir/private.png)\n\n![ok](alias.png)\n";
    let (stats, files) = build(&book, md).unwrap();
    assert_eq!(stats.images, 1, "a link that stays inside the folder still works");
    assert_eq!(images(&files).len(), 1);
    assert_eq!(stats.missing_images, ["dir/private.png", "escape.png"]);
}

#[test]
fn image_type_comes_from_content_not_from_the_extension() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("fake.png"), "password=hunter2, not a png\n").unwrap();
    std::fs::write(dir.path().join("notes.txt"), "notes that mention <svg in passing\n").unwrap();
    std::fs::write(dir.path().join("photo.png"), b"\xff\xd8\xff\xe0\x00\x10JFIF\x00").unwrap();
    std::fs::write(
        dir.path().join("drawing.svg"),
        "<?xml version=\"1.0\"?>\n<!-- made by hand -->\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
    )
    .unwrap();

    let md = "# One\n\n![a](fake.png)\n\n![b](notes.txt)\n\n![c](photo.png)\n\n![d](drawing.svg)\n";
    let (stats, files) = build(dir.path(), md).unwrap();
    assert_eq!(stats.missing_images, ["fake.png", "notes.txt"]);
    let mut names = images(&files);
    names.sort();
    assert_eq!(names, ["OEBPS/images/img0001.jpg", "OEBPS/images/img0002.svg"]);
    let opf = text(&files, "OEBPS/content.opf");
    assert!(opf.contains("href=\"images/img0001.jpg\" media-type=\"image/jpeg\""), "{opf}");
    assert!(!files.values().any(|bytes| bytes.windows(7).any(|w| w == b"hunter2")));
}

#[test]
fn oversized_image_is_an_error_and_is_not_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let file = std::fs::File::create(dir.path().join("huge.png")).unwrap();
    std::io::Write::write_all(&mut &file, PNG).unwrap();
    file.set_len(64 * 1024 * 1024 + 1).unwrap();
    drop(file);

    let error = build(dir.path(), "# One\n\n![a](huge.png)\n").err().expect("must be refused");
    assert!(error.to_string().contains("larger than 64 MiB"), "{error}");
}

#[cfg(unix)]
#[test]
fn fifo_named_as_image_does_not_block_the_conversion() {
    let dir = tempfile::tempdir().unwrap();
    let made = std::process::Command::new("mkfifo")
        .arg(dir.path().join("pipe.png"))
        .status()
        .unwrap();
    assert!(made.success());
    std::fs::write(dir.path().join("book.md"), "# One\n\n![a](pipe.png)\n\ntext\n").unwrap();

    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_bookconv"))
        .arg("convert")
        .arg(dir.path().join("book.md"))
        .arg(dir.path().join("book.epub"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > std::time::Duration::from_secs(10) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("conversion blocked on a FIFO");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert!(status.success());
    assert!(dir.path().join("book.epub").exists());
}

#[test]
fn deep_nesting_is_an_error_not_a_stack_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let depth = 100_000;
    let hostile = [
        format!("# One\n\n{} x\n", ">".repeat(depth)),
        format!("# One\n\n{}x{}\n", "<div>".repeat(depth), "</div>".repeat(depth)),
        format!("# One\n\n{}x\n", "<div>".repeat(depth)),
        format!("# One\n\n{}x{}\n", "<b>".repeat(depth), "</b>".repeat(depth)),
        format!("# One\n\n<center>x</center>{}x\n", "<div/>".repeat(depth)),
        format!("# One\n\n<div>\n{}x\n</div>\n", "<br>".repeat(depth)),
    ];
    for md in &hostile[..5] {
        let error = build(dir.path(), md).err().expect("must be refused");
        assert!(error.to_string().contains("levels deep"), "{error}");
    }
    let (_, files) = build(dir.path(), &hostile[5]).unwrap();
    assert!(text(&files, "OEBPS/ch0001.xhtml").matches("<br").count() >= depth);

    let fine = format!("# One\n\n{} quoted\n\n{}x\n", ">".repeat(60), "<div>".repeat(200));
    let (_, files) = build(dir.path(), &fine).unwrap();
    let page = text(&files, "OEBPS/ch0001.xhtml");
    assert_eq!(page.matches("<blockquote>").count(), 60);
    assert_eq!(page.matches("<div>").count(), 200);
}

#[test]
fn leading_thematic_break_does_not_swallow_the_text_below_it() {
    let dir = tempfile::tempdir().unwrap();
    for md in [
        "---\n\nIntro paragraph that matters: really.\n\n---\n\n# One\n\nBody\n",
        "---\nIntro paragraph that matters, under a rule.\n\n---\n\n# One\n\nBody\n",
    ] {
        let (_, files) = build(dir.path(), md).unwrap();
        let book: String = files
            .keys()
            .filter(|name| name.contains("/ch"))
            .map(|name| text(&files, name))
            .collect();
        assert!(book.contains("Intro paragraph that matters"), "{md:?} lost its opening");
        assert!(book.contains("Body"));
    }

    let md = "---\n# written by hand\ntitle: Real Title\ndescription: >\n  folded text\n\nauthor:\n  - Ann\n  - Bob\n---\n\n# One\n\nBody\n";
    let (_, files) = build(dir.path(), md).unwrap();
    let opf = text(&files, "OEBPS/content.opf");
    assert!(opf.contains("<dc:title>Real Title</dc:title>"), "{opf}");
    assert!(opf.contains("<dc:creator>Ann</dc:creator>\n<dc:creator>Bob</dc:creator>"), "{opf}");
    assert!(!text(&files, "OEBPS/ch0001.xhtml").contains("folded text"));
}

#[test]
fn link_to_an_id_in_its_own_chapter_stays_in_that_chapter() {
    let dir = tempfile::tempdir().unwrap();
    let md = "# One\n\nText[^1].\n\n<a id=\"top\"></a>\n\n[^1]: First chapter note.\n\n\
# Two\n\nText[^1]. See <a href=\"#top\">top</a> and <a href=\"#only-one\">one</a>.\n\n\
<a id=\"top\"></a>\n\n[^1]: Second chapter note.\n\n# Three\n\n<a id=\"only-three\"></a>\n";
    let md = md.replace("First chapter note.", "First chapter note. <a id=\"only-one\"></a>");
    let (_, files) = build(dir.path(), &md).unwrap();
    let two = text(&files, "OEBPS/ch0002.xhtml");
    assert!(two.contains("Second chapter note."));
    assert!(two.contains("<a href=\"#1\">1</a>"), "{two}");
    assert!(two.contains("<a href=\"#top\">top</a>"), "{two}");
    assert!(two.contains("<a href=\"ch0001.xhtml#only-one\">one</a>"), "{two}");
}

#[test]
fn front_matter_keeps_apostrophes_and_drops_empty_values() {
    let dir = tempfile::tempdir().unwrap();
    let md = "---\ntitle: Rock 'n'\nauthor: \"\"\nlanguage: ''\ntranslator:\n  - \"\"\n  - 'O''Brien'\n---\n\n# One\n\nx\n";
    let (_, files) = build(dir.path(), md).unwrap();
    let opf = text(&files, "OEBPS/content.opf");
    assert!(opf.contains("<dc:title>Rock 'n'</dc:title>"), "{opf}");
    assert!(opf.contains("<dc:language>en</dc:language>") && opf.contains("xml:lang=\"en\""), "{opf}");
    assert!(!opf.contains("<dc:creator>"), "{opf}");
    assert_eq!(opf.matches("<dc:contributor").count(), 1, "{opf}");
    assert!(opf.contains(">O'Brien</dc:contributor>"), "{opf}");

    let md = "---\ntitle: \"\"\n---\n\n## A\n\nx\n\n## B\n\ny\n";
    let (_, files) = build(dir.path(), md).unwrap();
    assert!(text(&files, "OEBPS/content.opf").contains("<dc:title>fallback</dc:title>"));
}

#[test]
fn empty_command_line_metadata_falls_back() {
    let dir = tempfile::tempdir().unwrap();
    let opts = Options {
        title: Some(String::new()),
        author: Some(" ".to_string()),
        language: Some(String::new()),
    };
    let md = "---\nauthor: Ann\nlanguage: fr\n---\n\n# Heading Title\n\nx\n";
    let (_, files) = build_with(dir.path(), md, &opts).unwrap();
    let opf = text(&files, "OEBPS/content.opf");
    assert!(opf.contains("<dc:title>Heading Title</dc:title>"), "{opf}");
    assert!(opf.contains("<dc:creator>Ann</dc:creator>"), "{opf}");
    assert!(opf.contains("<dc:language>fr</dc:language>"), "{opf}");
}
