//! Regression tests for defects found by the complex-layout corpus
//! (bench/complex): books that are not Project Gutenberg editions.

use bookconv::{convert_file, md2epub::Options};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bookconv-complex-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// Smallest valid PNG (1x1).
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

/// Write a minimal EPUB 3 from (file name, media type, bytes) entries. The
/// spine follows entry order, excluding images under `img/` and navigation resources.
fn write_epub(path: &Path, entries: &[(&str, &str, &[u8])]) {
    write_epub_with_spine(path, entries, "");
}

fn write_epub_with_spine(path: &Path, entries: &[(&str, &str, &[u8])], spine_attributes: &str) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("mimetype", options).unwrap();
    zip.write_all(b"application/epub+zip").unwrap();
    zip.start_file("META-INF/container.xml", options).unwrap();
    zip.write_all(br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#).unwrap();
    let mut opf = String::from(r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:uuid:1</dc:identifier><dc:title>Complex</dc:title><dc:language>en</dc:language></metadata><manifest>"#);
    for (i, (name, media_type, _)) in entries.iter().enumerate() {
        let properties = if *name == "nav.xhtml" { r#" properties="nav""# } else { "" };
        opf.push_str(&format!(r#"<item id="i{i}" href="{name}" media-type="{media_type}"{properties}/>"#));
    }
    opf.push_str(&format!("</manifest><spine{spine_attributes}>"));
    for (i, (name, _, _)) in entries.iter().enumerate() {
        if !name.starts_with("img/") && !matches!(*name, "nav.xhtml" | "toc.ncx") {
            opf.push_str(&format!(r#"<itemref idref="i{i}"/>"#));
        }
    }
    opf.push_str("</spine></package>");
    zip.start_file("OEBPS/content.opf", options).unwrap();
    zip.write_all(opf.as_bytes()).unwrap();
    for (name, _, bytes) in entries {
        zip.start_file(format!("OEBPS/{name}"), options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

fn page(body: &str) -> String {
    format!(r#"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>T</title><style>p {{ margin: 0 }}</style></head><body>{body}</body></html>"#)
}

/// (file name, content) of every chapter and the package document of an EPUB.
fn read_epub(path: &Path) -> (Vec<(String, String)>, String) {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let (mut pages, mut opf) = (Vec::new(), String::new());
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).unwrap();
        let name = file.name().trim_start_matches("OEBPS/").to_string();
        if name.starts_with("ch") && name.ends_with(".xhtml") {
            let mut content = String::new();
            file.read_to_string(&mut content).unwrap();
            pages.push((name, content));
        } else if name.ends_with(".opf") {
            file.read_to_string(&mut opf).unwrap();
        }
    }
    (pages, opf)
}

/// Every chapter parses as XML, no ID repeats within a chapter, and every
/// link into the book has a target.
fn assert_sound(pages: &[(String, String)]) {
    let docs: Vec<(&str, roxmltree::Document)> = pages
        .iter()
        .map(|(name, content)| {
            let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
            let doc = roxmltree::Document::parse_with_options(content, options)
                .unwrap_or_else(|e| panic!("{name} is not well-formed: {e}\n{content}"));
            (name.as_str(), doc)
        })
        .collect();
    let ids = |doc: &roxmltree::Document| -> Vec<String> {
        doc.descendants().filter_map(|n| n.attribute("id")).map(str::to_string).collect()
    };
    for (name, doc) in &docs {
        let mut seen = std::collections::HashSet::new();
        for id in ids(doc) {
            assert!(seen.insert(id.clone()), "{name} defines #{id} twice");
        }
        for href in doc.descendants().filter(|n| n.has_tag_name("a")).filter_map(|n| n.attribute("href")) {
            let Some((file, fragment)) = href.split_once('#') else { continue };
            if file.contains(':') {
                continue;
            }
            let target = if file.is_empty() { name } else { file };
            let (_, target_doc) = docs.iter().find(|(n, _)| *n == target).unwrap_or_else(|| panic!("{href}: no such chapter"));
            assert!(ids(target_doc).iter().any(|id| id == fragment), "{name}: {href} has no target");
        }
    }
}

#[test]
fn complex_epub_layouts_survive_markdown_and_back() {
    let dir = tmp("layouts");
    let one = page(r##"<h1 id="tables">Tables</h1><style>.leak { color: red }</style><script>var leaked = 1;</script><script src="x.js"/>
<p>After a self-closing script.</p>
<table><thead><tr><th>Name</th><th>Qty</th></tr></thead><tbody><tr><td>Alpha</td><td>1</td></tr></tbody></table>
<p>See <a href="two.xhtml#fn1">the note</a>, <a href="two.xhtml">chapter two</a> and <a href="#tables">this heading</a>.</p>"##);
    let two = page(r##"<h1>Notes</h1><p>Claim.<a epub:type="noteref" href="#fn1" id="r1"><sup>1</sup></a> H<sub>2</sub>O, x<sup>2</sup>, &nbsp;<br>unclosed.</p>
<aside epub:type="footnote" id="fn1"><p>Footnote text. <a href="#r1">back</a></p></aside>
<pre class="snippet" data-language="javascript"><a class="permalink" id="c1" href="#c1"></a><span class="k">let</span> total = 0;
  total &lt; 10;
```not a fence
~~~</pre>
<p id="after">After the code. <a href="#c1">the listing</a></p>
<p><svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><style>.s{fill:#000}</style><image xlink:href="img/dot.png"/></svg></p>
<p><a href="#after">up</a></p>"##);
    let epub = dir.join("complex.epub");
    write_epub(&epub, &[
        ("one.xhtml", "application/xhtml+xml", one.as_bytes()),
        ("plate.png", "image/png", PNG),
        ("two.xhtml", "application/xhtml+xml", two.as_bytes()),
        ("img/dot.png", "image/png", PNG),
    ]);

    let md = dir.join("complex.md");
    convert_file(&epub, &md, &Options::default()).unwrap();
    let text = std::fs::read_to_string(&md).unwrap();
    println!("{text}");
    // Style sheets and scripts are not book text, and a self-closing script hides nothing.
    assert!(!text.contains("leak") && !text.contains("fill:#000") && !text.contains("margin"), "{text}");
    assert!(text.contains("After a self-closing script."), "{text}");
    // Links between chapters and footnotes resolve inside the one Markdown file.
    assert!(text.contains("[the note](#fn1)") && text.contains("[this heading](#tables)"), "{text}");
    assert!(text.contains("<a id=\"fn1\"></a>") && text.contains("[back](#r1)"), "{text}");
    assert!(text.contains("H<sub>2</sub>O, x<sup>2</sup>"), "{text}");
    // A <pre> with markup is a clean fenced block: no link syntax inside, the
    // language kept, and code that starts with fence characters does not end it.
    assert!(text.contains("````javascript\nlet total = 0;\n  total < 10;\n```not a fence\n~~~\n````"), "{text}");
    // Anchors after the block stay after it; the one inside moves in front.
    let (c1, fence, after) = (text.find("<a id=\"c1\"></a>").unwrap(), text.find("````javascript").unwrap(), text.find("<a id=\"after\"></a>").unwrap());
    assert!(c1 < fence && fence < after, "{text}");
    // A page that is only an image, and an image wrapped in SVG, are kept.
    assert!(text.contains("![](complex_images/plate.png)") && text.contains("complex_images/dot.png"), "{text}");
    assert!(text.find("plate.png").unwrap() < text.find("Notes").unwrap(), "{text}");

    let back = dir.join("back.epub");
    convert_file(&md, &back, &Options::default()).unwrap();
    let (pages, _) = read_epub(&back);
    assert_eq!(pages.len(), 2);
    assert_sound(&pages);
    assert!(pages[0].1.contains("href=\"ch0002.xhtml#fn1\"") && pages[1].1.contains("<title>Notes</title>"));
}

#[test]
fn markdown_with_raw_html_becomes_valid_chapters() {
    let dir = tmp("rawhtml");
    // An extensionless image, as Wikisource exports name them.
    std::fs::write(dir.join("Seal"), PNG).unwrap();
    let md = "# <a id=\"one\"></a>One\n\n\
See [two](#two) and [the row](#row).\n\n\
<table><colgroup><col class=\"c1\"><col></colgroup><tbody><tr><td><span id=\"row\"><a id=\"row\"></a>cell</span><br>&nbsp;x</td></tr></tbody></table>\n\n\
`<meta id=\"two\">` is only an example.\n\n\
![seal](Seal)\n\n\
# <a id=\"two\"></a>Two\n\n\
<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mi>x</mi></math> and [back](#one).\n";
    let src = dir.join("book.md");
    std::fs::write(&src, md).unwrap();
    let epub = dir.join("book.epub");
    convert_file(&src, &epub, &Options::default()).unwrap();
    let (pages, opf) = read_epub(&epub);
    assert_eq!(pages.len(), 2);
    // Unclosed tags and HTML entities are repaired, and the repeated ID is defined once.
    assert_sound(&pages);
    // The escaped `id="two"` in the code sample is text: the link goes to chapter two.
    assert!(pages[0].1.contains("href=\"ch0002.xhtml#two\""), "{}", pages[0].1);
    assert!(pages[0].1.contains("&lt;meta id=\"two\"&gt;") || pages[0].1.contains("&lt;meta id=&quot;two&quot;&gt;"), "{}", pages[0].1);
    // Headings that carry an anchor still give plain chapter titles.
    assert!(pages[0].1.contains("<title>One</title>") && pages[1].1.contains("<title>Two</title>"));
    // The image is recognised by its content, and MathML is declared in the manifest.
    assert!(opf.contains("media-type=\"image/png\""), "{opf}");
    assert!(opf.contains("href=\"ch0002.xhtml\" media-type=\"application/xhtml+xml\" properties=\"mathml\""), "{opf}");
    assert!(!opf.contains("href=\"ch0001.xhtml\" media-type=\"application/xhtml+xml\" properties"), "{opf}");
}

#[test]
fn remote_html_base_links_survive_the_markdown_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("original.epub");
    let one = page(r##"<h1 id="start">Start</h1>
<p><a href="#start">Here</a>, <a href="next.xhtml#target">in book</a>,
<a href="../art?x=1&amp;y=2#entry">relative</a>, <a href="/archive">root</a>,
<a href="?print=1">query</a>, <a href="//museum.example/other">other</a>.</p>"##)
        .replace("<title>", r#"<!-- <base href="https://ignored.example/"/> --><base href="https://example.org/a/b/index.html?old=1"/><title>"#);
    let next = page(r#"<h1 id="target">End</h1>"#);
    write_epub(&epub, &[
        ("start.xhtml", "application/xhtml+xml", one.as_bytes()),
        ("next.xhtml", "application/xhtml+xml", next.as_bytes()),
    ]);

    let md = dir.path().join("roundtrip.md");
    convert_file(&epub, &md, &Options::default()).unwrap();
    let text = std::fs::read_to_string(&md).unwrap();
    for href in [
        "[Here](#start)",
        "[in book](#target)",
        "https://example.org/a/art?x=1&y=2#entry",
        "https://example.org/archive",
        "https://example.org/a/b/index.html?print=1",
        "https://museum.example/other",
    ] {
        assert!(text.contains(href), "missing {href} in {text}");
    }

    let output = dir.path().join("roundtrip.epub");
    convert_file(&md, &output, &Options::default()).unwrap();
    let (pages, _) = read_epub(&output);
    assert_sound(&pages);
    assert!(pages.iter().any(|(_, html)| html.contains("https://example.org/a/art?x=1&amp;y=2#entry")));
}

#[test]
fn svg_pages_carry_their_raster_stylesheet_and_font_into_the_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("svg.epub");
    let svg = br##"<?xml-stylesheet href="../img/page.css" type="text/css"?>
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 10 10">
  <style><![CDATA[.sample { fill: url(#tint); }]]></style>
  <image xlink:href="../img/dot.png" width="10" height="10"/>
  <text x="1" y="9">A page</text>
</svg>"##;
    let font = include_bytes!("fixtures/bookconv-fixture.ttf");
    write_epub(
        &input,
        &[
            ("pages/plate.svg", "image/svg+xml", svg),
            ("img/dot.png", "image/png", PNG),
            ("img/page.css", "text/css", b"@font-face {font-family: Test; src: url('plate.ttf');} text {font-family: Test;}"),
            ("img/plate.ttf", "font/ttf", font),
        ],
    );

    let md = dir.path().join("plates.md");
    let output = dir.path().join("plates.epub");
    convert_file(&input, &md, &Options::default()).unwrap();
    convert_file(&md, &output, &Options::default()).unwrap();
    let mut zip = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let mut svg = String::new();
    zip.by_name("OEBPS/images/img0001.svg").unwrap().read_to_string(&mut svg).unwrap();
    let tree = roxmltree::Document::parse(&svg).unwrap();
    let raster = tree.descendants().find(|n| n.has_tag_name("image")).unwrap()
        .attribute(("http://www.w3.org/1999/xlink", "href")).unwrap();
    let uri = |mime: &str, bytes| {
        use base64::Engine;
        format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
    };
    assert_eq!(raster, uri("image/png", PNG));
    assert!(svg.contains(&uri("font/ttf", font)));
    assert!(svg.contains("url(#tint)") || svg.contains("url(&quot;#tint&quot;)"));
    assert!(svg.contains(">A page</text>"));
    assert!(!svg.contains("xml-stylesheet"));
}

#[test]
fn data_tables_keep_their_structure_and_images_through_markdown() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("chart.epub");
    let one = page(r##"<h1>Overview</h1><p><a href="data.xhtml#source-row">Go to the row</a></p>
<p><img src="img/dot.png" alt="Dot outside the table"/></p>"##);
    let two = page(r#"<h1>Measurements</h1>
<table><caption>Measurements</caption><thead><tr><th colspan="2">Day one</th></tr></thead>
<tbody><tr id="source-row"><th scope="row" rowspan="2">North</th><td><img src="img/dot.png" alt="Dot in the table"/>
<pre>first line
  second line</pre>
<table><tr><td>Nested reading</td></tr></table>
</td></tr><tr><td><ul><li>Repeat</li></ul></td></tr></tbody></table>"#);
    write_epub(&epub, &[
        ("one.xhtml", "application/xhtml+xml", one.as_bytes()),
        ("data.xhtml", "application/xhtml+xml", two.as_bytes()),
        ("img/dot.png", "image/png", PNG),
    ]);

    let md = dir.path().join("chart.md");
    convert_file(&epub, &md, &Options::default()).unwrap();
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(text.contains(r#"<tr id="source-row"><th scope="row" rowspan="2">"#), "{text}");
    assert!(text.contains(r#"<th colspan="2">Day one</th>"#), "{text}");
    let back = dir.path().join("back.epub");
    convert_file(&md, &back, &Options::default()).unwrap();
    let (pages, package) = read_epub(&back);
    assert_sound(&pages);
    let chapter = &pages[1].1;
    assert!(pages[0].1.contains("href=\"ch0002.xhtml#source-row\""));
    assert!(chapter.contains("<caption>Measurements</caption>"));
    assert!(chapter.contains("<li>Repeat</li>"));
    assert!(chapter.contains("<td>Nested reading</td>"));
    assert!(chapter.contains("first line\n  second line") || chapter.contains("first line&#10;  second line"));
    assert!(chapter.contains(r#"src="images/img0001.png" alt="Dot in the table""#), "{chapter}");
    assert_eq!(package.matches(r#"media-type="image/png""#).count(), 1);
    let mut archive = zip::ZipArchive::new(std::fs::File::open(back).unwrap()).unwrap();
    let mut data = Vec::new();
    archive.by_name("OEBPS/images/img0001.png").unwrap().read_to_end(&mut data).unwrap();
    assert_eq!(data, PNG);
}

#[test]
fn mathml_and_ruby_round_trip_with_literal_annotation_text() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("annotations.epub");
    let one = page(r##"<h1>Start</h1><p><a href="formula.xhtml#power">Jump to equation</a></p>"##);
    let two = page(r#"<h1>Formula</h1>
<p><ruby xml:lang="ja">字<rp>(</rp><rt>[reading]*_</rt><rp>)</rp></ruby></p>
<p><math xmlns="http://www.w3.org/1998/Math/MathML" alttext="x squared"><semantics>
<m:msup xmlns:m="http://www.w3.org/1998/Math/MathML" id="power"><m:mi>x</m:mi><m:mn>2</m:mn></m:msup><annotation encoding="application/x-tex">x^{2}_[n]*</annotation>
</semantics></math></p>"#);
    write_epub(&epub, &[
        ("start.xhtml", "application/xhtml+xml", one.as_bytes()),
        ("formula.xhtml", "application/xhtml+xml", two.as_bytes()),
    ]);

    let md = dir.path().join("annotations.md");
    convert_file(&epub, &md, &Options::default()).unwrap();
    let mut text = std::fs::read_to_string(&md).unwrap();
    assert!(text.contains(r#"id="power"><mi>x</mi><mn>2</mn></msup>"#), "{text}");
    assert!(text.contains("<rt>&#91;reading&#93;&#42;&#95;</rt>"), "{text}");
    // Force the XHTML fallback and exercise author-written MathML without xmlns.
    text.push_str("\n\nOther<br><math><msub><mi>a</mi><mn>1</mn></msub></math>\n");
    std::fs::write(&md, text).unwrap();
    let back = dir.path().join("annotations-back.epub");
    convert_file(&md, &back, &Options::default()).unwrap();
    let (pages, opf) = read_epub(&back);
    assert_sound(&pages);
    assert!(pages[0].1.contains("href=\"ch0002.xhtml#power\""));
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let (_, chapter) = &pages[1];
    let doc = roxmltree::Document::parse_with_options(chapter, options).unwrap();
    let mathml = "http://www.w3.org/1998/Math/MathML";
    let power = doc.descendants().find(|n| n.has_tag_name((mathml, "msup"))).unwrap();
    assert_eq!(power.attribute("id"), Some("power"));
    assert!(doc.descendants().any(|n| n.has_tag_name((mathml, "msub"))));
    let tex = doc.descendants().find(|n| n.has_tag_name((mathml, "annotation"))).unwrap();
    assert_eq!(tex.text(), Some("x^{2}_[n]*"));
    let ruby = doc.descendants().find(|n| n.has_tag_name("ruby")).unwrap();
    let reading = ruby.children().find(|n| n.has_tag_name("rt")).unwrap();
    assert_eq!(reading.text(), Some("[reading]*_"));
    assert_eq!(ruby.attribute("lang"), Some("ja"));
    assert_eq!(ruby.children().filter(|n| n.has_tag_name("rp")).count(), 2);
    assert!(opf.contains("href=\"ch0002.xhtml\" media-type=\"application/xhtml+xml\" properties=\"mathml\""));
}

#[test]
fn definition_lists_keep_their_groups_and_link_targets() {
    let dir = tempfile::tempdir().unwrap();
    let epub = dir.path().join("glossary.epub");
    let start = page(r##"<h1>Start</h1><p><a href="glossary.xhtml#term">Term</a>
and <a href="glossary.xhtml#detail">details</a>.</p>"##);
    let glossary = page(r##"<h1>Glossary</h1><dl epub:type="glossary">
<div><dt id="term"><dfn>Alpha</dfn></dt><dt>Α</dt>
<dd id="detail"><p>First * literal [example].<br/>Next line.</p>
<p><img src="img/dot.png" alt="Dot"/></p>
<dl><dt>Nested term</dt><dd>Nested definition</dd></dl></dd>
<dd><p>Another definition with an <a href="#term">internal link</a>.</p></dd></div>
<div><dt>Beta</dt><dd>Second term.</dd></div></dl>"##);
    write_epub(&epub, &[
        ("start.xhtml", "application/xhtml+xml", start.as_bytes()),
        ("glossary.xhtml", "application/xhtml+xml", glossary.as_bytes()),
        ("img/dot.png", "image/png", PNG),
    ]);
    let md = dir.path().join("glossary.md");
    convert_file(&epub, &md, &Options::default()).unwrap();
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(text.contains("<dt id=\"term\"><dfn>Alpha</dfn></dt>"), "{text}");
    let rebuilt = dir.path().join("rebuilt.epub");
    convert_file(&md, &rebuilt, &Options::default()).unwrap();
    let (pages, _) = read_epub(&rebuilt);
    assert_sound(&pages);
    assert!(pages[0].1.contains("href=\"ch0002.xhtml#term\""));
    assert!(pages[0].1.contains("href=\"ch0002.xhtml#detail\""));
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(&pages[1].1, options).unwrap();
    let lists: Vec<_> = doc.descendants().filter(|node| node.has_tag_name("dl")).collect();
    assert_eq!(lists.len(), 2);
    assert_eq!(lists[0].attribute(("http://www.idpf.org/2007/ops", "type")), Some("glossary"));
    let groups: Vec<_> = lists[0].children().filter(|node| node.is_element()).collect();
    assert_eq!(groups.len(), 2);
    assert!(groups.iter().all(|node| node.has_tag_name("div")));
    let entries: Vec<_> = groups[0].children().filter(|node| node.is_element()).collect();
    assert_eq!(entries.iter().map(|node| node.tag_name().name()).collect::<Vec<_>>(), ["dt", "dt", "dd", "dd"]);
    assert_eq!(entries[2].attribute("id"), Some("detail"));
    assert_eq!(entries[2].first_element_child().unwrap().text(), Some("First * literal [example]."));
    assert!(entries[2].descendants().any(|node| node.has_tag_name("img")
        && node.attribute("src") == Some("images/img0001.png")));
    assert!(entries[2].children().any(|node| node == lists[1]));
    let mut archive = zip::ZipArchive::new(std::fs::File::open(rebuilt).unwrap()).unwrap();
    let mut data = Vec::new();
    archive.by_name("OEBPS/images/img0001.png").unwrap().read_to_end(&mut data).unwrap();
    assert_eq!(data, PNG);
}

#[test]
fn markdown_filters_hidden_content_without_losing_linked_notes_or_drop_caps() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("visibility.epub");
    let first = page(r##"<style>.chapter-only {display:none} .hide {display:none} .important {display:none!important}</style>
<h1>Visibility</h1>
<p><br/><span class="hide">T</span>he first sentence.</p>
<p><span class="ornament"><span class="hide">M</span></span><span>ost</span> readers.</p>
<div><img src="img/dot.png" alt="I"/></div><p><br/><br/><span class="hide">I</span> read.</p>
<div class="hide"><p style="display:block">Concealed child.</p><img src="img/hidden.png" alt="Invisible." /></div>
<p style="display:none">Concealed paragraph.</p>
<p hidden="hidden">Concealed attribute.</p>
<p class="hide" style="display:block">Visible override.</p>
<p class="important" style="display:block">Concealed important.</p>
<p class="chapter-only">Concealed only here.</p>
<p><a href="#footnote">Read the note</a>.</p>
<aside class="hide" epub:type="footnote" id="footnote"><p>Linked note stays readable.</p></aside>"##);
    let second = page(r#"<h1>Later</h1><p class="chapter-only">Visible in another chapter.</p>"#);
    write_epub(&input, &[
        ("first.xhtml", "application/xhtml+xml", first.as_bytes()),
        ("second.xhtml", "application/xhtml+xml", second.as_bytes()),
        ("img/dot.png", "image/png", PNG),
        ("img/hidden.png", "image/png", PNG),
    ]);
    let md = dir.path().join("visibility.md");
    convert_file(&input, &md, &Options::default()).unwrap();
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(!text.contains("Concealed") && !text.contains("hidden.png"), "{text}");
    assert!(text.contains("The first sentence.") && text.contains("Visible override."), "{text}");
    assert!(text.contains("Visible in another chapter."), "{text}");
    assert!(text.contains("Most readers.") && text.contains("I read."), "{text}");
    assert!(text.contains("[Read the note](#footnote)") && text.contains("Linked note stays readable."), "{text}");
}

#[test]
fn inline_svg_keeps_its_artwork_namespaces_assets_and_link_targets() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("art.epub");
    let intro = page(r##"<h1>Start</h1><p><a href="plate.xhtml#label">Go to the label</a>.</p>"##);
    let art = page(r##"<link rel="stylesheet" href="img/plate.css"/>
<h1>Plate</h1><figure><s:svg viewBox="0 0 10 10" xmlns:s="http://www.w3.org/2000/svg">
<s:title>Sample illustration</s:title><s:defs><s:clipPath id="clip"><s:rect width="9" height="9"/></s:clipPath></s:defs>
<s:g clip-path="url(#clip)"><s:image xlink:href="img/dot.png" width="10" height="10"/>
<s:text x="1" y="8" id="label">Illustration label</s:text></s:g>
</s:svg><figcaption>Printed caption.</figcaption></figure>"##)
        .replace("xmlns:epub=", "xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:epub=");
    let font = include_bytes!("fixtures/bookconv-fixture.ttf");
    write_epub(&source, &[
        ("start.xhtml", "application/xhtml+xml", intro.as_bytes()),
        ("plate.xhtml", "application/xhtml+xml", art.as_bytes()),
        ("img/plate.css", "text/css", b"@font-face{font-family:Plate;src:url(plate.ttf)}@font-face{font-family:Spare;src:url(plate.ttf)}text{font-family:Plate}"),
        ("img/plate.ttf", "font/ttf", font),
        ("img/dot.png", "image/png", PNG),
    ]);
    let md = dir.path().join("art.md");
    convert_file(&source, &md, &Options::default()).unwrap();
    let markdown = std::fs::read_to_string(&md).unwrap();
    assert!(markdown.contains("[Go to the label](#label)"), "{markdown}");
    assert!(markdown.contains("![Sample illustration](art_images/inline-figure-0001.svg)"), "{markdown}");
    assert!(markdown.contains("Printed caption.") && !markdown.contains("Illustration label"), "{markdown}");

    let output = dir.path().join("art-roundtrip.epub");
    convert_file(&md, &output, &Options::default()).unwrap();
    let (pages, opf) = read_epub(&output);
    assert_sound(&pages);
    assert!(opf.contains("href=\"images/img0001.svg\" media-type=\"image/svg+xml\""));
    let mut archive = zip::ZipArchive::new(std::fs::File::open(output).unwrap()).unwrap();
    let mut svg = String::new();
    archive.by_name("OEBPS/images/img0001.svg").unwrap().read_to_string(&mut svg).unwrap();
    let doc = roxmltree::Document::parse(&svg).unwrap();
    let ns = "http://www.w3.org/2000/svg";
    assert!(doc.root_element().has_tag_name((ns, "svg")));
    assert_eq!(doc.root_element().attribute("viewBox"), Some("0 0 10 10"));
    let image = doc.descendants().find(|node| node.has_tag_name((ns, "image"))).unwrap();
    let raster = image.attribute(("http://www.w3.org/1999/xlink", "href")).unwrap();
    use base64::Engine;
    let encoder = base64::engine::general_purpose::STANDARD;
    assert_eq!(raster, format!("data:image/png;base64,{}", encoder.encode(PNG)));
    let embedded_font = format!("data:font/ttf;base64,{}", encoder.encode(font));
    assert!(doc.descendants().filter(|node| node.has_tag_name((ns, "style")))
        .any(|node| node.text().is_some_and(|css| css.contains(&embedded_font))));
    assert!(!svg.contains("Spare") && svg.matches(&embedded_font).count() == 1);
    assert!(svg.contains("clip-path=\"url(#clip)\"") && svg.contains(">Illustration label</s:text>"));
}

#[test]
fn verse_keeps_layout_and_links_through_markdown() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.epub");
    let first = page(r##"<h1>Start</h1><p><a href="verse.xhtml#quoted">Read the verse</a></p>"##);
    let second = page(r##"<h1>Verse</h1><style>
.poem > p { white-space: pre-wrap; padding-left: 1em; font-weight: bold }
.poem > p.indented { padding-left: 3em }
@media print { .poem > p { white-space: normal } }
</style>
<div class="poem"><p class="indented" id="quoted" style='text-indent: 1em'>First line<br/>    <em>Second line</em> <big>Large initial</big><a href="intro.xhtml"> [return]</a></p></div>
<p class="indented">Ordinary prose.</p>"##);
    write_epub(
        &source,
        &[
            ("intro.xhtml", "application/xhtml+xml", first.as_bytes()),
            ("verse.xhtml", "application/xhtml+xml", second.as_bytes()),
        ],
    );

    let markdown = dir.path().join("verse.md");
    let output = dir.path().join("verse.epub");
    convert_file(&source, &markdown, &Options::default()).unwrap();
    let md = std::fs::read_to_string(&markdown).unwrap();
    assert!(!md.contains("data-bookconv-verse"));
    assert!(md.contains("\nOrdinary prose.\n"), "{md}");
    convert_file(&markdown, &output, &Options::default()).unwrap();
    let (pages, _) = read_epub(&output);
    assert_sound(&pages);
    let docs: Vec<_> = pages.iter().map(|(_, xhtml)| {
        roxmltree::Document::parse_with_options(
            xhtml,
            roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
        ).unwrap()
    }).collect();
    let verse = docs.iter().flat_map(|doc| doc.descendants())
        .find(|n| n.attribute("id") == Some("quoted"))
        .unwrap_or_else(|| panic!("Missing verse anchor in {pages:?}"));
    assert!(pages.iter().any(|(_, html)| html.contains(r#"style="font-size:larger">Large initial</span>"#)));
    let css = verse.attribute("style").unwrap();
    assert!(css.contains("white-space:pre-wrap;"), "{css}");
    assert!(css.contains("padding-left:1em;font-weight:bold;padding-left:3em;"), "{css}");
    assert!(css.ends_with("text-indent: 1em"), "{css}");
    let after_break = verse.children().find(|n| n.has_tag_name("br")).unwrap().next_sibling().unwrap();
    assert_eq!(after_break.text(), Some("    "));
    assert!(after_break.next_sibling().unwrap().has_tag_name("em"));
}

#[test]
fn reading_direction_roundtrips_across_markdown_heading_splits() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("directions.epub");
    let markdown = dir.path().join("directions.md");
    let output = dir.path().join("rebuilt.epub");
    let arabic = page(
        r#"<h1>القسم الأول</h1><p>First Arabic section.</p><p>بداية <span dir="ltr">item (42!)</span> نهاية</p><h1 id="second">القسم الثاني</h1><p>Second Arabic section.</p>"#,
    )
        .replace("<body>", "<body dir=\"rtl\">");
    let english = page(
        r#"<h1>English</h1><p>Explicit English direction.</p><p><a href="ar.xhtml#second">Back</a></p>"#,
    )
        .replace("<html ", "<html dir=\"rtl\" ")
        .replace("<body>", "<body dir=\"ltr\">");
    let default = page(r#"<h1>Default</h1><p>Default text direction.</p><div dir="rtl"><p>ملحق</p></div>"#);
    write_epub_with_spine(
        &source,
        &[
            ("ar.xhtml", "application/xhtml+xml", arabic.as_bytes()),
            ("en.xhtml", "application/xhtml+xml", english.as_bytes()),
            ("default.xhtml", "application/xhtml+xml", default.as_bytes()),
        ],
        r#" page-progression-direction="rtl""#,
    );

    convert_file(&source, &markdown, &Options::default()).unwrap();
    let text = std::fs::read_to_string(&markdown).unwrap();
    assert!(text.contains("page-progression-direction: rtl"));
    assert!(text.contains("<!-- bookconv:dir=rtl -->"));
    assert!(text.contains("<!-- bookconv:dir=ltr -->"));
    assert!(text.contains("<!-- bookconv:dir=default -->"));
    convert_file(&markdown, &output, &Options::default()).unwrap();
    let (chapters, opf) = read_epub(&output);
    assert_sound(&chapters);
    assert!(opf.contains(r#"page-progression-direction="rtl""#));
    assert_eq!(chapters.len(), 4);
    assert!(chapters[0].1.contains(r#"<span dir="ltr">item (42!)</span>"#));
    assert!(chapters[3].1.contains(r#"<div dir="rtl"><p>ملحق</p></div>"#));
    for ((_, page), (text, expected)) in chapters.iter().zip([
        ("First Arabic section.", Some("rtl")),
        ("Second Arabic section.", Some("rtl")),
        ("Explicit English direction.", Some("ltr")),
        ("Default text direction.", None),
    ]) {
        let parsed = roxmltree::Document::parse_with_options(
            page,
            roxmltree::ParsingOptions {
                allow_dtd: true,
                ..Default::default()
            },
        )
        .unwrap();
        let paragraph = parsed.descendants().find(|n| n.has_tag_name("p")).unwrap();
        assert_eq!(paragraph.text(), Some(text));
        assert_eq!(
            paragraph.ancestors().find_map(|n| n.attribute("dir")),
            expected,
        );
    }
}

#[test]
fn vertical_writing_follows_the_active_stylesheet_and_keeps_local_exceptions() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("vertical.epub");
    let markdown = dir.path().join("vertical.md");
    let output = dir.path().join("rebuilt.epub");
    let vertical = page(
        r#"<h1>第一章</h1><p>縦に読む<span class="number">42</span>行です。</p><h1>第二章</h1><p class="horizontal" style="writing-mode:vertical-lr">Horizontal exception.</p>"#,
    ).replace(
        "</head>",
        r#"<link rel="stylesheet" href="img/vertical.css"/><link rel="alternate stylesheet" title="horizontal" href="img/alternate.css"/></head>"#,
    );
    let styles = b"html { -epub-writing-mode: vertical-rl; text-orientation: upright }
        .number { -epub-text-combine: horizontal }
        p.horizontal { writing-mode: horizontal-tb !important }";
    write_epub(
        &source,
        &[
            ("sample.xhtml", "application/xhtml+xml", vertical.as_bytes()),
            ("img/vertical.css", "text/css", styles),
            ("img/alternate.css", "text/css", b"html { writing-mode: horizontal-tb !important }"),
        ],
    );
    convert_file(&source, &markdown, &Options::default()).unwrap();
    let md = std::fs::read_to_string(&markdown).unwrap();
    assert!(md.contains("bookconv:writing=writing-mode:vertical-rl;text-orientation:upright;"));
    assert!(md.contains("# 第一章") && md.contains("# 第二章"));
    convert_file(&markdown, &output, &Options::default()).unwrap();
    let (chapters, _) = read_epub(&output);
    assert_sound(&chapters);
    assert_eq!(chapters.len(), 2);
    assert!(chapters.iter().all(|(_, html)| html.contains("writing-mode:vertical-rl;text-orientation:upright;")));
    assert!(chapters[0].1.contains("text-combine-upright:all!important;"));
    assert!(chapters[1].1.contains("writing-mode:horizontal-tb!important;"));
}

#[test]
fn print_page_navigation_survives_markdown_and_back() {
    const OPS: &str = "http://www.idpf.org/2007/ops";
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("pages.epub");
    let markdown = dir.path().join("pages.md");
    let output = dir.path().join("rebuilt.epub");
    let a = page(r#"<h1>First</h1><p>Before <span epub:type="pagebreak" id="page" title="ii"/> following words.</p>"#);
    let b = page(r#"<h1>Second</h1><div role="doc-pagebreak" id="page" aria-label="1"></div><p>A new chapter.</p>"#);
    let nav = page(r#"<nav epub:type="page-list"><ol>
        <li><a href="a.xhtml#pa%67e">ii &amp; more</a></li>
        <li><a href="b.xhtml#page">1</a></li>
        <li><a href="scan.png">Foldout</a></li>
        <li><a href="b.xhtml#missing">Missing</a></li>
        </ol></nav>"#);
    let ncx = br#"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/"><pageList>
        <pageTarget><navLabel><text>Legacy label</text></navLabel><content src="b.xhtml#page"/></pageTarget>
        </pageList></ncx>"#;
    let mut entries = vec![
        ("a.xhtml", "application/xhtml+xml", a.as_bytes()),
        ("scan.png", "image/png", PNG),
        ("b.xhtml", "application/xhtml+xml", b.as_bytes()),
        ("toc.ncx", "application/x-dtbncx+xml", ncx.as_slice()),
    ];

    for prefer_epub3 in [false, true] {
        if prefer_epub3 {
            entries.push(("nav.xhtml", "application/xhtml+xml", nav.as_bytes()));
        }
        write_epub_with_spine(&source, &entries, r#" toc="i3""#);
        convert_file(&source, &markdown, &Options::default()).unwrap();
        let text = std::fs::read_to_string(&markdown).unwrap();
        assert!(text.contains("page-list:\n"));
        assert!(text.contains(r#"<span epub:type="pagebreak" id="page" title="ii"></span> following words."#));
        assert!(text.contains(r#"<div role="doc-pagebreak" id="page-2" aria-label="1"></div>"#));
        convert_file(&markdown, &output, &Options::default()).unwrap();

        let mut zip = zip::ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
        let read = |zip: &mut zip::ZipArchive<std::fs::File>, member: &str| {
            let mut xml = String::new();
            zip.by_name(member).unwrap().read_to_string(&mut xml).unwrap();
            xml
        };
        let xml = read(&mut zip, "OEBPS/nav.xhtml");
        let doc = roxmltree::Document::parse_with_options(
            &xml,
            roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
        )
        .unwrap();
        let section = doc.descendants().find(|n| n.attribute((OPS, "type")) == Some("page-list")).unwrap();
        let pages: Vec<_> = section.descendants().filter(|n| n.has_tag_name("a"))
            .map(|link| (link.text().unwrap(), link.attribute("href").unwrap())).collect();
        let expected: &[&str] = if prefer_epub3 { &["ii & more", "1", "Foldout"] } else { &["Legacy label"] };
        assert_eq!(pages.iter().map(|(label, _)| *label).collect::<Vec<_>>(), expected);
        for (label, href) in pages {
            let (file, id) = href.split_once('#').unwrap();
            let chapter = read(&mut zip, &format!("OEBPS/{file}"));
            let document = roxmltree::Document::parse_with_options(
                &chapter,
                roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
            )
            .unwrap();
            let target = document.descendants().find(|n| n.attribute("id") == Some(id)).unwrap();
            match label {
                "ii & more" => {
                    assert_eq!(target.attribute((OPS, "type")), Some("pagebreak"));
                    assert_eq!(target.next_sibling().and_then(|n| n.text()), Some(" following words."));
                }
                "Foldout" => {
                    let image = document.descendants().skip_while(|node| *node != target)
                        .skip(1).find(|node| node.has_tag_name("img") || node.has_tag_name("h1")).unwrap();
                    assert!(image.has_tag_name("img"));
                    let mut bytes = Vec::new();
                    let member = format!("OEBPS/{}", image.attribute("src").unwrap());
                    zip.by_name(&member).unwrap().read_to_end(&mut bytes).unwrap();
                    assert_eq!(bytes, PNG);
                }
                _ => assert_eq!(target.attribute("role"), Some("doc-pagebreak")),
            }
        }
    }
}

#[test]
fn cfi_print_page_navigation_preserves_the_utf16_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("point.epub");
    let markdown = dir.path().join("point.md");
    let output = dir.path().join("rebuilt.epub");
    let chapter = page(r#"<h1 id="bookconv-page-1">Chapter</h1>
        <p id="print,part">One <em>word</em>A&#x1F600;&amp;B<!-- ignored --> after.</p>"#);
    let nav = page(r#"<nav epub:type="page-list"><ol>
        <li><a href="content.opf#epubcfi(/6/2!/4/4[print^,part]/3:4[wordA😀&amp;,B])">12</a></li>
        <li><a href="content.opf#epubcfi(/6/2!/4/4[print^,part]/3:6[B%20])">13</a></li>
        <li><a href="chapter.xhtml#bookconv-page-1">Ordinary link</a></li>
        <li><a href="content.opf#epubcfi(/6/2!/4/4/3)">Implicit zero</a></li>
        <li><a href="content.opf#epubcfi(/6/2!/4/4/3:2)">Inside surrogate pair</a></li>
        <li><a href="content.opf#epubcfi(/6/2!/4/4/3:4[A😀&amp;,C])">Stale assertion</a></li>
        </ol></nav>"#);
    write_epub(
        &source,
        &[
            ("chapter.xhtml", "application/xhtml+xml", chapter.as_bytes()),
            ("nav.xhtml", "application/xhtml+xml", nav.as_bytes()),
        ],
    );

    convert_file(&source, &markdown, &Options::default()).unwrap();
    let text = std::fs::read_to_string(&markdown).unwrap();
    assert!(text.contains(r#"A😀&<span role="doc-pagebreak" id="bookconv-page-1-" aria-label="12"></span>B "#), "{text}");
    assert!(!text.contains("Inside surrogate pair"));
    assert!(!text.contains("Stale assertion"));
    convert_file(&markdown, &output, &Options::default()).unwrap();

    let chapter = &read_epub(&output).0[0].1;
    let document = roxmltree::Document::parse_with_options(
        chapter,
        roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
    )
    .unwrap();
    let a = document.descendants().find(|n| n.attribute("id") == Some("bookconv-page-1-")).unwrap();
    let b = document.descendants().find(|n| n.attribute("id") == Some("bookconv-page-2")).unwrap();
    assert_eq!(a.prev_sibling().and_then(|n| n.text()), Some("A😀&"));
    assert_eq!(a.next_sibling().and_then(|n| n.text()), Some("B "));
    assert_eq!(b.next_sibling().and_then(|n| n.text()), Some("after."));
    let zero = document.descendants().find(|n| n.attribute("id") == Some("bookconv-page-4")).unwrap();
    assert!(zero.prev_sibling().is_some_and(|n| n.has_tag_name("em")));
    assert_eq!(zero.next_sibling().and_then(|n| n.text()), Some("A😀&"));

    let mut zip = zip::ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
    let mut nav = String::new();
    zip.by_name("OEBPS/nav.xhtml").unwrap().read_to_string(&mut nav).unwrap();
    let doc = roxmltree::Document::parse_with_options(
        &nav,
        roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() },
    )
    .unwrap();
    let ops = "http://www.idpf.org/2007/ops";
    let pages: Vec<_> = doc.descendants().find(|n| n.attribute((ops, "type")) == Some("page-list"))
        .unwrap().descendants().filter(|n| n.has_tag_name("a"))
        .map(|n| (n.text().unwrap(), n.attribute("href").unwrap())).collect();
    assert_eq!(pages, [
        ("12", "ch0001.xhtml#bookconv-page-1-"),
        ("13", "ch0001.xhtml#bookconv-page-2"),
        ("Ordinary link", "ch0001.xhtml#bookconv-page-1"),
        ("Implicit zero", "ch0001.xhtml#bookconv-page-4"),
    ]);
}
