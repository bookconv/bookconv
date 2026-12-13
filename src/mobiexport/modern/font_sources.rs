//! Drop unpackageable local font sources while retaining usable fallbacks.

use cssparser::{Delimiter, ParseError, Parser, ParserInput, Token};
use std::borrow::Cow;
use std::ops::Range;

fn descriptors(
    body: &mut Parser<'_, '_>,
    unavailable: &impl Fn(&str) -> bool,
    edits: &mut Vec<(Range<usize>, String)>,
) {
    while !body.is_exhausted() {
        body.skip_whitespace();
        let start = body.position();
        let change = body.parse_until_after(Delimiter::Semicolon, |descriptor| {
            descriptor.expect_ident_matching("src")?;
            descriptor.expect_colon()?;
            let prefix = descriptor.slice_from(start);
            let mut omitted = false;
            let mut kept = Vec::new();
            let end = loop {
                let start = descriptor.position();
                let drop = descriptor.parse_until_before(Delimiter::Comma, |candidate| {
                    let drop = candidate
                        .try_parse(Parser::expect_url)
                        .is_ok_and(|url| unavailable(&url));
                    while candidate.next_including_whitespace_and_comments().is_ok() {}
                    Ok::<_, ParseError<'_, ()>>(drop)
                })?;
                if drop {
                    omitted = true;
                } else {
                    kept.push(descriptor.slice_from(start));
                }
                let end = descriptor.position();
                if descriptor.expect_comma().is_err() {
                    break end;
                }
            };
            Ok::<_, ParseError<'_, ()>>(omitted.then_some((prefix, kept, end)))
        });
        if let Ok(Some((prefix, kept, end))) = change {
            let (end, replacement) = if kept.is_empty() {
                (body.position(), String::new())
            } else {
                (end, format!("{prefix}{}", kept.join(",")))
            };
            edits.push((start.byte_index()..end.byte_index(), replacement));
        }
    }
}

fn rules(
    input: &mut Parser<'_, '_>,
    unavailable: &impl Fn(&str) -> bool,
    edits: &mut Vec<(Range<usize>, String)>,
    depth: usize,
) {
    if depth >= 48 {
        return;
    }
    while let Ok(token) = input.next().cloned() {
        match token {
            Token::AtKeyword(name) if name.eq_ignore_ascii_case("font-face") => {
                let _ = input.try_parse(|input| {
                    input.expect_curly_bracket_block()?;
                    input.parse_nested_block(|body| {
                        descriptors(body, unavailable, edits);
                        Ok::<_, ParseError<'_, ()>>(())
                    })
                });
            }
            Token::CurlyBracketBlock => {
                let _ = input.parse_nested_block(|body| {
                    rules(body, unavailable, edits, depth + 1);
                    Ok::<_, ParseError<'_, ()>>(())
                });
            }
            _ => {}
        }
    }
}

pub(super) fn prune<'a>(source: &'a str, unavailable: &impl Fn(&str) -> bool) -> Cow<'a, str> {
    if !source.contains('@') {
        return Cow::Borrowed(source);
    }
    let mut input = ParserInput::new(source);
    let mut edits = Vec::new();
    rules(&mut Parser::new(&mut input), unavailable, &mut edits, 0);
    if edits.is_empty() {
        return Cow::Borrowed(source);
    }
    let mut output = String::with_capacity(source.len());
    let mut from = 0;
    for (range, replacement) in edits {
        output.push_str(&source[from..range.start]);
        output.push_str(&replacement);
        from = range.end;
    }
    output.push_str(&source[from..]);
    Cow::Owned(output)
}

#[cfg(test)]
mod tests {
    use super::prune;

    #[test]
    fn removes_unavailable_font_candidates_only() {
        let css = r#"@media screen { @FONT-FACE { font-family: Body;
            SRC: local("A, B"), url("bad.ttf") format("truetype"), url(good.otf) tech(color-COLRv1);
            font-weight: 400; } }
            @font-face { font-family: Heading; src:url(bad.ttf); font-style: italic }
            @font-face { src:url(bad.ttf),url(data:font/ttf;base64,data) }
            p { background: url(bad.ttf) }"#;
        let output = prune(css, &|url| url == "bad.ttf");
        assert!(output.contains(r#"SRC: local("A, B"), url(good.otf) tech(color-COLRv1);"#));
        assert!(output.contains("font-family: Heading;  font-style: italic"));
        assert!(output.contains("src:url(data:font/ttf;base64,data)"));
        assert!(output.contains("background: url(bad.ttf)"));
        assert_eq!(output.matches("bad.ttf").count(), 1);
        assert_eq!(prune(css, &|_| false), css);
    }
}
