use bookconv::mdexport::{converter, strip_non_content, Backgrounds, Prep, Styles};
use std::sync::Arc;

/// Convert chapters the way `Book::to_markdown` does. Images named in
/// `images` are exported under `img/`.
fn convert_book(chapters: &[(&str, &str)], images: &[&str]) -> Vec<String> {
    let prep = Prep::new();
    let bodies: Vec<_> = chapters.iter().map(|(_, body)| strip_non_content(body)).collect();
    let links = prep.links(chapters.iter().zip(&bodies).map(|((path, _), body)| (*path, body.as_ref())));
    let conv = converter(Arc::new(Styles::default()));
    chapters
        .iter()
        .zip(&bodies)
        .map(|((path, _), body)| {
            let mut image = |p: &str| {
                images
                    .contains(&p)
                    .then(|| format!("img/{}", p.rsplit('/').next().unwrap()))
            };
            let html = prep.rewrite(body, path, &links, &Backgrounds::default(), &mut image);
            let md = conv.convert(html.as_str()).unwrap();
            prep.finish(md.trim(), &links)
        })
        .collect()
}

fn convert(body: &str) -> String {
    convert_book(&[("c1.xhtml", body)], &[]).remove(0)
}

#[test]
fn line_breaks_in_a_bare_pre_stay_line_breaks() {
    assert_eq!(
        convert("<p>before</p><pre>line1<br/>line2<br />line3<BR>line4</pre><p>after</p>"),
        "before\n\n```\nline1\nline2\nline3\nline4\n```\n\nafter"
    );
    assert_eq!(
        convert("<pre><div>d1</div><div>d2</div><p>p1</p>tail</pre>"),
        "```\nd1\nd2\np1\ntail\n```"
    );
    assert_eq!(
        convert("<pre><span>s1</span>\n<span>s2</span></pre>"),
        "```\ns1\ns2\n```"
    );
}

#[test]
fn an_empty_pre_does_not_take_the_text_after_it() {
    assert_eq!(
        convert("<p>one</p><pre/><p>two <b>bold</b></p><pre>real code</pre><p>three</p>"),
        "one\n\ntwo **bold**\n\n```\nreal code\n```\n\nthree"
    );
    assert_eq!(
        convert("<p>a</p><pre id=\"p1\" /><p>b <a href=\"#p1\">l</a></p><pre>x<i>y</i></pre>"),
        "a\n\n<a id=\"p1\"></a>\n\nb [l](#p1)\n\n```\nxy\n```"
    );
}

#[test]
fn empty_xhtml_elements_of_any_kind_do_not_swallow_what_follows() {
    let md = convert(
        "<p>a <code/>b</p><p>c <q/>d</p><section/><p>e</p><ul/><p>f <del/>g <font/>h</p>\
         <h2>Head</h2><p>j <ins/>k <kbd/>l</p><article/><p>m</p>",
    );
    assert!(!md.contains('`'), "{md}");
    assert!(md.contains("\n\n## Head\n\n"), "{md}");
    for paragraph in ["a b", "c d", "e", "f g h", "j k l", "m"] {
        assert!(md.split("\n\n").any(|block| block.trim() == paragraph), "{paragraph:?} in {md}");
    }
    // Inside SVG the short form is already an empty element to an HTML parser.
    let prep = Prep::new();
    let svg = "<svg viewBox=\"0 0 1 1\"><g/><rect width=\"1\" height=\"1\"/></svg><br/><img src=\"x.png\"/>";
    let links = prep.links([("c1.xhtml", svg)].into_iter());
    assert_eq!(
        prep.rewrite(svg, "c1.xhtml", &links, &Backgrounds::default(), &mut |_: &str| None),
        svg
    );
}

#[test]
fn an_anchor_inside_a_code_span_goes_in_front_of_it() {
    assert_eq!(
        convert("<p>See <code>foo <span id=\"tgt\">bar</span> baz</code> end.</p><p><a href=\"#tgt\">go</a></p>"),
        "See <a id=\"tgt\"></a>`foo bar baz` end.\n\n[go](#tgt)"
    );
    // An unclosed `<code>` runs on into the next paragraphs.
    let md = convert(
        "<p>Unclosed <code>code <span id=\"lost\">target</span> more</p><p id=\"alive\">after</p>\
         <p><a href=\"#lost\">to lost</a> <a href=\"#alive\">to alive</a></p>",
    );
    assert!(md.contains("<a id=\"lost\"></a>`code target more`"), "{md}");
    assert!(md.contains("<a id=\"alive\"></a>`after`"), "{md}");
    // Backticks that are text do not make a code span.
    assert_eq!(
        convert("<p>a `lit <span id=\"k\">z</span>` <a href=\"#k\">1</a></p>"),
        "a \\`lit <a id=\"k\"></a>z\\` [1](#k)"
    );
}

