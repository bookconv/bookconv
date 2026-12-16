//! Text-oriented document interchange. Embedded objects are never executed or fetched.
use crate::{
    epub::Book, md2epub::Options, pdf, plain, publication::Publication, util::xml_escape, Format,
};
use anyhow::{bail, ensure, Context, Result};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

const LIMIT: u64 = 32 * 1024 * 1024;
const OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const MIME: &str = "application/vnd.oasis.opendocument.text";

pub fn read(path: &Path, opts: &Options, format: Format) -> Result<Publication> {
    let mut options = opts.clone();
    let text = match format {
        Format::Pdf => {
            let (text, metadata) = pdf::extract(path, opts)?;
            options = metadata;
            text
        }
        Format::Rtf => {
            ensure!(path.metadata()?.len() <= LIMIT, "RTF exceeds 32 MiB");
            let bytes = std::fs::read(path)?;
            ensure!(bytes.starts_with(br"{\rtf"), "invalid RTF header");
            let doc = rtf_parser_tt::RtfDocument::from_bytes(&bytes).context("invalid RTF")?;
            let text = doc.get_text();
            options.title = options.title.or(doc.info.title);
            options.author = options.author.or(doc.info.author);
            text
        }
        Format::Tcr => tcr_text(path)?,
        Format::Odt => odt_text(path, &mut options)?,
        _ => bail!("expected PDF, RTF, TCR or ODT"),
    };
    plain::from_text(path, &options, text.into())
}

fn member(zip: &mut ZipArchive<File>, name: &str) -> Result<String> {
    let mut value = String::new();
    zip.by_name(name)?
        .take(LIMIT + 1)
        .read_to_string(&mut value)?;
    ensure!(
        value.len() as u64 <= LIMIT,
        "ODT member {name} exceeds 32 MiB"
    );
    Ok(value)
}

fn odt_text(path: &Path, options: &mut Options) -> Result<String> {
    let mut zip = ZipArchive::new(File::open(path)?).context("invalid ODT archive")?;
    if zip.index_for_name("meta.xml").is_some() {
        let xml = member(&mut zip, "meta.xml")?;
        let doc = roxmltree::Document::parse(&xml)?;
        let field = |name: &str| {
            doc.descendants()
                .find(|n| n.has_tag_name((DC, name)))?
                .text()
                .map(str::to_owned)
        };
        options.title = options.title.take().or_else(|| field("title"));
        options.author = options.author.take().or_else(|| field("creator"));
        options.language = options.language.take().or_else(|| field("language"));
    }
    let xml = member(&mut zip, "content.xml")?;
    let doc = roxmltree::Document::parse(&xml)?;
    let body = doc
        .descendants()
        .find(|n| n.has_tag_name((OFFICE, "text")))
        .context("missing ODT text body")?;
    let mut text = String::new();
    append_odt(body, false, 0, &mut text)?;
    Ok(text)
}

fn append_odt(
    n: roxmltree::Node<'_, '_>,
    inside: bool,
    depth: usize,
    text: &mut String,
) -> Result<()> {
    ensure!(depth < 128, "ODT nesting exceeds 128 levels");
    let paragraph = n.has_tag_name((TEXT, "p")) || n.has_tag_name((TEXT, "h"));
    if inside {
        if n.is_text() {
            text.push_str(n.text().unwrap_or_default());
        } else if n.has_tag_name((TEXT, "tab")) {
            text.push('\t');
        } else if n.has_tag_name((TEXT, "line-break")) {
            text.push('\n');
        } else if n.has_tag_name((TEXT, "s")) {
            let count = n.attribute((TEXT, "c")).unwrap_or("1").parse::<usize>()?;
            ensure!(count <= 65536, "excessive ODT space count");
            text.extend(std::iter::repeat_n(' ', count));
        }
    }
    for child in n.children() {
        append_odt(child, inside || paragraph, depth + 1, text)?;
    }
    if paragraph {
        text.push_str("\n\n");
    }
    ensure!(text.len() as u64 <= LIMIT, "ODT text exceeds 32 MiB");
    Ok(())
}

