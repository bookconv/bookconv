//! Render a bounded fallback and serialize the same vector drawing for Word.
use super::{Image, IMAGE_LIMIT};
use resvg::{tiny_skia, usvg};
use std::sync::{Arc, OnceLock};

pub(crate) const OFFICE_SVG: &str = "http://schemas.microsoft.com/office/drawing/2016/SVG/main";

fn fonts() -> Arc<usvg::fontdb::Database> {
    static SYSTEM_FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    SYSTEM_FONTS
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_system_fonts();
            db.set_sans_serif_family("Arial");
            db.set_serif_family("Times New Roman");
            db.set_monospace_family("Courier New");
            Arc::new(db)
        })
        .clone()
}

pub(super) fn normalize(svg: &[u8], allow_blank: bool) -> Option<Image> {
    if svg.len() > IMAGE_LIMIT {
        return None;
    }
    let embedded = usvg::ImageHrefResolver::default_data_resolver();
    let svg = std::str::from_utf8(svg).ok()?;
    let source = roxmltree::Document::parse(svg).ok()?;
    let has_text = source
        .descendants()
        .any(|node| node.has_tag_name(("http://www.w3.org/2000/svg", "text")));
    let mut fontdb = Arc::new(usvg::fontdb::Database::new());
    if has_text {
        fontdb = fonts();
        for (family, data) in crate::svg_bundle::embedded_font_faces(&source) {
            use usvg::fontdb::{Language, Source};
            let db = Arc::make_mut(&mut fontdb);
            for id in db.load_font_source(Source::Binary(Arc::new(data))) {
                if let Some(mut face) = db.face(id).cloned() {
                    face.families
                        .insert(0, (family.clone(), Language::English_UnitedStates));
                    db.remove_face(id);
                    db.push_face_info(face);
                }
            }
        }
    }
    let options = usvg::Options {
        // All EPUB resources have already been resolved explicitly by the caller.
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(move |mime, data, opts| {
                if !matches!(
                    mime,
                    "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp"
                ) {
                    return None;
                }
                let size = imagesize::blob_size(&data).ok()?;
                (size.width.checked_mul(size.height)? <= 16 * 1024 * 1024)
                    .then(|| embedded(mime, data, opts))
                    .flatten()
            }),
        },
        fontdb,
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(svg, &options).ok()?;
    if tree.root().children().is_empty() && !allow_blank {
        return None;
    }
    let size = tree.size();
    let scale = 2.0f32
        .min(1920.0 / size.width())
        .min(1920.0 / size.height());
    let width = (size.width() * scale).ceil().max(1.0) as u32;
    let height = (size.height() * scale).ceil().max(1.0) as u32;
    let mut raster = tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut raster.as_mut(),
    );
    let bytes = raster.encode_png().ok()?;
    // Outline text for portable rendering. Keep self-contained, text-free drawings unchanged.
    let original = (!has_text)
        .then(|| crate::htmlbook::safe_svg_artwork(svg.as_bytes()))
        .flatten();
    let svg = match original {
        Some(std::borrow::Cow::Borrowed(bytes)) => bytes.to_vec(),
        _ => tree.to_string(&usvg::WriteOptions::default()).into_bytes(),
    };
    if bytes.len().max(svg.len()) > IMAGE_LIMIT {
        return None;
    }
    Some(Image {
        extension: "png",
        bytes,
        svg: Some(svg),
        width: size.width().ceil().max(1.0) as usize,
        height: size.height().ceil().max(1.0) as usize,
    })
}
