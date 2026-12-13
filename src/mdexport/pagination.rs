//! Forced page breaks from CSS declarations.

use cssparser::{
    parse_important, AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Break {
    Page,
    Left,
    Right,
    Recto,
    Verso,
}

pub(crate) type Declarations = [Option<(Option<Break>, bool)>; 2];

struct ParserImpl;

impl<'i> DeclarationParser<'i> for ParserImpl {
    type Declaration = (usize, Option<Break>, bool);
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
    ) -> Result<Self::Declaration, ParseError<'i, ()>> {
        let edge = match name.to_ascii_lowercase().as_str() {
            "break-before" | "page-break-before" => 0,
            "break-after" | "page-break-after" => 1,
            _ => return Err(input.new_custom_error(())),
        };
        let value = match input.expect_ident()?.to_ascii_lowercase().as_str() {
            "page" | "always" => Some(Break::Page),
            "left" => Some(Break::Left),
            "right" => Some(Break::Right),
            "recto" => Some(Break::Recto),
            "verso" => Some(Break::Verso),
            "auto" | "avoid" | "avoid-page" | "avoid-column" | "avoid-region" | "column"
            | "region" | "initial" | "unset" => None,
            _ => return Err(input.new_custom_error(())),
        };
        let important = input.try_parse(parse_important).is_ok();
        input.expect_exhausted()?;
        Ok((edge, value, important))
    }
}

impl<'i> AtRuleParser<'i> for ParserImpl {
    type Prelude = ();
    type AtRule = (usize, Option<Break>, bool);
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for ParserImpl {
    type Prelude = ();
    type QualifiedRule = (usize, Option<Break>, bool);
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, (usize, Option<Break>, bool), ()> for ParserImpl {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

pub(crate) fn declarations(input: &mut Parser<'_, '_>) -> Declarations {
    let mut edges: Declarations = [None; 2];
    for (edge, value, important) in RuleBodyParser::new(input, &mut ParserImpl).flatten() {
        if important || edges[edge].is_none_or(|(_, old_important)| !old_important) {
            edges[edge] = Some((value, important));
        }
    }
    edges
}
