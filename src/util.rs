use anyhow::Context;
use percent_encoding::percent_decode_str;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Resolve `href` relative to the zip path of the file that contains it.
pub fn resolve(base_file: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    let href = percent_decode_str(href).decode_utf8_lossy().to_string();
    let mut parts: Vec<String> = base_file.split('/').map(|s| s.to_string()).collect();
    parts.pop();
    if href.starts_with('/') {
        parts.clear();
    }
    for seg in href.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s.to_string()),
        }
    }
    parts.join("/")
}

pub(crate) fn page_progression(value: &str) -> Option<&'static str> {
    match value.trim() {
        "ltr" => Some("ltr"),
        "rtl" => Some("rtl"),
        "default" => Some("default"),
        _ => None,
    }
}

pub(crate) fn text_direction(value: &str) -> Option<&'static str> {
    let value = value.trim();
    ["ltr", "rtl", "auto"]
        .into_iter()
        .find(|direction| value.eq_ignore_ascii_case(direction))
}

/// Characters XML 1.0 does not allow in a document.
pub(crate) fn xml_forbidden(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}')
}

pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // XML forbids these characters even as character references.
            c if xml_forbidden(c) => {}
            _ => out.push(c),
        }
    }
    out
}

/// Current UTC time as `YYYY-MM-DDThh:mm:ssZ` (required by EPUB 3).
pub fn utc_now_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Deterministic UUID-shaped identifier derived from the book content.
pub fn content_uuid(parts: &[&str]) -> String {
    let mut h1 = DefaultHasher::new();
    let mut h2 = DefaultHasher::new();
    0xB00Cu32.hash(&mut h2);
    for p in parts {
        p.hash(&mut h1);
        p.hash(&mut h2);
    }
    let a = h1.finish();
    let b = h2.finish();
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        (a >> 32) as u32,
        (a >> 16) as u16,
        a as u16,
        (b >> 48) as u16,
        b & 0xFFFF_FFFF_FFFF
    )
}

pub(crate) fn raster_type(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(("jpg", "image/jpeg"))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(("gif", "image/gif"))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(("webp", "image/webp"))
    } else {
        None
    }
}

/// A key for comparing file names. Names that differ only by case, or by how an
/// accented letter is encoded, are one file on most Mac and Windows disks.
pub fn name_key(name: &str) -> String {
    icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(name).to_lowercase()
}

/// An output file being written beside its destination.
///
/// Publishing it replaces the destination in one step, so a failed conversion
/// never damages a file that already exists.
pub(crate) struct Staged {
    file: tempfile::NamedTempFile,
    destination: PathBuf,
}

pub(crate) fn temporary_output(path: &Path) -> anyhow::Result<Staged> {
    // An existing link keeps pointing at its file, and that file is replaced.
    let destination = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let builder = &mut tempfile::Builder::new();
    // Temporary files are private by default. A converted book should get the
    // permissions of any other new file, which the umask still narrows.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o666));
    }
    let file = builder
        .tempfile_in(parent)
        .with_context(|| format!("cannot create {}", path.display()))?;
    // A file that is being replaced keeps the permissions it had.
    #[cfg(unix)]
    if let Ok(existing) = destination.metadata() {
        file.as_file()
            .set_permissions(existing.permissions())
            .with_context(|| format!("cannot create {}", path.display()))?;
    }
    Ok(Staged { file, destination })
}

impl Staged {
    pub(crate) fn as_file_mut(&mut self) -> &mut std::fs::File {
        self.file.as_file_mut()
    }

    pub(crate) fn publish(self) -> anyhow::Result<()> {
        self.file
            .persist(&self.destination)
            .map_err(|error| error.error)
            .with_context(|| format!("cannot write {}", self.destination.display()))?;
        Ok(())
    }
}
