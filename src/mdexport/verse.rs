//! Preserve verse groups whose layout requires HTML in Markdown.
use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, QualifiedRuleParser,
    RuleBodyItemParser, RuleBodyParser,
};
use roxmltree::Node;

pub(super) const MARKER: &str = "data-pagemink-verse";
pub(super) const MARKER_ATTR: &str = " data-pagemink-verse=\"\"";

pub(super) fn root(node: Node<'_, '_>) -> bool {
    const EPUB_NS: &str = "http://www.idpf.org/2007/ops";
    matches!(
        node.tag_name().name(),
        "div" | "section" | "blockquote" | "p"
    ) && (node.attribute("class").is_some_and(|value| {
        value
            .split_ascii_whitespace()
            .any(|class| matches!(class, "poem" | "poetry" | "stanza" | "linegroup"))
    }) || node.attribute((EPUB_NS, "type")).is_some_and(|value| {
        value
            .split_ascii_whitespace()
            .any(|term| matches!(term, "z3998:poem" | "z3998:verse" | "z3998:stanza"))
    })) && !node
        .descendants()
        .filter(Node::is_element)
        .any(|descendant| super::is_heading(descendant.tag_name().name()))
}

pub(crate) fn might_contain(html: &str) -> bool {
    use std::sync::LazyLock;
    static MARKED: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?i)<(?:div|section|blockquote|p)\b[^>]*\b(?:class|epub:type)\s*=\s*["'][^"'<>]*\b(?:poem|poetry|stanza|linegroup|z3998:verse)\b"#).unwrap()
    });
    MARKED.is_match(html)
}

struct Declarations;

impl<'i> DeclarationParser<'i> for Declarations {
    type Declaration = String;
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
    ) -> Result<String, ParseError<'i, ()>> {
        let name = name.to_ascii_lowercase();
        if !matches!(
            name.as_str(),
            "display"
                | "white-space"
                | "white-space-collapse"
                | "text-wrap-mode"
                | "tab-size"
                | "text-indent"
                | "text-align"
                | "direction"
                | "unicode-bidi"
                | "float"
                | "clear"
                | "line-height"
                | "font-size"
                | "font-style"
                | "font-weight"
                | "font-variant"
                | "letter-spacing"
                | "word-spacing"
                | "margin"
                | "margin-top"
                | "margin-right"
                | "margin-bottom"
                | "margin-left"
                | "margin-inline"
                | "margin-inline-start"
                | "margin-inline-end"
                | "margin-block"
                | "margin-block-start"
                | "margin-block-end"
                | "padding"
                | "padding-top"
                | "padding-right"
                | "padding-bottom"
                | "padding-left"
                | "padding-inline"
                | "padding-inline-start"
                | "padding-inline-end"
                | "padding-block"
                | "padding-block-start"
                | "padding-block-end"
        ) {
            return Err(input.new_custom_error(()));
        }
        let start = input.position();
        while input.next().is_ok() {}
        let value = input.slice_from(start).trim();
        if value.is_empty() {
            return Err(input.new_custom_error(()));
        }
        Ok(format!("{name}:{value};"))
    }
}

impl<'i> AtRuleParser<'i> for Declarations {
    type Prelude = ();
    type AtRule = String;
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for Declarations {
    type Prelude = ();
    type QualifiedRule = String;
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, String, ()> for Declarations {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

pub(super) fn layout(input: &mut Parser<'_, '_>) -> String {
    RuleBodyParser::new(input, &mut Declarations)
        .flatten()
        .collect()
}

pub(super) fn write_opening(
    node: Node<'_, '_>,
    root: bool,
    styles: &str,
    writing: &str,
    html: &str,
    output: &mut String,
    offset: &mut usize,
) {
    if !root && styles.is_empty() && writing.is_empty() {
        return;
    }
    let open = node.range().start;
    let name_end = html[open..]
        .find(|ch: char| ch.is_ascii_whitespace() || matches!(ch, '>' | '/'))
        .map_or(open, |length| open + length);
    output.push_str(&html[*offset..name_end]);
    *offset = name_end;
    if root {
        output.push_str(MARKER_ATTR);
    }
    if styles.is_empty() && writing.is_empty() {
        return;
    }
    let style = super::escape_attr(styles);
    if let Some(attribute) = node
        .attributes()
        .find(|attr| attr.name() == "style" && attr.namespace().is_none())
    {
        let value = attribute.range_value();
        output.push_str(&html[*offset..value.start]);
        // The source attribute may use either quote character.
        output.push_str(&style.replace('\'', "&#39;"));
        output.push_str(&html[value.clone()]);
        if !writing.is_empty() {
            output.push(';');
            output.push_str(writing);
        }
        *offset = value.end;
    } else {
        output.push_str(&format!(" style=\"{style}{writing}\""));
    }
}
