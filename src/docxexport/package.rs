use super::{notes::Kind, render::Document, xml_escape, Export};
use anyhow::{Context, Result};
use std::fmt::Write as _;
use std::io::Write;
use std::path::Path;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const WORD_TYPE: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";

const TABLE_BORDERS: &str = concat!(
    "<w:tblPr><w:tblBorders>",
    r#"<w:top w:val="single" w:sz="4"/><w:left w:val="single" w:sz="4"/><w:bottom w:val="single" w:sz="4"/>"#,
    r#"<w:right w:val="single" w:sz="4"/><w:insideH w:val="single" w:sz="4"/><w:insideV w:val="single" w:sz="4"/>"#,
    "</w:tblBorders></w:tblPr>",
);

fn styles(language: &str) -> String {
    let lang = xml_escape(language);
    let mut out = format!(
        concat!(
            r#"{xml}<w:styles xmlns:w="{word}"><w:docDefaults><w:rPrDefault><w:rPr><w:lang w:val="{lang}"/>"#,
            "</w:rPr></w:rPrDefault></w:docDefaults>",
            r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#,
            r#"<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/>"#,
            r#"<w:pPr><w:ind w:left="360" w:right="360"/></w:pPr></w:style>"#,
            r#"<w:style w:type="paragraph" w:styleId="Caption"><w:name w:val="Caption"/><w:basedOn w:val="Normal"/>"#,
            r#"<w:rPr><w:i/></w:rPr></w:style>"#,
            r#"<w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/>{borders}</w:style>"#,
        ),
        xml = XML,
        word = WORD,
        lang = lang,
        borders = TABLE_BORDERS
    );
    for (level, size) in [36, 30, 26, 24, 22, 20].into_iter().enumerate() {
        let n = level + 1;
        write!(out, concat!(
            r#"<w:style w:type="paragraph" w:styleId="Heading{n}"><w:name w:val="heading {n}"/>"#,
            r#"<w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/>"#,
            r#"<w:pPr><w:keepNext/><w:spacing w:before="240" w:after="120"/><w:outlineLvl w:val="{level}"/></w:pPr>"#,
            r#"<w:rPr><w:b/><w:sz w:val="{size}"/></w:rPr></w:style>"#,
        ), n=n, level=level, size=size).unwrap();
    }
    out.push_str("</w:styles>");
    out
}

