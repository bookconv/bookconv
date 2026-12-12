//! Rewrite Kindle resource URLs without flattening the EPUB stylesheet cascade.

use cssparser::{ParseError, Parser, ParserInput, Token};

pub(super) fn rewrite(source: &str, resolve: &impl Fn(&str) -> Option<String>) -> String {
    let mut input = ParserInput::new(source);
    let mut output = String::with_capacity(source.len());
    block(&mut Parser::new(&mut input), resolve, &mut output, 0);
    output
}

fn block(
    parser: &mut Parser<'_, '_>,
    resolve: &impl Fn(&str) -> Option<String>,
    output: &mut String,
    depth: usize,
) {
    let mut import = false;
    loop {
        let start = parser.position();
        let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
            break;
        };
        match &token {
            Token::UnquotedUrl(url) => write_url(parser, start, &url, resolve, output),
            Token::Function(function) if function.eq_ignore_ascii_case("url") => {
                let quoted = parser.parse_nested_block(|body| {
                    Ok::<_, ParseError<'_, ()>>(body.expect_string_cloned()?)
                });
                match quoted {
                    Ok(url) => write_url(parser, start, &url, resolve, output),
                    Err(_) => output.push_str(parser.slice_from(start)),
                }
            }
            Token::QuotedString(url) if import => write_url(parser, start, &url, resolve, output),
            Token::Function(_)
            | Token::CurlyBracketBlock
            | Token::ParenthesisBlock
            | Token::SquareBracketBlock
                if depth < 48 =>
            {
                output.push_str(parser.slice_from(start));
                let close = match token {
                    Token::CurlyBracketBlock => '}',
                    Token::SquareBracketBlock => ']',
                    _ => ')',
                };
                let _ = parser.parse_nested_block(|body| {
                    block(body, resolve, output, depth + 1);
                    Ok::<_, ParseError<'_, ()>>(())
                });
                output.push(close);
            }
            _ => output.push_str(parser.slice_from(start)),
        }
        match token {
            Token::AtKeyword(keyword) => import = keyword.eq_ignore_ascii_case("import"),
            Token::WhiteSpace(_) | Token::Comment(_) => {}
            _ => import = false,
        }
    }
}

fn write_url(
    parser: &Parser<'_, '_>,
    start: cssparser::SourcePosition,
    url: &str,
    resolve: &impl Fn(&str) -> Option<String>,
    output: &mut String,
) {
    if let Some(new) = resolve(url) {
        output.push_str("url(\"");
        output.push_str(&new);
        output.push_str("\")");
    } else {
        output.push_str(parser.slice_from(start));
    }
}
