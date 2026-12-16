//! Apply static visibility and verse layout before Markdown export.

use super::{capitalization, fonts, list_style, pagination, verse, writing};

use cssparser::{
    parse_important, AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, ParserInput,
    ParserState, QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser, Token,
};
use roxmltree::{Document, Node};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy)]
struct Display {
    hidden: bool,
    block: bool,
    important: bool,
}

struct Declarations;

impl<'i> DeclarationParser<'i> for Declarations {
    type Declaration = Display;
    type Error = ();

    fn parse_value<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
    ) -> Result<Display, ParseError<'i, ()>> {
        if !name.eq_ignore_ascii_case("display") {
            return Err(input.new_custom_error(()));
        }
        let value = input.expect_ident_cloned()?;
        let hidden = value.eq_ignore_ascii_case("none");
        if !hidden
            && !matches!(
                value.to_ascii_lowercase().as_str(),
                "block"
                    | "inline"
                    | "inline-block"
                    | "contents"
                    | "flow-root"
                    | "list-item"
                    | "table"
                    | "table-row"
                    | "table-cell"
                    | "table-caption"
                    | "table-row-group"
                    | "table-header-group"
                    | "table-footer-group"
                    | "table-column"
                    | "table-column-group"
                    | "flex"
                    | "inline-flex"
                    | "grid"
                    | "inline-grid"
                    | "inline-table"
                    | "ruby"
                    | "inherit"
                    | "initial"
                    | "unset"
                    | "revert"
                    | "-webkit-box"
                    | "-webkit-inline-box"
            )
        {
            return Err(input.new_custom_error(()));
        }
        Ok(Display {
            hidden,
            block: matches!(
                value.to_ascii_lowercase().as_str(),
                "block"
                    | "flow-root"
                    | "list-item"
                    | "flex"
                    | "grid"
                    | "table"
                    | "table-row"
                    | "table-row-group"
                    | "table-header-group"
                    | "table-footer-group"
                    | "table-cell"
                    | "table-caption"
            ),
            important: input.try_parse(parse_important).is_ok(),
        })
    }
}

