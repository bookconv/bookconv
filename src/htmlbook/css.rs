//! Rewrite resource references with the CSS tokenizer, including escaped URLs.

use cssparser::{Delimiter, ParseError, Parser, ParserInput, Token};

pub(crate) fn rewrite(css: &str, resolve: &mut impl FnMut(&str) -> Option<String>) -> String {
    rewrite_css(css, false, &mut |url, _| resolve(url))
}

pub(super) fn rewrite_css(
    css: &str,
    imports: bool,
    resolve: &mut impl FnMut(&str, bool) -> Option<String>,
) -> String {
    let mut input = ParserInput::new(css);
    rewrite_block(&mut Parser::new(&mut input), resolve, 0, imports)
}

fn rewrite_block(
    tokens: &mut Parser<'_, '_>,
    resolve: &mut impl FnMut(&str, bool) -> Option<String>,
    depth: usize,
    imports: bool,
) -> String {
    if depth == 48 {
        while tokens.next_including_whitespace_and_comments().is_ok() {}
        return String::new();
    }
    let mut out = String::new();
    loop {
        let start = tokens.position();
        let Ok(token) = tokens.next_including_whitespace_and_comments().cloned() else {
            break;
        };
        let end = tokens.position();
        match token {
            Token::UnquotedUrl(url) => append_url(&mut out, resolve(&url, false)),
            Token::Function(function) if function.eq_ignore_ascii_case("url") => {
                let url = tokens.parse_nested_block(|body| {
                    let value = body.expect_string_cloned()?;
                    Ok::<_, ParseError<'_, ()>>(value)
                });
                append_url(&mut out, url.ok().and_then(|value| resolve(&value, false)));
            }
            Token::Function(function)
                if [
                    "image",
                    "image-set",
                    "-webkit-image-set",
                    "src",
                    "paint",
                    "expression",
                ]
                .iter()
                .any(|name| function.eq_ignore_ascii_case(name)) =>
            {
                discard_nested(tokens);
                out.push_str("none");
            }
            Token::AtKeyword(name) if imports && name.eq_ignore_ascii_case("import") => {
                let rule = tokens.parse_until_before(
                    Delimiter::Semicolon | Delimiter::CurlyBracketBlock,
                    |prelude| {
                        let path = prelude.expect_url_or_string()?;
                        let start = prelude.position();
                        while prelude.next_including_whitespace_and_comments().is_ok() {}
                        Ok::<_, ParseError<'_, ()>>((path, prelude.slice_from(start)))
                    },
                );
                let complete = match tokens.next_including_whitespace_and_comments() {
                    Ok(Token::CurlyBracketBlock) => {
                        discard_nested(tokens);
                        false
                    }
                    Ok(Token::Semicolon) | Err(_) => true,
                    _ => false,
                };
                if complete {
                    if let Ok((path, conditions)) = rule {
                        if let Some(name) = resolve(&path, true) {
                            out.push_str("@import ");
                            append_url(&mut out, Some(name));
                            out.push_str(conditions);
                            out.push(';');
                        }
                    }
                }
            }
            Token::AtKeyword(name)
                if ![
                    "media",
                    "supports",
                    "font-face",
                    "page",
                    "keyframes",
                    "layer",
                    "container",
                ]
                .iter()
                .any(|allowed| name.eq_ignore_ascii_case(allowed)) =>
            {
                while let Ok(token) = tokens.next_including_whitespace_and_comments() {
                    match token {
                        Token::Semicolon => break,
                        Token::CurlyBracketBlock => {
                            discard_nested(tokens);
                            break;
                        }
                        _ => {}
                    }
                }
            }
            Token::Function(_)
            | Token::ParenthesisBlock
            | Token::SquareBracketBlock
            | Token::CurlyBracketBlock => {
                let close = match token {
                    Token::SquareBracketBlock => ']',
                    Token::CurlyBracketBlock => '}',
                    _ => ')',
                };
                let opening = tokens.slice(start..end);
                let body = tokens.parse_nested_block(|body| {
                    Ok::<_, ParseError<'_, ()>>(rewrite_block(body, resolve, depth + 1, false))
                });
                if let Ok(body) = body {
                    out.push_str(opening);
                    out.push_str(&body);
                    out.push(close);
                }
            }
            Token::BadUrl(_) | Token::BadString(_) => out.push_str("none"),
            _ => out.push_str(tokens.slice(start..end)),
        }
    }
    out
}

fn append_url(out: &mut String, path: Option<String>) {
    if let Some(path) = path {
        out.push_str("url(\"");
        for ch in path.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\n' => out.push_str("\\a "),
                '\r' => out.push_str("\\d "),
                _ => out.push(ch),
            }
        }
        out.push_str("\")");
    } else {
        out.push_str("none");
    }
}

fn discard_nested(tokens: &mut Parser<'_, '_>) {
    let _ = tokens.parse_nested_block(|body| {
        while body.next_including_whitespace_and_comments().is_ok() {}
        Ok::<_, ParseError<'_, ()>>(())
    });
}

#[cfg(test)]
mod tests {
    use super::append_url;

    #[test]
    fn append_url_escapes_quotes_and_backslashes() {
        let mut out = String::new();
        append_url(&mut out, Some("a\"b\\c\nd".to_string()));
        assert_eq!(out, r#"url("a\"b\\c\a d")"#);
    }
}