fn numbering(export: &Export<'_>) -> String {
    let mut out = format!(r#"{XML}<w:numbering xmlns:w="{WORD}">"#);
    for (id, list) in export.lists.iter().enumerate() {
        let (format, label) = list.word_marker();
        let suffix = if format == "none" {
            r#"<w:suff w:val="nothing"/>"#
        } else {
            ""
        };
        let left = (list.depth + 1) * 360;
        write!(out, concat!(
            r#"<w:abstractNum w:abstractNumId="{id}"><w:multiLevelType w:val="singleLevel"/><w:lvl w:ilvl="0">"#,
            r#"<w:start w:val="{start}"/><w:numFmt w:val="{format}"/>{suffix}<w:lvlText w:val="{label}"/>"#,
            r#"<w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{left}" w:hanging="280"/></w:pPr>"#,
            "</w:lvl></w:abstractNum>",
        ), id=id, start=list.start, format=format, suffix=suffix, label=label, left=left).unwrap();
    }
    for id in 0..export.lists.len() {
        write!(
            out,
            r#"<w:num w:numId="{}"><w:abstractNumId w:val="{id}"/></w:num>"#,
            id + 1
        )
        .unwrap();
    }
    out.push_str("</w:numbering>");
    out
}

fn note_part(kind: Kind, body: &str) -> String {
    let tag = kind.tag();
    let draw = super::render::DRAW;
    format!(
        concat!(
            r#"{xml}<w:{tag}s xmlns:w="{word}" xmlns:r="{rel}" xmlns:a="{draw}""#,
            r#" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing""#,
            r#" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
            r#"<w:{tag} w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:{tag}>"#,
            r#"<w:{tag} w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{tag}>"#,
            "{body}</w:{tag}s>",
        ),
        xml = XML,
        word = WORD,
        rel = REL,
        tag = tag,
        draw = draw,
        body = body
    )
}

pub(super) fn write(output: &Path, document: &Document, export: &Export<'_>) -> Result<()> {
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)
        .with_context(|| format!("cannot create DOCX in {}", parent.display()))?;
    let mut archive = ZipWriter::new(temp.as_file_mut());
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(1));
    let mut types = format!(
        concat!(
            r#"{xml}<Types xmlns="{types}"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
            r#"<Default Extension="xml" ContentType="application/xml"/><Default Extension="jpg" ContentType="image/jpeg"/>"#,
            r#"<Default Extension="png" ContentType="image/png"/><Default Extension="gif" ContentType="image/gif"/>"#,
            r#"<Override PartName="/word/document.xml" ContentType="{word_type}.document.main+xml"/>"#,
            r#"<Override PartName="/word/styles.xml" ContentType="{word_type}.styles+xml"/>"#,
            r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#,
        ),
        xml = XML,
        types = TYPES,
        word_type = WORD_TYPE
    );
    let mut rels = format!(
        r#"{XML}<Relationships xmlns="{PACKAGE_REL}"><Relationship Id="styles" Type="{REL}/styles" Target="styles.xml"/>"#
    );
    if !export.lists.is_empty() {
        write!(
            types,
            r#"<Override PartName="/word/numbering.xml" ContentType="{WORD_TYPE}.numbering+xml"/>"#
        )
        .unwrap();
        write!(
            rels,
            r#"<Relationship Id="numbering" Type="{REL}/numbering" Target="numbering.xml"/>"#
        )
        .unwrap();
    }
    for (kind, _) in &document.notes {
        let tag = kind.tag();
        write!(
            types,
            r#"<Override PartName="/word/{tag}s.xml" ContentType="{WORD_TYPE}.{tag}s+xml"/>"#
        )
        .unwrap();
        write!(
            rels,
            r#"<Relationship Id="{tag}s" Type="{REL}/{tag}s" Target="{tag}s.xml"/>"#
        )
        .unwrap();
    }
    if export.images.iter().any(|image| image.svg.is_some()) {
        types.push_str(r#"<Default Extension="svg" ContentType="image/svg+xml"/>"#);
    }
    let mut shared = String::new();
    for (i, link) in export.links.iter().enumerate() {
        write!(shared, r#"<Relationship Id="link{}" Type="{REL}/hyperlink" Target="{}" TargetMode="External"/>"#, i + 1, xml_escape(link)).unwrap();
    }
    for (i, image) in export.images.iter().enumerate() {
        write!(
            shared,
            r#"<Relationship Id="image{}" Type="{REL}/image" Target="media/image{}.{}"/>"#,
            i + 1,
            i + 1,
            image.extension
        )
        .unwrap();
        if image.svg.is_some() {
            let id = i + 1;
            write!(
                shared,
                r#"<Relationship Id="vector{id}" Type="{REL}/image" Target="media/vector{id}.svg"/>"#
            ).unwrap();
        }
    }
    rels.push_str(&shared);
    rels.push_str("</Relationships>");
    types.push_str("</Types>");
    let root = format!(
        concat!(
            r#"{xml}<Relationships xmlns="{package_rel}"><Relationship Id="document" Type="{rel}/officeDocument" Target="word/document.xml"/>"#,
            r#"<Relationship Id="core" Type="{package_rel}/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#,
        ),
        xml = XML,
        package_rel = PACKAGE_REL,
        rel = REL
    );

    let title = xml_escape(export.book.title.as_deref().unwrap_or("Untitled"));
    let language = xml_escape(export.book.language.as_deref().unwrap_or("und"));
    let authors = xml_escape(&export.book.authors.join("; "));
    let metadata = format!(concat!(
        r#"{xml}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties""#,
        r#" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{title}</dc:title>"#,
        "<dc:creator>{authors}</dc:creator><dc:language>{language}</dc:language></cp:coreProperties>",
    ), xml=XML, title=title, authors=authors, language=language);
    for (name, data) in [
        ("[Content_Types].xml", types.as_str()),
        ("_rels/.rels", root.as_str()),
        ("docProps/core.xml", metadata.as_str()),
        ("word/document.xml", document.main.as_str()),
        ("word/_rels/document.xml.rels", rels.as_str()),
        (
            "word/styles.xml",
            &styles(export.book.language.as_deref().unwrap_or("und")),
        ),
    ] {
        archive.start_file(name, options)?;
        archive.write_all(data.as_bytes())?;
    }
    if !export.lists.is_empty() {
        archive.start_file("word/numbering.xml", options)?;
        archive.write_all(numbering(export).as_bytes())?;
    }
    for (kind, body) in &document.notes {
        let tag = kind.tag();
        archive.start_file(format!("word/{tag}s.xml"), options)?;
        archive.write_all(note_part(*kind, body).as_bytes())?;
        if !shared.is_empty() {
            archive.start_file(format!("word/_rels/{tag}s.xml.rels"), options)?;
            write!(
                archive,
                r#"{XML}<Relationships xmlns="{PACKAGE_REL}">{shared}</Relationships>"#
            )?;
        }
    }
    for (i, image) in export.images.iter().enumerate() {
        archive.start_file(
            format!("word/media/image{}.{}", i + 1, image.extension),
            SimpleFileOptions::default(),
        )?;
        archive.write_all(&image.bytes)?;
        if let Some(svg) = &image.svg {
            archive.start_file(format!("word/media/vector{}.svg", i + 1), options)?;
            archive.write_all(svg)?;
        }
    }
    archive.finish()?;
    temp.persist(output)
        .with_context(|| format!("cannot write {}", output.display()))?;
    Ok(())
}
