use pagemink::{convert_file, docx, md2epub::Options};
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
    <ol class="chapter-list" type="a" reversed="reversed" start="5">
      <li>Fifth marker</li><li class="no-marker">Silent fourth</li><li><p>Third marker</p></li>
      <li value="8" style="list-style-type: upper-alpha">Eighth marker</li><li>Seventh marker</li>
    </ol>
    <ol type="a" start="26"><li>Z marker</li><li>AA marker</li><li>AB marker</li></ol>
    <ol type="I" reversed="reversed"><li>II marker</li><li>I marker</li></ol>
    <ul style="list-style: outside circle"><li>Circle marker</li></ul>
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
        ("css/illustrations.css", b".ornament { background: url(../art.png) no-repeat; } .missing { background-image: url(../missing.png); } .initial { display: none; } .chapter-list { list-style-type: upper-roman !important; } .chapter-list > .no-marker { list-style: none !important; }"),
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
    let numbering = Document::parse(&spacing).unwrap();
    for (item, start, format, label) in [
        ("Fifth marker", "5", "upperRoman", "%1."),
        ("Silent fourth", "4", "none", ""),
        ("Third marker", "3", "upperRoman", "%1."),
        ("Eighth marker", "8", "upperLetter", "%1."),
        ("Seventh marker", "7", "upperRoman", "%1."),
        ("Z marker", "26", "lowerLetter", "%1."),
        ("AA marker", "27", "decimal", "aa."),
        ("AB marker", "28", "decimal", "ab."),
        ("II marker", "2", "upperRoman", "%1."),
        ("I marker", "1", "upperRoman", "%1."),
        ("Circle marker", "1", "bullet", "◦"),
    ] {
        let paragraph = document
            .descendants()
            .find(|node| node.has_tag_name("t") && node.text() == Some(item))
            .unwrap()
            .ancestors()
            .find(|node| node.has_tag_name("p"))
            .unwrap();
        let id = |node: roxmltree::Node<'_, '_>, tag| {
            node.descendants()
                .find(|node| node.has_tag_name(tag))
                .and_then(|node| node.attribute((WORD, "val")))
                .map(str::to_owned)
        };
        let num_id = id(paragraph, "numId").expect(item);
        let num = numbering
            .descendants()
            .find(|node| {
                node.has_tag_name("num") && node.attribute((WORD, "numId")) == Some(&num_id)
            })
            .unwrap();
        let abstract_id = id(num, "abstractNumId").unwrap();
        let definition = numbering
            .descendants()
            .find(|node| {
                node.has_tag_name("abstractNum")
                    && node.attribute((WORD, "abstractNumId")) == Some(&abstract_id)
            })
            .unwrap();
        assert_eq!(id(definition, "start").as_deref(), Some(start), "{item}");
        assert_eq!(id(definition, "numFmt").as_deref(), Some(format), "{item}");
        assert_eq!(id(definition, "lvlText").as_deref(), Some(label), "{item}");
    }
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

