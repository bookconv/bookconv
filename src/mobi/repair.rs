//! Conformance repairs for well-formed KF8 XHTML and CSS.
//!
//! Calibre's KF8 writer drops namespace prefixes (`epub:type` becomes `type`,
//! MathML loses its namespace) and leaves references to files that Kindle
//! cannot carry (scripts, alternate style sheets, media). Each repair edits the
//! original markup in place so text, IDs and links are retained.

use percent_encoding::percent_decode_str;
use regex::Regex;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::LazyLock;
use url::Url;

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

/// The file a local reference points to, or `None` for remote, empty and same-document references.
/// Deepest element nesting a page may have and still be repaired.
pub(super) const MAX_NESTING: usize = 256;

/// Elements that run code or bring another document into the page.
const ACTIVE: &[&str] = &["script", "iframe", "frame", "frameset", "embed", "applet", "portal", "fencedframe"];
/// Attributes that fetch something, or send something, when a page is opened or used.
const FETCHED: &[&str] = &[
    "src", "srcset", "poster", "data", "background", "lowsrc", "dynsrc", "manifest", "codebase",
    "archive", "classid", "ping", "action", "formaction", "longdesc", "usemap", "profile", "cite",
];
/// SVG elements whose `href` is loaded rather than followed by the reader.
const HREF_LOADS: &[&str] = &["image", "use", "feimage", "tref", "mpath", "script", "link", "pattern", "filter", "textpath"];

/// A reference that leaves the book: any scheme, or a `//host` address.
/// A converted book must not fetch from, or report to, anywhere outside itself.
fn outside(value: &str) -> bool {
    let value: String = value.chars().filter(|c| !c.is_whitespace() && !c.is_control()).collect();
    if value.is_empty() || value.starts_with('#') {
        return false;
    }
    let path = value.split(['#', '?']).next().unwrap_or("");
    let scheme_end = path.find(':');
    let first_slash = path.find('/');
    scheme_end.is_some_and(|colon| first_slash.is_none_or(|slash| colon < slash))
        || value.starts_with("//")
        || value.starts_with("\\\\")
        || value.starts_with("/\\")
}

/// A link that runs code or opens an inline document when followed.
fn runs_code(value: &str) -> bool {
    let value: String = value
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .flat_map(char::to_lowercase)
        .collect();
    ["javascript:", "vbscript:", "data:", "livescript:", "mocha:"].iter().any(|scheme| value.starts_with(scheme))
}

/// CSS with every outside load taken out. Returns `None` when there is
/// nothing to take out, so ordinary style sheets stay byte for byte as written.
pub(super) fn css_without_loads(css: &str) -> Option<String> {
    let lower = css.to_ascii_lowercase();
    // An escape can spell any of the words below, so its presence means: check properly.
    let escaped = css.contains('\\');
    let suspicious = ["expression", "image-set", "src(", "paint(", "behavior", "-moz-binding"]
        .iter()
        .any(|word| lower.contains(word))
        || (escaped && (lower.contains('(') || lower.contains('@')));
    let mut hit = false;
    let rewritten = crate::htmlbook::css::rewrite_keeping_imports(css, &mut |url| {
        if outside(url) && !url.trim_start().to_ascii_lowercase().starts_with("data:image/") {
            hit = true;
            None
        } else {
            Some(url.to_string())
        }
    });
    (hit || suspicious).then_some(rewritten)
}

/// True when the markup nests deeper than `limit` elements. The XML parser
/// used for repairs recurses once per level, so a page nested tens of
/// thousands deep would otherwise overflow the stack.
pub(super) fn nested_beyond(markup: &str, limit: usize) -> bool {
    let bytes = markup.as_bytes();
    let (mut depth, mut i) = (0usize, 0usize);
    while let Some(at) = bytes[i..].iter().position(|&b| b == b'<') {
        i += at + 1;
        match bytes.get(i) {
            Some(b'/') => depth = depth.saturating_sub(1),
            Some(b'!') => {
                // Comments and CDATA can hold a bare '<'.
                let rest = &markup[i..];
                let end = if rest.starts_with("!--") {
                    rest.find("-->").map(|e| e + 3)
                } else if rest.starts_with("![CDATA[") {
                    rest.find("]]>").map(|e| e + 3)
                } else {
                    rest.find('>').map(|e| e + 1)
                };
                match end {
                    Some(end) => i += end,
                    None => break,
                }
            }
            Some(b'?') => {}
            Some(_) => {
                // Find the end of the tag, stepping over quoted attribute values.
                let (mut quote, mut j) = (0u8, i);
                while j < bytes.len() {
                    let b = bytes[j];
                    if quote != 0 {
                        if b == quote {
                            quote = 0;
                        }
                    } else if b == b'"' || b == b'\'' {
                        quote = b;
                    } else if b == b'>' {
                        break;
                    }
                    j += 1;
                }
                if j >= bytes.len() {
                    break;
                }
                if bytes[j - 1] != b'/' {
                    depth += 1;
                    if depth > limit {
                        return true;
                    }
                }
                i = j + 1;
            }
            None => break,
        }
    }
    false
}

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