impl<'i> AtRuleParser<'i> for Declarations {
    type Prelude = ();
    type AtRule = Display;
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for Declarations {
    type Prelude = ();
    type QualifiedRule = Display;
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, Display, ()> for Declarations {
    fn parse_declarations(&self) -> bool {
        true
    }
    fn parse_qualified(&self) -> bool {
        false
    }
}

fn display(input: &mut Parser<'_, '_>) -> Option<Display> {
    RuleBodyParser::new(input, &mut Declarations)
        .flatten()
        .max_by_key(|decl| decl.important)
}

#[derive(Clone, Copy)]
enum Relation {
    Descendant,
    Child,
    Adjacent,
}

#[derive(Default)]
struct Compound {
    tag: Option<String>,
    ids: Vec<String>,
    classes: Vec<String>,
    attributes: Vec<(Option<&'static str>, String, Option<String>, bool)>,
}

impl Compound {
    fn matches(&self, node: Node<'_, '_>) -> bool {
        self.tag
            .as_ref()
            .is_none_or(|tag| node.tag_name().name() == tag)
            && self.ids.iter().all(|id| node.attribute("id") == Some(id))
            && self.classes.iter().all(|class| {
                node.attribute("class")
                    .is_some_and(|value| value.split_ascii_whitespace().any(|part| part == class))
            })
            && self
                .attributes
                .iter()
                .all(|(namespace, name, value, word)| {
                    node.attributes()
                        .find(|attr| attr.name() == name && attr.namespace() == *namespace)
                        .is_some_and(|attr| {
                            value.as_ref().is_none_or(|value| {
                                if *word {
                                    attr.value()
                                        .split_ascii_whitespace()
                                        .any(|part| part == value)
                                } else {
                                    attr.value() == value
                                }
                            })
                        })
                })
    }
}

struct Selector {
    compounds: Vec<Compound>,
    relations: Vec<Relation>,
    specificity: [usize; 3],
}

impl Selector {
    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<Self, ParseError<'i, ()>> {
        let mut selector = Self {
            compounds: Vec::new(),
            relations: Vec::new(),
            specificity: [0; 3],
        };
        loop {
            input.skip_whitespace();
            let mut compound = Compound::default();
            let mut started = false;
            let mut whitespace = false;
            loop {
                let checkpoint = input.state();
                match input.next_including_whitespace() {
                    Ok(Token::Ident(tag)) if !started => {
                        compound.tag = Some(tag.to_string());
                        selector.specificity[2] += 1;
                    }
                    Ok(Token::Delim('*')) if !started => {}
                    Ok(Token::IDHash(id)) => {
                        compound.ids.push(id.to_string());
                        selector.specificity[0] += 1;
                    }
                    Ok(Token::Delim('.')) => {
                        compound.classes.push(input.expect_ident()?.to_string());
                        selector.specificity[1] += 1;
                    }
                    Ok(Token::SquareBracketBlock) => {
                        let attribute = input.parse_nested_block(|input| {
                            let first = input.expect_ident_cloned()?;
                            let (namespace, name) =
                                if input.try_parse(|input| input.expect_delim('|')).is_ok() {
                                    if first.as_ref() != "epub" {
                                        return Err(input.new_custom_error(()));
                                    }
                                    (
                                        Some("http://www.idpf.org/2007/ops"),
                                        input.expect_ident()?.to_string(),
                                    )
                                } else {
                                    (None, first.to_string())
                                };
                            if input.is_exhausted() {
                                return Ok((namespace, name, None, false));
                            }
                            let word = match input.next()? {
                                Token::IncludeMatch => true,
                                Token::Delim('=') => false,
                                _ => return Err(input.new_custom_error(())),
                            };
                            Ok((
                                namespace,
                                name,
                                Some(input.expect_ident_or_string()?.to_string()),
                                word,
                            ))
                        })?;
                        compound.attributes.push(attribute);
                        selector.specificity[1] += 1;
                    }
                    Ok(Token::WhiteSpace(_)) => {
                        whitespace = true;
                        break;
                    }
                    Ok(Token::Delim('>' | '+')) => {
                        input.reset(&checkpoint);
                        break;
                    }
                    Err(_) => break,
                    _ => return Err(input.new_custom_error(())),
                }
                started = true;
            }
            if !started || selector.compounds.len() >= 32 {
                return Err(input.new_custom_error(()));
            }
            selector.compounds.push(compound);
            if input.is_exhausted() {
                return Ok(selector);
            }
            let relation = if input.try_parse(|input| input.expect_delim('>')).is_ok() {
                Relation::Child
            } else if input.try_parse(|input| input.expect_delim('+')).is_ok() {
                Relation::Adjacent
            } else if whitespace {
                Relation::Descendant
            } else {
                return Err(input.new_custom_error(()));
            };
            selector.relations.push(relation);
        }
    }

    fn matches(&self, node: Node<'_, '_>, index: usize, budget: &mut usize) -> bool {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        if !self.compounds[index].matches(node) {
            return false;
        }
        if index == 0 {
            return true;
        }
        let previous = index - 1;
        match self.relations[previous] {
            Relation::Child => node
                .parent_element()
                .is_some_and(|parent| self.matches(parent, previous, budget)),
            Relation::Adjacent => node
                .prev_siblings()
                .skip(1)
                .find(Node::is_element)
                .is_some_and(|sibling| self.matches(sibling, previous, budget)),
            Relation::Descendant => node
                .ancestors()
                .skip(1)
                .filter(Node::is_element)
                .any(|ancestor| self.matches(ancestor, previous, budget)),
        }
    }
}

struct Rule {
    selector: Selector,
    display: Option<Display>,
    verse_layout: std::sync::Arc<str>,
    writing: writing::Declarations,
    list_marker: Option<(list_style::Marker, bool)>,
    pagination: pagination::Declarations,
    capitalization: capitalization::Declarations,
    font: Option<Arc<fonts::Declarations>>,
}

pub(crate) struct Sheet(Vec<Rule>);

pub(crate) fn screen_media(media: &str) -> bool {
    media.trim().is_empty()
        || media
            .split(',')
            .map(str::trim)
            .any(|value| value.eq_ignore_ascii_case("all") || value.eq_ignore_ascii_case("screen"))
}

pub(crate) fn print_media(media: &str) -> bool {
    media.trim().is_empty()
        || media
            .split(',')
            .map(str::trim)
            .any(|value| value.eq_ignore_ascii_case("all") || value.eq_ignore_ascii_case("print"))
}

struct SheetParser {
    depth: u8,
    writing: bool,
    list_markers: bool,
    paginated: bool,
    capitalization: bool,
    font: Option<fonts::Media>,
}

impl<'i> AtRuleParser<'i> for SheetParser {
    type Prelude = ();
    type AtRule = Vec<Rule>;
    type Error = ();

    fn parse_prelude<'t>(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i, 't>,
    ) -> Result<(), ParseError<'i, ()>> {
        let start = input.position();
        while input.next().is_ok() {}
        let media = input.slice_from(start);
        if self.depth < 8
            && name.eq_ignore_ascii_case("media")
            && match self.font {
                Some(profile) => profile.matches(media),
                None if self.paginated => print_media(media),
                None => screen_media(media),
            }
        {
            Ok(())
        } else {
            Err(input.new_custom_error(()))
        }
    }

