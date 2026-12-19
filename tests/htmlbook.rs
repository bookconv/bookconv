use pagemink::{convert_file, htmlbook, md2epub::Options};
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
            ("Bird count", "part-2.xhtml#pagemink-heading-1", 1),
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
    assert!(!upper.contains("<svg"));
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
        "pagemink-htmlz-{}-{}",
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

#[test]
fn html_and_htmlz_keep_static_svg_artwork_and_reuse_it_in_css() {
    let fixtures = Path::new("tests/fixtures/html-vector");
    let epub = tempfile::tempdir().unwrap();
    let archive = epub.path().join("vector.htmlz");
    let mut zip = ZipWriter::new(std::fs::File::create(&archive).unwrap());
    for name in ["index.html", "route.svg", "beacon.svg"] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&std::fs::read(fixtures.join(name)).unwrap())
            .unwrap();
    }
    zip.finish().unwrap();

    for input in [fixtures.join("index.html"), archive] {
        let output = epub.path().join("vector.epub");
        convert_file(&input, &output, &Options::default()).unwrap();
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&output).unwrap()).unwrap();
        let manifest = zip.by_name("OEBPS/content.opf").unwrap();
        let opf = std::io::read_to_string(manifest).unwrap();
        assert_eq!(opf.matches("media-type=\"image/svg+xml\"").count(), 2);
        for (index, name) in ["route.svg", "beacon.svg"].into_iter().enumerate() {
            use std::io::Read;
            let mut actual = Vec::new();
            zip.by_name(&format!("OEBPS/image-{}.svg", index + 1))
                .unwrap()
                .read_to_end(&mut actual)
                .unwrap();
            assert_eq!(actual, std::fs::read(fixtures.join(name)).unwrap());
        }
        let xhtml = std::io::read_to_string(zip.by_name("OEBPS/part-1.xhtml").unwrap()).unwrap();
        assert!(xhtml.contains("src=\"image-1.svg\""));
        assert!(xhtml.contains("alt=\"A blue route connects two orange landing points.\""));
        assert!(xhtml.contains("src=\"image-2.svg\""));
        let css = std::io::read_to_string(zip.by_name("OEBPS/style-1.css").unwrap()).unwrap();
        assert!(css.contains("background-image: url(\"image-1.svg\")"));
    }
}

#[test]
fn embedded_svg_keeps_local_geometry_without_active_or_external_content() {
    use base64::prelude::{Engine, BASE64_STANDARD};
    let input = tempfile::Builder::new().suffix(".html").tempfile().unwrap();
    let svg = r##"<?xml-stylesheet href="outside.css"?>
      <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
        xml:base="https://example.invalid/" width="20" height="20" onload="remote()">
        <defs><circle id="dot" r="9"/></defs>
        <script>remote()</script>
        <foreignObject><p xmlns="http://www.w3.org/1999/xhtml">outside</p></foreignObject>
        <image xlink:href="outside.png"/>
        <style>@import url(outside.css);</style>
        <rect width="20" height="20" style="fill: url(outside.svg); stroke: #000"/>
        <use xlink:href="#dot" x="10" y="10"/>
        <use xlink:href="outside.svg#dot"/>
      </svg>"##;
    std::fs::write(
        input.path(),
        format!(
            r#"<title>Embedded artwork</title><img src="data:image/svg+xml;base64,{}" alt="Dot">"#,
            BASE64_STANDARD.encode(svg)
        ),
    )
    .unwrap();
    let book = htmlbook::read(input.path(), &Options::default()).unwrap();
    let svg = std::str::from_utf8(&book.resources[0].data).unwrap();
    roxmltree::Document::parse(svg).unwrap();
    for dropped in [
        "example.invalid",
        "outside",
        "xml-stylesheet",
        "onload",
        "remote",
        "foreignObject",
    ] {
        assert!(!svg.contains(dropped), "unexpected {dropped} in {svg}");
    }
    assert!(svg.contains("xlink:href=\"#dot\""));
    assert_eq!(svg.matches("<use ").count(), 1);
    assert!(svg.contains("style=\"fill: none; stroke: #000\""));
    assert!(book.parts[0].xhtml.contains("alt=\"Dot\""));
}

