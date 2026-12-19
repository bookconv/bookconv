//! The static font declarations carried by Markdown front matter.

use cssparser::{
    parse_important, serialize_string, AtRuleParser, CowRcStr, DeclarationParser, ParseError,
    Parser, ParserInput, ParserState, QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser,
    StyleSheetParser, Token,
};
use std::fmt::Write;

pub(crate) const FAMILY_CLASS: &str = "pagemink-font-";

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

pub(crate) const APPEARANCE: [&str; 3] = ["font-weight", "font-style", "font-stretch"];
pub(crate) type Appearance<T> = [Option<T>; APPEARANCE.len()];
type AppearanceParser<'i> = fn(&mut Parser<'i, '_>) -> Result<String, ParseError<'i, ()>>;

fn weight<'i>(input: &mut Parser<'i, '_>) -> Result<String, ParseError<'i, ()>> {
    match input.next()? {
        Token::Ident(value) if value.eq_ignore_ascii_case("bold") => Ok("bold".to_owned()),
        Token::Number { value, .. } if (1.0..=1000.0).contains(value) => Ok(value.to_string()),
        _ => Err(input.new_custom_error(())),
    }
}

fn style<'i>(input: &mut Parser<'i, '_>) -> Result<String, ParseError<'i, ()>> {
    let value = input.expect_ident_cloned()?.to_ascii_lowercase();
    match value.as_str() {
        "italic" => Ok(value),
        "oblique" => {
            let angle = input
                .try_parse(|input| -> Result<_, ParseError<'i, ()>> {
                    let Token::Dimension { value, unit, .. } = input.next()? else {
                        return Err(input.new_custom_error(()));
                    };
                    let degrees = match unit.to_ascii_lowercase().as_str() {
                        "deg" => *value,
                        "grad" => value * 0.9,
                        "turn" => value * 360.0,
                        "rad" => value.to_degrees(),
                        _ => return Err(input.new_custom_error(())),
                    };
                    if !(-90.0..=90.0).contains(&degrees) {
                        return Err(input.new_custom_error(()));
                    }
                    Ok(format!("{value}{}", unit.to_ascii_lowercase()))
                })
                .ok();
            Ok(angle.map_or(value, |angle| format!("oblique {angle}")))
        }
        _ => Err(input.new_custom_error(())),
    }
}

fn stretch<'i>(input: &mut Parser<'i, '_>) -> Result<String, ParseError<'i, ()>> {
    let value = input.expect_ident_cloned()?.to_ascii_lowercase();
    match value.as_str() {
        "ultra-condensed" | "extra-condensed" | "condensed" | "semi-condensed"
        | "semi-expanded" | "expanded" | "extra-expanded" | "ultra-expanded" => Ok(value),
        _ => Err(input.new_custom_error(())),
    }
}

fn length(unit: &str) -> bool {
    matches!(
        unit.to_ascii_lowercase().as_str(),
        "cm" | "mm"
            | "q"
            | "in"
            | "pc"
            | "pt"
            | "px"
            | "em"
            | "rem"
            | "ex"
            | "rex"
            | "cap"
            | "rcap"
            | "ch"
            | "rch"
            | "ic"
            | "ric"
            | "lh"
            | "rlh"
            | "vw"
            | "vh"
            | "vmin"
            | "vmax"
            | "vi"
            | "vb"
            | "svw"
            | "svh"
            | "svmin"
            | "svmax"
            | "svi"
            | "svb"
            | "lvw"
            | "lvh"
            | "lvmin"
            | "lvmax"
            | "lvi"
            | "lvb"
            | "dvw"
            | "dvh"
            | "dvmin"
            | "dvmax"
            | "dvi"
            | "dvb"
            | "cqw"
            | "cqh"
            | "cqi"
            | "cqb"
            | "cqmin"
            | "cqmax"
    )
}

fn font_metric<'i>(
    input: &mut Parser<'i, '_>,
    line_height: bool,
) -> Result<(), ParseError<'i, ()>> {
    let valid = match input.next()? {
        Token::Dimension { value, unit, .. } => *value >= 0.0 && length(unit),
        Token::Percentage { unit_value, .. } => *unit_value >= 0.0,
        Token::Number { value, .. } => *value == 0.0 || (line_height && *value >= 0.0),
        Token::Ident(value) if line_height => value.eq_ignore_ascii_case("normal"),
        Token::Ident(value) => matches!(
            value.to_ascii_lowercase().as_str(),
            "xx-small"
                | "x-small"
                | "small"
                | "medium"
                | "large"
                | "x-large"
                | "xx-large"
                | "xxx-large"
                | "smaller"
                | "larger"
                | "math"
        ),
        _ => false,
    };
    valid
        .then_some(())
        .ok_or_else(|| input.new_custom_error(()))
}