    fn parse_block<'t>(
        &mut self,
        _: (),
        _: &ParserState,
        input: &mut Parser<'i, 't>,
    ) -> Result<Vec<Rule>, ParseError<'i, ()>> {
        let mut parser = Self {
            depth: self.depth + 1,
            ..*self
        };
        Ok(StyleSheetParser::new(input, &mut parser)
            .flatten()
            .flatten()
            .collect())
    }
}

impl<'i> QualifiedRuleParser<'i> for SheetParser {
    type Prelude = Vec<Selector>;
    type QualifiedRule = Vec<Rule>;
    type Error = ();

    fn parse_prelude<'t>(
        &mut self,
        input: &mut Parser<'i, 't>,
    ) -> Result<Vec<Selector>, ParseError<'i, ()>> {
        Ok(input.parse_comma_separated_ignoring_errors(Selector::parse))
    }

    fn parse_block<'t>(
        &mut self,
        selectors: Vec<Selector>,
        _: &ParserState,
        input: &mut Parser<'i, 't>,
    ) -> Result<Vec<Rule>, ParseError<'i, ()>> {
        let start = input.state();
        let display = if self.font.is_some() { None } else { display(input) };
        input.reset(&start);
        let verse_layout: Arc<str> = if self.paginated || self.font.is_some() {
            "".into()
        } else {
            verse::layout(input).into()
        };
        let writing = if self.writing {
            input.reset(&start);
            writing::declarations(input)
        } else {
            writing::Declarations::default()
        };
        let list_marker = if self.list_markers {
            input.reset(&start);
            list_style::declarations(input)
        } else {
            None
        };
        let pagination = if self.paginated {
            pagination::declarations(input)
        } else {
            [None; 2]
        };
        let capitalization = if self.capitalization {
            input.reset(&start);
            capitalization::declarations(input)
        } else {
            [None; 2]
        };
        let font = if self.font.is_some() {
            input.reset(&start);
            fonts::declarations(input).map(Arc::new)
        } else {
            None
        };
        if display.is_none()
            && font.is_none()
            && capitalization.iter().all(Option::is_none)
            && pagination.iter().all(Option::is_none)
            && verse_layout.is_empty()
            && writing.is_empty()
            && list_marker.is_none()
        {
            return Ok(Vec::new());
        }
        Ok(selectors
            .into_iter()
            .map(|selector| Rule {
                selector,
                display,
                verse_layout: verse_layout.clone(),
                writing,
                list_marker,
                pagination,
                capitalization,
                font: font.clone(),
            })
            .collect())
    }
}

