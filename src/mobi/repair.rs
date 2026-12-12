//! Conformance repairs for well-formed KF8 XHTML and CSS.
//!
//! Calibre's KF8 writer drops namespace prefixes (`epub:type` becomes `type`,
//! MathML loses its namespace) and leaves references to files that Kindle
//! cannot carry (scripts, alternate style sheets, media). Each repair edits the
//! original markup in place so text, IDs and links are retained.

use percent_encoding::percent_decode_str;
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;

const XHTML: &str = "http://www.w3.org/1999/xhtml";
const OPS: &str = "http://www.idpf.org/2007/ops";
const SSML: &str = "http://www.w3.org/2001/10/synthesis";
const MATHML: &str = "http://www.w3.org/1998/Math/MathML";

/// Elements whose `type` attribute is a media type.
const MEDIA_TYPED: &[&str] = &["a", "area", "link", "object", "embed", "source"];
/// Elements whose `type` attribute has its own HTML meaning.
const OWN_TYPE: &[&str] = &["script", "style", "input", "button", "menu"];
const LIST_MARKERS: &[&str] = &["1", "a", "A", "i", "I", "disc", "circle", "square", "none"];

/// Vocabularies that epub:type values may use only after declaring the prefix.
const VOCABULARIES: &[(&str, &str)] = &[
    ("z3998", "http://www.daisy.org/z3998/2012/vocab/structure/#"),
    ("media", "http://www.idpf.org/epub/vocab/overlays/#"),
];

/// Resolve a relative reference against an absolute http(s) base URL.
fn join_url(base: &str, reference: &str) -> String {
    let scheme_end = base.find("://").map_or(0, |i| i + 3);
    let origin_end = base[scheme_end..].find('/').map_or(base.len(), |i| scheme_end + i);
    if reference.starts_with('/') {
        return format!("{}{}", &base[..origin_end], reference);
    }
    let path_end = base.find(['?', '#']).unwrap_or(base.len());
    let directory = match base[..path_end].rfind('/') {
        Some(slash) if slash >= origin_end => &base[..=slash],
        _ => return format!("{}/{}", &base[..origin_end], reference),
    };
    format!("{directory}{reference}")
}

/// The file a local reference points to, or `None` for remote, empty and same-document references.
fn local_target(reference: &str) -> Option<String> {
    let path = reference.split(['#', '?']).next().unwrap_or("").trim();
    if path.is_empty() {
        return None;
    }
    let scheme_end = path.find(':');
    let first_slash = path.find('/');
    if scheme_end.is_some_and(|colon| first_slash.is_none_or(|slash| colon < slash)) || path.starts_with("//") {
        return None;
    }
    Some(percent_decode_str(path).decode_utf8_lossy().into_owned())
}

/// The range of an attribute together with the whitespace before it.
fn with_leading_space(source: &str, range: Range<usize>) -> Range<usize> {
    let before = source[..range.start].trim_end_matches([' ', '\t', '\r', '\n']).len();
    before..range.end
}

