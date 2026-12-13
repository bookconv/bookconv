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

pub(super) fn artwork(bytes: &[u8]) -> Option<Cow<'_, [u8]>> {
    let text = std::str::from_utf8(bytes).ok()?;
    if crate::plain::xml_nesting(text).is_some_and(|depth| depth > super::XML_NESTING) {
        return None;
    }
    let document = Document::parse(text).ok()?;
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
