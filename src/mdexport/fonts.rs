//! The static font declarations carried by Markdown front matter.

use cssparser::{
    parse_important, serialize_string, AtRuleParser, CowRcStr, DeclarationParser, ParseError,
    Parser, ParserInput, ParserState, QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser,
    StyleSheetParser, Token,
};
use std::fmt::Write;

pub(crate) const FAMILY_CLASS: &str = "bookconv-font-";

pub(crate) const FONT_LIMIT: usize = 16 * 1024 * 1024;
pub(crate) const TOTAL_LIMIT: usize = 64 * 1024 * 1024;

pub(crate) fn media_type(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    Some(match bytes.get(..4)? {
        b"OTTO" => ("otf", "font/otf"),
        b"\0\x01\0\0" | b"true" => ("ttf", "font/ttf"),
        b"wOFF" => ("woff", "font/woff"),
        b"wOF2" => ("woff2", "font/woff2"),
        _ => return None,
    })
}

#[derive(Clone)]
pub(crate) struct Family {
    name: String,
    generic: bool,
}

impl Family {
    fn css(&self, out: &mut String) {
        if self.generic {
            out.push_str(&self.name.to_ascii_lowercase());
        } else {
            serialize_string(&self.name, out).unwrap();
        }
    }
}

fn family(input: &mut Parser<'_, '_>) -> Result<Family, ()> {
    if let Ok(name) = input.try_parse(Parser::expect_string_cloned) {
        return Ok(Family {
            name: name.to_string(),
            generic: false,
        });
    }
    let mut name = input.expect_ident_cloned().map_err(|_| ())?.to_string();
    while let Ok(word) = input.try_parse(Parser::expect_ident_cloned) {
        name.push(' ');
        name.push_str(&word);
    }
    if matches!(
        name.to_ascii_lowercase().as_str(),
        "inherit" | "initial" | "unset" | "revert" | "revert-layer" | "default"
    ) {
        return Err(());
    }
    let generic = matches!(
        name.to_ascii_lowercase().as_str(),
        "serif"
            | "sans-serif"
            | "monospace"
            | "cursive"
            | "fantasy"
            | "system-ui"
            | "ui-serif"
            | "ui-sans-serif"
            | "ui-monospace"
            | "ui-rounded"
            | "math"
            | "emoji"
            | "fangsong"
    );
    Ok(Family { name, generic })
}

#[derive(Clone)]
pub(crate) enum FamilyList {
    Inherit,
    Default,
    Names(Vec<Family>),
}

impl FamilyList {
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        let names = match self {
            Self::Names(names) => names.as_slice(),
            _ => &[],
        };
        names
            .iter()
            .filter(|name| !name.generic)
            .map(|name| name.name.as_str())
    }

    pub(crate) fn css(&self) -> String {
        self.css_with_aliases(|_| None)
    }

    pub(crate) fn css_with_aliases<'a>(&self, alias: impl Fn(&str) -> Option<&'a str>) -> String {
        let mut css = String::new();
        if matches!(self, Self::Default) {
            css.push_str("initial");
        }
        if let Self::Names(list) = self {
            for (index, name) in list.iter().enumerate() {
                if index != 0 {
                    css.push(',');
                }
                if let Some(alias) = (!name.generic).then(|| alias(&name.name)).flatten() {
                    serialize_string(alias, &mut css).unwrap();
                } else {
                    name.css(&mut css);
                }
            }
        }
        css
    }
}

fn family_list<'i>(input: &mut Parser<'i, '_>) -> Result<FamilyList, ParseError<'i, ()>> {
    for (keyword, value) in [
        ("inherit", FamilyList::Inherit),
        ("unset", FamilyList::Inherit),
        ("revert", FamilyList::Inherit),
        ("initial", FamilyList::Default),
    ] {
        if input
            .try_parse(|input| input.expect_ident_matching(keyword))
            .is_ok()
        {
            return Ok(value);
        }
    }
    let mut names = vec![family(input).map_err(|()| input.new_custom_error(()))?];
    while input.try_parse(Parser::expect_comma).is_ok() {
        names.push(family(input).map_err(|()| input.new_custom_error(()))?);
    }
    Ok(FamilyList::Names(names))
}

pub(crate) const APPEARANCE: [&str; 2] = ["font-weight", "font-style"];

