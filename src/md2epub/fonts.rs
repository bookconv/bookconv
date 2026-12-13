//! Restore the companion fonts referenced in Bookconv Markdown front matter.

use crate::mdexport::fonts::{self, FontRule};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::io::Read;
use std::path::{Component, Path};

pub(super) struct Font {
    pub(super) path: String,
    pub(super) media_type: &'static str,
    pub(super) bytes: Vec<u8>,
}

fn load(root: &Path, name: &str, budget: usize) -> Option<(Vec<u8>, &'static str, &'static str)> {
    let relative = Path::new(name);
    let mut parts = relative.components();
    let (Some(Component::Normal(dir)), Some(Component::Normal(file)), None) =
        (parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let dir = dir.to_str()?;
    if !dir.ends_with("_images") {
        return None;
    }
    let (index, expected_extension) = file
        .to_str()?
        .strip_prefix("bookconv-font-")?
        .split_once('.')?;
    if index.is_empty() || !index.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let path = root.join(relative).canonicalize().ok()?;
    if !path.starts_with(&root) {
        return None;
    }
    let metadata = std::fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > budget as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(budget as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > budget {
        return None;
    }
    let (extension, media) = fonts::media_type(&bytes)?;
    (extension == expected_extension).then_some((bytes, extension, media))
}

pub(super) fn restore(
    base: &Path,
    face_css: &[String],
    family_css: &[String],
) -> (String, Vec<Font>) {
    let mut css = String::new();
    let mut files = Vec::new();
    if face_css.is_empty() {
        return (css, files);
    }
    let base = if base.as_os_str().is_empty() {
        Path::new(".")
    } else {
        base
    };
    let Ok(root) = base.canonicalize() else {
        return (css, files);
    };
    let mut names = HashMap::<String, Option<String>>::new();
    let mut installed = HashSet::new();
    let mut remaining = fonts::TOTAL_LIMIT;
    for face in face_css.iter().flat_map(|rule| fonts::rules(rule)) {
        let FontRule::Face(face) = face else { continue };
        let rebuilt = face.css(|src| {
            if let Some(path) = names.get(src) {
                return path.clone();
            }
            let path = load(&root, src, remaining.min(fonts::FONT_LIMIT)).map(
                |(bytes, ext, media_type)| {
                    remaining -= bytes.len();
                    let path = format!("fonts/font{:04}.{ext}", files.len() + 1);
                    files.push(Font {
                        path: path.clone(),
                        bytes,
                        media_type,
                    });
                    path
                },
            );
            names.insert(src.to_owned(), path.clone());
            path
        });
        if let Some(rule) = rebuilt {
            installed.insert(face.name().to_lowercase());
            writeln!(css, "{rule}").unwrap();
        }
    }
    for (index, family) in family_css.iter().enumerate() {
        if let Some(family) = fonts::read_list(family) {
            if family
                .names()
                .any(|name| installed.contains(&name.to_lowercase()))
            {
                writeln!(
                    css,
                    ".bookconv-font-{}{{font-family:{}}}",
                    index + 1,
                    family.css()
                )
                .unwrap();
            }
        }
    }
    (css, files)
}
