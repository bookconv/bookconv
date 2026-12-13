//! Keep self-contained SVG artwork while removing active or external content.

use crate::util::xml_escape;
use roxmltree::{Document, Node};
use std::borrow::Cow;
use std::fmt::Write;

const SVG: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

pub(super) fn local_reference(value: &str) -> Option<String> {
    let id = value.trim().strip_prefix('#')?;
    (!id.is_empty()
        && id
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.' | ':')))
    .then(|| format!("#{id}"))
}

fn element(name: &str) -> bool {
    matches!(
        name,
        "svg"
            | "g"
            | "defs"
            | "symbol"
            | "use"
            | "view"
            | "title"
            | "desc"
            | "path"
            | "rect"
            | "circle"
            | "ellipse"
            | "line"
            | "polyline"
            | "polygon"
            | "text"
            | "tspan"
            | "textPath"
            | "linearGradient"
            | "radialGradient"
            | "stop"
            | "pattern"
            | "clipPath"
            | "mask"
            | "marker"
    )
}

fn attribute<'a>(tag: &str, name: &str, value: &'a str) -> Option<Cow<'a, str>> {
    match name {
        "href"
            if matches!(
                tag,
                "use" | "textPath" | "linearGradient" | "radialGradient" | "pattern"
            ) =>
        {
            local_reference(value).map(Cow::Owned)
        }
        "fill" | "stroke" | "clip-path" | "mask" | "marker" | "marker-start" | "marker-mid"
        | "marker-end" | "style" => {
            Some(Cow::Owned(super::css::rewrite(value, &mut local_reference)))
        }
        "id"
        | "class"
        | "role"
        | "aria-label"
        | "aria-labelledby"
        | "aria-describedby"
        | "version"
        | "viewBox"
        | "preserveAspectRatio"
        | "width"
        | "height"
        | "x"
        | "y"
        | "x1"
        | "y1"
        | "x2"
        | "y2"
        | "dx"
        | "dy"
        | "rotate"
        | "cx"
        | "cy"
        | "r"
        | "rx"
        | "ry"
        | "fx"
        | "fy"
        | "d"
        | "points"
        | "transform"
        | "pathLength"
        | "textLength"
        | "lengthAdjust"
        | "startOffset"
        | "text-anchor"
        | "dominant-baseline"
        | "font-family"
        | "font-size"
        | "font-style"
        | "font-weight"
        | "letter-spacing"
        | "word-spacing"
        | "direction"
        | "writing-mode"
        | "color"
        | "display"
        | "visibility"
        | "opacity"
        | "fill-opacity"
        | "fill-rule"
        | "stroke-opacity"
        | "stroke-width"
        | "stroke-dasharray"
        | "stroke-dashoffset"
        | "stroke-linecap"
        | "stroke-linejoin"
        | "stroke-miterlimit"
        | "vector-effect"
        | "gradientUnits"
        | "gradientTransform"
        | "spreadMethod"
        | "offset"
        | "stop-color"
        | "stop-opacity"
        | "patternUnits"
        | "patternContentUnits"
        | "patternTransform"
        | "clipPathUnits"
        | "clip-rule"
        | "maskUnits"
        | "maskContentUnits"
        | "markerWidth"
        | "markerHeight"
        | "markerUnits"
        | "orient"
        | "refX"
        | "refY"
        | "overflow"
        | "shape-rendering"
        | "text-rendering" => Some(Cow::Borrowed(value)),
        _ => None,
    }
}

pub(crate) fn artwork(bytes: &[u8]) -> Option<Cow<'_, [u8]>> {
    let document = Document::parse(std::str::from_utf8(bytes).ok()?).ok()?;
    let root = document.root_element();
    if !root.has_tag_name((SVG, "svg")) {
        return None;
    }

    let mut changed = document.descendants().any(|node| node.is_pi());
    let mut out = format!("<svg xmlns=\"{SVG}\" xmlns:xlink=\"{XLINK}\"");
    let mut stack = vec![(root, false)];
    while let Some((node, closing)) = stack.pop() {
        if let Some(text) = node.text().filter(|_| node.is_text()) {
            out.push_str(&xml_escape(text));
            continue;
        }
        if !node.is_element() {
            continue;
        }
        let name = node.tag_name().name();
        if node.tag_name().namespace() != Some(SVG)
            || !element(name)
            || (name == "use"
                && !node.attributes().any(|attr| {
                    matches!(attr.namespace(), None | Some(XLINK))
                        && attr.name() == "href"
                        && local_reference(attr.value()).is_some()
                }))
        {
            changed = true;
            continue;
        }
        if closing {
            let _ = write!(out, "</{name}>");
            continue;
        }
        if node != root {
            let _ = write!(out, "<{name}");
        }
        write_attributes(node, &mut out, &mut changed);
        out.push('>');
        stack.push((node, true));
        stack.extend(node.children().rev().map(|child| (child, false)));
    }
    Some(if changed {
        Cow::Owned(out.into_bytes())
    } else {
        Cow::Borrowed(bytes)
    })
}