pub(crate) fn read_annotation(css: &str) -> Option<String> {
    let css = format!("font-family:{css}");
    let declarations = declarations(&mut Parser::new(&mut ParserInput::new(&css)))?;
    let mut result = declarations.family?.0.css();
    if result.is_empty() {
        return None;
    }
    for (key, value) in APPEARANCE.into_iter().zip(declarations.appearance) {
        if let Some((value, _)) = value {
            write!(result, ";{key}:{value}").unwrap();
        }
    }
    Some(result)
}

#[derive(Default)]
pub(crate) struct Face {
    family: Option<Family>,
    sources: Vec<String>,
    descriptors: Vec<(String, String)>,
}

impl Face {
    pub(crate) fn name(&self) -> &str {
        self.family
            .as_ref()
            .map_or("", |family| family.name.as_str())
    }

    pub(crate) fn css(&self, map: impl FnMut(&str) -> Option<String>) -> Option<String> {
        let mut out = String::from("@font-face{font-family:");
        self.family.as_ref()?.css(&mut out);
        out.push_str(&self.sources_css(map)?);
        Some(out)
    }

    pub(crate) fn sources_css(
        &self,
        mut map: impl FnMut(&str) -> Option<String>,
    ) -> Option<String> {
        let sources: Vec<_> = self.sources.iter().filter_map(|url| map(url)).collect();
        if sources.is_empty() {
            return None;
        }
        let mut out = String::from(";src:");
        for (index, src) in sources.iter().enumerate() {
            if index != 0 {
                out.push(',');
            }
            out.push_str("url(");
            serialize_string(src, &mut out).unwrap();
            out.push(')');
        }
        for (key, value) in &self.descriptors {
            write!(out, ";{key}:{value}").unwrap();
        }
        out.push('}');
        Some(out)
    }
}

enum Declaration {
    Family(FamilyList, bool),
    Appearance(usize, String, bool),
    FaceFamily(Family),
    Sources(Vec<String>),
    Descriptor(String, String),
}

enum Body {
    Style,
    Face,
}

impl<'i> DeclarationParser<'i> for Body {
    type Declaration = Declaration;
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
    ) -> Result<Declaration, ParseError<'i, ()>> {
        let name = name.to_ascii_lowercase();
        match (self, name.as_str()) {
            (Self::Style, "font-family") => {
                let families = family_list(input)?;
                Ok(Declaration::Family(
                    families,
                    input.try_parse(parse_important).is_ok(),
                ))
            }
            (Self::Style, "font-weight" | "font-style") => {
                let index = usize::from(name == "font-style");
                let value = match input.next()?.clone() {
                    Token::Ident(value) => match (index, value.to_ascii_lowercase().as_str()) {
                        (_, "inherit" | "unset") => "inherit".to_owned(),
                        (_, "normal" | "initial") => "normal".to_owned(),
                        (0, "bold") => "bold".to_owned(),
                        (1, "italic") => "italic".to_owned(),
                        (1, "oblique") => "oblique".to_owned(),
                        _ => return Err(input.new_custom_error(())),
                    },
                    Token::Number { value, .. }
                        if index == 0 && (1.0..=1000.0).contains(&value) =>
                    {
                        value.to_string()
                    }
                    _ => return Err(input.new_custom_error(())),
                };
                Ok(Declaration::Appearance(
                    index,
                    value,
                    input.try_parse(parse_important).is_ok(),
                ))
            }
            (Self::Face, "font-family") => family(input)
                .ok()
                .filter(|name| !name.generic)
                .map(Declaration::FaceFamily)
                .ok_or_else(|| input.new_custom_error(())),
            (Self::Face, "src") => Ok(Declaration::Sources(
                input.parse_comma_separated_ignoring_errors(|source| {
                    let url = source.expect_url()?.to_string();
                    while source.next().is_ok() {}
                    Ok::<_, ParseError<'_, ()>>(url)
                }),
            )),
            (
                Self::Face,
                "font-style" | "font-weight" | "font-stretch" | "unicode-range" | "font-display"
                | "size-adjust" | "ascent-override" | "descent-override" | "line-gap-override",
            ) => {
                let start = input.position();
                while let Ok(token) = input.next() {
                    if !matches!(
                        token,
                        Token::Ident(_)
                            | Token::Number { .. }
                            | Token::Percentage { .. }
                            | Token::Dimension { .. }
                            | Token::Comma
                            | Token::Delim('+' | '-' | '?')
                    ) {
                        return Err(input.new_custom_error(()));
                    }
                }
                let value = input.slice_from(start).trim();
                if value.is_empty() {
                    return Err(input.new_custom_error(()));
                }
                Ok(Declaration::Descriptor(name, value.to_owned()))
            }
            _ => Err(input.new_custom_error(())),
        }
    }
}