impl Sheet {
    pub(crate) fn hides_content(&self) -> bool {
        self.0
            .iter()
            .any(|rule| rule.display.is_some_and(|value| value.hidden))
    }

    pub(crate) fn sets_writing(&self) -> bool {
        self.0.iter().any(|rule| !rule.writing.is_empty())
    }

    pub(crate) fn parse(css: &str) -> Self {
        Self::parse_rules(css, false, false, false, None)
    }

    pub(crate) fn parse_word_styles(css: &str, list_markers: bool, capitalization: bool) -> Self {
        Self::parse_rules(css, list_markers, false, capitalization, None)
    }

    pub(crate) fn sets_capitalization(&self) -> bool {
        self.0
            .iter()
            .any(|rule| rule.capitalization.iter().any(Option::is_some))
    }

    pub(crate) fn sets_pagination(&self) -> bool {
        self.0
            .iter()
            .any(|rule| rule.pagination.iter().any(Option::is_some))
    }

    pub(crate) fn parse_pagination(css: &str) -> Self {
        Self::parse_rules(css, false, true, false, None)
    }

    pub(crate) fn parse_font_styles(css: &str, media: fonts::Media) -> Self {
        Self::parse_rules(css, false, false, false, Some(media))
    }

    /// Only the rules that set a font's weight or slant.
    pub(crate) fn parse_emphasis(css: &str) -> Self {
        let mut sheet = Self::parse_font_styles(css, fonts::Media::Screen);
        sheet.0.retain(|rule| {
            rule.font.as_ref().is_some_and(|font| font.appearance[..2].iter().any(Option::is_some))
        });
        sheet
    }

    fn parse_rules(
        css: &str,
        list_markers: bool,
        paginated: bool,
        capitalization: bool,
        font: Option<fonts::Media>,
    ) -> Self {
        let mut input = ParserInput::new(css);
        let mut parser = SheetParser {
            depth: 0,
            writing: !paginated && font.is_none() && writing::might_contain(css),
            list_markers,
            paginated,
            capitalization,
            font,
        };
        Self(
            StyleSheetParser::new(&mut Parser::new(&mut input), &mut parser)
                .flatten()
                .flatten()
                .collect(),
        )
    }
}

type Cascade<T> = Option<((bool, bool, [usize; 3]), T)>;

fn cascade<T>(
    target: &mut Cascade<T>,
    value: T,
    important: bool,
    inline: bool,
    specificity: [usize; 3],
) {
    let rank = (important, inline, specificity);
    if target.as_ref().is_none_or(|(previous, _)| rank >= *previous) {
        *target = Some((rank, value));
    }
}

pub(crate) fn capitalization<'a>(
    node: Node<'_, '_>,
    sheets: impl Iterator<Item = &'a Sheet>,
) -> [Option<capitalization::Setting>; 2] {
    let mut settings = [None; 2];
    for rule in sheets.flat_map(|sheet| &sheet.0) {
        if rule.capitalization.iter().all(Option::is_none)
            || !rule.selector.matches(node, rule.selector.compounds.len() - 1, &mut 256)
        {
            continue;
        }
        for (target, setting) in settings.iter_mut().zip(rule.capitalization) {
            if let Some((value, important)) = setting {
                cascade(target, value, important, false, rule.selector.specificity);
            }
        }
    }
    if let Some(css) = node.attribute("style") {
        let mut input = ParserInput::new(css);
        let local = capitalization::declarations(&mut Parser::new(&mut input));
        for (target, setting) in settings.iter_mut().zip(local) {
            if let Some((value, important)) = setting {
                cascade(target, value, important, true, [0; 3]);
            }
        }
    }
    settings.map(|setting| setting.map(|(_, value)| value))
}

