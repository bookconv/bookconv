use bookconv::{convert_file, epub::Book, md2epub::Options};
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

#[test]
fn docx_preserves_structure_notes_images_and_metadata() {
    let original = Path::new("tests/fixtures/field-journal.docx");
    let output = std::env::temp_dir().join(format!("bookconv-docx-{}.epub", std::process::id()));
    convert_file(original, &output, &Options::default()).unwrap();
    let book = Book::open(&output).unwrap();
    assert_eq!(book.title.as_deref(), Some("Field journal"));
    assert_eq!(book.authors, ["A. Reader"]);
    assert_eq!(book.language.as_deref(), Some("en-GB"));
    assert_eq!(book.image_count(), 1);

    let mut zip = ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
    let mut body = String::new();
    zip.by_name("OEBPS/document.xhtml")
        .unwrap()
        .read_to_string(&mut body)
        .unwrap();
    for expected in [
        "<strong><em>important</em></strong>",
        "<ol start=\"3\">",
        "<ul>",
        "<thead>",
        "<td colspan=\"2\">",
        "<td rowspan=\"2\">",
        "href=\"#bookmark-1\"",
        "href=\"https://example.org/reference\"",
        "href=\"https://example.org/source\"",
        "href=\"#note-1-ref-2\"",
        "epub:type=\"footnote\" id=\"note-1\"",
        "Raw data were checked twice.",
        "Revised.",
        "alt=\"Sample diagram\"",
    ] {
        assert!(body.contains(expected), "missing {expected} in {body}");
    }
    assert!(!body.contains("Removed draft text"));
    let mut nav = String::new();
    zip.by_name("OEBPS/nav.xhtml")
        .unwrap()
        .read_to_string(&mut nav)
        .unwrap();
    let doc = roxmltree::Document::parse_with_options(
        &nav,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .unwrap();
    let headings: Vec<_> = doc
        .descendants()
        .filter(|n| n.has_tag_name(("http://www.w3.org/1999/xhtml", "a")))
        .map(|node| {
            (
                node.text().unwrap(),
                node.ancestors()
                    .filter(|parent| parent.tag_name().name() == "ol")
                    .count(),
            )
        })
        .collect();
    assert_eq!(
        headings,
        [("Field Notes", 1), ("Results", 2), ("Discussion", 2)]
    );
    drop(zip);
    drop(book);
    std::fs::remove_file(output).unwrap();
}
