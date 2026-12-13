//! EPUB media overlays carried in a versioned, private KF8 flow.
use crate::epub::parse_xml;
use crate::publication::{MediaOverlays, Overlay, OverlayMetadata, Part, Resource};
use crate::util::xml_escape;
use percent_encoding::{percent_decode_str, utf8_percent_encode, NON_ALPHANUMERIC};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const MARKER: &str = "BOOKCONV-MEDIA-OVERLAYS/1\n";
const SMIL: &str = "http://www.w3.org/ns/SMIL";
const OPS: &str = "http://www.idpf.org/2007/ops";
pub(crate) const MEDIA_TYPE: &str = "application/smil+xml";
pub(crate) const LIMIT: usize = 32 << 20;

pub(crate) fn is_private_flow(flow: &str) -> bool {
    flow.starts_with(MARKER)
}

pub(crate) fn permitted_property(property: &str) -> bool {
    matches!(
        property,
        "media:duration" | "media:narrator" | "media:active-class" | "media:playback-active-class"
    )
}

pub(crate) fn chapter_url(chapter: usize, fragment: &str) -> String {
    if fragment.is_empty() {
        format!("bookconv:chapter:{chapter}")
    } else {
        format!(
            "bookconv:chapter:{chapter}#{}",
            utf8_percent_encode(fragment, NON_ALPHANUMERIC)
        )
    }
}

/// Rewrite URL attributes only, retaining the authored cue order, clock values,
/// nesting and EPUB semantics. A missing destination invalidates the overlay.
pub(crate) fn rewrite(
    source: &str,
    resolve: impl Fn(&str, bool) -> Option<String>,
) -> Option<String> {
    let source = source.trim_start_matches('\u{feff}');
    let xml = roxmltree::Document::parse(source).ok()?;
    if !xml.root_element().has_tag_name((SMIL, "smil")) {
        return None;
    }
    let mut output = String::with_capacity(source.len());
    let mut start = 0;
    for node in xml.descendants().filter(roxmltree::Node::is_element) {
        for attr in node.attributes() {
            let audio = node.has_tag_name((SMIL, "audio"));
            let reference = (attr.namespace() == Some(OPS) && attr.name() == "textref")
                || (attr.namespace().is_none()
                    && attr.name() == "src"
                    && (audio || node.has_tag_name((SMIL, "text"))));
            if reference {
                let range = attr.range_value();
                output.push_str(&source[start..range.start - 1]);
                output.push('"');
                output.push_str(&xml_escape(&resolve(attr.value(), audio)?));
                output.push('"');
                start = range.end + 1;
            }
        }
    }
    output.push_str(&source[start..]);
    Some(output)
}

pub(crate) fn encode(book: &MediaOverlays) -> Option<String> {
    if book.documents.is_empty() {
        return None;
    }
    let documents: Vec<_> = book
        .documents
        .iter()
        .map(|item| serde_json::json!([item.chapters, item.smil]))
        .collect();
    let metadata: Vec<_> = book
        .metadata
        .iter()
        .map(|item| serde_json::json!([item.property, item.refines, item.value]))
        .collect();
    let flow = format!("{MARKER}{}", serde_json::json!([documents, metadata]));
    (flow.len() <= LIMIT).then_some(flow)
}