impl<'i> AtRuleParser<'i> for Body {
    type Prelude = ();
    type AtRule = Declaration;
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for Body {
    type Prelude = ();
    type QualifiedRule = Declaration;
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, Declaration, ()> for Body {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

#[derive(Default)]
pub(crate) struct Declarations {
    pub(crate) family: Option<(FamilyList, bool)>,
    pub(crate) appearance: [Option<(String, bool)>; 2],
}

pub(crate) fn declarations(input: &mut Parser<'_, '_>) -> Option<Declarations> {
    fn set<T>(slot: &mut Option<(T, bool)>, value: T, important: bool) {
        if important || slot.as_ref().is_none_or(|(_, previous)| !previous) {
            *slot = Some((value, important));
        }
    }
    let mut declarations = Declarations::default();
    for declaration in RuleBodyParser::new(input, &mut Body::Style).flatten() {
        match declaration {
            Declaration::Family(list, important) => set(&mut declarations.family, list, important),
            Declaration::Appearance(index, value, important) => {
                set(&mut declarations.appearance[index], value, important);
            }
            _ => {}
        }
    }
    (declarations.family.is_some() || declarations.appearance.iter().any(Option::is_some))
        .then_some(declarations)
}

pub(crate) enum FontRule {
    Import(String),
    Face(Face),
}

enum Prelude {
    Import(String),
    Face,
}

struct Sheet;

impl<'i> AtRuleParser<'i> for Sheet {
    type Prelude = Prelude;
    type AtRule = FontRule;
    type Error = ();

    fn parse_prelude<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
    ) -> Result<Prelude, ParseError<'i, ()>> {
        if name.eq_ignore_ascii_case("font-face") {
            return Ok(Prelude::Face);
        }
        if name.eq_ignore_ascii_case("import") {
            let url = input.expect_url_or_string()?.to_string();
            let start = input.position();
            while input.next().is_ok() {}
            let media = input.slice_from(start).trim();
            if media.is_empty() || super::visibility::screen_media(media) {
                return Ok(Prelude::Import(url));
            }
        }
        Err(input.new_custom_error(()))
    }

    fn rule_without_block(&mut self, prelude: Prelude, _: &ParserState) -> Result<FontRule, ()> {
        match prelude {
            Prelude::Import(url) => Ok(FontRule::Import(url)),
            Prelude::Face => Err(()),
        }
    }

    fn parse_block<'t>(
        &mut self,
        prelude: Prelude,
        _: &ParserState,
        input: &mut Parser<'i, 't>,
    ) -> Result<FontRule, ParseError<'i, ()>> {
        if !matches!(prelude, Prelude::Face) {
            return Err(input.new_custom_error(()));
        }
        let mut face = Face::default();
        for declaration in RuleBodyParser::new(input, &mut Body::Face).flatten() {
            match declaration {
                Declaration::FaceFamily(family) => face.family = Some(family),
                Declaration::Sources(sources) => face.sources = sources,
                Declaration::Descriptor(name, value) => face.descriptors.push((name, value)),
                Declaration::Family(..) | Declaration::Appearance(..) => unreachable!(),
            }
        }
        if face.family.is_none() || face.sources.is_empty() {
            return Err(input.new_custom_error(()));
        }
        Ok(FontRule::Face(face))
    }
}

impl<'i> QualifiedRuleParser<'i> for Sheet {
    type Prelude = ();
    type QualifiedRule = FontRule;
    type Error = ();
}

pub(crate) fn rules(css: &str) -> Vec<FontRule> {
    let mut input = ParserInput::new(css);
    StyleSheetParser::new(&mut Parser::new(&mut input), &mut Sheet)
        .flatten()
        .collect()
}
