//! Convert Office Math markup into EPUB's Presentation MathML.
use crate::util::xml_escape;
use roxmltree::Node;
use std::fmt::Write;

const OMML: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
const STRICT_OMML: &str = "http://purl.oclc.org/ooxml/officeDocument/math";

fn name<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    matches!(node.tag_name().namespace(), Some(OMML | STRICT_OMML)).then(|| node.tag_name().name())
}

fn child<'a, 'i>(node: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|node| name(*node) == Some(tag))
}

fn property<'a>(node: Node<'a, '_>, parent: &str, key: &str) -> Option<&'a str> {
    let item = child(child(node, parent)?, key)?;
    value(item)
}

fn value<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    node.attribute((OMML, "val"))
        .or_else(|| node.attribute((STRICT_OMML, "val")))
}

fn flag(node: Node<'_, '_>, parent: &str, key: &str) -> bool {
    child(node, parent)
        .and_then(|node| child(node, key))
        .is_some()
        && !matches!(property(node, parent, key), Some("0" | "false" | "off"))
}

pub(super) fn is_equation(node: Node<'_, '_>) -> bool {
    matches!(name(node), Some("oMath" | "oMathPara"))
}

#[derive(Clone, Copy, Default)]
pub(super) struct Limits {
    integral: Option<bool>,
    other: Option<bool>,
}

impl Limits {
    pub(super) fn read(settings: Option<Node<'_, '_>>) -> Self {
        let Some(math) = settings.and_then(|root| child(root, "mathPr")) else {
            return Self::default();
        };
        Self {
            integral: child(math, "intLim").map(|node| value(node) == Some("undOvr")),
            other: child(math, "naryLim").map(|node| value(node) != Some("subSup")),
        }
    }
}

#[derive(Clone, Copy)]
struct Layout {
    depth: usize,
    block: bool,
    limits: Limits,
}

impl Layout {
    fn nested(self) -> Self {
        Self {
            depth: self.depth + 1,
            ..self
        }
    }
}

pub(super) fn write(node: Node<'_, '_>, out: &mut String, block: bool, limits: Limits) {
    if name(node) == Some("oMathPara") {
        for formula in node
            .children()
            .filter(|child| name(*child) == Some("oMath"))
        {
            write(formula, out, true, limits);
        }
        return;
    }
    out.push_str("<math xmlns=\"http://www.w3.org/1998/Math/MathML\"");
    if block {
        out.push_str(" display=\"block\"");
    }
    out.push('>');
    render(
        node,
        out,
        Layout {
            depth: 0,
            block,
            limits,
        },
    );
    out.push_str("</math>");
}

fn token(out: &mut String, tag: &str, text: &str) {
    let _ = write!(out, "<{tag}>{}</{tag}>", xml_escape(text));
}

fn run(node: Node<'_, '_>, out: &mut String) {
    let normal = flag(node, "rPr", "nor");
    for text in node
        .children()
        .filter(|item| name(*item) == Some("t"))
        .filter_map(|item| item.text())
    {
        if normal {
            token(out, "mtext", text);
            continue;
        }
        let mut chars = text.char_indices().peekable();
        while let Some((at, ch)) = chars.next() {
            let tag = if ch.is_ascii_digit() {
                let mut decimal = false;
                while let Some(&(_, next)) = chars.peek() {
                    if next.is_ascii_digit() {
                        chars.next();
                    } else if next == '.' && !decimal {
                        let mut lookahead = chars.clone();
                        lookahead.next();
                        if !lookahead
                            .peek()
                            .is_some_and(|(_, digit)| digit.is_ascii_digit())
                        {
                            break;
                        }
                        decimal = true;
                        chars.next();
                    } else {
                        break;
                    }
                }
                "mn"
            } else if ch.is_alphabetic() {
                "mi"
            } else if ch.is_whitespace() {
                continue;
            } else {
                "mo"
            };
            let end = chars.peek().map_or(text.len(), |(index, _)| *index);
            token(out, tag, &text[at..end]);
        }
    }
}

fn group(node: Option<Node<'_, '_>>, out: &mut String, layout: Layout) {
    out.push_str("<mrow>");
    if let Some(node) = node {
        for child in node.children().filter(Node::is_element) {
            render(child, out, layout.nested());
        }
    }
    out.push_str("</mrow>");
}

fn args(node: Node<'_, '_>, out: &mut String, layout: Layout, tag: &str, names: &[&str]) {
    let _ = write!(out, "<{tag}>");
    for key in names {
        group(child(node, key), out, layout);
    }
    let _ = write!(out, "</{tag}>");
}