pub(crate) fn font_style<'a>(
    node: Node<'_, '_>,
    sheets: impl Iterator<Item = &'a Sheet>,
) -> (Option<fonts::FamilyList>, fonts::Appearance<String>) {
    let mut family = None;
    let mut appearance = [const { None }; fonts::APPEARANCE.len()];
    let mut apply = |style: &fonts::Declarations, inline, specificity| {
        if let Some((value, important)) = &style.family {
            cascade(&mut family, value.clone(), *important, inline, specificity);
        }
        for (slot, value) in appearance.iter_mut().zip(&style.appearance) {
            if let Some((value, important)) = value {
                cascade(slot, value.clone(), *important, inline, specificity);
            }
        }
    };
    for rule in sheets.flat_map(|sheet| &sheet.0) {
        if let Some(style) = rule.font.as_deref() {
            if rule.selector.matches(node, rule.selector.compounds.len() - 1, &mut 256) {
                apply(style, false, rule.selector.specificity);
            }
        }
    }
    if let Some(css) = node.attribute("style") {
        let mut input = ParserInput::new(css);
        if let Some(style) = fonts::declarations(&mut Parser::new(&mut input)) {
            apply(&style, true, [0; 3]);
        }
    }
    (family.map(|(_, value)| value), appearance.map(|value| value.map(|(_, value)| value)))
}

/// Whether the styles make an element bold and italic. `None` leaves that to its parent or tag.
pub(crate) fn emphasis<'a>(node: Node<'_, '_>, sheets: impl Iterator<Item = &'a Sheet>) -> [Option<bool>; 2] {
    let (_, [weight, style, _]) = font_style(node, sheets);
    let bold = weight.and_then(|weight| match weight.as_str() {
        "bold" => Some(true),
        "normal" | "initial" => Some(false),
        number => number.parse::<f32>().ok().map(|number| number >= 600.0),
    });
    let italic = style.and_then(|style| match style.as_str() {
        "normal" | "initial" => Some(false),
        "inherit" | "unset" | "revert" => None,
        _ => Some(true),
    });
    [bold, italic]
}

pub(crate) fn page_breaks<'a>(
    node: Node<'_, '_>,
    sheets: impl Iterator<Item = &'a Sheet>,
    block: bool,
) -> [Option<pagination::Break>; 2] {
    let mut edges = [None; 2];
    let mut display = None;
    for rule in sheets.flat_map(|sheet| &sheet.0) {
        if !rule
            .selector
            .matches(node, rule.selector.compounds.len() - 1, &mut 256)
        {
            continue;
        }
        let specificity = rule.selector.specificity;
        for (index, declaration) in rule.pagination.iter().copied().enumerate() {
            if let Some((value, important)) = declaration {
                cascade(&mut edges[index], value, important, false, specificity);
            }
        }
        if let Some(value) = rule.display {
            cascade(&mut display, value, value.important, false, specificity);
        }
    }
    if let Some(css) = node.attribute("style") {
        let mut input = ParserInput::new(css);
        let mut input = Parser::new(&mut input);
        let start = input.state();
        for (index, declaration) in pagination::declarations(&mut input).into_iter().enumerate() {
            if let Some((value, important)) = declaration {
                cascade(&mut edges[index], value, important, true, [0; 3]);
            }
        }
        input.reset(&start);
        if let Some(value) = self::display(&mut input) {
            cascade(&mut display, value, value.important, true, [0; 3]);
        }
    }
    if display.is_some_and(|(_, value)| value.hidden || !value.block) || !block && display.is_none()
    {
        return [None; 2];
    }
    edges.map(|edge| edge.and_then(|(_, value)| value))
}

pub(crate) fn list_marker<'a>(
    node: Node<'_, '_>,
    sheets: impl Iterator<Item = &'a Sheet>,
) -> Option<list_style::Marker> {
    let from_sheet = sheets
        .flat_map(|sheet| &sheet.0)
        .filter_map(|rule| rule.list_marker.map(|value| (&rule.selector, value)))
        .filter(|(selector, _)| selector.matches(node, selector.compounds.len() - 1, &mut 256))
        .max_by_key(|(selector, (_, important))| (*important, selector.specificity))
        .map(|(_, value)| value);
    let inline = node.attribute("style").and_then(|css| {
        let mut input = ParserInput::new(css);
        list_style::declarations(&mut Parser::new(&mut input))
    });
    match (inline, from_sheet) {
        (Some((marker, true)), _) | (Some((marker, false)), None | Some((_, false))) => Some(marker),
        (_, from_sheet) => from_sheet.map(|(marker, _)| marker),
    }
}

