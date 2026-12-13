//! Rewrite resource references with the CSS tokenizer, including escaped URLs.

use cssparser::{ParseError, Parser, ParserInput, Token};

pub(crate) fn rewrite(css: &str, resolve: &mut impl FnMut(&str) -> Option<String>) -> String {
    let mut input = ParserInput::new(css);
    rewrite_block(&mut Parser::new(&mut input), resolve, 0, false)
}

/// Like [`rewrite`], but an `@import` whose target `resolve` accepts is kept
/// exactly as written. Used where a book's own style sheets import each other.
pub(crate) fn rewrite_keeping_imports(css: &str, resolve: &mut impl FnMut(&str) -> Option<String>) -> String {
    let mut input = ParserInput::new(css);
    rewrite_block(&mut Parser::new(&mut input), resolve, 0, true)
}

fn rewrite_block(
    tokens: &mut Parser<'_, '_>,
    resolve: &mut impl FnMut(&str) -> Option<String>,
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
            Token::UnquotedUrl(url) => append_url(&mut out, resolve(&url)),
            Token::Function(function) if function.eq_ignore_ascii_case("url") => {
                let url = tokens.parse_nested_block(|body| {
                    let value = body.expect_string_cloned()?;
                    Ok::<_, ParseError<'_, ()>>(value)
                });
                append_url(&mut out, url.ok().and_then(|value| resolve(&value)));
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
            Token::AtKeyword(name) if imports && depth == 0 && name.eq_ignore_ascii_case("import") => {
                // Read the whole rule, noting the first thing that names a file.
                let mut target: Option<String> = None;
                let mut named = false;
                let mut finish = tokens.position();
                while let Ok(token) = tokens.next_including_whitespace_and_comments().cloned() {
                    match token {
                        Token::Semicolon => {
                            finish = tokens.position();
                            break;
                        }
                        Token::UnquotedUrl(url) if !named => {
                            named = true;
                            target = Some(url.to_string());
                        }
                        Token::QuotedString(url) if !named => {
                            named = true;
                            target = Some(url.to_string());
                        }
                        Token::Function(function) if !named && function.eq_ignore_ascii_case("url") => {
                            named = true;
                            target = tokens
                                .parse_nested_block(|body| Ok::<_, ParseError<'_, ()>>(body.expect_string_cloned()?))
                                .ok()
                                .map(|url| url.to_string());
                        }
                        Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                            discard_nested(tokens);
                        }
                        _ => {}
                    }
                    finish = tokens.position();
                }
                if target.is_some_and(|url| resolve(&url).is_some()) {
                    out.push_str(tokens.slice(start..finish));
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
                    Ok::<_, ParseError<'_, ()>>(rewrite_block(body, resolve, depth + 1, imports))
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
        out.push_str(&path);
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
