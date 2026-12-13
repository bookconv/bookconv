//! Resolve package-relative EPUB CFI text points to places for XHTML anchors.

use roxmltree::Node;

struct Step {
    index: usize,
    id: Option<String>,
}

pub(super) struct TextPoint {
    elements: Vec<Step>,
    slot: usize,
    offset: usize,
    assertion: Option<(String, String)>,
}

pub(super) struct Location {
    package: Vec<Step>,
    pub(super) point: TextPoint,
}

// Delimiters inside an assertion may be escaped with a caret.
fn unescape(value: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        out.push(if ch == '^' { chars.next()? } else { ch });
    }
    Some(out)
}

fn unescaped(value: &str, delimiter: char) -> Option<usize> {
    let mut chars = value.char_indices();
    while let Some((index, ch)) = chars.next() {
        if ch == delimiter {
            return Some(index);
        }
        if ch == '^' {
            chars.next();
        }
    }
    None
}

fn number(value: &mut &str) -> Option<usize> {
    let digits = value.bytes().take_while(u8::is_ascii_digit).count();
    let (digits, rest) = value.split_at(digits);
    *value = rest;
    digits.parse().ok()
}

fn assertion<'a>(value: &mut &'a str) -> Option<&'a str> {
    let inner = value.strip_prefix('[')?;
    let end = unescaped(inner, ']')?;
    *value = &inner[end + 1..];
    Some(&inner[..end])
}

fn steps(mut value: &str) -> Option<(Vec<Step>, &str)> {
    let mut elements = Vec::new();
    while let Some(mut step) = value.strip_prefix('/') {
        let index = number(&mut step)?;
        if index % 2 != 0 {
            return Some((elements, value));
        }
        let index = (index / 2).checked_sub(1)?;
        let id = if step.starts_with('[') {
            Some(unescape(assertion(&mut step)?)?)
        } else {
            None
        };
        elements.push(Step { index, id });
        value = step;
    }
    Some((elements, value))
}

impl Location {
    pub(super) fn parse(fragment: &str) -> Option<Self> {
        let cfi = fragment.strip_prefix("epubcfi(")?.strip_suffix(')')?;
        let (package, content) = steps(cfi)?;
        let (elements, terminal) = steps(content.strip_prefix('!')?)?;
        let mut terminal = terminal.strip_prefix('/')?;
        let slot = number(&mut terminal)?;
        if slot % 2 == 0 {
            return None;
        }
        let (offset, text_assertion) = if terminal.is_empty() {
            (0, None)
        } else {
            terminal = terminal.strip_prefix(':')?;
            let offset = number(&mut terminal)?;
            let text = if terminal.starts_with('[') {
                let value = assertion(&mut terminal)?;
                if unescaped(value, ';').is_some() {
                    return None;
                }
                let (before, after) = unescaped(value, ',')
                    .map_or((value, ""), |comma| (&value[..comma], &value[comma + 1..]));
                Some((unescape(before)?, unescape(after)?))
            } else {
                None
            };
            (offset, text)
        };
        terminal.is_empty().then_some(Self {
            package,
            point: TextPoint {
                elements,
                slot: slot / 2,
                offset,
                assertion: text_assertion,
            },
        })
    }

    pub(super) fn item_ref<'a, 'input>(&self, package: Node<'a, 'input>) -> Option<&'a str> {
        let item = follow(package, &self.package)?;
        let spine = item.parent()?;
        if !item.has_tag_name("itemref")
            || !spine.has_tag_name("spine")
            || spine.parent() != Some(package)
        {
            return None;
        }
        item.attribute("idref")
    }
}

fn follow<'a, 'input>(mut node: Node<'a, 'input>, steps: &[Step]) -> Option<Node<'a, 'input>> {
    for step in steps {
        node = node.children().filter(Node::is_element).nth(step.index)?;
        if let Some(id) = &step.id {
            // Check the assertion before using the position in this edition.
            let found = node
                .attribute("id")
                .or_else(|| node.attribute(("http://www.w3.org/XML/1998/namespace", "id")));
            if found != Some(id.as_str()) {
                return None;
            }
        }
    }
    Some(node)
}

fn byte_at_utf16(text: &str, offset: usize) -> Option<usize> {
    let mut remaining = offset;
    for (byte, ch) in text.char_indices() {
        if remaining == 0 {
            return Some(byte);
        }
        remaining = remaining.checked_sub(ch.len_utf16())?;
    }
    (remaining == 0).then_some(text.len())
}

