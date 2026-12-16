//! Convert EPUB Presentation MathML into editable Office Math.
use crate::util::xml_escape;
use roxmltree::Node;
use std::fmt::Write;

const MATHML: &str = "http://www.w3.org/1998/Math/MathML";
const OMML: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";

fn name<'a>(node: Node<'a, '_>) -> &'a str {
    if node.tag_name().namespace() == Some(MATHML) {
        node.tag_name().name()
    } else {
        ""
    }
}

pub(super) fn is_equation(node: Node<'_, '_>) -> bool {
    name(node) == "math"
}

pub(super) fn write(node: Node<'_, '_>, out: &mut String, block: bool) {
    let root = if block { "oMathPara" } else { "oMath" };
    let _ = write!(out, r#"<m:{root} xmlns:m="{OMML}">"#);
    if block {
        out.push_str("<m:oMath>");
    }
    render(node, out, 0);
    if block {
        out.push_str("</m:oMath>");
    }
    let _ = write!(out, "</m:{root}>");
}

fn run(out: &mut String, text: &str, normal: bool) {
    if text.is_empty() {
        return;
    }
    out.push_str("<m:r>");
    if normal {
        out.push_str("<m:rPr><m:nor/></m:rPr>");
    }
    let _ = write!(
        out,
        r#"<m:t xml:space="preserve">{}</m:t></m:r>"#,
        xml_escape(text)
    );
}

fn render(node: Node<'_, '_>, out: &mut String, depth: usize) {
    let tag = name(node);
    if matches!(
        tag,
        "annotation" | "annotation-xml" | "none" | "mprescripts" | ""
    ) {
        return;
    }
    if depth >= 96 {
        for text in node.descendants().filter(|item| item.is_text()) {
            if !text
                .ancestors()
                .take_while(|ancestor| *ancestor != node)
                .any(|ancestor| matches!(name(ancestor), "annotation" | "annotation-xml"))
            {
                run(out, text.text().unwrap_or_default().trim(), false);
            }
        }
        return;
    }
    let depth = depth + 1;
    let mut children = node.children().filter(Node::is_element);
    match tag {
        "mi" | "mn" | "mo" | "mtext" | "ms" => {
            for text in node
                .children()
                .filter(Node::is_text)
                .filter_map(|node| node.text())
            {
                let normal = matches!(tag, "mtext" | "ms");
                run(out, if normal { text } else { text.trim() }, normal);
            }
        }
        "mfrac" => {
            let kind = if node.attribute("linethickness").is_some_and(zero_length) {
                "noBar"
            } else if node.attribute("bevelled") == Some("true") {
                "skw"
            } else {
                "bar"
            };
            let _ = write!(out, r#"<m:f><m:fPr><m:type m:val="{kind}"/></m:fPr>"#);
            argument(out, "num", children.next(), depth);
            argument(out, "den", children.next(), depth);
            out.push_str("</m:f>");
        }
        "msqrt" | "mroot" => {
            out.push_str("<m:rad>");
            if tag == "msqrt" {
                out.push_str(r#"<m:radPr><m:degHide m:val="1"/></m:radPr><m:deg/><m:e>"#);
                for term in children {
                    render(term, out, depth);
                }
                out.push_str("</m:e>");
            } else {
                let base = children.next();
                argument(out, "deg", children.next(), depth);
                argument(out, "e", base, depth);
            }
            out.push_str("</m:rad>");
        }
        "msub" | "msup" | "msubsup" | "munder" | "mover" | "munderover" => {
            let base = children.next();
            let first = children.next();
            let second = children.next();
            match tag {
                "msub" => script(out, "sSub", base, &[("sub", first)], depth),
                "msup" => script(out, "sSup", base, &[("sup", first)], depth),
                "msubsup" => script(
                    out,
                    "sSubSup",
                    base,
                    &[("sub", first), ("sup", second)],
                    depth,
                ),
                _ => limits(out, node, base, first, second, depth),
            }
        }
        "mmultiscripts" => multiscripts(out, children, depth),
        "mtable" => matrix(out, node, depth),
        "mphantom" => {
            out.push_str(r#"<m:phant><m:phantPr><m:show m:val="0"/></m:phantPr><m:e>"#);
            for child in children {
                render(child, out, depth);
            }
            out.push_str("</m:e></m:phant>");
        }
        "mfenced" => fence(out, node, depth),
        "mspace" => {
            let width = node.attribute("width").unwrap_or_default();
            if !width.starts_with('-') && !zero_length(width) {
                let space = match width {
                    "2em" => "\u{2003}\u{2003}",
                    "1em" => "\u{2003}",
                    _ => "\u{2009}",
                };
                run(out, space, true);
            }
        }
        "semantics" => {
            if let Some(presentation) =
                children.find(|child| !matches!(name(*child), "annotation" | "annotation-xml"))
            {
                render(presentation, out, depth);
            }
        }
        "maction" => {
            let selected = node
                .attribute("selection")
                .and_then(|value| value.parse::<usize>().ok())
                .and_then(|value| value.checked_sub(1))
                .unwrap_or_default();
            if let Some(choice) = children.nth(selected) {
                render(choice, out, depth);
            }
        }
        _ => {
            for child in children {
                render(child, out, depth);
            }
        }
    }
}

fn fence(out: &mut String, node: Node<'_, '_>, depth: usize) {
    let opening = node.attribute("open").unwrap_or("(");
    let closing = node.attribute("close").unwrap_or(")");
    let separators: Vec<_> = node
        .attribute("separators")
        .unwrap_or(",")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let children = node.children().filter(Node::is_element);
    let separator = separators.first().copied();
    if opening.chars().count() <= 1
        && closing.chars().count() <= 1
        && separators.iter().all(|&mark| Some(mark) == separator)
    {
        let separator = separator.map(|c| c.to_string()).unwrap_or_default();
        let _ = write!(
            out,
            r#"<m:d><m:dPr><m:begChr m:val="{}"/><m:sepChr m:val="{}"/><m:endChr m:val="{}"/></m:dPr>"#,
            xml_escape(opening),
            xml_escape(&separator),
            xml_escape(closing)
        );
        let mut content = children.peekable();
        if content.peek().is_none() {
            out.push_str("<m:e/>");
        }
        for term in content {
            argument(out, "e", Some(term), depth);
        }
        out.push_str("</m:d>");
        return;
    }
    run(out, opening, false);
    for (index, child) in children.enumerate() {
        if index != 0 {
            if let Some(separator) = separators.get(index - 1).or_else(|| separators.last()) {
                run(out, separator.encode_utf8(&mut [0; 4]), false);
            }
        }
        render(child, out, depth);
    }
    run(out, closing, false);
}

fn zero_length(value: &str) -> bool {
    let number = value.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
    number.parse::<f64>() == Ok(0.0)
}

fn argument(out: &mut String, key: &str, node: Option<Node<'_, '_>>, depth: usize) {
    let _ = write!(out, "<m:{key}>");
    if let Some(node) = node {
        render(node, out, depth);
    }
    let _ = write!(out, "</m:{key}>");
}

fn script(
    out: &mut String,
    tag: &str,
    base: Option<Node<'_, '_>>,
    scripts: &[(&str, Option<Node<'_, '_>>)],
    depth: usize,
) {
    let _ = write!(out, "<m:{tag}>");
    argument(out, "e", base, depth);
    for &(key, part) in scripts {
        argument(out, key, part, depth);
    }
    let _ = write!(out, "</m:{tag}>");
}

fn limits(
    out: &mut String,
    node: Node<'_, '_>,
    base: Option<Node<'_, '_>>,
    first: Option<Node<'_, '_>>,
    second: Option<Node<'_, '_>>,
    depth: usize,
) {
    let tag = name(node);
    if tag == "mover" && node.attribute("accent") == Some("true") {
        if let Some(accent) = first
            .filter(|part| name(*part) == "mo")
            .and_then(|part| part.text())
        {
            let _ = write!(
                out,
                r#"<m:acc><m:accPr><m:chr m:val="{}"/></m:accPr>"#,
                xml_escape(accent)
            );
            argument(out, "e", base, depth);
            out.push_str("</m:acc>");
            return;
        }
    }
    if let Some(operator) = base
        .filter(|part| name(*part) == "mo")
        .and_then(|part| part.text())
        .map(str::trim)
        .filter(|symbol| {
            matches!(
                *symbol,
                "∑" | "∏"
                    | "∐"
                    | "⋁"
                    | "⋀"
                    | "⋂"
                    | "⋃"
                    | "⨁"
                    | "⨂"
                    | "⨀"
                    | "∫"
                    | "∬"
                    | "∭"
                    | "∮"
            )
        })
    {
        let (sub, sup) = if tag == "mover" {
            (None, first)
        } else {
            (first, second)
        };
        let _ = write!(
            out,
            r#"<m:nary><m:naryPr><m:chr m:val="{}"/><m:limLoc m:val="undOvr"/>"#,
            xml_escape(operator)
        );
        if sub.is_none() {
            out.push_str(r#"<m:subHide m:val="1"/>"#);
        }
        if sup.is_none() {
            out.push_str(r#"<m:supHide m:val="1"/>"#);
        }
        out.push_str("</m:naryPr>");
        argument(out, "sub", sub, depth);
        argument(out, "sup", sup, depth);
        out.push_str("<m:e/></m:nary>");
        return;
    }
    if tag == "munderover" {
        out.push_str("<m:limUpp><m:e>");
    }
    let kind = if tag == "mover" { "limUpp" } else { "limLow" };
    script(out, kind, base, &[("lim", first)], depth);
    if tag == "munderover" {
        out.push_str("</m:e>");
        argument(out, "lim", second, depth);
        out.push_str("</m:limUpp>");
    }
}

fn multiscripts<'a, 'i: 'a>(
    out: &mut String,
    mut children: impl Iterator<Item = Node<'a, 'i>>,
    depth: usize,
) {
    let Some(base) = children.next() else { return };
    let mut left = false;
    let mut layers = Vec::new();
    let mut rest = children.peekable();
    while let Some(sub) = rest.next() {
        if name(sub) == "mprescripts" {
            left = true;
            continue;
        }
        let sup = rest.next_if(|node| name(*node) != "mprescripts" && !name(*node).is_empty());
        let sub = (name(sub) != "none").then_some(sub);
        let sup = sup.filter(|node| name(*node) != "none");
        let tag = match (left, sub.is_some(), sup.is_some()) {
            (_, false, false) => continue,
            (true, _, _) => "sPre",
            (false, true, false) => "sSub",
            (false, false, true) => "sSup",
            _ => "sSubSup",
        };
        layers.push((tag, sub, sup));
    }
    for &(tag, sub, sup) in layers.iter().rev() {
        let _ = write!(out, "<m:{tag}>");
        if tag == "sPre" {
            argument(out, "sub", sub, depth);
            argument(out, "sup", sup, depth);
        }
        out.push_str("<m:e>");
    }
    render(base, out, depth);
    for (tag, sub, sup) in layers {
        out.push_str("</m:e>");
        if tag != "sPre" {
            if sub.is_some() {
                argument(out, "sub", sub, depth);
            }
            if sup.is_some() {
                argument(out, "sup", sup, depth);
            }
        }
        let _ = write!(out, "</m:{tag}>");
    }
}

fn matrix(out: &mut String, node: Node<'_, '_>, depth: usize) {
    let rows = || {
        node.children()
            .filter(|row| matches!(name(*row), "mtr" | "mlabeledtr"))
    };
    let cells = |row: Node<'_, '_>| row.children().filter(|cell| name(*cell) == "mtd").count();
    let columns = rows().map(cells).max().unwrap_or(0);
    if columns > 64 {
        for row in rows() {
            render(row, out, depth);
        }
        return;
    }
    if columns == 0 {
        return;
    }
    let _ = write!(
        out,
        r#"<m:m><m:mPr><m:mcs><m:mc><m:mcPr><m:count m:val="{columns}"/><m:mcJc m:val="center"/></m:mcPr></m:mc></m:mcs></m:mPr>"#
    );
    for row in rows() {
        out.push_str("<m:mr>");
        for cell in row.children().filter(|cell| name(*cell) == "mtd") {
            argument(out, "e", Some(cell), depth);
        }
        for _ in cells(row)..columns {
            out.push_str("<m:e/>");
        }
        out.push_str("</m:mr>");
    }
    out.push_str("</m:m>");
}