fn write_attributes(node: Node<'_, '_>, out: &mut String, changed: &mut bool) {
    for attr in node.attributes() {
        let name = attr.name();
        let value = attr.value();
        let (prefix, safe) = match attr.namespace() {
            Some(XML) if matches!(name, "lang" | "space") => ("xml:", Some(Cow::Borrowed(value))),
            Some(XLINK) if name == "href" => {
                ("xlink:", attribute(node.tag_name().name(), name, value))
            }
            None => ("", attribute(node.tag_name().name(), name, value)),
            _ => ("", None),
        };
        if let Some(safe) = safe {
            *changed |= safe != value;
            let _ = write!(out, " {prefix}{name}=\"{}\"", xml_escape(&safe));
        } else {
            *changed = true;
        }
    }
}

pub(super) fn is_inline_svg(node: &markup5ever_rcdom::Handle) -> bool {
    matches!(&node.data, markup5ever_rcdom::NodeData::Element { name, .. }
        if name.ns.as_ref() == SVG && name.local.as_ref() == "svg")
}

/// Write the HTML parser's SVG namespace nodes without reinterpreting them as HTML.
pub(super) fn inline_artwork(
    root: &markup5ever_rcdom::Handle,
    used: &mut std::collections::HashSet<String>,
    anchors: &mut std::collections::HashMap<String, String>,
) -> String {
    use crate::mobi::xhtml::push_escaped;
    use markup5ever_rcdom::NodeData;
    use std::rc::Rc;

    let mut out = String::new();
    let mut has_content = false;
    let mut stack = vec![(root.clone(), false)];
    while let Some((node, closing)) = stack.pop() {
        let (name, attrs) = match &node.data {
            NodeData::Text { contents } => {
                let contents = contents.borrow();
                has_content |= !contents.trim().is_empty();
                push_escaped(&mut out, &contents, false);
                continue;
            }
            NodeData::Element { name, attrs, .. } if name.ns.as_ref() == SVG => {
                (name.local.as_ref(), attrs.borrow())
            }
            _ => continue,
        };
        if name == "style" {
            if attrs.iter().any(|attr| {
                attr.name.ns.as_ref().is_empty()
                    && attr.name.local.as_ref() == "type"
                    && !attr.value.trim().eq_ignore_ascii_case("text/css")
            }) {
                continue;
            }
        } else if !element(name) {
            continue;
        }
        if name == "use"
            && !attrs.iter().any(|attr| {
                matches!(attr.name.ns.as_ref(), "" | XLINK)
                    && attr.name.local.as_ref() == "href"
                    && local_reference(&attr.value).is_some()
            })
        {
            continue;
        }
        if closing {
            let _ = write!(out, "</{name}>");
            continue;
        }
        let _ = write!(out, "<{name}");
        if Rc::ptr_eq(&node, root) {
            let _ = write!(out, " xmlns=\"{SVG}\" xmlns:xlink=\"{XLINK}\"");
        } else {
            has_content = true;
        }
        for attr in attrs.iter() {
            let key = attr.name.local.as_ref();
            let value = attr.value.as_ref();
            let (prefix, safe) = match attr.name.ns.as_ref() {
                XML if matches!(key, "lang" | "space") => ("xml:", Some(Cow::Borrowed(value))),
                XLINK if key == "href" => ("xlink:", attribute(name, key, value)),
                "" if name == "style" && key == "media" => ("", Some(Cow::Borrowed(value))),
                "" => ("", attribute(name, key, value)),
                _ => continue,
            };
            let Some(safe) = safe else { continue };
            if key == "id" {
                if value.is_empty()
                    || value
                        .chars()
                        .any(|ch| ch.is_whitespace() || ch.is_control())
                    || !used.insert(value.to_owned())
                {
                    continue;
                }
                anchors.insert(value.to_owned(), value.to_owned());
            }
            has_content = true;
            let _ = write!(out, " {prefix}{key}=\"");
            push_escaped(&mut out, &safe, true);
            out.push('"');
        }
        out.push('>');
        if name == "style" {
            let mut css = String::new();
            for child in node.children.borrow().iter() {
                if let NodeData::Text { contents } = &child.data {
                    css.push_str(&contents.borrow());
                }
            }
            let safe = super::css::rewrite(&css, &mut local_reference);
            push_escaped(&mut out, &safe, false);
            out.push_str("</style>");
        } else {
            stack.push((node.clone(), true));
            stack.extend(
                node.children
                    .borrow()
                    .iter()
                    .rev()
                    .map(|child| (child.clone(), false)),
            );
        }
    }
    if !has_content {
        out.clear();
    }
    out
}