fn collapse_spaces(text: &str) -> String {
    let mut collapsed = String::new();
    for ch in text.chars() {
        if !ch.is_whitespace() {
            collapsed.push(ch);
        } else if !collapsed.ends_with(' ') {
            collapsed.push(' ');
        }
    }
    collapsed
}

fn matches_assertion(
    root: Node<'_, '_>,
    target: Node<'_, '_>,
    offset: usize,
    before: &str,
    after: &str,
) -> bool {
    let before = collapse_spaces(before);
    let after = collapse_spaces(after);
    let matches = |text: &str, split| {
        collapse_spaces(&text[..split]).ends_with(&before)
            && collapse_spaces(&text[split..]).starts_with(&after)
    };
    if matches(target.text().unwrap_or_default(), offset) {
        return true;
    }
    // Assertions can cross text node and element boundaries.
    let mut text = String::new();
    let mut boundary = 0;
    for node in root.descendants().filter(Node::is_text) {
        if node == target {
            boundary = text.len() + offset;
        }
        text.push_str(node.text().unwrap_or_default());
    }
    matches(&text, boundary)
}

fn decode_entity(entity: &str) -> Option<char> {
    Some(match entity {
        "amp" => '&',
        "apos" => '\'',
        "gt" => '>',
        "lt" => '<',
        "quot" => '"',
        _ => {
            let number = entity.strip_prefix('#')?;
            let code = match number.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)?
        }
    })
}

// Map the decoded text boundary back to the original XML, leaving the source
// markup untouched. Verify the entire run since roxmltree can merge adjacent
// CDATA and text nodes whose source range describes only the first token.
fn source_offset(mut raw: &str, decoded: &str, offset: usize) -> Option<usize> {
    let source_len = raw.len();
    let mut boundary = None;
    for (index, expected) in decoded.char_indices() {
        if index == offset {
            boundary = Some(source_len - raw.len());
        }
        let (actual, rest) = if let Some(entity) = raw.strip_prefix('&') {
            let (entity, rest) = entity.split_once(';')?;
            (decode_entity(entity)?, rest)
        } else if let Some(rest) = raw.strip_prefix('\r') {
            ('\n', rest.strip_prefix('\n').unwrap_or(rest))
        } else {
            let actual = raw.chars().next()?;
            (actual, &raw[actual.len_utf8()..])
        };
        if actual != expected {
            return None;
        }
        raw = rest;
    }
    if !raw.is_empty() {
        return None;
    }
    if offset == decoded.len() {
        Some(source_len)
    } else {
        boundary
    }
}

impl TextPoint {
    pub(super) fn xml_offset(&self, xml: &str, root: Node<'_, '_>) -> Option<usize> {
        let parent = follow(root, &self.elements)?;
        if !parent.ancestors().any(|node| node.has_tag_name("body"))
            || parent.ancestors().any(|node| {
                matches!(
                    node.tag_name().name(),
                    "script" | "style" | "pre" | "code" | "textarea" | "svg" | "math"
                )
            })
        {
            return None;
        }
        // Odd CFI steps count the character data between element siblings.
        // Comments and processing instructions do not advance the slot.
        let children = parent
            .children()
            .skip(if self.slot == 0 {
                0
            } else {
                parent
                    .children()
                    .enumerate()
                    .filter(|(_, node)| node.is_element())
                    .nth(self.slot - 1)?
                    .0
                    + 1
            })
            .take_while(|node| !node.is_element())
            .filter(Node::is_text);
        let mut remaining = self.offset;
        for child in children {
            let decoded = child.text()?;
            let length = decoded.encode_utf16().count();
            if remaining > length {
                remaining -= length;
                continue;
            }
            let offset = byte_at_utf16(decoded, remaining)?;
            if let Some((before, after)) = &self.assertion {
                if !matches_assertion(root, child, offset, before, after) {
                    return None;
                }
            }
            let range = child.range();
            // Entity expansion ranges can refer back to a declaration.
            if range.start <= parent.range().start || range.end >= parent.range().end {
                return None;
            }
            let raw = xml.get(range.clone())?;
            if raw.starts_with("<![CDATA[") {
                return None;
            }
            return Some(range.start + source_offset(raw, decoded, offset)?);
        }
        None
    }
}