#[test]
fn html_imports_rebase_nested_styles_and_preserve_cascade_conditions() {
    let root = Path::new("tests/fixtures/html-imports");
    let files = [
        "index.html",
        "styles/main.css",
        "styles/inline.css",
        "styles/theme/base.css",
        "styles/theme/shared.css",
        "styles/theme/wide.css",
        "styles/theme/layers.css",
        "styles/river.png",
    ];
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("imports.htmlz");
    let mut zip = ZipWriter::new(std::fs::File::create(&archive).unwrap());
    for file in files {
        zip.start_file(file, SimpleFileOptions::default()).unwrap();
        zip.write_all(&std::fs::read(root.join(file)).unwrap())
            .unwrap();
    }
    zip.finish().unwrap();

    for input in [root.join("index.html"), archive] {
        let book = htmlbook::read(&input, &Options::default()).unwrap();
        assert_eq!(book.styles.len(), 7);
        assert_eq!(book.resources.len(), 1);
        assert_eq!(
            book.resources[0].data,
            std::fs::read(root.join(files[7])).unwrap()
        );
        let sheet = |index: usize| book.styles[index - 1].content.trim();
        assert_eq!(sheet(1), "#no-print { color: rgb(16, 32, 64); }");
        assert!(sheet(2).contains("@import url(\"style-1.css\");"));
        assert!(sheet(2).contains("url(\"image-1.png\")"));
        assert_eq!(sheet(2).matches("@import").count(), 1);
        assert!(sheet(3).contains("@import url(\"style-1.css\");"));
        assert!(sheet(5).contains(
            "@import url(\"style-3.css\") supports(display: grid) screen and (min-width: 600px);"
        ));
        assert!(sheet(5).contains("@import url(\"style-4.css\") layer(notes);"));
        assert_eq!(sheet(5).matches("@import").count(), 3);
        assert_eq!(sheet(7), "@import url(\"style-6.css\") print;");
        assert!(book.parts[0].xhtml.contains("href=\"style-5.css\""));
        assert!(book.parts[0].xhtml.contains("href=\"style-7.css\""));
    }
}

#[test]
fn inline_svg_keeps_svg_ids_styles_and_text_and_filters_active_content() {
    let fixtures = Path::new("tests/fixtures/html-inline-svg");
    let book = htmlbook::read(&fixtures.join("index.html"), &Options::default()).unwrap();
    let xhtml = &book.parts[0].xhtml;
    let doc = roxmltree::Document::parse_with_options(
        xhtml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .unwrap();
    let ns = "http://www.w3.org/2000/svg";
    let figures: Vec<_> = doc
        .descendants()
        .filter(|node| node.has_tag_name((ns, "svg")))
        .collect();
    assert_eq!(figures.len(), 2);
    assert_eq!(figures[0].attribute("viewBox"), Some("0 0 240 120"));
    assert!(figures[0]
        .descendants()
        .any(|n| n.has_tag_name((ns, "linearGradient"))));
    assert!(figures[1]
        .descendants()
        .any(|n| n.has_tag_name((ns, "text")) && n.text() == Some("Mooring line")));
    assert!(book.styles[0].content.contains("url(\"#water\")"));
    assert!(xhtml.contains("href=\"part-1.xhtml#harbour\""));
    assert!(xhtml.contains("xlink:href=\"#beacon\""));

    let input = tempfile::Builder::new().suffix(".html").tempfile().unwrap();
    std::fs::write(input.path(), r##"<h1>Title</h1><svg onload="active()"><script>active()</script>
    <foreignObject><p>excluded</p></foreignObject><image href="https://example.invalid/image"/>
    <defs><circle id="local" r="2"/></defs><use href="https://example.invalid/shape"/>
    <use href="#local"/><text>Vector text</text>
    <style type="text/plain">discard this</style><style>@import "external.css"; .x { fill: red; }</style></svg>"##).unwrap();
    let output = htmlbook::read(input.path(), &Options::default()).unwrap();
    let cleaned = &output.parts[0].xhtml;
    for forbidden in [
        "onload",
        "<script",
        "foreignObject",
        "excluded",
        "example.invalid",
        "external.css",
        "discard this",
    ] {
        assert!(!cleaned.contains(forbidden), "{cleaned}");
    }
    assert!(cleaned.contains("href=\"#local\""));
    assert!(cleaned.contains("Vector text"));
    assert!(cleaned.contains(".x { fill: red; }"));
}
