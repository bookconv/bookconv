//! Write a `Publication` as an EPUB 3 file.

pub(crate) mod pages;
mod remote_fonts;

use crate::publication::{Publication, TocEntry};
use crate::util::{content_uuid, page_progression, utc_now_iso, xml_escape};
use anyhow::{Context, Result};
use std::io::Write;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub(crate) const MATHML: &str = "http://www.w3.org/1998/Math/MathML";
pub(crate) const XHTML: &str = "http://www.w3.org/1999/xhtml";

/// Preserve publisher content while imposing the XHTML and MathML content models.
pub(crate) fn repair_publisher_markup(
    node: roxmltree::Node<'_, '_>,
    prefix_len: usize,
    edits: &mut Vec<(Range<usize>, String)>,
) {
    let tag = node.tag_name();
    if tag.namespace().is_some_and(|ns| ns != XHTML && ns != MATHML) {
        return;
    }
    if tag.name() == "dl" && tag.namespace() != Some(MATHML) {
        if let Some(description) = node.first_element_child().filter(|child| {
            child.has_tag_name("dd") && child.tag_name().namespace() == tag.namespace()
        }) {
            // The list must begin with a term. Keep the original unlabelled
            // description without introducing text.
            let start = description.range().start - prefix_len;
            edits.push((start..start, r#"<dt hidden="hidden"></dt>"#.into()));
        }
    }
    if tag.name() != "math"
        || node.parent_element().is_some_and(|parent| parent.tag_name().namespace() == Some(MATHML))
    {
        return;
    }

    // MathML disallows these RDFa attributes. An XHTML wrapper preserves them.
    let mut rdfa = node.attributes().filter(|attr| {
        attr.namespace().is_none() && matches!(attr.name(), "about" | "typeof")
    }).peekable();
    if rdfa.peek().is_none() {
        return;
    }
    let source = node.document().input_text();
    let mut wrapper = String::from("<span");
    for attr in rdfa {
        let range = attr.range();
        wrapper.push(' ');
        wrapper.push_str(&source[range.clone()]);
        edits.push((range.start - prefix_len..range.end - prefix_len, String::new()));
    }
    let range = node.range();
    let start = range.start - prefix_len;
    let end = range.end - prefix_len;
    wrapper.push_str("><");
    edits.push((start..start + 1, wrapper));
    edits.push((end - 1..end, "></span>".into()));
}

pub(crate) fn content_properties(xhtml: &str) -> Vec<&'static str> {
    const SVG: &str = "http://www.w3.org/2000/svg";
    const OPS: &str = "http://www.idpf.org/2007/ops";
    if !xhtml.contains(MATHML) && !xhtml.contains(SVG) && !xhtml.contains("<script")
        && !(xhtml.contains(OPS) && xhtml.contains("switch"))
    {
        return Vec::new();
    }
    let Ok(document) = roxmltree::Document::parse_with_options(
        xhtml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    ) else {
        return Vec::new();
    };
    let mut mathml = false;
    let mut svg = false;
    let mut scripted = false;
    let mut switch = false;
    for node in document.descendants().filter(|node| node.is_element()) {
        match node.tag_name().namespace() {
            Some(MATHML) => mathml = true,
            Some(SVG) => svg = true,
            Some(OPS) if node.tag_name().name() == "switch" => switch = true,
            _ => scripted |= node.tag_name().name() == "script",
        }
    }
    let mut properties = Vec::new();
    if mathml {
        properties.push("mathml");
    }
    if scripted {
        properties.push("scripted");
    }
    if svg {
        properties.push("svg");
    }
    if switch {
        properties.push("switch");
    }
    properties
}

pub(crate) struct FixedLayout {
    pub rtl: bool,
    pub cover_page: usize,
    pub identifier_seed: String,
    pub credits: Vec<(&'static str, String)>,
}

pub fn write(book: &Publication, out: &Path) -> Result<()> {
    anyhow::ensure!(!book.parts.is_empty(), "the book has no readable content");
    let mut temp = crate::util::temporary_output(out)?;
    write_package(book, temp.as_file_mut(), None, |i, zip| {
        zip.write_all(&book.resources[i].data)?;
        Ok(())
    })?;
    temp.persist(out)
        .map_err(|error| error.error)
        .with_context(|| format!("cannot write {}", out.display()))?;
    Ok(())
}

pub(crate) fn write_package(
    book: &Publication,
    file: impl std::io::Seek + Write,
    layout: Option<&FixedLayout>,
    mut write_resource: impl FnMut(usize, &mut dyn Write) -> Result<()>,
) -> Result<()> {
    anyhow::ensure!(!book.parts.is_empty(), "the book has no readable content");
    let mut zip = ZipWriter::new(file);
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    zip.start_file("mimetype", stored)?;
    zip.write_all(b"application/epub+zip")?;
    zip.start_file("META-INF/container.xml", deflated)?;
    zip.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>
"#,
    )?;

    let uid = format!(
        "urn:uuid:{}",
        content_uuid(&[
            &book.title,
            layout.map_or(&book.parts[0].xhtml, |fixed| &fixed.identifier_seed)
        ])
    );
    let etitle = xml_escape(&book.title);
    let elang = xml_escape(&book.language);

    let mut opf = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\" xml:lang=\"{elang}\">\n\
<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
<dc:identifier id=\"uid\">{uid}</dc:identifier>\n\
<dc:title>{etitle}</dc:title>\n\
<dc:language>{elang}</dc:language>\n"
    );
    for a in &book.authors {
        opf.push_str(&format!("<dc:creator>{}</dc:creator>\n", xml_escape(a)));
    }
    if let Some(id) = &book.identifier {
        opf.push_str(&format!(
            "<dc:identifier>{}</dc:identifier>\n",
            xml_escape(id)
        ));
    }
    for (i, name) in book.metadata.translators.iter().enumerate() {
        let name = xml_escape(name);
        let id = format!("translator-{}", i + 1);
        opf.push_str(&format!(
            "<dc:contributor id=\"{id}\">{name}</dc:contributor>\n<meta refines=\"#{id}\" property=\"role\" scheme=\"marc:relators\">trl</meta>\n"
        ));
    }
    if let Some(fixed) = layout {
        opf.push_str("<meta property=\"rendition:layout\">pre-paginated</meta>\n<meta property=\"rendition:spread\">none</meta>\n");
        for (i, (role, name)) in fixed.credits.iter().enumerate() {
            let name = xml_escape(name);
            opf.push_str(&format!(
                "<dc:contributor id=\"credit-{i}\">{name}</dc:contributor>\n<meta refines=\"#credit-{i}\" property=\"role\" scheme=\"marc:relators\">{role}</meta>\n"
            ));
        }
    }
    for (tag, value) in [
        ("publisher", book.metadata.publisher.as_deref()),
        ("description", book.metadata.description.as_deref()),
    ] {
        if let Some(value) = value {
            opf.push_str(&format!("<dc:{tag}>{}</dc:{tag}>\n", xml_escape(value)));
        }
    }
    for subject in &book.metadata.subjects {
        opf.push_str(&format!(
            "<dc:subject>{}</dc:subject>\n",
            xml_escape(subject)
        ));
    }
    let overlays = &book.metadata.media_overlays;
    for item in &overlays.metadata {
        let refines = match item.refines {
            Some(i) => {
                anyhow::ensure!(i < overlays.documents.len(), "unknown EPUB media overlay");
                format!(" refines=\"#overlay{}\"", i + 1)
            }
            None => String::new(),
        };
        opf.push_str(&format!(
            "<meta property=\"{}\"{refines}>{}</meta>\n",
            xml_escape(&item.property),
            xml_escape(&item.value)
        ));
    }
    opf.push_str(&format!(
        "<meta property=\"dcterms:modified\">{}</meta>\n</metadata>\n<manifest>\n\
<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n\
<item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>\n",
        utc_now_iso()
    ));
    let mut external_fonts = remote_fonts::Fonts::new();
    let mut overlay_links = vec![None; book.parts.len()];
    for (i, overlay) in overlays.documents.iter().enumerate() {
        for &chapter in &overlay.chapters {
            let link = overlay_links.get_mut(chapter).context("unknown EPUB overlay chapter")?;
            anyhow::ensure!(link.replace(i + 1).is_none(), "duplicate EPUB chapter overlay");
        }
    }
    for (i, p) in book.parts.iter().enumerate() {
        let overlay = overlay_links[i]
            .map_or_else(String::new, |id| format!(" media-overlay=\"overlay{id}\""));
        let mut properties = content_properties(&p.xhtml);
        let fonts = remote_fonts::markup(&p.xhtml);
        if !fonts.is_empty() {
            properties.push("remote-resources");
            external_fonts.extend(fonts);
        }
        opf.push_str(&format!(
            "<item id=\"p{}\" href=\"{}\" media-type=\"application/xhtml+xml\"{overlay}{}/>\n",
            i + 1,
            xml_escape(&p.name),
            if properties.is_empty() {
                String::new()
            } else {
                format!(" properties=\"{}\"", properties.join(" "))
            }
        ));
    }
    for (i, s) in book.styles.iter().enumerate() {
        let fonts = match s.media_type {
            "text/css" => remote_fonts::css(&s.content),
            "image/svg+xml" => remote_fonts::markup(&s.content),
            _ => remote_fonts::Fonts::new(),
        };
        let properties = if fonts.is_empty() {
            ""
        } else {
            " properties=\"remote-resources\""
        };
        external_fonts.extend(fonts);
        opf.push_str(&format!(
            "<item id=\"s{}\" href=\"{}\" media-type=\"{}\"{properties}/>\n",
            i + 1,
            xml_escape(&s.name),
            s.media_type
        ));
    }
    for (i, r) in book.resources.iter().enumerate() {
        let mut properties = Vec::new();
        if r.cover {
            properties.push("cover-image");
        }
        if r.media_type == "image/svg+xml" {
            if let Ok(markup) = std::str::from_utf8(&r.data) {
                let fonts = remote_fonts::markup(markup);
                if !fonts.is_empty() {
                    properties.push("remote-resources");
                    external_fonts.extend(fonts);
                }
            }
        }
        opf.push_str(&format!(
            "<item id=\"r{}\" href=\"{}\" media-type=\"{}\"{}/>\n",
            i + 1,
            xml_escape(&r.name),
            r.media_type,
            if properties.is_empty() {
                String::new()
            } else {
                format!(" properties=\"{}\"", properties.join(" "))
            }
        ));
    }
    for (i, _) in overlays.documents.iter().enumerate() {
        let id = i + 1;
        opf.push_str(&format!(
            "<item id=\"overlay{id}\" href=\"overlay{id}.smil\" media-type=\"application/smil+xml\"/>\n"
        ));
    }
    for (i, (href, media_type)) in external_fonts.iter().enumerate() {
        opf.push_str(&format!(
            "<item id=\"remote-font{}\" href=\"{}\" media-type=\"{media_type}\"/>\n",
            i + 1,
            xml_escape(href),
        ));
    }
    let direction = layout
        .map(|fixed| if fixed.rtl { "rtl" } else { "ltr" })
        .or_else(|| book.metadata.page_progression.and_then(page_progression));
    opf.push_str("</manifest>\n<spine toc=\"ncx\"");
    if let Some(direction) = direction {
        opf.push_str(&format!(" page-progression-direction=\"{direction}\""));
    }
    opf.push_str(">\n");
    for i in 0..book.parts.len() {
        opf.push_str(&format!("<itemref idref=\"p{}\"/>\n", i + 1));
    }
    opf.push_str("</spine>\n</package>\n");
    zip.start_file("OEBPS/content.opf", deflated)?;
    zip.write_all(opf.as_bytes())?;

    let fallback = [TocEntry {
        label: book.title.clone(),
        href: book.parts[0].name.clone(),
        depth: 0,
    }];
    let toc: &[TocEntry] = if book.toc.is_empty() {
        &fallback
    } else {
        &book.toc
    };
    let mut nav = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE html>\n\
<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{elang}\">\n\
<head><meta charset=\"utf-8\"/><title>{etitle}</title></head>\n<body>\n\
<nav epub:type=\"toc\" id=\"toc\"><h1>Contents</h1><ol>\n"
    );
    let mut ncx = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\">\n\
<head><meta name=\"dtb:uid\" content=\"{uid}\"/></head>\n\
<docTitle><text>{etitle}</text></docTitle>\n<navMap>\n"
    );
    let mut open = 0;
    let mut play_order: HashMap<&str, usize> = HashMap::new();
    for (i, entry) in toc.iter().enumerate() {
        // A missing parent in a damaged index cannot create an empty navigation node.
        let depth = entry.depth.min(open);
        while open > depth + 1 {
            nav.push_str("</li></ol>\n");
            ncx.push_str("</navPoint>\n");
            open -= 1;
        }
        if open == depth + 1 {
            nav.push_str("</li>\n");
            ncx.push_str("</navPoint>\n");
        } else if open > 0 {
            nav.push_str("<ol>\n");
        }
        let (l, h) = (xml_escape(&entry.label), xml_escape(&entry.href));
        nav.push_str(&format!("<li><a href=\"{h}\">{l}</a>"));
        // NCX requires entries with the same target to share one playOrder.
        let next = play_order.len() + 1;
        let order = *play_order.entry(entry.href.as_str()).or_insert(next);
        ncx.push_str(&format!(
            "<navPoint id=\"n{0}\" playOrder=\"{3}\"><navLabel><text>{1}</text></navLabel>\
<content src=\"{2}\"/>\n",
            i + 1,
            l,
            h,
            order
        ));
        open = depth + 1;
    }
    while open > 1 {
        nav.push_str("</li></ol>\n");
        ncx.push_str("</navPoint>\n");
        open -= 1;
    }
    nav.push_str("</li>\n");
    ncx.push_str("</navPoint>\n");
    nav.push_str("</ol></nav>\n");
    let authored_pages = if layout.is_none() {
        pages::authored(&book.parts)
    } else {
        Vec::new()
    };
    let marked_pages = if layout.is_none() && authored_pages.is_empty() {
        book.parts.iter().map(|part| pages::collect(&part.name, &part.xhtml)).collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let page_links = authored_pages
        .iter()
        .chain(marked_pages.iter().flat_map(|part| &part.links));
    if page_links.clone().next().is_some() {
        nav.push_str("<nav epub:type=\"page-list\" hidden=\"\"><h2>Pages</h2><ol>\n");
        for (label, href) in page_links {
            nav.push_str(&format!(
                "<li><a href=\"{}\">{}</a></li>\n",
                xml_escape(href),
                xml_escape(label)
            ));
        }
        nav.push_str("</ol></nav>\n");
    }
    if let Some(fixed) = layout {
        nav.push_str("<nav epub:type=\"page-list\"><h2>Pages</h2><ol>\n");
        for (i, page) in book.parts.iter().enumerate() {
            let href = xml_escape(&page.name);
            nav.push_str(&format!("<li><a href=\"{href}\">{}</a></li>\n", i + 1));
        }
        let cover = xml_escape(&book.parts[fixed.cover_page].name);
        nav.push_str(&format!(
            "</ol></nav>\n<nav epub:type=\"landmarks\"><h2>Landmarks</h2><ol><li><a epub:type=\"cover\" href=\"{cover}\">Cover</a></li></ol></nav>\n"
        ));
    }
    nav.push_str("</body>\n</html>\n");
    ncx.push_str("</navMap>\n</ncx>\n");
    zip.start_file("OEBPS/nav.xhtml", deflated)?;
    zip.write_all(nav.as_bytes())?;
    zip.start_file("OEBPS/toc.ncx", deflated)?;
    zip.write_all(ncx.as_bytes())?;

    for (i, p) in book.parts.iter().enumerate() {
        zip.start_file(format!("OEBPS/{}", p.name), deflated)?;
        let xhtml = marked_pages.get(i).map_or(p.xhtml.as_str(), |part| &part.xhtml);
        zip.write_all(xhtml.as_bytes())?;
    }
    for s in &book.styles {
        zip.start_file(format!("OEBPS/{}", s.name), deflated)?;
        zip.write_all(s.content.as_bytes())?;
    }
    for (i, r) in book.resources.iter().enumerate() {
        zip.start_file(format!("OEBPS/{}", r.name), stored)?;
        write_resource(i, &mut zip)?;
    }
    for (i, overlay) in overlays.documents.iter().enumerate() {
        zip.start_file(format!("OEBPS/overlay{}.smil", i + 1), deflated)?;
        zip.write_all(overlay.smil.as_bytes())?;
    }
    zip.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use crate::publication::{Part, TocEntry};
    use std::io::Read;

    fn part(name: &str, body: &str) -> Part {
        Part {
            name: name.to_string(),
            xhtml: format!(
                "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>T</title></head><body>{body}</body></html>"
            ),
        }
    }

    #[test]
    fn declares_manifest_properties_and_shares_play_order_between_equal_targets() {
        let entry = |label: &str, href: &str, depth| TocEntry {
            label: label.to_string(),
            href: href.to_string(),
            depth,
        };
        let book = Publication {
            title: "T".to_string(),
            authors: Vec::new(),
            language: "en".to_string(),
            identifier: None,
            metadata: Default::default(),
            parts: vec![
                part("part0000.xhtml", "<p>plain &lt;math&gt; in text</p>"),
                part(
                    "part0001.xhtml",
                    "<p><math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mi>x</mi></math><svg xmlns=\"http://www.w3.org/2000/svg\"/></p><script>1</script>",
                ),
            ],
            styles: Vec::new(),
            resources: Vec::new(),
            // A group label and its first child point at the same place.
            toc: vec![
                entry("Group", "part0000.xhtml", 0),
                entry("First", "part0000.xhtml", 1),
                entry("Second", "part0001.xhtml", 1),
            ],
        };
        let path = std::env::temp_dir().join(format!("bookconv-epubwrite-{}.epub", std::process::id()));
        write(&book, &path).unwrap();
        let mut zip = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
        let mut read = |suffix: &str| {
            let name = zip.file_names().find(|n| n.ends_with(suffix)).unwrap().to_string();
            let mut text = String::new();
            zip.by_name(&name).unwrap().read_to_string(&mut text).unwrap();
            text
        };
        let opf = read(".opf");
        let item = |name: &str| {
            let at = opf.find(&format!("href=\"{name}\"")).unwrap();
            let start = opf[..at].rfind("<item").unwrap();
            opf[start..start + opf[start..].find("/>").unwrap()].to_string()
        };
        assert!(!item("part0000.xhtml").contains("properties"), "{opf}");
        assert!(item("part0001.xhtml").contains("properties=\"mathml scripted svg\""), "{opf}");
        let ncx = read(".ncx");
        let orders: Vec<&str> = ncx
            .split("playOrder=\"")
            .skip(1)
            .map(|rest| &rest[..rest.find('"').unwrap()])
            .collect();
        assert_eq!(orders, ["1", "1", "2"], "{ncx}");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn page_navigation_uses_labels_and_resolves_reading_order_targets() {
        let book = Publication {
            title: "With pages".into(),
            language: "en".into(),
            authors: Vec::new(),
            identifier: None,
            metadata: Default::default(),
            parts: vec![
                part("start.xhtml", r#"
                    <p id="bookconv-page-1">Before the first marker.
                    <span xmlns:e="http://www.idpf.org/2007/ops" e:type="pagebreak" id="p-iv" title="iv"/>
                    <span role="doc-pagebreak" aria-label="1 &amp; 2" title="ignored"/>
                    <span role="doc-pagebreak" id="unnamed"/>
                    <span role="doc-pagebreak" id="p%é"> 3 </span></p>
                "#),
                part("last.xhtml", r#"<p><span role="doc-pagebreak" title="4" id="p4"/></p>"#),
            ],
            resources: Vec::new(),
            styles: Vec::new(),
            toc: Vec::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pages.epub");
        write(&book, &path).unwrap();
        let mut archive = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
        let mut read = |name: &str| {
            let mut text = String::new();
            archive.by_name(name).unwrap().read_to_string(&mut text).unwrap();
            text
        };
        let nav = read("OEBPS/nav.xhtml");
        let tree = crate::epub::parse_xml(&nav).unwrap();
        let pages = tree
            .descendants()
            .find(|node| node.attribute(("http://www.idpf.org/2007/ops", "type")) == Some("page-list"))
            .unwrap();
        let links: Vec<_> = pages
            .descendants()
            .filter_map(|node| Some((node.text()?, node.attribute("href")?)))
            .collect();
        assert_eq!(links, [
            ("iv", "start.xhtml#p-iv"),
            ("1 & 2", "start.xhtml#bookconv-page-2"),
            ("3", "start.xhtml#p%25%C3%A9"),
            ("4", "last.xhtml#p4"),
        ]);
        let start = read("OEBPS/start.xhtml");
        assert!(start.contains(r#"<span id="bookconv-page-2" role="doc-pagebreak" aria-label="1 &amp; 2" title="ignored"/>"#));
        assert_eq!(read("OEBPS/last.xhtml"), book.parts[1].xhtml);
    }
}