/// A default namespace declared in a start tag.
static DEFAULT_XMLNS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\sxmlns\s*=").unwrap());

/// The offset just past the `>` that closes the start tag beginning at `start`.
fn start_tag_end(source: &str, start: usize) -> Option<usize> {
    let mut quote = None;
    let close = source.as_bytes()[start..].iter().position(|&byte| match quote {
        Some(open) => {
            if byte == open {
                quote = None;
            }
            false
        }
        None if matches!(byte, b'"' | b'\'') => {
            quote = Some(byte);
            false
        }
        None => byte == b'>',
    })?;
    Some(start + close + 1)
}

/// The content between an element's start and end tags, or `None` for an empty-element tag.
fn content_range(source: &str, element: Range<usize>) -> Option<Range<usize>> {
    let start = start_tag_end(source, element.start)?;
    let end = element.start + source[element.clone()].rfind("</")?;
    (start <= end && !source[..start].ends_with("/>")).then_some(start..end)
}

/// Calibre can flatten EPUB switching elements and their alternative's root
/// to XHTML. Repair a well-formed switch while retaining its default branch.
fn restore_switch(
    node: roxmltree::Node<'_, '_>,
    source: &str,
    edits: &mut Vec<(Range<usize>, String)>,
    preserved: &mut Vec<Range<usize>>,
) -> Option<()> {
    use crate::util::xml_escape;

    let unprefixed = |node: roxmltree::Node, name| {
        node.has_tag_name((XHTML, name))
            && source[node.range().start + 1..]
                .strip_prefix(name)
                .is_some_and(|rest| rest.starts_with([' ', '\t', '\r', '\n', '/', '>']))
    };
    let epub_prefix_available = |node: roxmltree::Node| {
        node.lookup_namespace_uri(Some("epub")).is_none_or(|ns| ns == OPS)
    };
    let children: Vec<_> = node.children().filter(roxmltree::Node::is_element).collect();
    let (default, cases) = children.split_last()?;
    if !unprefixed(node, "switch")
        || !unprefixed(*default, "default")
        || cases.is_empty()
        || !epub_prefix_available(node)
        || !epub_prefix_available(*default)
        || node.children().any(|child| child.is_text() && !child.text().unwrap_or("").trim().is_empty())
    {
        return None;
    }
    let mut restored = Vec::new();
    for case in cases {
        if !unprefixed(*case, "case") || !epub_prefix_available(*case) {
            return None;
        }
        let namespace = case.attribute("required-namespace")?;
        if namespace == XHTML || namespace == OPS || Url::parse(namespace).is_err() {
            return None;
        }
        let mut elements = case.children().filter(roxmltree::Node::is_element);
        let foreign = elements.next()?;
        if elements.next().is_some()
            || case.children().any(|child| child.is_text() && !child.text().unwrap_or("").trim().is_empty())
        {
            return None;
        }
        let content = case.range();
        let mut markup = source[content.clone()].to_owned();
        if foreign.tag_name().namespace() != Some(namespace) {
            let name = foreign.tag_name().name();
            if !unprefixed(foreign, name) {
                return None;
            }
            let at = foreign.range().start + 1 + name.len();
            let opening = &source[at..foreign
                .first_child()
                .map_or(foreign.range().end, |child| child.range().start)];
            // A namespace already declared on the tag cannot be redeclared.
            if DEFAULT_XMLNS.is_match(opening) {
                return None;
            }
            markup.insert_str(at - content.start, &format!(" xmlns=\"{}\"", xml_escape(namespace)));
        }
        let close = markup.rfind("</case")?;
        markup.insert_str(close + 2, "epub:");
        markup.insert_str(1, "epub:");
        restored.push((content, markup));
    }
    for wrapper in [node, *default] {
        let range = wrapper.range();
        edits.push((range.start + 1..range.start + 1, "epub:".into()));
        if let Some(close) = source[range.clone()].rfind(&format!("</{}", wrapper.tag_name().name())) {
            let at = range.start + close + 2;
            edits.push((at..at, "epub:".into()));
        }
    }
    preserved.extend(restored.iter().map(|(range, _)| range.clone()));
    edits.extend(restored);
    Some(())
}

