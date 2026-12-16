//! PDF reading order and page rendering are deliberately separate conversions.
use crate::{cbz::Comic, epub::Book, md2epub::Options};
use anyhow::{ensure, Context, Result};
use krilla::{
    geom::Point,
    metadata::Metadata,
    text::{Font, TextDirection},
};
use std::{io::Write, path::Path};

fn load(path: &Path, opts: &Options) -> Result<(lopdf::Document, Options, usize)> {
    ensure!(
        path.metadata()?.len() <= 512 * 1024 * 1024,
        "PDF exceeds 512 MiB"
    );
    let doc = lopdf::Document::load(path).context("cannot read PDF")?;
    ensure!(
        !doc.is_encrypted() && !doc.was_encrypted(),
        "encrypted PDFs are unsupported"
    );
    let pages = doc.page_iter().take(4097).count();
    ensure!((1..=4096).contains(&pages), "PDF requires 1–4096 pages");
    let field = |key: &[u8]| {
        let dict = doc
            .dereference(doc.trailer.get(b"Info").ok()?)
            .ok()?
            .1
            .as_dict()
            .ok()?;
        let value = lopdf::decode_text_string(doc.dereference(dict.get(key).ok()?).ok()?.1).ok()?;
        (!value.trim().is_empty()).then_some(value)
    };
    let mut options = opts.clone();
    options.title = options
        .title
        .or_else(|| field(b"Title"))
        .or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()));
    options.author = options.author.or_else(|| field(b"Author"));
    Ok((doc, options, pages))
}

pub fn info(path: &Path, opts: &Options) -> Result<(Options, usize)> {
    let (_, opts, pages) = load(path, opts)?;
    Ok((opts, pages))
}

pub(crate) fn extract(path: &Path, opts: &Options) -> Result<(String, Options)> {
    let (doc, opts, pages) = load(path, opts)?;
    let mut text = String::new();
    for number in 1..=pages as u32 {
        let page = doc
            .extract_text_with_limit(&[number], 16 * 1024 * 1024)
            .with_context(|| {
                format!("cannot extract PDF page {number}; try --fixed-layout with EPUB output")
            })?;
        if !page.trim().is_empty() {
            ensure!(
                text.len() + page.len() <= 64 * 1024 * 1024,
                "PDF text exceeds 64 MiB"
            );
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(page.trim());
        }
    }
    ensure!(
        !text.trim().is_empty(),
        "PDF has no extractable text; try --fixed-layout with EPUB output or run OCR first"
    );
    Ok((text, opts))
}

pub(crate) fn to_text(path: &Path, out: &Path) -> Result<String> {
    let (text, _) = extract(path, &Options::default())?;
    std::fs::write(out, text)?;
    Ok("extracted PDF text".into())
}

pub fn fixed(path: &Path, out: &Path, opts: &Options) -> Result<String> {
    let (opts, count) = info(path, opts)?;
    let pdf = hayro::hayro_syntax::Pdf::new(std::fs::read(path)?).context("cannot render PDF")?;
    ensure!(pdf.pages().len() == count, "inconsistent PDF page count");
    let mut zip = zip::ZipWriter::new(tempfile::tempfile()?);
    let cache = hayro::RenderCache::new();
    let interpreter = hayro::hayro_interpret::InterpreterSettings::default();
    let mut total = 0;
    for (i, page) in pdf.pages().iter().enumerate() {
        let (w, h) = page.render_dimensions();
        let scale = 2f32.min(2400. / w.max(h));
        ensure!(
            w.is_finite() && h.is_finite() && w * scale >= 1. && h * scale >= 1.,
            "invalid PDF page dimensions"
        );
        let settings = hayro::PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        };
        let png =
            hayro::render(page, &cache, &interpreter, &Default::default(), &settings).into_png()?;
        total += png.len() as u64;
        ensure!(
            total <= 2 * 1024 * 1024 * 1024,
            "rendered PDF exceeds 2 GiB"
        );
        zip.start_file(
            format!("page-{}.png", i + 1),
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )?;
        zip.write_all(&png)?;
    }
    Comic::from_file(zip.finish()?, path, &opts)?.write(out)?;
    Ok(format!("{count} rendered pages"))
}

pub(crate) fn write(book: &Book, text: &str, out: &mut std::fs::File) -> Result<()> {
    let bytes = dejavu::sans::regular();
    let face = ttf_parser::Face::parse(bytes, 0)?;
    let font = Font::new(bytes.to_vec().into(), 0).context("cannot load PDF font")?;
    let mut doc = krilla::Document::new();
    let mut meta = Metadata::new().authors(book.authors.clone());
    if let Some(title) = &book.title {
        meta = meta.title(title.clone());
    }
    doc.set_metadata(meta);
    let mut lines = Vec::new();
    // Measure in font units and break long unspaced tokens at character boundaries.
    let limit = 480. * f32::from(face.units_per_em()) / 11.;
    for paragraph in text.lines() {
        let mut line = String::new();
        let mut width = 0.;
        for word in paragraph.split_whitespace() {
            let advance = |ch: char| -> Result<f32> {
                let glyph = face
                    .glyph_index(ch)
                    .with_context(|| format!("PDF font cannot represent U+{:04X}", ch as u32))?;
                Ok(f32::from(
                    face.glyph_hor_advance(glyph)
                        .context("missing glyph width")?,
                ))
            };
            let word_width = word.chars().map(advance).sum::<Result<f32>>()?;
            if !line.is_empty() {
                if width + advance(' ')? + word_width > limit {
                    lines.push(std::mem::take(&mut line));
                    width = 0.;
                } else {
                    line.push(' ');
                    width += advance(' ')?;
                }
            }
            for ch in word.chars() {
                let step = advance(ch)?;
                if width + step > limit {
                    lines.push(std::mem::take(&mut line));
                    width = 0.;
                }
                line.push(ch);
                width += step;
            }
        }
        lines.push(line);
    }
    for chunk in lines.chunks(45) {
        let mut page =
            doc.start_page_with(krilla::page::PageSettings::from_wh(595., 842.).unwrap());
        let mut surface = page.surface();
        for (index, line) in chunk.iter().enumerate() {
            if !line.is_empty() {
                surface.draw_text(
                    Point::from_xy(54., 64. + index as f32 * 16.),
                    font.clone(),
                    11.,
                    line,
                    false,
                    TextDirection::Auto,
                );
            }
        }
    }
    out.write_all(&doc.finish()?)?;
    Ok(())
}