#[test]
fn epub_notes_become_native_word_footnotes_and_endnotes() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("notes.epub");
    let output = dir.path().join("notes.docx");
    let container = r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>"#;
    let package = r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata/><manifest>
    <item id="first" href="a.xhtml" media-type="application/xhtml+xml"/>
    <item id="notes" href="notes.xhtml" media-type="application/xhtml+xml"/>
    <item id="art" href="art.png" media-type="image/png"/>
    </manifest><spine><itemref idref="first"/><itemref idref="notes" linear="no"/></spine></package>"#;
    let chapter = r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:e="http://www.idpf.org/2007/ops"><body>
    <p>One<a id="ref" e:type="noteref" href="notes.xhtml#foot">*</a>, again<a role="doc-noteref" href="notes.xhtml#foot">†</a>.
    Two<a role="doc-noteref" href="notes.xhtml#end">a</a>. <a e:type="noteref" href="notes.xhtml#missing">Unresolved note</a>.</p>
    </body></html>"##;
    let notes = r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:e="http://www.idpf.org/2007/ops"><body>
    <aside e:type="footnote" id="foot" hidden="hidden"><p><em>Footnote body</em> with <img src="art.png" alt="Art"/> and
    <a href="https://example.org/">an external link</a>. <a href="a.xhtml#ref">Return</a></p></aside>
    <div role="doc-endnote" id="end"><p>Endnote body.</p></div>
    <aside e:type="footnote" id="unused"><p>Unreferenced note.</p></aside>
    </body></html>"##;
    let mut zip = ZipWriter::new(File::create(&epub).unwrap());
    for (name, bytes) in [
        ("META-INF/container.xml", container.as_bytes()),
        ("book.opf", package.as_bytes()),
        ("a.xhtml", chapter.as_bytes()),
        ("notes.xhtml", notes.as_bytes()),
        ("art.png", PNG),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();

    convert_file(&epub, &output, &Options::default()).unwrap();
    let mut zip = ZipArchive::new(File::open(&output).unwrap()).unwrap();
    let main = member(&mut zip, "word/document.xml");
    assert!(!main.contains("Footnote body"));
    assert!(!main.contains("Endnote body"));
    assert!(main.contains("Unreferenced note."));
    assert!(main.contains("Unresolved note"));
    let root = Document::parse(&main).unwrap();
    for (kind, expected) in [("footnote", vec!["*", "†"]), ("endnote", vec!["a"])] {
        let content = member(&mut zip, &format!("word/{kind}s.xml"));
        let doc = Document::parse(&content).unwrap();
        let name = format!("{kind}Reference");
        let refs: Vec<_> = root
            .descendants()
            .filter(|node| node.has_tag_name(name.as_str()))
            .collect();
        assert_eq!(refs.len(), expected.len());
        for (reference, label) in refs.into_iter().zip(expected) {
            assert_eq!(reference.attribute((WORD, "customMarkFollows")), Some("1"));
            assert_eq!(
                reference
                    .next_sibling_element()
                    .and_then(|node| node.text()),
                Some(label)
            );
            let id = reference.attribute((WORD, "id")).unwrap();
            let note = doc
                .descendants()
                .find(|node| node.attribute((WORD, "id")) == Some(id))
                .unwrap();
            let text: String = note
                .descendants()
                .filter(|node| node.has_tag_name("t"))
                .filter_map(|node| node.text())
                .collect();
            if kind == "footnote" {
                assert!(text.contains("Footnote body with"));
                assert!(note.descendants().any(|node| node.has_tag_name("drawing")));
                assert_eq!(
                    note.descendants()
                        .filter(|node| node.has_tag_name("hyperlink"))
                        .count(),
                    2
                );
                let rels = member(&mut zip, "word/_rels/footnotes.xml.rels");
                assert!(rels.contains("https://example.org/"));
                assert!(rels.contains("media/image1.png"));
            } else {
                assert!(text.contains("Endnote body."));
            }
        }
    }

    let reopened = docx::read(&output, &Options::default()).unwrap();
    assert!(reopened
        .parts
        .iter()
        .any(|chapter| chapter.xhtml.contains("Footnote body")));
    assert!(reopened
        .parts
        .iter()
        .any(|chapter| chapter.xhtml.contains("Endnote body")));
    let imported = reopened
        .parts
        .iter()
        .map(|section| section.xhtml.as_str())
        .collect::<String>();
    assert!(imported.contains(r#"id="note-1-ref-1">*</a>"#));
    assert!(imported.contains(r#"id="note-2-ref-1">†</a>"#));
    assert!(imported.contains(r#"id="note-3-ref-1">a</a>"#));
}

fn chapter_fixture(epub: &Path, source: &[u8]) {
    let mut zip = ZipWriter::new(File::create(epub).unwrap());
    for (name, content) in [
        ("mimetype", b"application/epub+zip".as_slice()),
        (
            "META-INF/container.xml",
            br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>"#.as_slice(),
        ),
        (
            "book.opf",
            br#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Equations</dc:title></metadata><manifest><item id="main" href="chapter.xhtml" media-type="application/xhtml+xml" properties="mathml"/></manifest><spine><itemref idref="main"/></spine></package>"#.as_slice(),
        ),
        ("chapter.xhtml", source),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn epub_equations_are_editable_and_stay_in_the_reading_order() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("equations.epub");
    let output = dir.path().join("equations.docx");
    let source = include_bytes!("fixtures/epub-equations/chapter.xhtml");
    chapter_fixture(&epub, source);
    convert_file(&epub, &output, &Options::default()).unwrap();

    let xml = member(
        &mut ZipArchive::new(File::open(&output).unwrap()).unwrap(),
        "word/document.xml",
    );
    let document = Document::parse(&xml).unwrap();
    let math = "http://schemas.openxmlformats.org/officeDocument/2006/math";
    let equations: Vec<_> = document
        .descendants()
        .filter(|node| node.has_tag_name((math, "oMath")))
        .collect();
    assert_eq!(equations.len(), 7);
    for (index, names) in [
        &["sSubSup"][..],
        &["f", "rad", "deg"],
        &["d", "m", "mr"],
        &["nary", "sub", "sup", "sSub"],
        &["acc", "rad"],
        &["sPre", "d", "f", "type"],
        &["sSup"],
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            equations[index]
                .parent_element()
                .unwrap()
                .has_tag_name((math, "oMathPara")),
            (1..=5).contains(&index)
        );
        for name in names {
            assert!(equations[index]
                .descendants()
                .any(|node| node.has_tag_name((math, *name))));
        }
    }
    let inline = equations[0].parent_element().unwrap();
    let text: String = inline
        .descendants()
        .filter(|node| node.is_text())
        .filter_map(|node| node.text())
        .collect();
    assert_eq!(text, "The value xi2 stays in the sentence.");
    assert!(equations[6]
        .parent_element()
        .unwrap()
        .has_tag_name((WORD, "hyperlink")));
    assert!(equations[5]
        .descendants()
        .any(|node| node.attribute((math, "val")) == Some("noBar")));
}

#[test]
fn ruby_guides_remain_paired_through_word_and_epub() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("ruby.epub");
    let docx = dir.path().join("ruby.docx");
    let rebuilt = dir.path().join("rebuilt.epub");
    chapter_fixture(
        &epub,
        r#"<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="ja">
        <head><title>Ruby test</title></head>
        <body>
          <h1>Reading <ruby><strong>日</strong><rp>(</rp><rt>に</rt><rp>)</rp>本<rt>ほん</rt></ruby> today</h1>
          <p><a href="https://example.org/"><ruby><rb>東</rb> <rb>京</rb>
            <rt xml:lang="en">Tō</rt> <rt>kyō</rt></ruby></a> then <ruby>空<rt/></ruby>.</p>
        </body></html>"#.as_bytes(),
    );
    convert_file(&epub, &docx, &Options::default()).unwrap();
    let xml = member(
        &mut ZipArchive::new(File::open(&docx).unwrap()).unwrap(),
        "word/document.xml",
    );
    let word = Document::parse(&xml).unwrap();
    let ruby: Vec<_> = word
        .descendants()
        .filter(|node| node.has_tag_name((WORD, "ruby")))
        .collect();
    assert_eq!(ruby.len(), 4);
    for (node, (base, reading, language)) in ruby.into_iter().zip([
        ("日", "に", "ja"),
        ("本", "ほん", "ja"),
        ("東", "Tō", "en"),
        ("京", "kyō", "ja"),
    ]) {
        for (child, expected) in [("rubyBase", base), ("rt", reading)] {
            let part = node
                .children()
                .find(|node| node.has_tag_name((WORD, child)))
                .unwrap();
            let text: String = part
                .descendants()
                .filter(|node| node.is_text())
                .filter_map(|node| node.text())
                .collect();
            assert_eq!(text, expected);
        }
        let lid = node
            .descendants()
            .find(|node| node.has_tag_name((WORD, "lid")))
            .unwrap();
        assert_eq!(lid.attribute((WORD, "val")), Some(language));
    }

    convert_file(&docx, &rebuilt, &Options::default()).unwrap();
    let mut rebuilt = ZipArchive::new(File::open(&rebuilt).unwrap()).unwrap();
    let xml = member(&mut rebuilt, "OEBPS/document.xhtml");
    let html = Document::parse_with_options(
        &xml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .unwrap();
    let ruby: Vec<_> = html
        .descendants()
        .filter(|node| node.has_tag_name("ruby"))
        .collect();
    assert_eq!(ruby.len(), 4);
    let base = ruby[0].first_element_child().unwrap();
    assert!(base.descendants().any(|node| node.has_tag_name("strong")));
    assert!(base.has_attribute("lang"));
    let guide = ruby[2]
        .children()
        .find(|node| node.has_tag_name("rt"))
        .unwrap();
    assert_eq!(
        guide.attribute(("http://www.w3.org/XML/1998/namespace", "lang")),
        Some("en")
    );
    assert!(ruby[2]
        .ancestors()
        .any(|node| node.attribute("href") == Some("https://example.org/")));
    let text: String = html.descendants().filter(|node| node.is_text()).filter_map(|node| node.text()).collect();
    assert!(text.contains(" then 空."), "{xml}");
    let nav = member(&mut rebuilt, "OEBPS/nav.xhtml");
    assert!(nav.contains(">Reading 日本 today</a>"));
}

#[test]
fn svg_drawings_have_native_vectors_and_compatible_fallbacks() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("symbols.epub");
    let docx_path = dir.path().join("symbols.docx");
    let roundtrip = dir.path().join("rebuilt.epub");
    convert_file(
        Path::new("tests/fixtures/html-vector/index.html"),
        &epub,
        &Options::default(),
    )
    .unwrap();
    convert_file(&epub, &docx_path, &Options::default()).unwrap();

    let mut archive = ZipArchive::new(File::open(&docx_path).unwrap()).unwrap();
    let xml = member(&mut archive, "word/document.xml");
    let word = Document::parse(&xml).unwrap();
    let namespace = "http://schemas.microsoft.com/office/drawing/2016/SVG/main";
    let relationships = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let svgs: Vec<_> = word
        .descendants()
        .filter(|node| node.has_tag_name((namespace, "svgBlip")))
        .collect();
    assert_eq!(svgs.len(), 2);
    for (index, drawing) in svgs.iter().enumerate() {
        let id = index + 1;
        assert_eq!(
            drawing.attribute((relationships, "embed")),
            Some(format!("vector{id}").as_str())
        );
        let fallback = drawing
            .ancestors()
            .find(|node| node.has_tag_name("blip"))
            .unwrap();
        assert_eq!(
            fallback.attribute((relationships, "embed")),
            Some(format!("image{id}").as_str())
        );
        let fallback = archive
            .by_name(&format!("word/media/image{id}.png"))
            .unwrap();
        let mut png = Vec::new();
        std::io::BufReader::new(fallback)
            .read_to_end(&mut png)
            .unwrap();
        assert_eq!(image::load_from_memory(&png).unwrap().width(), 480);
        let svg = member(&mut archive, &format!("word/media/vector{id}.svg"));
        assert!(svg.contains("<path"));
    }
    let imported = docx::read(&docx_path, &Options::default()).unwrap();
    assert_eq!(
        imported
            .resources
            .iter()
            .filter(|asset| asset.media_type == "image/svg+xml")
            .count(),
        2
    );
    assert_eq!(imported.resources.len(), 2);
    convert_file(&docx_path, &roundtrip, &Options::default()).unwrap();
    let xml = member(
        &mut ZipArchive::new(File::open(&roundtrip).unwrap()).unwrap(),
        "OEBPS/document.xhtml",
    );
    assert!(xml.contains("Marked channel"));
    assert!(xml.contains("Night beacon"));
}