fn heading_rank(node: roxmltree::Node<'_, '_>) -> Option<u8> {
    let tag = node.tag_name();
    let [b'h', rank @ b'1'..=b'6'] = tag.name().as_bytes() else {
        return None;
    };
    (tag.namespace() == Some(XHTML)).then_some(*rank)
}

fn repair_heading_group(
    group: roxmltree::Node<'_, '_>,
    source: &str,
    edits: &mut Vec<(Range<usize>, String)>,
) {
    let heading = group.children().filter_map(|child| heading_rank(child).map(|rank| (child, rank)))
        .min_by_key(|(_, rank)| *rank);
    let Some((main, _)) = heading else { return };
    for child in group.children().filter(|child| *child != main && heading_rank(*child).is_some()) {
        let range = child.range();
        let name = child.tag_name().name();
        let opening = &source[range.clone()];
        let qualified = opening[1..].split([' ', '\r', '\n', '\t', '/', '>']).next().unwrap_or("");
        let Some(local) = qualified.strip_suffix(name) else { continue };
        let start = range.start + 1 + local.len();
        edits.push((start..start + name.len(), "p".into()));
        let close = format!("</{qualified}");
        if let Some(offset) = opening.rfind(&close) {
            let start = range.start + offset + 2 + local.len();
            edits.push((start..start + name.len(), "p".into()));
        }
    }
}

fn presentation_self_link(node: roxmltree::Node<'_, '_>, filename: &str) -> bool {
    if !node.has_tag_name((XHTML, "a"))
        || !node.attribute("role").is_some_and(|role| {
            matches!(role.trim(), "none" | "presentation")
        })
        || node.children().any(|child| child.is_element() || child.text().is_some_and(|text| !text.trim().is_empty()))
    {
        return false;
    }
    let Some((file, fragment)) = node.attribute("href").and_then(|href| href.split_once('#')) else {
        return false;
    };
    let target = percent_decode_str(fragment).decode_utf8_lossy();
    (file.is_empty() || local_target(file).as_deref() == Some(filename))
        && !target.is_empty()
        && node.attribute("id") == Some(target.as_ref())
}

/// True when the document declares its own entities or other markup in a
/// DOCTYPE. Such entities can expand without bound, and the nodes they expand
/// to have no place of their own in the markup to edit.
fn declares_markup(document: &str) -> bool {
    static SUBSET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<!doctype(?:[^>"'\[]|"[^"]*"|'[^']*')*\["#).unwrap()
    });
    SUBSET.is_match(document)
}