#[test]
fn placeholder_text_in_the_book_stays_text() {
    let md = convert(
        "<p id=\"real\">Real target</p><p>Literal BCANCHOR0Z and BCANCHO&#82;0Z text</p>\
         <pre>BCANCHOR0Z</pre><p><a href=\"#real\">go</a></p>",
    );
    assert_eq!(
        md,
        "<a id=\"real\"></a>Real target\n\nLiteral BCANCHOR0Z and BCANCHOR0Z text\n\n```\nBCANCHOR0Z\n```\n\n[go](#real)"
    );
}

#[test]
fn placeholders_cannot_be_predicted_from_one_book_to_the_next() {
    let prep = Prep::new();
    let body = "<p id=\"real\">Real target</p><p><a href=\"#real\">go</a></p>";
    let rewritten = |links| {
        prep.rewrite(body, "c1.xhtml", &links, &Backgrounds::default(), &mut |_: &str| None)
    };
    let first = rewritten(prep.links([("c1.xhtml", body)].into_iter()));
    let second = rewritten(prep.links([("c1.xhtml", body)].into_iter()));
    assert_ne!(first, second);
}

#[test]
fn svg_descriptions_are_not_book_text() {
    let chapter = "<p>x</p><svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" viewBox=\"0 0 1 1\">\
                   <title id=\"t\">SVGTITLE</title><desc>SVGDESC</desc><image width=\"1\" height=\"1\" xlink:href=\"i.png\"/></svg>\
                   <p>y <a href=\"#t\">picture</a></p>";
    let md = convert_book(&[("c1.xhtml", chapter)], &["i.png"]).remove(0);
    assert!(!md.contains("SVGTITLE") && !md.contains("SVGDESC"), "{md}");
    assert!(md.contains("![](img/i.png)"), "{md}");
    assert!(md.contains("<a id=\"t\"></a>") && md.contains("[picture](#t)"), "{md}");
    // A description that never ends must not take the chapter with it.
    let unclosed = convert("<svg viewBox=\"0 0 1 1\"><title>T</svg><p>kept</p>");
    assert!(unclosed.contains("kept"), "{unclosed}");
}

#[test]
fn a_link_to_a_picture_of_the_book_points_at_the_exported_file() {
    let md = convert_book(
        &[("text/c1.xhtml", "<p><a href=\"../images/map.png#top\">full size</a> <a href=\"gone.png\">gone</a></p>")],
        &["images/map.png"],
    )
    .remove(0);
    assert_eq!(md, "[full size](img/map.png) [gone](gone.png)");
}

#[test]
fn unclosed_formatting_elements_are_bounded() {
    let blocks = 3000;
    let body: String = (0..blocks)
        .map(|i| format!("<div><b class=\"c{i}\">x<I id=\"i{i}\">y<font size=\"{i}\">z</div>"))
        .collect();
    let prep = Prep::new();
    let links = prep.links([("c1.xhtml", body.as_str())].into_iter());
    let html = prep.rewrite(&body, "c1.xhtml", &links, &Backgrounds::default(), &mut |_: &str| None);
    let closed = html.matches("</b>").count() + html.matches("</i>").count() + html.matches("</font>").count();
    assert!(closed >= blocks * 3 - 16, "{closed} end tags written");
    let md = converter(Arc::new(Styles::default())).convert(&html).unwrap();
    assert_eq!(md.matches('x').count(), blocks);
    assert_eq!(md.matches('z').count(), blocks);
}

#[test]
fn a_tag_start_the_rewrite_cannot_read_is_text() {
    let prep = Prep::new();
    let rewrite = |body: &str| {
        let links = prep.links([("c1.xhtml", body)].into_iter());
        prep.rewrite(body, "c1.xhtml", &links, &Backgrounds::default(), &mut |_: &str| None)
    };
    for hidden in ["<b title=\"<\" class=\"c1\">", "<b a=< class=\"c1\">", "<i <b class=\"c1\">"] {
        let html = rewrite(&format!("<div>{hidden}x</div>"));
        assert!(html.starts_with("<div>&lt;"), "{html}");
    }
    assert_eq!(rewrite("<p>1 < 2, a<!-- c --> <?x y?></p>"), "<p>1 < 2, a<!-- c --> <?x y?></p>");
    // The words after an unescaped `<` used to disappear into a tag.
    let md = convert("<p>if x <y then stop</p><p>next</p>");
    assert!(md.contains("then stop") && md.contains("next"), "{md}");
}
