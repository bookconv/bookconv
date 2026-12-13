use super::{destination, Assets, Book, Destination, Packed};
use crate::media_overlays::{self, LIMIT, MEDIA_TYPE};
use crate::publication::{MediaOverlays, Overlay, OverlayMetadata};
use roxmltree::Document;
use std::collections::HashMap;

const OPF: &str = "http://www.idpf.org/2007/opf";

/// Keep overlay associations together, so an unsupported chapter or audio
/// reference cannot silently produce a truncated narration.
pub(super) fn flow(
    book: &mut Book,
    package: &Document<'_>,
    packed: &Packed,
    assets: &Assets,
) -> Option<String> {
    let manifest = package
        .root_element()
        .children()
        .find(|node| node.has_tag_name((OPF, "manifest")))?;
    let mut associations: HashMap<&str, Vec<usize>> = HashMap::new();
    let paths: HashMap<_, _> = book
        .manifest
        .iter()
        .map(|item| (item.id.as_str(), &item.path))
        .collect();
    for item in manifest
        .children()
        .filter(|item| item.has_tag_name((OPF, "item")))
    {
        let Some((overlay, path)) = item
            .attribute("media-overlay")
            .zip(item.attribute("id").and_then(|id| paths.get(id)))
        else {
            continue;
        };
        let Some(&(chapter, _)) = packed.targets.get(&Destination {
            path: (*path).clone(),
            fragment: String::new(),
        }) else {
            continue;
        };
        associations.entry(overlay).or_default().push(chapter);
    }
    if associations.is_empty() {
        return None;
    }

    let sources: Vec<_> = book
        .manifest
        .iter()
        .filter(|item| item.media_type == MEDIA_TYPE && associations.contains_key(item.id.as_str()))
        .map(|item| (item.id.clone(), item.path.clone()))
        .collect();
    if sources.len() != associations.len() {
        return None;
    }
    let mut overlays = MediaOverlays::default();
    let mut ids = HashMap::new();
    let mut remaining = LIMIT;
    for (id, path) in &sources {
        let bytes = book.read_bytes_limited(path, remaining).ok()?;
        remaining -= bytes.len();
        let source = std::str::from_utf8(&bytes).ok()?;
        let chapters = associations.remove(id.as_str())?;
        let smil = media_overlays::rewrite(source, |href, audio| {
            if audio {
                let url = assets.url(path, href)?;
                return url
                    .split_once("?mime=")?
                    .1
                    .starts_with("audio/")
                    .then_some(url);
            }
            let target = destination(path, href)?;
            let &(chapter, _) = packed.targets.get(&target)?;
            chapters
                .contains(&chapter)
                .then(|| media_overlays::chapter_url(chapter, &target.fragment))
        })?;
        ids.insert(id.as_str(), overlays.documents.len());
        overlays.documents.push(Overlay { chapters, smil });
    }

    let metadata = package
        .root_element()
        .children()
        .find(|node| node.has_tag_name((OPF, "metadata")))?;
    for item in metadata
        .children()
        .filter(|item| item.has_tag_name((OPF, "meta")))
    {
        let Some(property) = item
            .attribute("property")
            .filter(|property| media_overlays::permitted_property(property))
        else {
            continue;
        };
        let refines = match item.attribute("refines") {
            Some(target) => {
                let Some(index) = target.strip_prefix('#').and_then(|id| ids.get(id)) else {
                    continue;
                };
                Some(*index)
            }
            None => None,
        };
        let Some(value) = item.text().map(str::trim) else {
            continue;
        };
        overlays.metadata.push(OverlayMetadata {
            property: property.to_owned(),
            refines,
            value: value.to_owned(),
        });
    }
    media_overlays::encode(&overlays)
}
