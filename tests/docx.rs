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

#[test]
fn equations_keep_math_structure_in_the_epub_package() {
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    let dir = tempfile::tempdir().unwrap();
    let fixture = std::fs::read_to_string("tests/fixtures/docx-equations/document.xml").unwrap();
    for strict in [false, true] {
        let input = dir.path().join(format!("equations-{strict}.docx"));
        let output = dir.path().join(format!("equations-{strict}.epub"));
        let mut docx =
            ZipArchive::new(std::fs::File::open("tests/fixtures/field-journal.docx").unwrap())
                .unwrap();
        let mut writer = ZipWriter::new(std::fs::File::create(&input).unwrap());
        let source = if strict {
            fixture.replace(
                "http://schemas.openxmlformats.org/officeDocument/2006/math",
                "http://purl.oclc.org/ooxml/officeDocument/math",
            )
        } else {
            fixture.clone()
        };
        for i in 0..docx.len() {
            let mut member = docx.by_index(i).unwrap();
            writer
                .start_file(member.name(), SimpleFileOptions::default())
                .unwrap();
            if member.name() == "word/document.xml" {
                use std::io::Write;
                writer.write_all(source.as_bytes()).unwrap();
            } else {
                std::io::copy(&mut member, &mut writer).unwrap();
            }
        }
        writer.finish().unwrap();
        convert_file(&input, &output, &Options::default()).unwrap();

        let mut epub = ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
        let opf = std::io::read_to_string(epub.by_name("OEBPS/content.opf").unwrap()).unwrap();
        assert!(opf.contains(
            "href=\"document.xhtml\" media-type=\"application/xhtml+xml\" properties=\"mathml\""
        ));
        let body = std::io::read_to_string(epub.by_name("OEBPS/document.xhtml").unwrap()).unwrap();
        let document = roxmltree::Document::parse_with_options(
            &body,
            roxmltree::ParsingOptions {
                allow_dtd: true,
                ..Default::default()
            },
        )
        .unwrap();
        let namespace = "http://www.w3.org/1998/Math/MathML";
        let equations: Vec<_> = document
            .descendants()
            .filter(|node| node.has_tag_name((namespace, "math")))
            .collect();
        assert_eq!(equations.len(), 9);
        assert_eq!(equations[0].attribute("display"), None);
        assert_eq!(
            equations[0].parent().unwrap().text(),
            Some("The inline expression ")
        );
        assert!(equations[1..]
            .iter()
            .all(|eq| eq.attribute("display") == Some("block")));
        for (index, tag) in [
            (0, "msubsup"),
            (1, "mfrac"),
            (1, "mroot"),
            (2, "msqrt"),
            (3, "mtable"),
            (4, "munderover"),
            (5, "msubsup"),
            (6, "mover"),
            (7, "mmultiscripts"),
            (8, "mtable"),
        ] {
            assert!(equations[index]
                .descendants()
                .any(|node| node.has_tag_name((namespace, tag))));
        }
        assert!(body.contains("<mn>12.5</mn>"));
        assert!(body.contains("<mo largeop=\"true\" movablelimits=\"false\">∑</mo>"));
        assert!(body.contains("<mi>cos</mi><mo>\u{2061}</mo>"));
        assert!(body.contains("<mfrac linethickness=\"0\">"));
    }
}
