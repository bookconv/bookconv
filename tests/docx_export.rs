use bookconv::{convert_file, docx, md2epub::Options};
use roxmltree::Document;
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

const PNG: &[u8] = include_bytes!("fixtures/html-survey/illustrations/river.png");
const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn fixture(path: &Path) {
    let container = r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>"#;
    let package = r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>River notes</dc:title><dc:creator>Ana Reed</dc:creator><dc:language>fr-CA</dc:language></metadata><manifest>
    <item id="first" href="a.xhtml" media-type="application/xhtml+xml"/><item id="last" href="b.xhtml" media-type="application/xhtml+xml"/>
    <item id="river" href="art.png" media-type="image/png"/>
    <item id="styles" href="css/illustrations.css" media-type="text/css"/></manifest><spine><itemref idref="first"/><itemref idref="river"/><itemref idref="last"/></spine></package>"#;
    let first = r##"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Field notes</title><link rel="stylesheet" href="css/illustrations.css"/></head><body>
    <h1 id="start">Field notes</h1>
    <p>A <strong>bold</strong> line with <a href="b.xhtml#caf%C3%A9">a local link</a> and <a href="https://example.org/?a=1&amp;b=2">an external link</a>.</p>
    <ol start="3"><li><p>Third</p><ul><li>Inside</li></ul></li><li>Fourth</li></ol>
    <table><thead><tr><th colspan="2">Observations</th></tr></thead><tbody>
    <tr><td rowspan="2">Date</td><td>Morning</td></tr><tr><td>Evening</td></tr></tbody></table>
    <figure><img src="art.png" alt="The river at dawn"/><figcaption>The shoreline <a href="art.png">Full page</a></figcaption></figure>
    <p><span class="ornament">
        <span class="initial" id="letter">“M</span>
    </span>orning again.</p>
    <p><span class="missing"><span hidden="hidden">R</span></span>iver walk.</p>
    <p><span class="ornament">Normal text.</span></p>
    <pre>line  one
line  two</pre><p hidden="hidden">Hidden note</p></body></html>"##;
    let second = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>End</title></head><body><h2 id="café">Café stop</h2><p>End of the route.</p></body></html>"#;

    let mut zip = ZipWriter::new(File::create(path).unwrap());
    for (name, bytes) in [
        ("META-INF/container.xml", container.as_bytes()),
        ("book.opf", package.as_bytes()),
        ("a.xhtml", first.as_bytes()),
        ("b.xhtml", second.as_bytes()),
        ("art.png", PNG),
        ("css/illustrations.css", b".ornament { background: url(../art.png) no-repeat; } .missing { background-image: url(../missing.png); } .initial { display: none; }"),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

fn member(archive: &mut ZipArchive<File>, name: &str) -> String {
    let mut text = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn epub_to_docx_preserves_editable_structure_and_assets() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("river.epub");
    let output = dir.path().join("river.docx");
    fixture(&epub);
    convert_file(&epub, &output, &Options::default()).unwrap();

    let mut archive = ZipArchive::new(File::open(&output).unwrap()).unwrap();
    let text = member(&mut archive, "word/document.xml");
    let document = Document::parse(&text).unwrap();
    let bookmarks: HashSet<_> = document
        .descendants()
        .filter(|node| node.has_tag_name("bookmarkStart"))
        .filter_map(|node| node.attribute((WORD, "name")))
        .collect();
    let links: Vec<_> = document
        .descendants()
        .filter(|node| node.has_tag_name("hyperlink"))
        .collect();
    assert_eq!(links.len(), 3);
    assert!(bookmarks.contains(links[0].attribute((WORD, "anchor")).unwrap()));
    assert!(text.contains(r#"w:val="Heading1""#));
    assert!(text.contains(r#"w:val="Heading2""#));
    assert!(text.contains(r#"<w:gridSpan w:val="2"/>"#));
    assert!(text.contains(r#"<w:vMerge w:val="restart"/>"#));
    assert!(text.contains(r#"<w:vMerge w:val="continue"/>"#));
    assert!(text.contains(r#"descr="The river at dawn""#));
    let hidden: Vec<_> = document
        .descendants()
        .filter(|n| n.has_tag_name("vanish"))
        .collect();
    assert_eq!(hidden.len(), 1);
    let initial = hidden[0].parent().unwrap().parent().unwrap();
    assert_eq!(
        initial
            .children()
            .find(|n| n.has_tag_name("t"))
            .unwrap()
            .text(),
        Some("M")
    );
    let drawing = initial.next_sibling_element().unwrap();
    assert!(drawing
        .descendants()
        .any(|n| n.attribute("descr") == Some("M")));
    assert_eq!(
        initial
            .prev_sibling_element()
            .unwrap()
            .children()
            .find(|n| n.has_tag_name("t"))
            .unwrap()
            .text(),
        Some("“")
    );
    assert_eq!(
        document
            .descendants()
            .filter(|n| n.has_tag_name("drawing"))
            .count(),
        3
    );
    let breaks: Vec<_> = document
        .descendants()
        .filter(|n| n.has_tag_name("pageBreakBefore"))
        .collect();
    assert_eq!(breaks.len(), 2);
    let image_page = breaks[0].ancestors().find(|n| n.has_tag_name("p")).unwrap();
    assert!(image_page.descendants().any(|n| n.has_tag_name("drawing")));
    assert!(image_page.descendants().any(|n| n.attribute((WORD, "name"))
        == links[2].attribute((WORD, "anchor"))
        && n.has_tag_name("bookmarkStart")));
    assert!(image_page.descendants().all(|n| !n.has_tag_name("t")));
    let visible: Vec<_> = document
        .descendants()
        .filter(|n| n.has_tag_name("p"))
        .map(|paragraph| {
            paragraph
                .descendants()
                .filter(|n| n.has_tag_name("t"))
                .filter_map(|n| n.text())
                .collect::<String>()
        })
        .collect();
    assert!(visible.iter().any(|text| text == "“Morning again."));
    assert!(visible.iter().any(|text| text == "River walk."));
    assert!(text.contains("line  one"));
    assert!(!text.contains("Hidden note"));
    let spacing = member(&mut archive, "word/numbering.xml");
    assert!(spacing.contains(r#"<w:start w:val="3"/>"#));
    assert!(spacing.contains(r#"<w:numFmt w:val="bullet"/>"#));
    let rels = member(&mut archive, "word/_rels/document.xml.rels");
    assert!(rels.contains("https://example.org/?a=1&amp;b=2"));

    let mut image = Vec::new();
    archive
        .by_name("word/media/image1.png")
        .unwrap()
        .read_to_end(&mut image)
        .unwrap();
    assert_eq!(image, PNG);
    let reopened = docx::read(&output, &Options::default()).unwrap();
    assert_eq!(reopened.title, "River notes");
    assert_eq!(reopened.language, "fr-CA");
    assert_eq!(reopened.toc.len(), 2);
}