/// Repair one XHTML document. `exists` reports whether a file name is part of the book.
pub(super) fn repair_document(document: &mut String, exists: &dyn Fn(&str) -> bool) {
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(tree) = roxmltree::Document::parse_with_options(document, options) else {
        return;
    };
    let source = document.as_str();
    let root = tree.root_element();
    // (range, replacement); a removal is an empty replacement.
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut removed: Vec<Range<usize>> = Vec::new();
    let (mut needs_epub, mut needs_ssml) = (false, false);
    let mut vocabularies: Vec<&(&str, &str)> = Vec::new();
    // Relative links in a document with a remote <base> point at that site, not into the book.
    let base = tree
        .descendants()
        .find(|node| node.has_tag_name((XHTML, "base")))
        .and_then(|node| node.attribute("href"))
        .filter(|href| href.starts_with("http://") || href.starts_with("https://"));

    for node in tree.descendants().filter(|node| node.is_element()) {
        let tag = node.tag_name();
        if tag.namespace() != Some(XHTML) {
            continue;
        }
        let name = tag.name();
        let missing = |attribute: &str| {
            node.attribute(attribute)
                .and_then(local_target)
                .is_some_and(|target| !exists(&target))
        };
        let drop_element = match name {
            "base" | "trigger" => true,
            // Only style sheets: other link relations (icons, metadata) are not fetched.
            "link" => {
                missing("href")
                    && node.attribute("rel").is_some_and(|rel| {
                        rel.split_whitespace().any(|kind| kind.eq_ignore_ascii_case("stylesheet"))
                    })
            }
            "script" | "source" | "track" => missing("src"),
            _ => false,
        };
        // An element with an ID can be a link target, so it stays.
        if drop_element && node.attribute("id").is_none() {
            removed.push(node.range());
            continue;
        }
        // A prefix-less epub:switch keeps its default branch; an object whose data file
        // is not in the book keeps its fallback content.
        let keep_inside = match name {
            "switch" => Some(node.children().find(|child| child.has_tag_name((XHTML, "default")))),
            "object" if missing("data") => Some(Some(node)),
            _ => None,
        };
        if let Some(holder) = keep_inside {
            let fallback: String = holder
                .into_iter()
                .flat_map(|holder| holder.children())
                .filter(|child| !child.has_tag_name((XHTML, "param")))
                .map(|child| &source[child.range()])
                .collect();
            edits.push((node.range(), fallback));
            removed.push(node.range());
            continue;
        }
        // MathML that lost its namespace: declare it on the root math element and
        // leave everything inside to MathML's own attribute rules.
        if node.ancestors().skip(1).any(|parent| parent.has_tag_name((XHTML, "math"))) {
            continue;
        }
        if name == "math" {
            let at = node.range().start + 1 + name.len();
            edits.push((at..at, format!(" xmlns=\"{MATHML}\"")));
            continue;
        }
        for attribute in node.attributes().filter(|attribute| attribute.namespace().is_none()) {
            let value = attribute.value().trim();
            match attribute.name() {
                "src" | "poster" if matches!(name, "audio" | "video") => {
                    if local_target(value).is_some_and(|target| !exists(&target)) {
                        edits.push((with_leading_space(source, attribute.range()), String::new()));
                    }
                }
                "href" if name == "a" => {
                    if let (Some(base), Some(target)) = (base, local_target(value)) {
                        if !exists(&target) {
                            let absolute = join_url(base, value).replace('&', "&amp;").replace('"', "&quot;");
                            edits.push((attribute.range_value(), absolute));
                        }
                    }
                }
                "nowrap" if matches!(name, "td" | "th") => {
                    edits.push((with_leading_space(source, attribute.range()), String::new()));
                }
                "ph" | "alphabet" => {
                    edits.push((attribute.range_qname(), format!("ssml:{}", attribute.name())));
                    needs_ssml = true;
                }
                "type" => {
                    let keep = OWN_TYPE.contains(&name)
                        || (MEDIA_TYPED.contains(&name) && value.contains('/'))
                        || (name == "ol" && matches!(value, "1" | "a" | "A" | "i" | "I"));
                    if keep {
                        continue;
                    }
                    let obsolete_marker =
                        matches!(name, "ul" | "li" | "ol") && LIST_MARKERS.contains(&value);
                    if obsolete_marker || value.is_empty() || node.attribute((OPS, "type")).is_some() {
                        edits.push((with_leading_space(source, attribute.range()), String::new()));
                    } else {
                        edits.push((attribute.range_qname(), "epub:type".to_string()));
                        needs_epub = true;
                        for vocabulary in VOCABULARIES {
                            let used = value.split_whitespace().any(|term| {
                                term.strip_prefix(vocabulary.0).is_some_and(|rest| rest.starts_with(':'))
                            });
                            if used && !vocabularies.contains(&vocabulary) {
                                vocabularies.push(vocabulary);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let root_name_end = root.range().start + 1 + source[root.range().start + 1..]
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(0);
    for (needed, prefix, namespace) in [(needs_epub, "epub", OPS), (needs_ssml, "ssml", SSML)] {
        if needed && root.lookup_namespace_uri(Some(prefix)) != Some(namespace) {
            edits.push((root_name_end..root_name_end, format!(" xmlns:{prefix}=\"{namespace}\"")));
        }
    }
    // Vocabulary prefixes used by restored epub:type values must be declared on the root.
    if !vocabularies.is_empty() && root.attribute((OPS, "prefix")).is_none() {
        let declared: Vec<String> = vocabularies
            .iter()
            .map(|(prefix, uri)| format!("{prefix}: {uri}"))
            .collect();
        let existing = root.attributes().find(|a| a.namespace().is_none() && a.name() == "prefix");
        match existing {
            // Calibre flattens epub:prefix to prefix as well.
            Some(attribute) => edits.push((attribute.range_qname(), "epub:prefix".to_string())),
            None => edits.push((
                root_name_end..root_name_end,
                format!(" epub:prefix=\"{}\"", declared.join(" ")),
            )),
        }
    }
    for range in &removed {
        if !edits.iter().any(|(edit, _)| edit == range) {
            edits.push((range.clone(), String::new()));
        }
    }
    // Drop edits that fall inside a removed or replaced element, then apply from the end.
    edits.retain(|(range, _)| {
        !removed
            .iter()
            .any(|gone| gone != range && gone.start <= range.start && range.end <= gone.end)
    });
    edits.sort_by(|a, b| b.0.start.cmp(&a.0.start).then(b.0.end.cmp(&a.0.end)));
    if edits.is_empty() {
        return;
    }
    let mut repaired = document.clone();
    for (range, replacement) in edits {
        repaired.replace_range(range, &replacement);
    }
    *document = repaired;
}

/// Remove `@font-face` rules whose only source is an empty `url()`, left behind when a font is dropped.
pub(super) fn repair_css(css: &str) -> String {
    static EMPTY_FONT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)@font-face\s*\{[^{}]*\bsrc\s*:\s*url\(\s*(?:""|'')?\s*\)\s*;?[^{}]*\}\s*"#).unwrap()
    });
    EMPTY_FONT.replace_all(css, "").into_owned()
}

#[cfg(test)]
mod tests {
    use super::{repair_css, repair_document};

    fn repaired(body: &str, root_attributes: &str) -> String {
        let mut document = format!(
            "<!DOCTYPE html><html xmlns=\"http://www.w3.org/1999/xhtml\"{root_attributes}><head><title>T</title>\
<base href=\"https://example.org/x\"/><link rel=\"stylesheet\" href=\"flow0001.css\"/>\
<link rel=\"alternate stylesheet\" href=\"night.css\"/><script src=\"missing.js\"></script></head><body>{body}</body></html>"
        );
        repair_document(&mut document, &|name| name == "flow0001.css" || name == "part0002.xhtml");
        assert!(roxmltree::Document::parse_with_options(
            &document,
            roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }
        )
        .is_ok());
        document
    }

    #[test]
    fn restores_dropped_epub_and_ssml_prefixes() {
        let xhtml = repaired(
            r##"<nav type="toc" id="toc"><ol type="list"><li type="disc"><a type="noteref" href="#n1">1</a></li></ol></nav>
<ol type="a"><li>x</li></ol><a type="application/pdf" href="https://example.org/a.pdf">pdf</a>
<aside type="footnote" id="n1"><span ph="t&#601;">word</span></aside><table><tr><td nowrap="nowrap">c</td></tr></table>"##,
            "",
        );
        assert!(xhtml.contains(r#"<html xmlns:epub="http://www.idpf.org/2007/ops" xmlns:ssml="http://www.w3.org/2001/10/synthesis" xmlns="http://www.w3.org/1999/xhtml">"#)
            || xhtml.contains(r#"<html xmlns:ssml="http://www.w3.org/2001/10/synthesis" xmlns:epub="http://www.idpf.org/2007/ops" xmlns="http://www.w3.org/1999/xhtml">"#));
        assert!(xhtml.contains(r##"<nav epub:type="toc" id="toc"><ol epub:type="list"><li><a epub:type="noteref" href="#n1">1</a>"##));
        assert!(xhtml.contains(r#"<ol type="a">"#));
        assert!(xhtml.contains(r#"<a type="application/pdf""#));
        assert!(xhtml.contains(r#"<aside epub:type="footnote" id="n1"><span ssml:ph="t&#601;">word</span>"#));
        assert!(xhtml.contains("<td>c</td>"));
    }

    #[test]
    fn keeps_existing_prefix_declarations() {
        let xhtml = repaired(
            r#"<p type="bridgehead" epub:type="bridgehead">x</p><p type="z3998:verse">y</p>"#,
            r#" xmlns:epub="http://www.idpf.org/2007/ops""#,
        );
        assert_eq!(xhtml.matches("xmlns:epub").count(), 1);
        assert!(xhtml.contains(r#"<p epub:type="bridgehead">x</p><p epub:type="z3998:verse">y</p>"#));
    }

    #[test]
    fn removes_references_to_files_outside_the_book() {
        let xhtml = repaired(
            r#"<video src="clip.mp4" poster="part0002.xhtml" controls="controls"><source src="clip.webm"/><track src="subs.vtt"/>fallback</video>
<script src="https://example.org/remote.js"></script><trigger ref="x"/><p><a href="gone.xhtml">kept link</a></p>"#,
            "",
        );
        assert!(!xhtml.contains("<base"));
        assert!(xhtml.contains(r#"<link rel="stylesheet" href="flow0001.css"/>"#));
        assert!(!xhtml.contains("night.css") && !xhtml.contains("missing.js"));

        // A link that is not a style sheet, or that carries an ID, is left alone.
        let mut document = r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>T</title><link rel="icon" href="cover.png" id="target"/><link rel="stylesheet" href="gone.css" id="css"/></head><body><p>x</p></body></html>"#.to_string();
        let original = document.clone();
        repair_document(&mut document, &|_| false);
        assert_eq!(document, original);
        assert!(xhtml.contains(r#"<video poster="part0002.xhtml" controls="controls">fallback</video>"#));
        assert!(xhtml.contains("remote.js") && !xhtml.contains("<trigger"));
        // The test document has a remote base, so the dead relative link resolves against it.
        assert!(xhtml.contains(r#"<a href="https://example.org/gone.xhtml">kept link</a>"#));
    }

    #[test]
    fn restores_mathml_namespace_and_switch_fallback() {
        let xhtml = repaired(
            r#"<p><math alttext="x"><mi type="x">x</mi></math></p><switch id="s"><case required-namespace="n"><math><mi>y</mi></math></case><default><p>Plain <b>fallback</b></p></default></switch>"#,
            "",
        );
        assert!(xhtml.contains(r#"<math xmlns="http://www.w3.org/1998/Math/MathML" alttext="x"><mi type="x">x</mi></math>"#));
        assert!(xhtml.contains("</p><p>Plain <b>fallback</b></p></body>"));
        assert!(!xhtml.contains("<switch") && !xhtml.contains("<case"));

        let xhtml = repaired(
            r#"<div><object data="widget.xml" type="application/x-demo"><param name="a" value="b"/><p>Shown <i>instead</i></p></object><object data="flow0001.css" type="text/css">kept</object></div>"#,
            "",
        );
        assert!(xhtml.contains(r#"<div><p>Shown <i>instead</i></p><object data="flow0001.css" type="text/css">kept</object></div>"#));
    }

    #[test]
    fn declares_vocabularies_and_resolves_links_against_a_remote_base() {
        let xhtml = repaired(
            r##"<p type="z3998:verse">v</p><p><a href="wiki/Page?x=1&amp;y=2">wiki</a> <a href="/w/index.php">root</a> <a href="part0002.xhtml#a">in book</a> <a href="#local">local</a></p>"##,
            "",
        );
        assert!(xhtml.contains(r#" epub:prefix="z3998: http://www.daisy.org/z3998/2012/vocab/structure/#""#));
        assert!(xhtml.contains(r#"<a href="https://example.org/wiki/Page?x=1&amp;y=2">wiki</a>"#));
        assert!(xhtml.contains(r#"<a href="https://example.org/w/index.php">root</a>"#));
        assert!(xhtml.contains(r##"<a href="part0002.xhtml#a">in book</a> <a href="#local">local</a>"##));
    }

    #[test]
    fn drops_font_faces_without_a_source() {
        let css = "p{margin:0}\n@font-face {\n  font-family: \"X\";\n  src: url();\n}\n@font-face{font-family:Y;src:url(res0001.ttf)}\nq{}";
        assert_eq!(repair_css(css), "p{margin:0}\n@font-face{font-family:Y;src:url(res0001.ttf)}\nq{}");
    }
}
