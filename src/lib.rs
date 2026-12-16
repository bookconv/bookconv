pub mod cbz;
pub mod documents;
pub mod docx;
mod docxexport;
pub mod epub;
pub mod epubwrite;
pub mod fb2;
pub mod htmlbook;
pub mod htmlz;
mod kepub;
pub mod md2epub;
pub mod mdexport;
mod media_overlays;
pub mod mobi;
mod mobiexport;
pub mod pdf;
pub mod plain;
pub mod publication;
mod svg_bundle;
pub mod util;

use anyhow::{bail, Context, Result};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Epub,
    Kepub,
    Markdown,
    Text,
    Docx,
    Fb2,
    Html,
    Htmlz,
    Cbz,
    Cbt,
    Pdf,
    Rtf,
    Odt,
    Tcr,
    /// Kindle: MOBI, AZW, AZW3, PRC (read; .mobi and .azw3 also writable from EPUB/KEPUB)
    Kindle,
}

impl Format {
    pub fn from_path(p: &Path) -> Option<Format> {
        let extension = p.extension()?.to_str()?.to_ascii_lowercase();
        let preceding = p.file_stem().and_then(|stem| Path::new(stem).extension());
        match extension.as_str() {
            "kepub" => Some(Format::Kepub),
            "epub" if preceding.is_some_and(|ext| ext.eq_ignore_ascii_case("kepub")) => {
                Some(Format::Kepub)
            }
            "zip" if preceding.is_some_and(|extension| extension.eq_ignore_ascii_case("fb2")) => {
                Some(Format::Fb2)
            }
            "fb2" => Some(Format::Fb2),
            "htm" | "html" | "xhtml" => Some(Format::Html),
            "htmlz" => Some(Format::Htmlz),
            "cbt" => Some(Format::Cbt),
            "pdf" => Some(Format::Pdf),
            "rtf" => Some(Format::Rtf),
            "tcr" => Some(Format::Tcr),
            "odt" => Some(Format::Odt),
            "cbz" => Some(Format::Cbz),
            "txt" => Some(Format::Text),
            "docx" => Some(Format::Docx),
            "epub" => Some(Format::Epub),
            "md" | "markdown" => Some(Format::Markdown),
            "mobi" | "azw" | "azw3" | "prc" | "pdb" => Some(Format::Kindle),
            _ => None,
        }
    }
    pub fn extension(self) -> &'static str {
        match self {
            Format::Docx => "docx",
            Format::Fb2 => "fb2",
            Format::Html => "html",
            Format::Htmlz => "htmlz",
            Format::Cbt => "cbt",
            Format::Pdf => "pdf",
            Format::Rtf => "rtf",
            Format::Tcr => "tcr",
            Format::Odt => "odt",
            Format::Cbz => "cbz",
            Format::Epub => "epub",
            Format::Kepub => "kepub.epub",
            Format::Markdown => "md",
            Format::Text => "txt",
            Format::Kindle => "azw3",
        }
    }
}

