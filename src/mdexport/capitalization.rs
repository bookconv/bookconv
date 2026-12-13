//! Capitalization properties that can be represented by editable Word runs.

use cssparser::{
    parse_important, AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser,
};

#[derive(Clone, Copy, Default)]
pub(crate) struct Capitalization {
    pub uppercase: bool,
    pub small_caps: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum Setting {
    Inherit,
    Off,
    On,
}

impl Setting {
    fn apply(self, inherited: bool) -> bool {
        match self {
            Self::Inherit => inherited,
            Self::Off => false,
            Self::On => true,
        }
    }
}

pub(crate) type Declarations = [Option<(Setting, bool)>; 2];

impl Capitalization {
    pub(crate) fn apply(self, declarations: [Option<Setting>; 2]) -> Self {
        Self {
            uppercase: declarations[0]
                .unwrap_or(Setting::Inherit)
                .apply(self.uppercase),
            small_caps: declarations[1]
                .unwrap_or(Setting::Inherit)
                .apply(self.small_caps),
        }
    }
}

struct ParserImpl;

impl<'i> DeclarationParser<'i> for ParserImpl {
    type Declaration = (usize, Setting, bool);
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
    ) -> Result<Self::Declaration, ParseError<'i, ()>> {
        let property = name.to_ascii_lowercase();
        let index = match property.as_str() {
            "text-transform" => 0,
            "font-variant" | "font-variant-caps" => 1,
            _ => return Err(input.new_custom_error(())),
        };
        let ident = input.expect_ident()?.to_ascii_lowercase();
        let mut setting = match (index, ident.as_str()) {
            (_, "inherit" | "unset" | "revert") => Setting::Inherit,
            (_, "initial") => Setting::Off,
            (0, "uppercase") | (1, "small-caps") => Setting::On,
            (
                0,
                "none" | "lowercase" | "capitalize" | "full-width" | "full-size-kana" | "math-auto",
            )
            | (
                1,
                "normal" | "none" | "all-small-caps" | "petite-caps" | "all-petite-caps"
                | "unicase" | "titling-caps",
            ) => Setting::Off,
            (1, value) if property == "font-variant" && other_variant(value) => Setting::Off,
            _ => return Err(input.new_custom_error(())),
        };

        if property == "font-variant"
            && !matches!(
                ident.as_str(),
                "normal" | "none" | "inherit" | "unset" | "revert" | "initial"
            )
        {
            while let Ok(ident) = input.try_parse(|input| input.expect_ident_cloned()) {
                let ident = ident.to_ascii_lowercase();
                if ident == "small-caps" {
                    setting = Setting::On;
                } else if !other_variant(&ident) {
                    return Err(input.new_custom_error(()));
                }
            }
        }
        let important = input.try_parse(parse_important).is_ok();
        input.expect_exhausted()?;
        Ok((index, setting, important))
    }
}

fn other_variant(value: &str) -> bool {
    matches!(
        value,
        "common-ligatures"
            | "no-common-ligatures"
            | "discretionary-ligatures"
            | "no-discretionary-ligatures"
            | "historical-ligatures"
            | "no-historical-ligatures"
            | "contextual"
            | "no-contextual"
            | "lining-nums"
            | "oldstyle-nums"
            | "proportional-nums"
            | "tabular-nums"
            | "diagonal-fractions"
            | "stacked-fractions"
            | "ordinal"
            | "slashed-zero"
            | "historical-forms"
            | "jis78"
            | "jis83"
            | "jis90"
            | "jis04"
            | "simplified"
            | "traditional"
            | "full-width"
            | "proportional-width"
            | "ruby"
            | "sub"
            | "super"
    )
}

impl<'i> AtRuleParser<'i> for ParserImpl {
    type Prelude = ();
    type AtRule = (usize, Setting, bool);
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for ParserImpl {
    type Prelude = ();
    type QualifiedRule = (usize, Setting, bool);
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, (usize, Setting, bool), ()> for ParserImpl {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

pub(crate) fn declarations(input: &mut Parser<'_, '_>) -> Declarations {
    let mut settings: Declarations = [None; 2];
    for (index, setting, important) in RuleBodyParser::new(input, &mut ParserImpl).flatten() {
        if important || settings[index].is_none_or(|(_, previous)| !previous) {
            settings[index] = Some((setting, important));
        }
    }
    settings
}
