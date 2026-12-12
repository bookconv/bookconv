use bookconv::{convert_file, htmlbook, md2epub::Options};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use zip::{write::SimpleFileOptions, ZipWriter};

const ROOT: &str = "tests/fixtures/html-survey";
const MEMBERS: &[&str] = &[
    "index.html",
    "chapters/upper.html",
    "chapters/lower.html",
    "styles/survey.css",
    "illustrations/river.png",
];

#[test]
fn html_preserves_linked_chapters_navigation_metadata_and_local_resources() {
    let source = Path::new(ROOT).join("index.html");
    let book = htmlbook::read(&source, &Options::default()).unwrap();
    assert_eq!(book.title, "River survey");
    assert_eq!(book.authors, ["Mae Reed", "Ivo Gale"]);
    assert_eq!(
        book.metadata.description.as_deref(),
        Some("An illustrated survey of the river.")
    );
    assert_eq!(book.parts.len(), 3);
    let entries: Vec<_> = book
        .toc
        .iter()
        .map(|item| (item.label.as_str(), item.href.as_str(), item.depth))
        .collect();
    assert_eq!(
        entries,
        [
            ("Upper river", "part-2.xhtml#upper", 0),
            ("Bird count", "part-2.xhtml#bookconv-heading-1", 1),
            ("Lower river", "part-3.xhtml", 0),
        ]
    );
    let upper = &book.parts[1].xhtml;
    assert!(upper.contains("href=\"part-3.xhtml#shore\""));
    assert!(upper.contains("href=\"part-1.xhtml#survey\""));
    assert!(upper.contains("<th scope=\"col\">Count</th>"));
    assert!(upper.contains("<figcaption>River location</figcaption>"));
    assert!(upper.contains("<span>Remote illustration</span>"));
    assert!(!upper.contains("example.invalid"));
    assert!(!upper.contains("discard_script") && !upper.contains("discard_handler"));
    assert!(book.parts[2].xhtml.contains("<a>Inert link label</a>"));
    assert!(!book.parts[2].xhtml.contains("javascript:"));
    assert_eq!(book.styles.len(), 2);
    assert!(book.styles[0].content.contains("url(\"image-1.png\")"));
    assert!(book.styles[0].content.contains("color: #243234"));
    assert!(!book.styles[0].content.contains("example.invalid"));
    assert_eq!(book.resources.len(), 1);
    assert_eq!(
        book.resources[0].data,
        std::fs::read(Path::new(ROOT).join("illustrations/river.png")).unwrap()
    );
}

#[test]
fn htmlz_uses_the_same_documents_and_resolves_assets_inside_the_archive() {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "bookconv-htmlz-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir(&dir).unwrap();
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir = Scratch(dir);
    let archive = dir.0.join("survey.htmlz");
    let output = dir.0.join("survey.epub");
    let mut zip = ZipWriter::new(std::fs::File::create(&archive).unwrap());
    for name in MEMBERS {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&std::fs::read(Path::new(ROOT).join(name)).unwrap())
            .unwrap();
    }
    zip.finish().unwrap();
    let direct = htmlbook::read(&Path::new(ROOT).join("index.html"), &Options::default()).unwrap();
    let bundled = htmlbook::read(&archive, &Options::default()).unwrap();
    assert!(direct
        .parts
        .iter()
        .zip(&bundled.parts)
        .all(|(a, b)| a.xhtml == b.xhtml));
    assert_eq!(direct.resources[0].data, bundled.resources[0].data);
    convert_file(&archive, &output, &Options::default()).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
    assert!(zip.by_name("OEBPS/part-3.xhtml").is_ok());
    assert!(zip.by_name("OEBPS/style-1.css").is_ok());
}