/// Convert one file. Returns a short human-readable summary.
pub fn convert_file(input: &Path, output: &Path, opts: &md2epub::Options) -> Result<String> {
    let from = Format::from_path(input).with_context(|| {
        format!(
            "unsupported input type: {} (supported: .epub, .kepub.epub, .md, .txt, .docx, .fb2, .fb2.zip, .html, .htmlz, .cbz, .mobi, .azw, .azw3, .prc, .pdb, .pdf, .rtf, .odt, .cbt, .tcr)",
            input.display()
        )
    })?;
    let to = Format::from_path(output).with_context(|| {
        format!(
            "unsupported output type: {} (supported: .epub, .md, .txt, .htmlz, .mobi, .azw3, .docx, .pdf, .rtf, .odt, .kepub.epub)",
            output.display()
        )
    })?;
    let stem = output
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("book")
        .to_string();

    match (from, to) {
        (Format::Epub | Format::Kepub, Format::Kindle)
            if output
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mobi")) =>
        {
            mobiexport::export(input, output)
        }
        (Format::Epub | Format::Kepub, Format::Kindle)
            if output
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("azw3")) =>
        {
            mobiexport::export_azw3(input, output)
        }
        (Format::Epub, Format::Kepub) => kepub::export(input, output),
        (Format::Epub | Format::Kepub, Format::Docx) => docxexport::export(input, output),
        (Format::Epub | Format::Kepub, Format::Htmlz) => htmlz::export(input, output),
        (Format::Epub | Format::Kepub, Format::Text) => {
            plain::export(input, output, plain::ImageDescriptions::Include)
        }
        (Format::Epub | Format::Kepub, Format::Markdown) => {
            let mut book = epub::Book::open(input)?;
            let images_dir = format!("{stem}_images");
            let export = book.to_markdown(&images_dir)?;
            std::fs::write(output, &export.markdown)
                .with_context(|| format!("cannot write {}", output.display()))?;
            if !export.images.is_empty() || !export.fonts.is_empty() {
                let dir = output.with_file_name(&images_dir);
                std::fs::create_dir_all(&dir)
                    .with_context(|| format!("cannot create {}", dir.display()))?;
                for (name, bytes) in export.images.iter().chain(&export.fonts) {
                    std::fs::write(dir.join(name), bytes)
                        .with_context(|| format!("cannot write asset {name}"))?;
                }
            }
            Ok(format!(
                "{} chapters, {} images",
                book.spine.len(),
                export.images.len()
            ))
        }
        (Format::Markdown, Format::Epub) => {
            let md = std::fs::read_to_string(input)
                .with_context(|| format!("cannot read {}", input.display()))?;
            let base = input.parent().unwrap_or(Path::new("."));
            let fallback = input
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Untitled");
            let stats = md2epub::convert(&md, base, fallback, opts, output)?;
            let mut s = format!("{} chapters, {} images", stats.chapters, stats.images);
            if !stats.missing_images.is_empty() {
                s.push_str(&format!(
                    " (images not found, left as links: {})",
                    stats.missing_images.join(", ")
                ));
            }
            Ok(s)
        }
        (Format::Epub | Format::Kepub, Format::Pdf | Format::Rtf | Format::Odt) => {
            documents::export(input, output, to)
        }
        (Format::Pdf, Format::Text) => pdf::to_text(input, output),
        (Format::Pdf | Format::Rtf | Format::Odt | Format::Tcr, Format::Epub) => {
            let book = documents::read(input, opts, from)?;
            epubwrite::write(&book, output)?;
            Ok(format!("{} text sections", book.parts.len()))
        }
        (Format::Cbz | Format::Cbt, Format::Epub) => {
            let mut comic = cbz::Comic::open(input, opts)?;
            comic.write(output)?;
            Ok(format!("{} comic pages", comic.book.parts.len()))
        }
        (
            Format::Kindle
            | Format::Docx
            | Format::Fb2
            | Format::Html
            | Format::Htmlz
            | Format::Text,
            Format::Epub,
        ) => {
            let book = match from {
                Format::Docx => docx::read(input, opts)?,
                Format::Fb2 => fb2::read(input, opts)?,
                Format::Html | Format::Htmlz => htmlbook::read(input, opts)?,
                Format::Text => plain::read(input, opts)?,
                _ => mobi::read(input)?,
            };
            epubwrite::write(&book, output)?;
            Ok(format!(
                "{} parts, {} images",
                book.parts.len(),
                book.resources
                    .iter()
                    .filter(|resource| resource.media_type.starts_with("image/"))
                    .count()
            ))
        }
        (
            Format::Kindle | Format::Pdf | Format::Rtf | Format::Odt | Format::Tcr,
            Format::Markdown,
        ) => {
            // Go through a temporary EPUB so both paths share one Markdown exporter.
            let book = if from == Format::Kindle {
                mobi::read(input)?
            } else {
                documents::read(input, opts, from)?
            };
            let tmp_dir = tempfile::Builder::new()
                .prefix("bookconv-")
                .tempdir()
                .context("cannot create temporary directory for Markdown conversion")?;
            let tmp_epub = tmp_dir.path().join("book.epub");
            epubwrite::write(&book, &tmp_epub)?;
            convert_file(&tmp_epub, output, opts)
        }
        (Format::Text, Format::Markdown) => bail!("TXT input currently supports EPUB output"),
        (format, Format::Text) if format != Format::Text => {
            bail!("TXT output currently supports EPUB, KEPUB and PDF input")
        }
        (_, Format::Pdf | Format::Rtf | Format::Odt) => {
            bail!("{} output requires EPUB or KEPUB input", to.extension())
        }
        (_, Format::Tcr) => bail!("writing TCR is not supported"),
        (_, Format::Cbt) => bail!("writing CBT is not supported"),
        (Format::Cbt, Format::Markdown) => bail!("CBT input currently supports EPUB output"),
        (_, Format::Cbz) => bail!("writing CBZ is not supported yet"),
        (Format::Cbz, Format::Markdown) => bail!("CBZ input currently supports EPUB output"),
        (_, Format::Html) => bail!("writing HTML is not supported yet"),
        (_, Format::Kepub) => bail!("Kobo KEPUB export requires an EPUB input"),
        (_, Format::Htmlz) => bail!("HTMLZ output currently requires EPUB input"),
        (Format::Html | Format::Htmlz, Format::Markdown) => {
            bail!("HTML input currently supports EPUB output")
        }
        (_, Format::Fb2) => bail!("writing FictionBook is not supported yet"),
        (Format::Fb2, Format::Markdown) => bail!("FB2 input currently supports EPUB output"),
        (_, Format::Docx) => bail!("DOCX output currently requires EPUB or KEPUB input"),
        (Format::Docx, Format::Markdown) => bail!("DOCX input currently supports EPUB output"),
        (Format::Epub | Format::Kepub, Format::Kindle) => {
            bail!("writing this Kindle extension is not supported yet (use .mobi or .azw3)")
        }
        (_, Format::Kindle) => {
            bail!("Kindle output (.mobi, .azw3) currently requires EPUB or KEPUB input")
        }
        _ => bail!(
            "nothing to do: input and output are both {}",
            from.extension()
        ),
    }
}
