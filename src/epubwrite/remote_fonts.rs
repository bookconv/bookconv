//! Discover externally hosted fonts without downloading any publication resources.
use cssparser::{Delimiter, ParseError, Parser, ParserInput, Token};
use std::collections::BTreeMap;
use url::Url;

pub(super) type Fonts = BTreeMap<String, &'static str>;

fn media_type(format: &str) -> Option<&'static str> {
    Some(match format.to_ascii_lowercase().as_str() {
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "otf" | "opentype" => "font/otf",
        "ttf" | "truetype" => "font/ttf",
        "ttc" | "otc" | "collection" => "font/collection",
        _ => return None,
    })
}

fn font_sources(input: &mut Parser<'_, '_>, fonts: &mut Fonts) {
    while !input.is_exhausted() {
        let _ = input.parse_until_after(Delimiter::Semicolon, |decl| {
            decl.expect_ident_matching("src")?;
            decl.expect_colon()?;
            while let Ok(token) = decl.next().cloned() {
                let href = match token {
                    Token::UnquotedUrl(href) => href,
                    Token::Function(name) if name.eq_ignore_ascii_case("url") => {
                        let Ok(href) = decl.parse_nested_block(|url| {
                            Ok::<_, ParseError<'_, ()>>(url.expect_string_cloned()?)
                        }) else {
                            continue;
                        };
                        href
                    }
                    _ => continue,
                };
                let hint = decl
                    .try_parse(|decl| {
                        decl.expect_function_matching("format")?;
                        decl.parse_nested_block(|format| {
                            Ok::<_, ParseError<'_, ()>>(format.expect_ident_or_string()?.clone())
                        })
                    })
                    .ok();
                let Ok(url) = Url::parse(href.trim()) else {
                    continue;
                };
                if !matches!(url.scheme(), "http" | "https") {
                    continue;
                }
                let format = url
                    .path()
                    .rsplit_once('.')
                    .and_then(|(_, extension)| media_type(extension))
                    .or_else(|| hint.as_deref().and_then(media_type));
                if let Some(format) = format {
                    fonts.insert(url.to_string(), format);
                }
            }
            Ok::<_, ParseError<'_, ()>>(())
        });
    }
}

fn rules(input: &mut Parser<'_, '_>, fonts: &mut Fonts, depth: usize) {
    if depth >= 32 {
        return;
    }
    while let Ok(token) = input.next().cloned() {
        match token {
            Token::AtKeyword(name) if name.eq_ignore_ascii_case("font-face") => {
                let _ = input.try_parse(|input| {
                    input.expect_curly_bracket_block()?;
                    input.parse_nested_block(|body| {
                        font_sources(body, fonts);
                        Ok::<_, ParseError<'_, ()>>(())
                    })
                });
            }
            Token::CurlyBracketBlock => {
                let _ = input.parse_nested_block(|body| {
                    rules(body, fonts, depth + 1);
                    Ok::<_, ParseError<'_, ()>>(())
                });
            }
            _ => {}
        }
    }
}

pub(super) fn css(source: &str) -> Fonts {
    let mut fonts = Fonts::new();
    if source.contains('@') {
        let mut input = ParserInput::new(source);
        rules(&mut Parser::new(&mut input), &mut fonts, 0);
    }
    fonts
}

pub(super) fn markup(source: &str) -> Fonts {
    let mut fonts = Fonts::new();
    if !source.contains('@') || !source.contains("style") {
        return fonts;
    }
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    if let Ok(doc) = roxmltree::Document::parse_with_options(source, options) {
        for style in doc.descendants().filter(|node| {
            let tag = node.tag_name();
            tag.name() == "style"
                && matches!(
                    tag.namespace(),
                    Some("http://www.w3.org/1999/xhtml" | "http://www.w3.org/2000/svg")
                )
        }) {
            let source: String = style
                .children()
                .filter(roxmltree::Node::is_text)
                .filter_map(|node| node.text())
                .collect();
            fonts.extend(css(&source));
        }
    }
    fonts
}

#[cfg(test)]
mod tests {
    use super::{css, Fonts};

    #[test]
    fn lists_remote_font_sources_only() {
        let stylesheet = r#"
            /* @font-face { src: url(https://example.com/comment.woff) } */
            p { background: url(https://example.com/texture.woff); }
            @media screen {
                @font-face { src: local("A"), url("https://example.com/f.woff2?version=2"), url(local.otf), url(https://example.com/font) format(woff2); }
            }
            @font-face { src: url(http://example.com/f.woff), url(https://example.com/f.woff2?version=2); }
        "#;
        assert_eq!(
            css(stylesheet),
            Fonts::from([
                ("http://example.com/f.woff".into(), "font/woff"),
                ("https://example.com/font".into(), "font/woff2"),
                ("https://example.com/f.woff2?version=2".into(), "font/woff2"),
            ])
        );
    }
}
