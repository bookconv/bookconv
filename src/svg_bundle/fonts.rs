//! Find font faces with no family reference in static SVG artwork.

use cssparser::{Delimiter, ParseError, Parser, ParserInput, Token};
use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

struct Face {
    range: Range<usize>,
    family: String,
}

fn family(input: &mut Parser<'_, '_>) -> Option<String> {
    let mut last = None;
    while !input.is_exhausted() {
        let declaration = input.parse_until_after(Delimiter::Semicolon, |value| {
            value.expect_ident_matching("font-family")?;
            value.expect_colon()?;
            if let Ok(quoted) = value.try_parse(Parser::expect_string_cloned) {
                return Ok::<_, ParseError<'_, ()>>(quoted.to_string());
            }
            let mut words = vec![value.expect_ident()?.to_string()];
            while !value.is_exhausted() {
                words.push(value.expect_ident()?.to_string());
            }
            Ok(words.join(" "))
        });
        if let Ok(name) = declaration {
            last = Some(name);
        }
    }
    last
}

// Only remove top-level rules that name a known family. Conditional rules
// stay intact, and their CSS still participates in reference collection.
fn faces(css: &str) -> Vec<Face> {
    let mut input = ParserInput::new(css);
    let mut tokens = Parser::new(&mut input);
    let mut at_boundary = true;
    let mut faces = Vec::new();
    while !tokens.is_exhausted() {
        tokens.skip_whitespace();
        let start = tokens.position().byte_index();
        let Ok(token) = tokens.next().cloned() else {
            break;
        };
        if at_boundary
            && matches!(token, Token::AtKeyword(ref name) if name.eq_ignore_ascii_case("font-face"))
        {
            let found = tokens.try_parse(|tokens| {
                tokens.expect_curly_bracket_block()?;
                tokens.parse_nested_block(|body| Ok::<_, ParseError<'_, ()>>(family(body)))
            });
            if let Ok(family) = found {
                if let Some(family) = family {
                    faces.push(Face {
                        range: start..tokens.position().byte_index(),
                        family,
                    });
                }
                continue;
            }
        }
        at_boundary = matches!(token, Token::Semicolon | Token::CurlyBracketBlock);
    }
    faces
}

pub(super) fn embedded_faces(css: &str) -> Vec<(String, Vec<u8>)> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    faces(css)
        .into_iter()
        .filter_map(|face| {
            let mut bytes = None;
            crate::htmlbook::css::rewrite(&css[face.range], &mut |url| {
                if bytes.is_none() {
                    if let Some((kind, data)) = url.split_once(";base64,") {
                        if matches!(kind, "data:font/ttf" | "data:font/otf") {
                            bytes = STANDARD
                                .decode(data)
                                .ok()
                                .filter(|bytes| bytes.len() <= super::RESOURCE_LIMIT);
                        }
                    }
                }
                None
            });
            Some((face.family, bytes?))
        })
        .collect()
}

#[derive(Default)]
pub(super) struct References {
    words: HashSet<String>,
    uncertain: bool,
}

impl References {
    fn collect(&mut self, input: &mut Parser<'_, '_>, depth: usize) {
        if depth >= 48 {
            self.uncertain = true;
            return;
        }
        while let Ok(token) = input.next().cloned() {
            match token {
                Token::Ident(word) | Token::QuotedString(word) => {
                    self.uncertain |= !word.is_ascii();
                    self.words
                        .extend(word.split_ascii_whitespace().map(str::to_ascii_lowercase));
                }
                Token::Function(ref name) if name.eq_ignore_ascii_case("attr") => {
                    // Computed font names can come from arbitrary attribute values.
                    self.uncertain = true;
                }
                Token::Function(ref name) if name.eq_ignore_ascii_case("url") => {}
                Token::Function(_)
                | Token::CurlyBracketBlock
                | Token::SquareBracketBlock
                | Token::ParenthesisBlock => {
                    let _ = input.parse_nested_block(|body| {
                        self.collect(body, depth + 1);
                        Ok::<_, ParseError<'_, ()>>(())
                    });
                }
                _ => {}
            }
        }
    }

    pub(super) fn add(&mut self, values: &str) {
        if !self.uncertain {
            let mut input = ParserInput::new(values);
            self.collect(&mut Parser::new(&mut input), 0);
        }
    }

    pub(super) fn add_sheet(&mut self, css: &str) {
        let mut start = 0;
        for face in faces(css) {
            self.add(&css[start..face.range.start]);
            start = face.range.end;
        }
        self.add(&css[start..]);
    }

    pub(super) fn prune<'a>(&self, css: &'a str) -> Cow<'a, str> {
        if self.uncertain {
            return Cow::Borrowed(css);
        }
        let mut output = String::new();
        let mut start = 0;
        for face in faces(css) {
            let family = face.family.to_ascii_lowercase();
            let mut words = family.split_ascii_whitespace();
            if face.family.is_ascii() && words.any(|word| !self.words.contains(word)) {
                output.push_str(&css[start..face.range.start]);
                start = face.range.end;
            }
        }
        if start == 0 {
            return Cow::Borrowed(css);
        }
        output.push_str(&css[start..]);
        Cow::Owned(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_escaped_names_and_conditional_faces() {
        let css = r#"
@font-face { font-family: 'Used Face'; src: url(used.ttf) }
@font-face { font-family: Unused; src: url(unused.ttf) }
@font-face { font-family: PrintFont; src: url(print.ttf) }
@media print {
    @font-face { font-family: Conditional; src: url(conditional.ttf) }
    text { font: 12px PrintFont }
}
"#;
        let mut refs = References::default();
        refs.add_sheet(css);
        refs.add(r#"font-family: var(--title, U\73 ed Face)"#);
        let rewritten = refs.prune(css);
        assert!(rewritten.contains("used.ttf"));
        assert!(rewritten.contains("print.ttf"));
        assert!(rewritten.contains("conditional.ttf"));
        assert!(!rewritten.contains("unused.ttf"));
    }

    #[test]
    fn keeps_fonts_when_an_attribute_can_supply_a_family() {
        let css = "@font-face { font-family: Dynamic; src: url(dynamic.ttf) }";
        let mut refs = References::default();
        refs.add_sheet(css);
        refs.add("font-family: attr(data-family type(<custom-ident>))");
        assert!(matches!(refs.prune(css), Cow::Borrowed(_)));
    }
}