pub(crate) fn hidden_with<'a>(node: Node<'_, '_>, sheets: impl Iterator<Item = &'a Sheet>) -> bool {
    hidden(node, sheets.flat_map(|sheet| &sheet.0))
}

fn hidden<'a>(node: Node<'_, '_>, rules: impl Iterator<Item = &'a Rule>) -> bool {
    let from_sheet = rules
        .filter_map(|rule| rule.display.map(|value| (&rule.selector, value)))
        .filter(|(selector, _)| selector.matches(node, selector.compounds.len() - 1, &mut 256))
        .max_by_key(|(selector, value)| (value.important, selector.specificity))
        .map(|(_, value)| value);
    let inline = node.attribute("style").and_then(|css| {
        let mut input = ParserInput::new(css);
        display(&mut Parser::new(&mut input))
    });
    match (inline, from_sheet) {
        (Some(inline), Some(rule)) if rule.important && !inline.important => rule.hidden,
        (Some(inline), _) => inline.hidden,
        (None, Some(rule)) => rule.hidden,
        _ => node.has_attribute("hidden"),
    }
}

fn sibling_initial(sibling: Node<'_, '_>) -> Option<char> {
    let mut images = sibling
        .descendants()
        .filter(|node| node.has_tag_name("img"));
    let image = images.next()?;
    if images.next().is_some()
        || sibling
            .descendants()
            .any(|node| node.is_text() && node.text().is_some_and(|value| !value.trim().is_empty()))
    {
        return None;
    }
    image
        .attribute("alt")
        .and_then(crate::plain::isolated_initial)
}

fn drop_cap(node: Node<'_, '_>) -> bool {
    if !node.has_tag_name("span") || node.children().count() != 1 {
        return false;
    }
    let Some(initial) = node.text().and_then(crate::plain::isolated_initial) else {
        return false;
    };
    let mut span = node;
    let mut completes_word = false;
    let mut has_following_text = false;
    loop {
        for sibling in span.prev_siblings().skip(1) {
            if sibling.has_tag_name("br")
                || sibling.is_comment()
                || sibling.is_text() && sibling.text().is_some_and(|text| text.trim().is_empty())
            {
                continue;
            }
            return sibling_initial(sibling) == Some(initial);
        }
        if !has_following_text {
            if let Some(first) = span
                .next_siblings()
                .skip(1)
                .flat_map(|sibling| sibling.descendants())
                .find_map(|next| {
                    next.is_text()
                        .then(|| next.text()?.chars().next())
                        .flatten()
                })
            {
                completes_word = first.is_lowercase();
                has_following_text = true;
            }
        }
        let Some(parent) = span.parent_element() else {
            return false;
        };
        if parent.has_tag_name("span") {
            span = parent;
            continue;
        }
        return completes_word
            || parent
                .prev_siblings()
                .skip(1)
                .find(Node::is_element)
                .and_then(sibling_initial)
                == Some(initial);
    }
}

pub(crate) fn might_hide(html: &str) -> bool {
    use std::sync::LazyLock;
    static HIDDEN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)display\s*:|<[a-z][^<>]*\s+hidden(?:\s|[=/>])").unwrap()
    });
    HIDDEN.is_match(html)
}

