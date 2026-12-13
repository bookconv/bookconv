//! List marker values shared by the stylesheet reader and Word export.

use cssparser::{
    parse_important, AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser,
};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Marker {
    Decimal,
    LowerLetter,
    UpperLetter,
    LowerRoman,
    UpperRoman,
    Disc,
    Circle,
    Square,
    None,
}

impl Marker {
    fn css(value: &str) -> Option<Self> {
        Some(match value {
            "decimal" => Self::Decimal,
            "lower-alpha" | "lower-latin" => Self::LowerLetter,
            "upper-alpha" | "upper-latin" => Self::UpperLetter,
            "lower-roman" => Self::LowerRoman,
            "upper-roman" => Self::UpperRoman,
            "disc" => Self::Disc,
            "circle" => Self::Circle,
            "square" => Self::Square,
            "none" => Self::None,
            _ => return None,
        })
    }

    pub(crate) fn html(value: &str) -> Option<Self> {
        Some(match value {
            "1" => Self::Decimal,
            "a" => Self::LowerLetter,
            "A" => Self::UpperLetter,
            "i" => Self::LowerRoman,
            "I" => Self::UpperRoman,
            "disc" => Self::Disc,
            "circle" => Self::Circle,
            "square" => Self::Square,
            _ => return None,
        })
    }
}

struct Declarations;

impl<'i> DeclarationParser<'i> for Declarations {
    type Declaration = (Marker, bool);
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
    ) -> Result<Self::Declaration, ParseError<'i, ()>> {
        let shorthand = name.eq_ignore_ascii_case("list-style");
        if !shorthand && !name.eq_ignore_ascii_case("list-style-type") {
            return Err(input.new_custom_error(()));
        }
        let mut marker = None;
        let mut position = false;
        loop {
            let important = input.try_parse(parse_important).is_ok();
            if important || input.is_exhausted() {
                return marker
                    .or(position.then_some(Marker::Disc))
                    .map(|marker| (marker, important))
                    .ok_or_else(|| input.new_custom_error(()));
            }
            let ident = input.expect_ident_cloned()?.to_ascii_lowercase();
            if shorthand && !position && matches!(ident.as_str(), "inside" | "outside") {
                position = true;
            } else if marker.is_none() {
                marker = Some(Marker::css(&ident).ok_or_else(|| input.new_custom_error(()))?);
            } else {
                return Err(input.new_custom_error(()));
            }
        }
    }
}

impl<'i> AtRuleParser<'i> for Declarations {
    type Prelude = ();
    type AtRule = (Marker, bool);
    type Error = ();
}
impl<'i> QualifiedRuleParser<'i> for Declarations {
    type Prelude = ();
    type QualifiedRule = (Marker, bool);
    type Error = ();
}
impl<'i> RuleBodyItemParser<'i, (Marker, bool), ()> for Declarations {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

pub(super) fn declarations(input: &mut Parser<'_, '_>) -> Option<(Marker, bool)> {
    RuleBodyParser::new(input, &mut Declarations)
        .flatten()
        .max_by_key(|(_, important)| *important)
}
