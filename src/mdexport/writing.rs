//! Writing-mode declarations that can be carried through Markdown.
use cssparser::{
    parse_important, AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, ParserInput,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser,
};

const PROPERTIES: [&str; 3] = ["writing-mode", "text-orientation", "text-combine-upright"];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Layout(pub(super) [Option<&'static str>; 3]);

impl Layout {
    pub(crate) fn css(self) -> String {
        self.serialize("")
    }

    pub(super) fn inline_override(self) -> String {
        self.serialize("!important")
    }

    fn serialize(self, priority: &str) -> String {
        let mut css = String::new();
        for (property, value) in PROPERTIES.into_iter().zip(self.0) {
            if let Some(value) = value {
                css.push_str(property);
                css.push(':');
                css.push_str(value);
                css.push_str(priority);
                css.push(';');
            }
        }
        css
    }

    pub(crate) fn vertical(self) -> bool {
        self.0[0].is_some_and(|mode| mode.starts_with("vertical-") || mode.starts_with("sideways-"))
    }

    pub(super) fn inherited(self, parent: Self) -> Self {
        Self(std::array::from_fn(|index| match self.0[index] {
            None | Some("inherit") => parent.0[index],
            value => value,
        }))
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Declarations([Option<(&'static str, bool)>; 3]);

impl Declarations {
    pub(super) fn resolve(self) -> Layout {
        Layout(self.0.map(|decl| decl.map(|(value, _)| value)))
    }

    // Apply matching rules in specificity and source order. Important values
    // still outrank subsequent normal declarations, including inline styles.
    pub(super) fn apply(&mut self, other: Self) {
        for (current, next) in self.0.iter_mut().zip(other.0) {
            if let Some(next) = next {
                if next.1 || current.is_none_or(|(_, important)| !important) {
                    *current = Some(next);
                }
            }
        }
    }

    pub(super) fn is_empty(self) -> bool {
        self.0.iter().all(Option::is_none)
    }
}

fn canonical(property: usize, value: &str) -> Option<&'static str> {
    if matches!(value, "inherit" | "unset") {
        return Some("inherit");
    }
    match (property, value) {
        (0, "horizontal-tb" | "lr" | "lr-tb" | "rl" | "rl-tb" | "initial") => Some("horizontal-tb"),
        (0, "vertical-rl" | "tb" | "tb-rl") => Some("vertical-rl"),
        (0, "vertical-lr" | "tb-lr") => Some("vertical-lr"),
        (0, "sideways-rl") => Some("sideways-rl"),
        (0, "sideways-lr") => Some("sideways-lr"),
        (1, "mixed" | "vertical-right" | "initial") => Some("mixed"),
        (1, "upright") => Some("upright"),
        (1, "sideways" | "sideways-right" | "rotate-right" | "rotate-normal") => Some("sideways"),
        (2, "none" | "initial") => Some("none"),
        (2, "all" | "horizontal") => Some("all"),
        _ => None,
    }
}

struct ParserImpl;

impl<'i> DeclarationParser<'i> for ParserImpl {
    type Declaration = Declarations;
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
    ) -> Result<Declarations, ParseError<'i, ()>> {
        let name = name.to_ascii_lowercase();
        let unprefixed = ["-epub-", "-webkit-", "-moz-", "-ms-"]
            .into_iter()
            .find_map(|prefix| name.strip_prefix(prefix))
            .unwrap_or(&name);
        let property = match unprefixed {
            "writing-mode" => 0,
            "text-orientation" => 1,
            "text-combine-upright" | "text-combine-horizontal" | "text-combine" => 2,
            _ => return Err(input.new_custom_error(())),
        };
        let value = input.expect_ident_cloned()?.to_ascii_lowercase();
        let value = canonical(property, &value).ok_or_else(|| input.new_custom_error(()))?;
        let mut declarations = Declarations::default();
        declarations.0[property] = Some((value, input.try_parse(parse_important).is_ok()));
        Ok(declarations)
    }
}

impl<'i> AtRuleParser<'i> for ParserImpl {
    type Prelude = ();
    type AtRule = Declarations;
    type Error = ();
}
impl<'i> QualifiedRuleParser<'i> for ParserImpl {
    type Prelude = ();
    type QualifiedRule = Declarations;
    type Error = ();
}
impl<'i> RuleBodyItemParser<'i, Declarations, ()> for ParserImpl {
    fn parse_declarations(&self) -> bool {
        true
    }
    fn parse_qualified(&self) -> bool {
        false
    }
}

pub(super) fn declarations(input: &mut Parser<'_, '_>) -> Declarations {
    let mut styles = Declarations::default();
    for next in RuleBodyParser::new(input, &mut ParserImpl).flatten() {
        styles.apply(next);
    }
    styles
}

pub(crate) fn might_contain(text: &str) -> bool {
    use std::sync::LazyLock;
    static PROPERTIES_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)writing-mode|text-orientation|text-combine").unwrap()
    });
    PROPERTIES_RE.is_match(text)
}

pub(crate) fn inline(style: &str) -> Layout {
    declarations(&mut Parser::new(&mut ParserInput::new(style))).resolve()
}