fn shorthand<'i>(input: &mut Parser<'i, '_>) -> Result<Declaration, ParseError<'i, ()>> {
    let global = input.try_parse(|input| -> Result<_, ParseError<'i, ()>> {
        let keyword = input.expect_ident_cloned()?.to_ascii_lowercase();
        let (family, appearance) = match keyword.as_str() {
            "inherit" | "unset" => (FamilyList::Inherit, "inherit"),
            "initial" => (FamilyList::Default, "normal"),
            _ => return Err(input.new_custom_error(())),
        };
        Ok((family, appearance))
    });
    if let Ok((family, appearance)) = global {
        return Ok(Declaration::Shorthand(
            family,
            APPEARANCE.map(|_| appearance.to_owned()),
            input.try_parse(parse_important).is_ok(),
        ));
    }

    let mut appearance = [None, None, None];
    let mut caps = false;
    let mut normal = 0;
    loop {
        if input.try_parse(|input| font_metric(input, false)).is_ok() {
            if input.try_parse(|input| input.expect_delim('/')).is_ok() {
                font_metric(input, true)?;
            }
            let families = family_list(input)?;
            if !matches!(families, FamilyList::Names(_)) {
                return Err(input.new_custom_error(()));
            }
            return Ok(Declaration::Shorthand(
                families,
                appearance.map(|value| value.unwrap_or_else(|| "normal".to_owned())),
                input.try_parse(parse_important).is_ok(),
            ));
        }
        if normal + usize::from(caps) + appearance.iter().flatten().count() == 4 {
            return Err(input.new_custom_error(()));
        }
        if input
            .try_parse(|input| input.expect_ident_matching("normal"))
            .is_ok()
        {
            normal += 1;
        } else if !caps
            && input
                .try_parse(|input| input.expect_ident_matching("small-caps"))
                .is_ok()
        {
            caps = true;
        } else {
            let mut matched = false;
            let parsers: [AppearanceParser<'i>; 3] = [
                |input| weight(input),
                |input| style(input),
                |input| stretch(input),
            ];
            for (slot, parse) in appearance.iter_mut().zip(parsers) {
                if slot.is_none() {
                    if let Ok(value) = input.try_parse(parse) {
                        *slot = Some(value);
                        matched = true;
                        break;
                    }
                }
            }
            if !matched {
                return Err(input.new_custom_error(()));
            }
        }
    }
}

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
    Shorthand(FamilyList, [String; APPEARANCE.len()], bool),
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
            (Self::Style, "font") => shorthand(input),
            (Self::Style, "font-weight" | "font-style" | "font-stretch" | "font-width") => {
                let (index, parser): (_, AppearanceParser<'i>) = match name.as_str() {
                    "font-weight" => (0, weight),
                    "font-style" => (1, style),
                    _ => (2, stretch),
                };
                let value = match input.try_parse(|input| {
                    let keyword = input.expect_ident_cloned()?.to_ascii_lowercase();
                    match keyword.as_str() {
                        "inherit" | "unset" => Ok("inherit".to_owned()),
                        "normal" | "initial" => Ok("normal".to_owned()),
                        _ => Err(input.new_custom_error::<_, ()>(())),
                    }
                }) {
                    Ok(value) => value,
                    Err(_) if index == 2 => match input.try_parse(Parser::expect_percentage) {
                        Ok(value) if value >= 0.0 && value.is_finite() => {
                            format!("{}%", value * 100.0)
                        }
                        Ok(_) => return Err(input.new_custom_error(())),
                        Err(_) => parser(input)?,
                    },
                    Err(_) => parser(input)?,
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
                "font-style" | "font-weight" | "font-stretch" | "font-width" | "unicode-range"
                | "font-display" | "size-adjust" | "ascent-override" | "descent-override"
                | "line-gap-override",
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
    pub(crate) appearance: Appearance<(String, bool)>,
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
            Declaration::Shorthand(list, values, important) => {
                set(&mut declarations.family, list, important);
                for (slot, value) in declarations.appearance.iter_mut().zip(values) {
                    set(slot, value, important);
                }
            }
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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Media {
    Screen,
    Print,
}

impl Media {
    pub(crate) fn matches(self, query: &str) -> bool {
        let mut input = ParserInput::new(query);
        let mut input = Parser::new(&mut input);
        if input.is_exhausted() {
            return true;
        }
        input
            .parse_comma_separated_ignoring_errors(|clause| {
                let negate = clause.try_parse(|p| p.expect_ident_matching("not")).is_ok();
                if !negate {
                    let _ = clause.try_parse(|p| p.expect_ident_matching("only"));
                }
                let medium = clause.expect_ident_cloned()?;
                let matches = match medium.to_ascii_lowercase().as_str() {
                    "all" => true,
                    "screen" => self == Self::Screen,
                    "print" => self == Self::Print,
                    _ => false,
                };
                Ok::<_, ParseError<'_, ()>>(matches != negate)
            })
            .into_iter()
            .any(|matches| matches)
    }
}

pub(crate) fn has_media_at_rules(css: &str) -> bool {
    let mut source = ParserInput::new(css);
    let mut input = Parser::new(&mut source);
    while let Ok(token) = input.next() {
        if matches!(token, Token::AtKeyword(name)
            if name.eq_ignore_ascii_case("media") || name.eq_ignore_ascii_case("import"))
        {
            return true;
        }
    }
    false
}

enum Prelude {
    Import(String),
    Face,
    Media,
}

struct Sheet {
    depth: u8,
    media: Media,
}

impl<'i> AtRuleParser<'i> for Sheet {
    type Prelude = Prelude;
    type AtRule = Vec<FontRule>;
    type Error = ();

    fn parse_prelude<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
    ) -> Result<Prelude, ParseError<'i, ()>> {
        if name.eq_ignore_ascii_case("font-face") {
            return Ok(Prelude::Face);
        }
        let import = if self.depth == 0 && name.eq_ignore_ascii_case("import") {
            Some(input.expect_url_or_string()?.to_string())
        } else if self.depth < 8 && name.eq_ignore_ascii_case("media") {
            None
        } else {
            return Err(input.new_custom_error(()));
        };
        let start = input.position();
        while input.next().is_ok() {}
        if self.media.matches(input.slice_from(start)) {
            Ok(import.map_or(Prelude::Media, Prelude::Import))
        } else {
            Err(input.new_custom_error(()))
        }
    }

    fn rule_without_block(
        &mut self,
        prelude: Prelude,
        _: &ParserState,
    ) -> Result<Vec<FontRule>, ()> {
        match prelude {
            Prelude::Import(url) => Ok(vec![FontRule::Import(url)]),
            _ => Err(()),
        }
    }

    fn parse_block<'t>(
        &mut self,
        prelude: Prelude,
        _: &ParserState,
        input: &mut Parser<'i, 't>,
    ) -> Result<Vec<FontRule>, ParseError<'i, ()>> {
        match prelude {
            Prelude::Import(_) => return Err(input.new_custom_error(())),
            Prelude::Media => {
                let mut parser = Self {
                    depth: self.depth + 1,
                    media: self.media,
                };
                return Ok(StyleSheetParser::new(input, &mut parser)
                    .flatten()
                    .flatten()
                    .collect());
            }
            Prelude::Face => {}
        }
        let mut face = Face::default();
        for declaration in RuleBodyParser::new(input, &mut Body::Face).flatten() {
            match declaration {
                Declaration::FaceFamily(family) => face.family = Some(family),
                Declaration::Sources(sources) => face.sources = sources,
                Declaration::Descriptor(name, value) => face.descriptors.push((name, value)),
                Declaration::Family(..)
                | Declaration::Appearance(..)
                | Declaration::Shorthand(..) => unreachable!(),
            }
        }
        if face.family.is_none() || face.sources.is_empty() {
            return Err(input.new_custom_error(()));
        }
        Ok(vec![FontRule::Face(face)])
    }
}

impl<'i> QualifiedRuleParser<'i> for Sheet {
    type Prelude = ();
    type QualifiedRule = Vec<FontRule>;
    type Error = ();
}

pub(crate) fn rules(css: &str) -> Vec<FontRule> {
    rules_for_media(css, Media::Screen)
}

pub(crate) fn rules_for_media(css: &str, media: Media) -> Vec<FontRule> {
    let mut input = ParserInput::new(css);
    let mut sheet = Sheet { depth: 0, media };
    StyleSheetParser::new(&mut Parser::new(&mut input), &mut sheet)
        .flatten()
        .flatten()
        .collect()
}