fn adorn(node: Node<'_, '_>, out: &mut String, layout: Layout, mark: &str, below: bool) {
    let (tag, accent) = if below {
        ("munder", "accentunder")
    } else {
        ("mover", "accent")
    };
    let _ = write!(out, "<{tag} {accent}=\"true\">");
    group(child(node, "e"), out, layout);
    token(out, "mo", mark);
    let _ = write!(out, "</{tag}>");
}

fn fence(out: &mut String, mark: &str, stretch: bool) {
    if !mark.is_empty() {
        let _ = write!(out, "<mo stretchy=\"{stretch}\">{}</mo>", xml_escape(mark));
    }
}

fn render(node: Node<'_, '_>, out: &mut String, layout: Layout) {
    let Some(tag) = name(node) else { return };
    if layout.depth >= 96 {
        for text in node
            .descendants()
            .filter(|child| name(*child) == Some("t"))
            .filter_map(|child| child.text())
        {
            token(out, "mtext", text);
        }
        return;
    }
    match tag {
        "r" => run(node, out),
        "f" => {
            let kind = property(node, "fPr", "type");
            match kind {
                Some("lin") => out.push_str("<mrow>"),
                Some("noBar") => out.push_str("<mfrac linethickness=\"0\">"),
                Some("skw") => out.push_str("<mfrac bevelled=\"true\">"),
                _ => out.push_str("<mfrac>"),
            }
            group(child(node, "num"), out, layout);
            if kind == Some("lin") {
                token(out, "mo", "/");
            }
            group(child(node, "den"), out, layout);
            out.push_str(if kind == Some("lin") {
                "</mrow>"
            } else {
                "</mfrac>"
            });
        }
        "rad" => {
            if !flag(node, "radPr", "degHide")
                && child(node, "deg")
                    .is_some_and(|deg| deg.children().any(|item| item.is_element()))
            {
                args(node, out, layout, "mroot", &["e", "deg"]);
            } else {
                args(node, out, layout, "msqrt", &["e"]);
            }
        }
        "sSub" => args(node, out, layout, "msub", &["e", "sub"]),
        "sSup" => args(node, out, layout, "msup", &["e", "sup"]),
        "sSubSup" => args(node, out, layout, "msubsup", &["e", "sub", "sup"]),
        "sPre" => {
            out.push_str("<mmultiscripts>");
            group(child(node, "e"), out, layout);
            out.push_str("<mprescripts/>");
            group(child(node, "sub"), out, layout);
            group(child(node, "sup"), out, layout);
            out.push_str("</mmultiscripts>");
        }
        "limLow" => args(node, out, layout, "munder", &["e", "lim"]),
        "limUpp" => args(node, out, layout, "mover", &["e", "lim"]),
        "d" => {
            let stretch = !matches!(property(node, "dPr", "grow"), Some("0" | "false" | "off"));
            out.push_str("<mrow>");
            fence(out, property(node, "dPr", "begChr").unwrap_or("("), stretch);
            for (i, item) in node
                .children()
                .filter(|child| name(*child) == Some("e"))
                .enumerate()
            {
                if i > 0 {
                    fence(out, property(node, "dPr", "sepChr").unwrap_or("|"), stretch);
                }
                group(Some(item), out, layout);
            }
            fence(out, property(node, "dPr", "endChr").unwrap_or(")"), stretch);
            out.push_str("</mrow>");
        }
        "nary" => nary(node, out, layout),
        "m" | "eqArr" => {
            out.push_str("<mtable>");
            for row in node.children().filter(|child| {
                matches!(
                    (tag, name(*child)),
                    ("m", Some("mr")) | ("eqArr", Some("e"))
                )
            }) {
                out.push_str("<mtr>");
                if tag == "eqArr" {
                    out.push_str("<mtd>");
                    group(Some(row), out, layout);
                    out.push_str("</mtd>");
                } else {
                    for cell in row.children().filter(|child| name(*child) == Some("e")) {
                        out.push_str("<mtd>");
                        group(Some(cell), out, layout);
                        out.push_str("</mtd>");
                    }
                }
                out.push_str("</mtr>");
            }
            out.push_str("</mtable>");
        }
        "func" => {
            out.push_str("<mrow>");
            let function = child(node, "fName");
            let simple_name = function
                .and_then(|function| {
                    let mut children = function.children().filter(Node::is_element);
                    let run = children.next().filter(|item| name(*item) == Some("r"))?;
                    let mut texts = run.children().filter(|item| name(*item) == Some("t"));
                    let text = texts.next()?.text()?;
                    (children.next().is_none() && texts.next().is_none()).then_some(text)
                })
                .filter(|text| !text.is_empty() && text.chars().all(char::is_alphabetic));
            if let Some(text) = simple_name {
                token(out, "mi", text);
            } else {
                group(function, out, layout);
            }
            token(out, "mo", "\u{2061}");
            group(child(node, "e"), out, layout);
            out.push_str("</mrow>");
        }
        "acc" => adorn(
            node,
            out,
            layout,
            property(node, "accPr", "chr").unwrap_or("\u{302}"),
            false,
        ),
        "bar" => {
            let below = property(node, "barPr", "pos") == Some("bot");
            adorn(node, out, layout, if below { "_" } else { "¯" }, below);
        }
        "groupChr" => {
            let below = property(node, "groupChrPr", "pos") != Some("top");
            let mark =
                property(node, "groupChrPr", "chr").unwrap_or(if below { "⏟" } else { "⏞" });
            adorn(node, out, layout, mark, below);
        }
        "box" | "borderBox" => group(child(node, "e"), out, layout),
        "phant" if !flag(node, "phantPr", "show") => args(node, out, layout, "mphantom", &["e"]),
        "phant" => group(child(node, "e"), out, layout),
        _ if !tag.ends_with("Pr") => group(Some(node), out, layout),
        _ => {}
    }
}