/// Repair one XHTML document. `exists` reports whether a file name is part of the book.
///
/// Returns false when the document cannot be read safely: it is not
/// well-formed, or it declares its own entities. The document is then left
/// as it was, and the caller must not use it as it stands, because nothing in
/// it has been checked for scripts or outside loads.
#[must_use]
pub(super) fn repair_document(document: &mut String, filename: &str, exists: &dyn Fn(&str) -> bool) -> bool {
    if declares_markup(document) {
        return false;
    }
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(tree) = roxmltree::Document::parse_with_options(document, options) else {
        return false;
    };
    let source = document.as_str();
    let root = tree.root_element();
    // (range, replacement); a removal is an empty replacement.
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut removed: Vec<Range<usize>> = Vec::new();
    let (mut needs_epub, mut needs_ssml) = (false, false);
    let mut vocabularies: Vec<&(&str, &str)> = Vec::new();
    // Where the last math element seen ends; nodes are visited in document order.
    let mut math_end = 0;
    // Relative links in a document with a remote <base> point at that site, not into the book.
    let base = tree
        .descendants()
        .find(|node| node.has_tag_name((XHTML, "base")))
        .and_then(|node| node.attribute("href"))
        .and_then(|href| Url::parse(href.trim()).ok())
        .filter(|url| matches!(url.scheme(), "http" | "https"));

    // Nothing in the converted book may run code or reach outside the book.
    // This pass covers every namespace: SVG and MathML carry scripts and
    // links of their own.
    for node in tree.descendants().filter(|node| node.is_element()) {
        let local = node.tag_name().name().to_ascii_lowercase();
        let local = local.as_str();
        let attribute_named = |wanted: &str| {
            node.attributes().find(|attribute| attribute.name().eq_ignore_ascii_case(wanted)).map(|attribute| attribute.value())
        };
        let gone = ACTIVE.contains(&local)
            || (local == "meta" && attribute_named("http-equiv").is_some())
            || (local == "link" && attribute_named("href").is_some_and(outside))
            || (matches!(local, "source" | "track") && attribute_named("src").is_some_and(outside))
            || (matches!(local, "animate" | "set" | "animatetransform" | "animatemotion")
                && attribute_named("attributename").is_some_and(|target| {
                    let target = target.trim().to_ascii_lowercase();
                    target.ends_with("href") || target.starts_with("on")
                }));
        if gone {
            removed.push(node.range());
            continue;
        }
        // A picture that would be fetched from elsewhere is replaced by its description.
        if local == "img"
            && attribute_named("src").is_some_and(|src| {
                outside(src) && !src.trim_start().to_ascii_lowercase().starts_with("data:image/")
            })
        {
            let description = attribute_named("alt").unwrap_or("").trim();
            edits.push((node.range(), crate::util::xml_escape(description)));
            removed.push(node.range());
            continue;
        }
        // An object that would be fetched from elsewhere gives way to its fallback content.
        if local == "object" && attribute_named("data").is_some_and(outside) {
            let fallback: String = node
                .children()
                .filter(|child| !child.tag_name().name().eq_ignore_ascii_case("param"))
                .map(|child| &source[child.range()])
                .collect();
            edits.push((node.range(), fallback));
            removed.push(node.range());
            continue;
        }
        for attribute in node.attributes() {
            let key = attribute.name().to_ascii_lowercase();
            let value = attribute.value();
            let drop = if key.starts_with("on") {
                true
            } else if key == "href" {
                runs_code(value) || (HREF_LOADS.contains(&local) && outside(value))
            } else if FETCHED.contains(&key.as_str()) {
                let inline_picture = matches!(local, "img" | "image" | "input")
                    && value.trim_start().to_ascii_lowercase().starts_with("data:image/");
                (outside(value) || key == "srcset" && value.contains("//")) && !inline_picture
            } else {
                false
            };
            if drop {
                edits.push((with_leading_space(source, attribute.range()), String::new()));
            } else if key == "style" {
                if let Some(safe) = css_without_loads(value) {
                    edits.push((attribute.range_value(), crate::util::xml_escape(&safe).replace('\'', "&apos;")));
                }
            }
        }
        if local == "style" {
            let css: String = node.children().filter_map(|child| child.text()).collect();
            if let (Some(safe), Some(first), Some(last)) = (css_without_loads(&css), node.first_child(), node.last_child()) {
                let safe = safe.replace('&', "&amp;").replace('<', "&lt;");
                edits.push((first.range().start..last.range().end, safe));
            }
        }
    }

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
        if name == "switch" && restore_switch(node, source, &mut edits, &mut removed).is_some() {
            needs_epub = true;
            continue;
        }
        // An unrecognized switch or missing object keeps its fallback content.
        let keep_inside = match name {
            "switch" => Some(node.children().find(|child| child.has_tag_name((XHTML, "default")))),
            "object" if missing("data") => Some(Some(node)),
            _ => None,
        };
        if let Some(holder) = keep_inside {
            let range = node.range();
            // An ID can be a link target, so an empty anchor keeps it.
            let anchor = node
                .attributes()
                .find(|attribute| attribute.namespace().is_none() && attribute.name() == "id")
                .map(|id| {
                    let qualified = source[range.start + 1..]
                        .split([' ', '\t', '\r', '\n', '/', '>'])
                        .next()
                        .unwrap_or("");
                    let prefix = qualified.strip_suffix(name).unwrap_or("");
                    format!("<{prefix}span {}></{prefix}span>", &source[id.range()])
                })
                .unwrap_or_default();
            // Only the tags around the fallback go, so repairs inside it still apply.
            let kept = holder.and_then(|holder| {
                content_range(source, holder.range()).map(|content| (holder, content))
            });
            match kept {
                Some((holder, content)) => {
                    edits.push((range.start..content.start, anchor));
                    removed.push(range.start..content.start);
                    removed.push(content.end..range.end);
                    removed.extend(
                        holder
                            .children()
                            .filter(|child| child.has_tag_name((XHTML, "param")))
                            .map(|child| child.range()),
                    );
                }
                None => {
                    edits.push((range.clone(), anchor));
                    removed.push(range);
                }
            }
            continue;
        }
        // MathML that lost its namespace: declare it on the root math element and
        // leave everything inside to MathML's own attribute rules.
        if node.range().start < math_end {
            continue;
        }
        if name == "math" {
            math_end = node.range().end;
            let at = node.range().start + 1 + name.len();
            // A prefixed name or a namespace declared on the tag is left as it is.
            let bare = start_tag_end(source, node.range().start)
                .and_then(|end| source.get(at..end))
                .is_some_and(|rest| {
                    rest.starts_with([' ', '\t', '\r', '\n', '/', '>']) && !DEFAULT_XMLNS.is_match(rest)
                });
            if bare {
                edits.push((at..at, format!(" xmlns=\"{MATHML}\"")));
            }
            continue;
        }
        if name == "hgroup" {
            repair_heading_group(node, source, &mut edits);
        }
        let self_link = presentation_self_link(node, filename);
        // A prefix bound to another namespace here cannot be used for a restored name.
        let prefix_free = |prefix: &str, namespace: &str| {
            node.lookup_namespace_uri(Some(prefix)).is_none_or(|bound| bound == namespace)
        };
        for attribute in node.attributes().filter(|attribute| attribute.namespace().is_none()) {
            let value = attribute.value().trim();
            match attribute.name() {
                "src" | "poster" if matches!(name, "audio" | "video") => {
                    if local_target(value).is_some_and(|target| !exists(&target)) {
                        edits.push((with_leading_space(source, attribute.range()), String::new()));
                    }
                }
                "href" | "role" if self_link => {
                    edits.push((with_leading_space(source, attribute.range()), String::new()));
                }
                "tabindex" if self_link && value == "-1" => {
                    edits.push((with_leading_space(source, attribute.range()), String::new()));
                }
                "role" if name == "a" && node.has_attribute("href") => {
                    let roles: Vec<_> = value.split_ascii_whitespace().collect();
                    let kept: Vec<_> = roles.iter().copied()
                        .filter(|role| !matches!(*role, "none" | "presentation"))
                        .collect();
                    if kept.is_empty() && !roles.is_empty() {
                        edits.push((with_leading_space(source, attribute.range()), String::new()));
                    } else if kept.len() != roles.len() {
                        edits.push((attribute.range_value(), crate::util::xml_escape(&kept.join(" ")).replace('\'', "&apos;")));
                    }
                }
                "href" if name == "a" => {
                    if let (Some(base), Some(target)) = (&base, local_target(value)) {
                        if !exists(&target) {
                            if let Ok(absolute) = base.join(value) {
                                let escaped = crate::util::xml_escape(absolute.as_str()).replace('\'', "&apos;");
                                edits.push((attribute.range_value(), escaped));
                            }
                        }
                    }
                }
                "nowrap" if matches!(name, "td" | "th") => {
                    edits.push((with_leading_space(source, attribute.range()), String::new()));
                }
                "ph" | "alphabet" => {
                    if node.attribute((SSML, attribute.name())).is_some() {
                        edits.push((with_leading_space(source, attribute.range()), String::new()));
                    } else if prefix_free("ssml", SSML) {
                        edits.push((attribute.range_qname(), format!("ssml:{}", attribute.name())));
                        needs_ssml = true;
                    }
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
                    } else if prefix_free("epub", OPS) {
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
        if needed && root.lookup_namespace_uri(Some(prefix)).is_none() {
            edits.push((root_name_end..root_name_end, format!(" xmlns:{prefix}=\"{namespace}\"")));
        }
    }
    // Vocabulary prefixes used by restored epub:type values must be declared on the root.
    if !vocabularies.is_empty()
        && root.attribute((OPS, "prefix")).is_none()
        && root.lookup_namespace_uri(Some("epub")).is_none_or(|bound| bound == OPS)
    {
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
    // Outer ranges first, so everything that can contain a range sorts before it.
    let outer_first = |range: &Range<usize>| (range.start, std::cmp::Reverse(range.end));
    removed.sort_by_key(outer_first);
    removed.dedup();
    let replaced: HashSet<Range<usize>> = edits.iter().map(|(range, _)| range.clone()).collect();
    edits.extend(
        removed.iter().filter(|range| !replaced.contains(*range)).map(|range| (range.clone(), String::new())),
    );
    // Drop edits that fall inside a removed or replaced element.
    edits.sort_by_key(|(range, _)| outer_first(range));
    let (mut passed, mut gone_until) = (0, None::<usize>);
    edits.retain(|(range, _)| {
        while passed < removed.len() && outer_first(&removed[passed]) < outer_first(range) {
            gone_until = gone_until.max(Some(removed[passed].end));
            passed += 1;
        }
        gone_until.is_none_or(|end| range.end > end)
    });
    if edits.is_empty() {
        return true;
    }
    // At one position an insertion goes before a replacement.
    edits.sort_by(|a, b| a.0.start.cmp(&b.0.start).then(a.0.end.cmp(&b.0.end)));
    let mut repaired = String::with_capacity(document.len());
    let mut at = 0;
    for (range, replacement) in &edits {
        // Two repairs can ask for the same change, or for changes that
        // overlap. The one that starts first wins (removing an attribute
        // starts before rewriting its value) and the other is skipped, so
        // nothing is applied twice and a clash never cancels the clean-up.
        if range.start < at {
            continue;
        }
        let Some(kept) = document.get(at..range.start) else { continue };
        if !document.is_char_boundary(range.end) {
            continue;
        }
        repaired.push_str(kept);
        repaired.push_str(replacement);
        at = range.end;
    }
    let Some(rest) = document.get(at..) else { return false };
    repaired.push_str(rest);
    *document = repaired;
    true
}

/// Remove the empty `url()` sources left behind when a font is dropped, and
/// every `@font-face` rule that has no other source.
pub(super) fn repair_css(css: &str) -> String {
    const EMPTY: &str = r#"url\(\s*(?:""|'')?\s*\)(?:\s*format\([^()]*\))?"#;
    static FONT_FACE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)@font-face\s*\{([^{}]*)\}\s*").unwrap());
    static LISTED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"(?is){EMPTY}\s*,\s*|\s*,\s*{EMPTY}")).unwrap());
    static ALONE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(&format!(r"(?is)\bsrc\s*:\s*{EMPTY}\s*;?\s*")).unwrap());
    static SOURCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bsrc\s*:").unwrap());
    FONT_FACE
        .replace_all(css, |rule: &regex::Captures| {
            let (whole, body) = (rule.get(0).unwrap(), rule.get(1).unwrap());
            if !ALONE.is_match(body.as_str()) && !LISTED.is_match(body.as_str()) {
                return whole.as_str().to_owned();
            }
            let sources = LISTED.replace_all(body.as_str(), "");
            let sources = ALONE.replace_all(&sources, "");
            if !SOURCE.is_match(&sources) {
                return String::new();
            }
            format!("{}{sources}{}", &css[whole.start()..body.start()], &css[body.end()..whole.end()])
        })
        .into_owned()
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
        assert!(repair_document(&mut document, "part0001.xhtml", &|name| name == "flow0001.css" || name == "part0002.xhtml"));
        assert!(roxmltree::Document::parse_with_options(
            &document,
            roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }
        )
        .is_ok());
        document
    }

    #[test]
    fn repairs_subtitles_and_presentation_links() {
        let xhtml = repaired(
            r##"<hgroup><h2 class="subtitle" id="sub">Subtitle</h2><h1>Title</h1></hgroup>
<p><a id="p-one" href="part0001.xhtml#p-one" role="presentation" tabindex="-1"></a>Paragraph</p>
<p><a id="p-two" href="part0002.xhtml#p-two" role="none doc-noteref">Two</a></p>"##,
            "",
        );
        assert!(xhtml.contains(r#"<p class="subtitle" id="sub">Subtitle</p><h1>Title</h1>"#));
        assert!(xhtml.contains(r#"<a id="p-one"></a>Paragraph"#));
        assert!(xhtml.contains(r##"<a id="p-two" href="part0002.xhtml#p-two" role="doc-noteref">Two</a>"##));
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
        assert!(repair_document(&mut document, "part0001.xhtml", &|_| false));
        assert_eq!(document, original);
        assert!(xhtml.contains(r#"<video poster="part0002.xhtml" controls="controls">fallback</video>"#));
        // A script is removed wherever it comes from: a converted book runs no code.
        assert!(!xhtml.contains("remote.js") && !xhtml.contains("<trigger"));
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
        assert!(xhtml.contains(r#"</p><span id="s"></span><p>Plain <b>fallback</b></p></body>"#));
        assert!(!xhtml.contains("<switch") && !xhtml.contains("<case"));

        let xhtml = repaired(
            r#"<div><object data="widget.xml" type="application/x-demo"><param name="a" value="b"/><p>Shown <i>instead</i></p></object><object data="flow0001.css" type="text/css">kept</object></div>"#,
            "",
        );
        assert!(xhtml.contains(r#"<div><p>Shown <i>instead</i></p><object data="flow0001.css" type="text/css">kept</object></div>"#));
    }

    #[test]
    fn restores_switch_alternatives_and_preserves_the_fallback() {
        let xhtml = repaired(
            r#"<switch id="experiment">
                <case required-namespace="http://www.xml-cml.org/schema"><chem><atom id="oxygen">Oxygen</atom></chem></case>
                <case required-namespace="http://www.w3.org/1998/Math/MathML"><math><mi>x</mi></math></case>
                <default><p id="fallback" type="bridgehead">Chemical equation</p></default>
            </switch>"#,
            "",
        );
        assert!(xhtml.contains(r#"<epub:switch id="experiment">"#));
        assert!(xhtml.contains(r#"<chem xmlns="http://www.xml-cml.org/schema"><atom id="oxygen">Oxygen</atom></chem></epub:case>"#));
        assert!(xhtml.contains(r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><mi>x</mi></math></epub:case>"#));
        assert!(xhtml.contains(r#"<epub:default><p id="fallback" epub:type="bridgehead">Chemical equation</p></epub:default>"#));
        assert_eq!(crate::epubwrite::content_properties(&xhtml), ["mathml", "switch"]);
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

    #[test]
    fn nothing_in_a_page_runs_code_or_loads_from_outside() {
        let page = repaired(
            "<h1 onclick=\"x()\">Chapter</h1>\
<p ONLOAD='y()'>Kept <a href=\" java&#9;script:alert(1)\">words</a> and <a href=\"https://example.org/\">a real link</a>.</p>\
<script>alert('gone')</script><iframe src=\"https://evil.example/\">frame</iframe>\
<img src=\"https://evil.example/t.png\" alt=\"A &amp; B\"/><img src=\"//evil.example/u.png\"/>\
<img src=\"cover.jpg\" alt=\"local\"/><img src=\"data:image/png;base64,AAAA\" alt=\"inline\"/>\
<p style=\"color:red;background:url(https://evil.example/bg.png)\">styled</p>\
<p style=\"background:url(local.png)\">local style</p>\
<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" onload=\"z()\">\
<script>alert(5)</script><image xlink:href=\"https://evil.example/i.png\"/><a xlink:href=\"javascript:q()\"><text>svg words</text></a>\
<set attributeName=\"xlink:href\" to=\"javascript:r()\"/></svg>\
<form action=\"https://evil.example/\"><input name=\"q\"/></form>\
<video src=\"https://evil.example/v.mp4\" poster=\"//evil.example/p.png\"><source src=\"https://evil.example/w.webm\"/></video>\
<object data=\"https://evil.example/o.swf\"><param name=\"a\" value=\"b\"/>fallback <b>words</b></object>",
            "",
        );
        for gone in ["onclick", "ONLOAD", "onload", "script", "alert", "iframe", "evil.example", "attributeName", "action="] {
            assert!(!page.contains(gone), "{gone} survived: {page}");
        }
        // Every word a reader would have seen is still there.
        for kept in [
            ">Chapter</h1>", "Kept <a>words</a>", "<a href=\"https://example.org/\">a real link</a>", "A &amp; B",
            "<img src=\"cover.jpg\" alt=\"local\"/>", "data:image/png;base64,AAAA", "color:red", ">styled</p>",
            "<p style=\"background:url(local.png)\">local style</p>", "svg words", "</video>fallback <b>words</b></body>",
        ] {
            assert!(page.contains(kept), "{kept} was lost: {page}");
        }
    }

    #[test]
    fn style_sheets_lose_outside_loads_and_nothing_else() {
        use super::css_without_loads;
        // Ordinary sheets, including local files and escapes in strings, are left exactly as written.
        for plain in [
            "p { margin: 0 } q:before { content: \"\\201C\" }",
            "@font-face { font-family: f; src: url(fonts/f.otf) } body { background: url(\"paper.png\") }",
            "@media print { p { color: #000 } }",
            "@import url(\"flow0002.css\"); @import 'other.css' screen; p { color: red }",
        ] {
            assert_eq!(css_without_loads(plain), None, "{plain}");
        }
        let cleaned = css_without_loads(
            "@import url(https://evil.example/i.css); @import '//evil.example/j.css';\
 p { color: red; background: url(https://evil.example/x.png) }\
 q { background: u\\72l(https://evil.example/y.png) } r { background: url(\\68ttps://evil.example/z.png) }\
 s { background: url(local.png) }",
        )
        .unwrap();
        assert!(!cleaned.contains("evil.example") && !cleaned.contains("@import"), "{cleaned}");
        assert!(cleaned.contains("color: red") && cleaned.contains("url(\"local.png\")"), "{cleaned}");
        // A sheet's import of another sheet in the book survives when something else is removed.
        let mixed = css_without_loads("@import url(\"flow0002.css\"); @import url(//evil.example/k.css); p { top: 0 }").unwrap();
        assert_eq!(mixed, "@import url(\"flow0002.css\");  p { top: 0 }");
    }

    #[test]
    fn nesting_depth_is_measured_without_parsing() {
        use super::nested_beyond;
        let deep = format!("<html><body>{}text{}</body></html>", "<i>".repeat(300), "</i>".repeat(300));
        assert!(nested_beyond(&deep, 256));
        assert!(!nested_beyond(&deep, 400));
        // Siblings, empty elements, comments, CDATA and quoted '>' do not count as depth.
        let wide = format!(
            "<html><body>{}<!-- <i><i><i> --><![CDATA[<i><i>]]><p title=\"a > b <i>\">x</p></body></html>",
            "<p>x</p><br/>".repeat(5000)
        );
        assert!(!nested_beyond(&wide, 4));
        assert!(nested_beyond(&wide, 2));
    }

    #[test]
    fn a_page_that_cannot_be_checked_is_reported_and_left_for_the_caller() {
        let exists = |_: &str| false;
        // Declared entities: never expanded, never repaired in place.
        let mut declared = "<?xml version=\"1.0\"?><!DOCTYPE html [<!ENTITY x \"y\">]><html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>T</title></head><body><script>a()</script><p>&x;</p></body></html>".to_string();
        let before = declared.clone();
        assert!(!repair_document(&mut declared, "p.xhtml", &exists));
        assert_eq!(declared, before);
        // Not well-formed.
        let mut broken = "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><script>a()</script><p>end<br></body></html>".to_string();
        assert!(!repair_document(&mut broken, "p.xhtml", &exists));
        // The text `<!ENTITY` in a comment is not a declaration: the page is checked and cleaned.
        let mut comment = "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>T</title><!-- <!ENTITY --></head><body><script>a()</script><p>end</p></body></html>".to_string();
        assert!(repair_document(&mut comment, "p.xhtml", &exists));
        assert!(!comment.contains("<script") && comment.contains("<p>end</p>"), "{comment}");
        // An external DOCTYPE with no internal subset is fine.
        let mut external = "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.1//EN\" \"http://www.w3.org/TR/xhtml11/DTD/xhtml11.dtd\"><html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>T</title></head><body><p>x</p></body></html>".to_string();
        assert!(repair_document(&mut external, "p.xhtml", &exists));
    }
}