pub(crate) fn decode(
    flow: &str,
    parts: &[Part],
    names: &[Option<String>],
    resources: &[Resource],
) -> Option<MediaOverlays> {
    if flow.len() > LIMIT {
        return None;
    }
    let payload: Value = serde_json::from_str(flow.strip_prefix(MARKER)?).ok()?;
    let mut documents = Vec::new();
    let mut anchors = HashMap::new();
    let mut assigned = HashSet::new();
    let audio: HashSet<_> = resources
        .iter()
        .filter(|resource| resource.media_type.starts_with("audio/"))
        .map(|resource| resource.name.as_str())
        .collect();
    for item in payload.get(0)?.as_array()? {
        let chapters = item
            .get(0)?
            .as_array()?
            .iter()
            .map(index)
            .collect::<Option<Vec<_>>>()?;
        if chapters.is_empty() || chapters.iter().any(|&chapter| !assigned.insert(chapter)) {
            return None;
        }
        for &chapter in &chapters {
            let part = parts.get(chapter)?;
            let xml = parse_xml(&part.xhtml).ok()?;
            let ids = xml
                .descendants()
                .filter_map(|node| node.attribute("id"))
                .map(str::to_owned)
                .collect::<HashSet<_>>();
            anchors.insert(chapter, ids);
        }
        let members: HashSet<_> = chapters.iter().copied().collect();
        let smil = rewrite(item.get(1)?.as_str()?, |href, is_audio| {
            if is_audio {
                let (record, _) = href.strip_prefix("kindle:embed:")?.split_once("?mime=")?;
                let slot = usize::from_str_radix(record, 32).ok()?.checked_sub(1)?;
                let name = names.get(slot)?.as_ref()?;
                return audio.contains(name.as_str()).then(|| name.clone());
            }
            let target = href.strip_prefix("bookconv:chapter:")?;
            let (chapter, fragment) = target.split_once('#').unwrap_or((target, ""));
            let chapter = chapter.parse().ok()?;
            if !members.contains(&chapter) {
                return None;
            }
            let name = &parts.get(chapter)?.name;
            if fragment.is_empty() {
                return Some(name.clone());
            }
            let id = percent_decode_str(fragment).decode_utf8().ok()?;
            anchors
                .get(&chapter)?
                .contains(id.as_ref())
                .then(|| format!("{name}#{fragment}"))
        })?;
        documents.push(Overlay { chapters, smil });
    }
    let mut metadata = Vec::new();
    for item in payload.get(1)?.as_array()? {
        let property = item.get(0)?.as_str()?;
        let target = item.get(1)?;
        let refines = if target.is_null() {
            None
        } else {
            let target = index(target)?;
            documents.get(target)?;
            Some(target)
        };
        if !permitted_property(property) {
            return None;
        }
        metadata.push(OverlayMetadata {
            property: property.to_owned(),
            refines,
            value: item.get(2)?.as_str()?.to_owned(),
        });
    }
    (!documents.is_empty()).then_some(MediaOverlays {
        documents,
        metadata,
    })
}

fn index(value: &Value) -> Option<usize> {
    value.as_u64()?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_flow_restores_nested_timing_and_requires_exact_targets() {
        use crate::publication::Resource;
        let source = r#"<smil xmlns="http://www.w3.org/ns/SMIL" xmlns:epub="http://www.idpf.org/2007/ops" version="3.0">
<body><seq epub:textref='chapter.xhtml'><seq epub:textref='chapter.xhtml#読%27' epub:type="figure">
<par><text src='chapter.xhtml#読%27'/><audio src='sound.mp3' clipBegin="0.012" clipEnd="1.234"/></par>
</seq></seq></body></smil>"#;
        let smil = rewrite(source, |href, audio| {
            Some(if audio {
                "kindle:embed:0001?mime=audio/mpeg".to_owned()
            } else {
                let fragment = if href.contains('#') { "読'" } else { "" };
                chapter_url(0, fragment)
            })
        })
        .unwrap();
        let overlay = Overlay {
            chapters: vec![0],
            smil,
        };
        let book = MediaOverlays {
            documents: vec![overlay],
            metadata: vec![OverlayMetadata {
                property: "media:duration".to_owned(),
                refines: Some(0),
                value: "0:00:01.222".to_owned(),
            }],
        };
        let flow = encode(&book).unwrap();
        let mut parts = [Part {
            name: "part0001.xhtml".to_owned(),
            xhtml: r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><p id="読'">Spoken text.</p></body></html>"#.to_owned(),
        }];
        let resources = [Resource {
            name: "r0001.mp3".to_owned(),
            media_type: "audio/mpeg",
            data: vec![],
            cover: false,
        }];
        let names = [Some(resources[0].name.clone())];
        let restored = decode(&flow, &parts, &names, &resources).unwrap();
        assert_eq!(restored.metadata[0].refines, Some(0));
        assert_eq!(restored.metadata[0].value, "0:00:01.222");
        assert_eq!(
            restored.documents[0].smil,
            source
                .replace("chapter.xhtml#読%27", "part0001.xhtml#%E8%AA%AD%27")
                .replace("chapter.xhtml", "part0001.xhtml")
                .replace("sound.mp3", "r0001.mp3")
                .replace('\'', "\"")
        );
        parts[0].xhtml = parts[0].xhtml.replace("読'", "different");
        assert!(decode(&flow, &parts, &names, &resources).is_none());
        assert!(decode(&flow, &parts, &[], &[]).is_none());
    }
}