fn nary(node: Node<'_, '_>, out: &mut String, layout: Layout) {
    let symbol = property(node, "naryPr", "chr").unwrap_or("∫");
    let integral = matches!(symbol, "∫" | "∬" | "∭" | "∮" | "∯" | "∰");
    let default = if integral {
        layout.limits.integral
    } else {
        layout.limits.other
    };
    let above_below = child(node, "naryPr")
        .and_then(|pr| child(pr, "limLoc"))
        .map(|loc| value(loc) != Some("subSup"))
        .or(default)
        .unwrap_or(layout.block);
    let lower = child(node, "sub").filter(|_| !flag(node, "naryPr", "subHide"));
    let upper = child(node, "sup").filter(|_| !flag(node, "naryPr", "supHide"));
    let tag = match (above_below, lower.is_some(), upper.is_some()) {
        (true, true, true) => "munderover",
        (true, true, false) => "munder",
        (true, false, true) => "mover",
        (false, true, true) => "msubsup",
        (false, true, false) => "msub",
        (false, false, true) => "msup",
        (_, false, false) => "",
    };
    out.push_str("<mrow>");
    if !tag.is_empty() {
        let _ = write!(out, "<{tag}>");
    }
    let _ = write!(
        out,
        "<mo largeop=\"true\" movablelimits=\"false\">{}</mo>",
        xml_escape(symbol)
    );
    for limit in lower.into_iter().chain(upper) {
        group(Some(limit), out, layout);
    }
    if !tag.is_empty() {
        let _ = write!(out, "</{tag}>");
    }
    group(child(node, "e"), out, layout);
    out.push_str("</mrow>");
}

#[cfg(test)]
mod tests {
    use super::*;
    use roxmltree::Document;

    #[test]
    fn limits_follow_document_defaults_and_explicit_operator_placement() {
        let source = format!(
            r#"<m:oMath xmlns:m="{OMML}"><m:nary>
                <m:naryPr><m:chr m:val="∑"/></m:naryPr>
                <m:sub><m:r><m:t>1</m:t></m:r></m:sub>
                <m:sup><m:r><m:t>n</m:t></m:r></m:sup>
                <m:e><m:r><m:t>x</m:t></m:r></m:e>
            </m:nary></m:oMath>"#
        );
        let formula = Document::parse(&source).unwrap();
        let settings = format!(
            r#"<settings xmlns:m="{OMML}"><m:mathPr><m:naryLim m:val="undOvr"/></m:mathPr></settings>"#
        );
        let settings = Document::parse(&settings).unwrap();
        let limits = Limits::read(Some(settings.root_element()));

        let mut out = String::new();
        write(formula.root_element(), &mut out, false, Limits::default());
        assert!(out.contains("<msubsup>"));
        out.clear();
        write(formula.root_element(), &mut out, true, Limits::default());
        assert!(out.contains("<munderover>"));
        out.clear();
        write(formula.root_element(), &mut out, false, limits);
        assert!(out.contains("<munderover>"));

        let explicit = source.replace("</m:naryPr>", "<m:limLoc m:val=\"subSup\"/></m:naryPr>");
        let explicit = Document::parse(&explicit).unwrap();
        out.clear();
        write(explicit.root_element(), &mut out, true, limits);
        assert!(out.contains("<msubsup>"));
    }
}