pub(crate) fn export(input: &Path, output: &Path, format: Format) -> Result<String> {
    let mut book = Book::open(input)?;
    let mut bytes = Vec::new();
    let parts = book.write_plain_text(&mut bytes)?;
    let text = String::from_utf8(bytes)?;
    ensure!(!text.trim().is_empty(), "no readable text to export");
    let mut temp = tempfile::NamedTempFile::new_in(output.parent().unwrap_or(Path::new(".")))?;
    match format {
        Format::Pdf => pdf::write(&book, &text, temp.as_file_mut())?,
        Format::Rtf => rtf(&book, &text, temp.as_file_mut())?,
        Format::Odt => odt(&book, &text, temp.as_file_mut())?,
        _ => bail!("expected PDF, RTF or ODT"),
    }
    temp.persist(output)?;
    Ok(format!("{parts} text sections"))
}

fn rtf(book: &Book, text: &str, file: &mut File) -> Result<()> {
    fn escape(value: &str) -> String {
        use std::fmt::Write;
        let mut result = String::new();
        for unit in value.encode_utf16() {
            match unit {
                10 => result.push_str(r"\par "),
                9 => result.push_str(r"\tab "),
                92 | 123 | 125 => {
                    result.push('\\');
                    result.push(unit as u8 as char);
                }
                32..=126 => result.push(unit as u8 as char),
                _ => write!(result, r"\u{}?", unit as i16).unwrap(),
            }
        }
        result
    }
    write!(
        file,
        r"{{\rtf1\ansi\uc1{{\info{{\title {}}}{{\author {}}}}}\pard {}}}",
        escape(book.title.as_deref().unwrap_or_default()),
        escape(&book.authors.join(", ")),
        escape(text)
    )?;
    Ok(())
}

fn odt(book: &Book, text: &str, file: &mut File) -> Result<()> {
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default();
    zip.start_file(
        "mimetype",
        opts.compression_method(zip::CompressionMethod::Stored),
    )?;
    zip.write_all(MIME.as_bytes())?;
    zip.start_file("META-INF/manifest.xml", opts)?;
    write!(
        zip,
        r#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:media-type="{MIME}"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/><manifest:file-entry manifest:full-path="meta.xml" manifest:media-type="text/xml"/></manifest:manifest>"#
    )?;
    zip.start_file("meta.xml", opts)?;
    write!(
        zip,
        r#"<office:document-meta xmlns:office="{OFFICE}" xmlns:dc="{DC}" office:version="1.3"><office:meta><dc:title>{}</dc:title><dc:creator>{}</dc:creator><dc:language>{}</dc:language></office:meta></office:document-meta>"#,
        xml_escape(book.title.as_deref().unwrap_or_default()),
        xml_escape(&book.authors.join(", ")),
        xml_escape(book.language.as_deref().unwrap_or("und"))
    )?;
    zip.start_file("content.xml", opts)?;
    write!(
        zip,
        r#"<office:document-content xmlns:office="{OFFICE}" xmlns:text="{TEXT}" office:version="1.3"><office:body><office:text>"#
    )?;
    for line in text.lines() {
        writeln!(
            zip,
            "<text:p>{}</text:p>",
            xml_escape(line).replace('\t', "<text:tab/>")
        )?;
    }
    zip.write_all(b"</office:text></office:body></office:document-content>")?;
    zip.finish()?;
    Ok(())
}

// TCR uses one byte per index into a length-prefixed dictionary.
fn tcr_text(path: &Path) -> Result<String> {
    ensure!(path.metadata()?.len() <= LIMIT, "TCR exceeds 32 MiB");
    let data = std::fs::read(path)?;
    let mut input = data
        .strip_prefix(b"!!8-Bit!!")
        .context("invalid TCR header")?;
    let mut dictionary = [&[][..]; 256];
    for value in &mut dictionary {
        let (&length, rest) = input
            .split_first()
            .context("missing TCR dictionary entry")?;
        (*value, input) = rest
            .split_at_checked(length as usize)
            .context("truncated TCR dictionary entry")?;
    }
    let mut decoded = Vec::new();
    for index in input {
        let bytes = dictionary[*index as usize];
        ensure!(
            decoded.len() + bytes.len() <= LIMIT as usize,
            "TCR text exceeds 32 MiB"
        );
        decoded.extend_from_slice(bytes);
    }
    Ok(plain::decode(&decoded)?.into_owned())
}
