use anyhow::{bail, ensure, Context, Result};
use encoding_rs::{Encoding, WINDOWS_1252};
use percent_encoding::percent_decode_str;
use regex::bytes::Regex;
use std::borrow::Cow;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use zip::ZipArchive;

const TOTAL_LIMIT: u64 = 64 * 1024 * 1024;

enum Backend {
    Directory(PathBuf),
    Archive(ZipArchive<File>),
}

pub(super) struct Source {
    backend: Backend,
    bytes: u64,
}

fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    // The browser filesystem has no symlinks and WASI lacks realpath.
    if cfg!(target_os = "wasi") && !path.components().any(|c| c == std::path::Component::ParentDir) {
        path.metadata()?;
        Ok(path.to_owned())
    } else {
        path.canonicalize()
    }
}

impl Source {
    pub(super) fn open(path: &Path) -> Result<(Self, String)> {
        let (backend, entry) = if extension(&path.to_string_lossy()) == "htmlz" {
            let archive = ZipArchive::new(File::open(path)?).context("invalid HTMLZ archive")?;
            let mut entries: Vec<_> = archive
                .file_names()
                .filter(|name| resolve("", name).as_deref() == Some(*name) && is_html(name))
                .map(str::to_owned)
                .collect();
            entries.sort_unstable();
            let entry = entries
                .iter()
                .find(|name| {
                    ["index.html", "index.htm", "index.xhtml"]
                        .iter()
                        .any(|index| name.eq_ignore_ascii_case(index))
                })
                .cloned();
            let entry = match (entry, entries.as_slice()) {
                (Some(index), _) => index,
                (None, [only]) => only.clone(),
                (None, []) => bail!("HTMLZ archive contains no HTML document"),
                _ => bail!("HTMLZ archive with multiple documents needs a root index.html"),
            };
            (Backend::Archive(archive), entry)
        } else {
            let path = canonical(path)
                .with_context(|| format!("cannot open {}", path.display()))?;
            let entry = path
                .file_name()
                .and_then(|file| file.to_str())
                .context("HTML file name is not valid Unicode")?
                .to_owned();
            let root = path
                .parent()
                .context("HTML file has no parent directory")?
                .to_owned();
            (Backend::Directory(root), entry)
        };
        Ok((Self { backend, bytes: 0 }, entry))
    }

    pub(super) fn read_opf(&mut self) -> Result<Option<Vec<u8>>> {
        if matches!(self.backend, Backend::Archive(_)) {
            self.read("metadata.opf", 1024 * 1024)
        } else {
            Ok(None)
        }
    }

    pub(super) fn read(&mut self, name: &str, maximum: u64) -> Result<Option<Vec<u8>>> {
        match &mut self.backend {
            Backend::Directory(root) => {
                let resolved = match canonical(&root.join(name)) {
                    Ok(path) if path.starts_with(root) => path,
                    Ok(_) => return Ok(None),
                    Err(error)
                        if matches!(
                            error.kind(),
                            ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::InvalidInput
                        ) =>
                    {
                        return Ok(None);
                    }
                    Err(error) => return Err(error.into()),
                };
                if !resolved.is_file() {
                    return Ok(None);
                }
                let file = File::open(resolved)?;
                read_member(file, name, maximum, &mut self.bytes).map(Some)
            }
            Backend::Archive(archive) => {
                let item = match archive.by_name(name) {
                    Ok(entry) if entry.is_file() && entry.enclosed_name().is_some() => entry,
                    Ok(_) | Err(zip::result::ZipError::FileNotFound) => return Ok(None),
                    Err(error) => return Err(error.into()),
                };
                read_member(item, name, maximum, &mut self.bytes).map(Some)
            }
        }
    }
}

fn read_member(reader: impl Read, name: &str, maximum: u64, total: &mut u64) -> Result<Vec<u8>> {
    let limit = maximum.min(TOTAL_LIMIT - *total);
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "HTML input limit exceeded while reading {name}"
    );
    *total += bytes.len() as u64;
    Ok(bytes)
}

pub(super) fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

pub(super) fn is_html(path: &str) -> bool {
    matches!(extension(path).as_str(), "html" | "htm" | "xhtml")
}

pub(super) fn location(url: &str) -> (&str, Option<&str>) {
    let (path, fragment) = url
        .split_once('#')
        .map_or((url, None), |(path, fragment)| (path, Some(fragment)));
    (path.split('?').next().unwrap_or_default(), fragment)
}

/// Resolve a link from one source member to another member of the same workspace.
pub(super) fn resolve(base: &str, path: &str) -> Option<String> {
    let decoded = percent_decode_str(path).decode_utf8().ok()?;
    if decoded.starts_with('/')
        || decoded.contains([':', '\\'])
        || decoded.chars().any(char::is_control)
    {
        return None;
    }
    if decoded.is_empty() {
        return Some(base.to_owned());
    }
    let mut components: Vec<_> = base.split('/').filter(|part| !part.is_empty()).collect();
    components.pop();
    for part in decoded.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                components.pop()?;
            }
            part => components.push(part),
        }
    }
    (!components.is_empty()).then(|| components.join("/"))
}

pub(super) fn decode_html(bytes: &[u8]) -> Cow<'_, str> {
    static META: OnceLock<Regex> = OnceLock::new();
    if let Some((encoding, bom)) = Encoding::for_bom(bytes) {
        return encoding.decode_without_bom_handling(&bytes[bom..]).0;
    }
    let meta = META.get_or_init(|| {
        Regex::new(r#"(?i)<meta\b[^>]*?\bcharset\s*=\s*["']?\s*([a-z0-9_-]+)"#).unwrap()
    });
    if let Some(encoding) = meta
        .captures(&bytes[..bytes.len().min(1024)])
        .and_then(|m| Encoding::for_label(m.get(1)?.as_bytes()))
    {
        return encoding.decode_without_bom_handling(bytes).0;
    }
    match std::str::from_utf8(bytes) {
        Ok(utf8) => Cow::Borrowed(utf8),
        Err(_) => WINDOWS_1252.decode_without_bom_handling(bytes).0,
    }
}