pub(crate) fn prepare<'a>(
    html: &'a str,
    sheets: &HashMap<String, Sheet>,
    resolve_sheet: impl Fn(&str) -> String,
    linked: impl Fn(&str) -> bool,
) -> (Cow<'a, str>, writing::Layout) {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let Ok(doc) = Document::parse_with_options(html, options) else {
        return (Cow::Borrowed(html), writing::Layout::default());
    };
    let embedded: HashMap<_, _> = doc
        .descendants()
        .filter(|node| {
            node.has_tag_name("style") && node.attribute("media").is_none_or(screen_media)
        })
        .filter_map(|node| node.text().map(|css| (node.id(), Sheet::parse(css))))
        .collect();
    let mut rules = Vec::new();
    for node in doc.descendants().filter(Node::is_element) {
        let sheet = if node.has_tag_name("link")
            && node
                .attribute("rel")
                .is_some_and(|value| value.eq_ignore_ascii_case("stylesheet"))
            && node.attribute("media").is_none_or(screen_media)
            && !node.has_attribute("disabled")
        {
            node.attribute("href")
                .and_then(|href| sheets.get(&resolve_sheet(href)))
        } else {
            embedded.get(&node.id())
        };
        if let Some(sheet) = sheet {
            rules.extend(&sheet.0);
        }
    }
    let Some(body) = doc.descendants().find(|node| node.has_tag_name("body")) else {
        return (Cow::Borrowed(html), writing::Layout::default());
    };
    let mut output = String::new();
    let mut offset = 0;
    let keep_verse = verse::might_contain(html);
    let mut layout_rules: Vec<_> = rules
        .iter()
        .copied()
        .filter(|rule| !rule.verse_layout.is_empty())
        .collect();
    // Preserve source order within a specificity tier. Inline declarations
    // from the source are appended after these matching rules.
    layout_rules.sort_by_key(|rule| rule.selector.specificity);
    let mut writing_rules: Vec<_> = rules.iter().copied().filter(|rule| !rule.writing.is_empty()).collect();
    writing_rules.sort_by_key(|rule| rule.selector.specificity);
    let keep_writing = !writing_rules.is_empty() || writing::might_contain(html);
    let writing_for = |node: Node<'_, '_>| {
        let mut declarations = writing::Declarations::default();
        for rule in &writing_rules {
            if rule.selector.matches(node, rule.selector.compounds.len() - 1, &mut 256) {
                declarations.apply(rule.writing);
            }
        }
        if let Some(css) = node.attribute("style").filter(|css| writing::might_contain(css)) {
            declarations.apply(writing::declarations(&mut Parser::new(&mut ParserInput::new(css))));
        }
        declarations.resolve()
    };
    let document_layout = if keep_writing {
        writing_for(body).inherited(writing_for(doc.root_element()))
    } else {
        writing::Layout::default()
    };
    let mut stack = vec![(body, false)];
    while let Some((node, in_verse)) = stack.pop() {
        if hidden(node, rules.iter().copied()) && !drop_cap(node) {
            // Reading systems can reveal linked notes and the EPUB contents.
            // Keep their content and targets in the static reading order.
            if node.descendants().any(|child| {
                child.attribute("id").is_some_and(&linked)
                    || child.has_tag_name("nav")
                        && child
                            .attribute(("http://www.idpf.org/2007/ops", "type"))
                            .is_some_and(|value| {
                                value.split_ascii_whitespace().any(|kind| kind == "toc")
                            })
            }) {
                continue;
            }
            let range = node.range();
            output.push_str(&html[offset..range.start]);
            if node == body {
                output.push_str("<body></body>");
            }
            offset = range.end;
        } else {
            let verse_root = keep_verse && !in_verse && verse::root(node);
            let in_verse = in_verse || verse_root;
            let mut styles = String::new();
            if in_verse {
                styles.extend(layout_rules
                    .iter()
                    .filter(|rule| {
                        rule.selector
                            .matches(node, rule.selector.compounds.len() - 1, &mut 256)
                    })
                    .map(|rule| rule.verse_layout.as_ref()));
            }
            let writing = if keep_writing && node != body {
                writing_for(node).inline_override()
            } else {
                String::new()
            };
            verse::write_opening(node, verse_root, &styles, &writing, html, &mut output, &mut offset);
            stack.extend(
                node.children()
                    .rev()
                    .filter(Node::is_element)
                    .map(|child| (child, in_verse)),
            );
        }
    }
    if offset == 0 {
        return (Cow::Borrowed(html), document_layout);
    }
    output.push_str(&html[offset..]);
    (Cow::Owned(output), document_layout)
}
