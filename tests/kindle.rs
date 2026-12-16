//! Builds a tiny old-format MOBI file in memory and converts it.

use bookconv::{convert_file, epub::Book, md2epub::Options, mobi};
use std::io::Read;
use std::path::PathBuf;

const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bookconv-kindle-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn put32(v: &mut [u8], o: usize, x: u32) {
    v[o..o + 4].copy_from_slice(&x.to_be_bytes());
}
fn put16(v: &mut [u8], o: usize, x: u16) {
    v[o..o + 2].copy_from_slice(&x.to_be_bytes());
}

/// A minimal uncompressed MOBI 6 book: one text record and one image.
fn build_mobi(text: &[u8], encryption: u16) -> Vec<u8> {
    build_mobi_with_images(text, encryption, &[PNG])
}

fn build_mobi_with_images(text: &[u8], encryption: u16, images: &[&[u8]]) -> Vec<u8> {
    let title = b"Tiny Book";
    let author = b"A. Writer";
    const HLEN: usize = 232;

    let mut exth = Vec::new();
    exth.extend_from_slice(b"EXTH");
    exth.extend_from_slice(&((12 + 8 + author.len()) as u32).to_be_bytes());
    exth.extend_from_slice(&1u32.to_be_bytes());
    exth.extend_from_slice(&100u32.to_be_bytes());
    exth.extend_from_slice(&((8 + author.len()) as u32).to_be_bytes());
    exth.extend_from_slice(author);

    let mut rec0 = vec![0u8; 16 + HLEN];
    put16(&mut rec0, 0, 1); // no compression
    put32(&mut rec0, 4, text.len() as u32);
    put16(&mut rec0, 8, 1); // one text record
    put16(&mut rec0, 10, 4096);
    put16(&mut rec0, 12, encryption);
    rec0[16..20].copy_from_slice(b"MOBI");
    put32(&mut rec0, 20, HLEN as u32);
    put32(&mut rec0, 24, 2);
    put32(&mut rec0, 28, 65001);
    put32(&mut rec0, 36, 6); // version
    for o in (0x28..0x50).step_by(4) {
        put32(&mut rec0, o, 0xffff_ffff);
    }
    put32(&mut rec0, 0x50, 2);
    put32(&mut rec0, 0x54, (16 + HLEN + exth.len()) as u32);
    put32(&mut rec0, 0x58, title.len() as u32);
    put32(&mut rec0, 0x5c, 9);
    put32(&mut rec0, 0x6c, 2); // first resource record
    put32(&mut rec0, 0x80, 0x40); // EXTH present
    put32(&mut rec0, 0xa8, 0xffff_ffff);
    put32(&mut rec0, 0xf4, 0xffff_ffff); // no NCX index
    rec0.extend_from_slice(&exth);
    rec0.extend_from_slice(title);

    let mut records: Vec<&[u8]> = vec![&rec0, text];
    records.extend_from_slice(images);
    let mut out = vec![0u8; 78];
    out[..9].copy_from_slice(b"Tiny_Book");
    out[60..68].copy_from_slice(b"BOOKMOBI");
    put16(&mut out, 76, records.len() as u16);
    let mut offset = 78 + 8 * records.len();
    for (i, r) in records.iter().enumerate() {
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&[0, 0, 0, i as u8]);
        offset += r.len();
    }
    for r in records {
        out.extend_from_slice(r);
    }
    out
}

fn sample_text() -> Vec<u8> {
    let head = "<html><head><guide></guide></head><body><p>Hello <a filepos=XXXXXXXXXX>jump</a> &amp; caf\u{e9}<br><font size=3>unclosed</p><mbp:pagebreak/>";
    let pos = head.len();
    let head = head.replace("XXXXXXXXXX", &format!("{pos:010}"));
    format!("{head}<h1>Two</h1><p><img recindex=\"00001\" hirecindex=\"00009\"></p></body></html>")
        .into_bytes()
}

fn read_zip(path: &std::path::Path, name: &str) -> String {
    let mut z = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut s = String::new();
    z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
    s
}

#[test]
fn old_mobi_to_epub() {
    let dir = tmp("mobi6");
    let src = dir.join("tiny.mobi");
    std::fs::write(&src, build_mobi(&sample_text(), 0)).unwrap();

    let info = mobi::info(&src).unwrap();
    assert_eq!(info.title, "Tiny Book");
    assert_eq!(info.authors, vec!["A. Writer".to_string()]);
    assert_eq!(info.kind, "MOBI (old format)");
    assert_eq!(info.images, 1);
    assert!(!info.drm);

    let epub = dir.join("tiny.epub");
    convert_file(&src, &epub, &Options::default()).unwrap();
    let book = Book::open(&epub).unwrap();
    assert_eq!(book.title.as_deref(), Some("Tiny Book"));
    assert_eq!(book.authors, vec!["A. Writer".to_string()]);
    assert_eq!(book.spine.len(), 2);
    assert_eq!(book.image_count(), 1);

    let p1 = read_zip(&epub, "OEBPS/part0001.xhtml");
    let p2 = read_zip(&epub, "OEBPS/part0002.xhtml");
    // The byte-offset link now points at the page and anchor it meant.
    let href = p1.split("href=\"").nth(2).unwrap().split('"').next().unwrap().to_string();
    assert!(href.starts_with("part0002.xhtml#filepos"), "{href}");
    let anchor = href.split('#').nth(1).unwrap();
    assert!(p2.contains(&format!("<span id=\"{anchor}\"></span><h1>Two</h1>")), "{p2}");
    // Tag soup became well-formed XHTML.
    assert!(p1.contains("<br/>") && p1.contains("caf\u{e9}") && p1.contains("&amp;"));
    // The obsolete <font size=3> became a styled span.
    assert!(p1.contains("<span style=\"font-size:medium\">unclosed</span>"), "{p1}");
    assert!(!p1.contains("<font") && !p1.contains("filepos="));
    assert!(p2.contains("src=\"images/img0001.png\"") && !p2.contains("recindex"));

    // Kindle straight to Markdown also works.
    let md = dir.join("tiny.md");
    convert_file(&src, &md, &Options::default()).unwrap();
    let text = std::fs::read_to_string(&md).unwrap();
    assert!(text.contains("# Two") && text.contains("Hello"), "{text}");
}

#[test]
fn mobi_binary_page_labels_point_into_valid_chapter_markup() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("pages.mobi");
    let epub = dir.path().join("pages.epub");
    let markup = "<html><body><p>Before café &amp; things</p><mbp:pagebreak/><ol><li>Second arrival</li> <li>Third arrival</li></ol></body></html>";
    let offsets = [
        markup.find('é').unwrap() + 1,
        markup.find("<mbp:pagebreak").unwrap(),
        markup.find(" <li>").unwrap(),
    ];
    let map = r#"{"pageMap":"(1,r,4),(2,a,10),(3,c,Appendix & Ω: A=B)"}"#;
    let mut record = vec![0; 20];
    record[..4].copy_from_slice(b"PAGE");
    for field in [1, map.len() as u16, offsets.len() as u16, 32] {
        record.extend_from_slice(&field.to_be_bytes());
    }
    record.extend_from_slice(map.as_bytes());
    for offset in offsets {
        record.extend_from_slice(&(offset as u32).to_be_bytes());
    }
    std::fs::write(&src, build_mobi_with_images(markup.as_bytes(), 0, &[PNG, b"PAGE", &record]))
        .unwrap();
    convert_file(&src, &epub, &Options::default()).unwrap();

    let nav = read_zip(&epub, "OEBPS/nav.xhtml");
    assert!(nav.contains(r#"epub:type="page-list""#), "{nav}");
    let p1 = read_zip(&epub, "OEBPS/part0001.xhtml");
    let p2 = read_zip(&epub, "OEBPS/part0002.xhtml");
    for (part, label, chapter, text) in [
        (1, "iv", &p1, "</span>é &amp; things"),
        (2, "10", &p2, "</span><ol>"),
        (2, "Appendix &amp; Ω: A=B", &p2, "</span>Third arrival"),
    ] {
        let link = format!("part{part:04}.xhtml#");
        let id = nav
            .split("href=\"")
            .filter_map(|entry| entry.strip_prefix(&link))
            .filter_map(|entry| entry.split_once("\">"))
            .find_map(|(id, title)| title.starts_with(&format!("{label}</a>")).then_some(id))
            .unwrap_or_else(|| panic!("Missing {label} in {nav}"));
        let (_, marker) = chapter
            .split_once(&format!("id=\"{id}\""))
            .unwrap_or_else(|| panic!("Missing {id} in {chapter}"));
        assert!(marker.split_once('>').unwrap().1.starts_with(text), "{chapter}");
    }
}

#[test]
fn bitmap_artwork_is_losslessly_packaged_as_png() {
    let dir = tempfile::tempdir().unwrap();
    let mobi = dir.path().join("bitmap.mobi");
    let epub = dir.path().join("bitmap.epub");
    let markdown = dir.path().join("bitmap.md");
    let original = image::RgbImage::from_raw(2, 2, vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0]).unwrap();
    let mut bmp = Vec::new();
    image::codecs::bmp::BmpEncoder::new(&mut bmp)
        .encode(original.as_raw(), 2, 2, image::ExtendedColorType::Rgb8)
        .unwrap();
    // An oversized header is ignored without losing the following native image slot.
    let mut oversized = bmp.clone();
    oversized[18..22].copy_from_slice(&8192_i32.to_le_bytes());
    oversized[22..26].copy_from_slice(&8192_i32.to_le_bytes());
    let text = br#"<html><body><p>Pictures</p><img recindex="1"><img recindex="2"><img recindex="3"></body></html>"#;
    std::fs::write(&mobi, build_mobi_with_images(text, 0, &[&bmp, &oversized, PNG])).unwrap();

    convert_file(&mobi, &epub, &Options::default()).unwrap();
    let opf = read_zip(&epub, "OEBPS/content.opf");
    assert!(!opf.contains("image/bmp") && !opf.contains("img0002"));
    let page = read_zip(&epub, "OEBPS/part0001.xhtml");
    assert!(page.contains("src=\"images/img0001.png\""));
    assert!(page.contains("src=\"images/img0003.png\"") && !page.contains("img0002"));

    let mut zip = zip::ZipArchive::new(std::fs::File::open(epub).unwrap()).unwrap();
    let read_image = |zip: &mut zip::ZipArchive<_>, name| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let converted = read_image(&mut zip, "OEBPS/images/img0001.png");
    let decoded = image::load_from_memory_with_format(&converted, image::ImageFormat::Png).unwrap();
    assert_eq!(decoded.to_rgb8(), original);
    assert_eq!(read_image(&mut zip, "OEBPS/images/img0003.png"), PNG);

    convert_file(&mobi, &markdown, &Options::default()).unwrap();
    let text = std::fs::read_to_string(markdown).unwrap();
    assert!(text.contains(".png") && !text.contains(".bmp"));
}

#[test]
fn drm_and_garbage_are_refused_clearly() {
    let dir = tmp("refuse");
    let drm = dir.join("locked.azw");
    std::fs::write(&drm, build_mobi(&sample_text(), 2)).unwrap();
    let err = format!("{:#}", convert_file(&drm, &dir.join("x.epub"), &Options::default()).err().unwrap());
    assert!(err.contains("DRM-protected"), "{err}");
    assert!(mobi::info(&drm).unwrap().drm);

    let bad = dir.join("bad.mobi");
    std::fs::write(&bad, vec![7u8; 500]).unwrap();
    let err = format!("{:#}", mobi::read(&bad).err().unwrap());
    assert!(err.contains("not a Kindle book"), "{err}");

    // Truncating a real file anywhere must give an error or a book, never a crash.
    let good = build_mobi(&sample_text(), 0);
    for cut in (0..good.len()).step_by(7) {
        let p = dir.join("cut.mobi");
        std::fs::write(&p, &good[..cut]).unwrap();
        let _ = mobi::read(&p);
    }

    let err = format!("{:#}", convert_file(&dir.join("a.epub"), &dir.join("a.azw"), &Options::default()).err().unwrap());
    assert!(err.contains("not supported yet"), "{err}");
}

/// An old PalmDoc file: no MOBI header, just a 16-byte text header and text records.
fn build_palmdoc(text: &[u8], encryption: u16) -> Vec<u8> {
    let mut rec0 = vec![0u8; 16];
    put16(&mut rec0, 0, 1); // no compression
    put32(&mut rec0, 4, text.len() as u32);
    put16(&mut rec0, 8, 1);
    put16(&mut rec0, 10, 4096);
    put16(&mut rec0, 12, encryption);
    if encryption != 0 {
        // Old Mobipocket files with DRM carry a longer first record than plain PalmDoc.
        rec0.resize(65, 0);
    }
    let records: Vec<&[u8]> = vec![&rec0, text];
    let mut out = vec![0u8; 78];
    out[..8].copy_from_slice(b"Old_Text");
    out[60..68].copy_from_slice(b"TEXtREAd");
    put16(&mut out, 76, records.len() as u16);
    let mut offset = 78 + 8 * records.len();
    for (i, r) in records.iter().enumerate() {
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&[0, 0, 0, i as u8]);
        offset += r.len();
    }
    for r in records {
        out.extend_from_slice(r);
    }
    out
}

#[test]
fn palmdoc_text_converts_and_its_drm_variant_is_refused() {
    let dir = tmp("palmdoc");
    let src = dir.join("old.prc");
    std::fs::write(&src, build_palmdoc(b"First line & more\r\n\r\nSecond <line>\n", 0)).unwrap();
    let info = mobi::info(&src).unwrap();
    assert_eq!(info.title, "Old Text");
    assert_eq!(info.kind, "PalmDoc (old Mobipocket)");
    assert!(!info.drm);

    let epub = dir.join("old.epub");
    convert_file(&src, &epub, &Options::default()).unwrap();
    let page = read_zip(&epub, "OEBPS/part0001.xhtml");
    assert!(page.contains("<p>First line &amp; more</p>"), "{page}");
    assert!(page.contains("<p>Second &lt;line&gt;</p>"), "{page}");

    let pdb = dir.join("old.pdb");
    std::fs::copy(&src, &pdb).unwrap();
    let markdown = dir.join("old.md");
    convert_file(&pdb, &markdown, &Options::default()).unwrap();
    assert!(std::fs::read_to_string(markdown).unwrap().contains("First line"));

    let locked = dir.join("locked.prc");
    std::fs::write(&locked, build_palmdoc(b"\x99\xa0 scrambled", 1)).unwrap();
    assert!(mobi::info(&locked).unwrap().drm);
    let err = format!("{:#}", mobi::read(&locked).err().unwrap());
    assert!(err.contains("DRM-protected"), "{err}");
}

#[test]
fn legacy_markup_becomes_valid_modern_markup() {
    let dir = tmp("legacy");
    let text = b"<html><body><metadata><dc-metadata>junk</dc-metadata></metadata>\
<center>Mid</center><p align=\"right\" width=\"2em\" onclick=\"x()\">P</p>\
<ul><li value=\"3\">item</li></ul><a href=\"missing.html\">gone</a>\
<blink>kept text</blink></body></html>";
    let src = dir.join("legacy.mobi");
    std::fs::write(&src, build_mobi(text, 0)).unwrap();
    let epub = dir.join("legacy.epub");
    convert_file(&src, &epub, &Options::default()).unwrap();
    let p = read_zip(&epub, "OEBPS/part0001.xhtml");
    assert!(!p.contains("junk") && !p.contains("metadata>"), "{p}");
    assert!(p.contains("<div style=\"text-align:center\">Mid</div>"), "{p}");
    assert!(p.contains("<p style=\"text-align:right;text-indent:2em\">P</p>"), "{p}");
    assert!(p.contains("<li>item</li>"), "{p}");
    assert!(p.contains("<a>gone</a>") && !p.contains("missing.html"), "{p}");
    assert!(p.contains("kept text") && !p.contains("<blink"), "{p}");
}

/// A permanent stress test: thousands of damaged copies of a valid book must
/// each give a clean error or a book, never a panic.
#[test]
fn damaged_files_never_panic() {
    let dir = tmp("stress");
    let good = build_mobi(&sample_text(), 0);
    let edges = [0u32, 1, 0x7f, 0xff, 0x7fff, 0xffff, 0x10000, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff];
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let path = dir.join("m.mobi");
    for _ in 0..3000 {
        let mut m = good.clone();
        for _ in 0..(1 + next() % 4) {
            let at = (next() as usize) % (m.len() - 4);
            match next() % 3 {
                0 => m[at] = next() as u8,
                1 => m[at..at + 4].copy_from_slice(&edges[(next() % 10) as usize].to_be_bytes()),
                _ => m.truncate(at.max(1)),
            }
            if m.len() < 8 {
                break;
            }
        }
        std::fs::write(&path, &m).unwrap();
        let _ = mobi::read(&path);
        let _ = mobi::info(&path);
    }
}

fn convert_text(name: &str, text: &[u8]) -> (PathBuf, String) {
    let dir = tmp(name);
    let src = dir.join("book.mobi");
    std::fs::write(&src, build_mobi(text, 0)).unwrap();
    let epub = dir.join("book.epub");
    convert_file(&src, &epub, &Options::default()).unwrap();
    let page = read_zip(&epub, "OEBPS/part0001.xhtml");
    (epub, page)
}

#[test]
fn prose_that_mentions_markup_is_left_alone() {
    // A book about HTML: the text itself contains href="..." and src="...".
    let (_, p) = convert_text(
        "prose",
        b"<html><body><p>Write &lt;a href=\"page.html\"&gt;x&lt;/a&gt; and set href=\"other.html\" \
too, or &lt;img src=\"\"&gt;. See href=\"#filepos12\".</p></body></html>",
    );
    assert!(p.contains("href=&quot;page.html&quot;"), "{p}");
    assert!(p.contains("set href=&quot;other.html&quot; too"), "{p}");
    assert!(p.contains("&lt;img src=&quot;&quot;&gt;"), "{p}");
    assert!(p.contains("See href=&quot;#filepos12&quot;."), "{p}");
}

#[test]
fn only_safe_links_and_resolved_images_survive() {
    let (_, p) = convert_text(
        "links",
        b"<html><body><p><a href=\"javascript:alert(1)\">js</a> <a href=\"part2.html\">file</a> \
<a href=\"HTTPS://example.org/x\">web</a> <a href=\"mailto:a@b.c\">mail</a></p>\
<p><img recindex=\"1\" data-src=\"x.jpg\"><img src=\"images/cover.jpg\" recindex=\"00001\">\
<img alt=\"no source\"><img src=\"images/ghost.jpg\"><img recindex=\"99\"></p></body></html>",
    );
    assert!(p.contains("<a>js</a>") && p.contains("<a>file</a>"), "{p}");
    assert!(p.contains("<a href=\"HTTPS://example.org/x\">web</a>"), "{p}");
    assert!(p.contains("<a href=\"mailto:a@b.c\">mail</a>"), "{p}");
    // Two images resolve to the one real resource; the three unresolvable ones are gone.
    assert_eq!(p.matches("<img").count(), 2, "{p}");
    assert_eq!(p.matches("src=\"images/img0001.png\"").count(), 2, "{p}");
    assert!(!p.contains("cover.jpg") && !p.contains("ghost") && !p.contains("no source"), "{p}");
    assert!(!p.contains("data-bookconv-src"), "{p}");
}

#[test]
fn unknown_containers_keep_their_text_and_spacing() {
    let (_, p) = convert_text(
        "unwrap",
        b"<html><body><p>a<noscript>fallback</noscript>b<object>alt text</object>c\
<textarea>ta text</textarea>d<blink>in</blink>line</p></body></html>",
    );
    for needle in ["a fallback b", "alt text", "ta text", "inline"] {
        assert!(p.contains(needle), "missing {needle:?} in {p}");
    }
}

#[test]
fn a_book_with_many_short_chapters_is_not_merged() {
    let mut text = String::from("<html><body>");
    for i in 0..600 {
        text.push_str(&format!("<h2>Chapter {i}</h2><p>Short.</p><mbp:pagebreak/>"));
    }
    text.push_str("</body></html>");
    let (epub, _) = convert_text("chapters", text.as_bytes());
    assert_eq!(Book::open(&epub).unwrap().spine.len(), 600);
}

#[test]
fn palmdoc_reading_position_is_not_mistaken_for_drm() {
    let dir = tmp("position");
    // A true 16-byte PalmDoc header stores the reading position at offset 12.
    let mut file = build_palmdoc(b"Line one\nLine two mentions <br> and <p> in passing\n", 0);
    let rec0 = 78 + 8 * 2;
    file[rec0 + 12..rec0 + 16].copy_from_slice(&70_000u32.to_be_bytes());
    let src = dir.join("pos.prc");
    std::fs::write(&src, &file).unwrap();
    assert!(!mobi::info(&src).unwrap().drm);
    let epub = dir.join("pos.epub");
    convert_file(&src, &epub, &Options::default()).unwrap();
    let page = read_zip(&epub, "OEBPS/part0001.xhtml");
    // Still plain text: one paragraph per line, tags shown as text.
    assert!(page.contains("<p>Line one</p>"), "{page}");
    assert!(page.contains("<p>Line two mentions &lt;br&gt; and &lt;p&gt; in passing</p>"), "{page}");
}

#[test]
fn text_wrapped_by_an_unclosed_metadata_tag_is_kept() {
    // Old Mobipocket files embed OPF metadata; the outer tag can be left open,
    // so the parser nests the whole book inside it.
    let (_, p) = convert_text(
        "metadata",
        b"<html><body><metadata><dc-metadata>Title Junk</dc-metadata></metadata>\
<metadata href=\"x.htm\"><h1>Real heading</h1><p>Real text.</p></body></html>",
    );
    assert!(p.contains("<h1>Real heading</h1>") && p.contains("<p>Real text.</p>"), "{p}");
    assert!(!p.contains("Title Junk") && !p.contains("<metadata"), "{p}");
}

#[test]
fn a_dictionary_sized_book_is_grouped_and_its_links_still_resolve() {
    // 2,100 one-line entries, each ending in a page break, with a link from
    // the first entry to entry 2000.
    let mut text = String::from("<html><body><p><a filepos=XXXXXXXXXX>jump</a></p><mbp:pagebreak/>");
    let mut target = 0;
    for i in 0..2100 {
        if i == 2000 {
            target = text.len();
        }
        text.push_str(&format!("<h3>Entry {i}</h3><p>Definition {i}.</p><mbp:pagebreak/>"));
    }
    text.push_str("</body></html>");
    let text = text.replace("XXXXXXXXXX", &format!("{target:010}"));
    let (epub, first) = convert_text("grouped", text.as_bytes());

    let files = Book::open(&epub).unwrap().spine.len();
    assert!(files > 1 && files < 60, "{files} files");
    let href = first.split("href=\"").nth(2).unwrap().split('"').next().unwrap().to_string();
    let (file, anchor) = href.split_once('#').expect("link has no anchor");
    let page = read_zip(&epub, &format!("OEBPS/{file}"));
    assert!(page.contains(&format!("<span id=\"{anchor}\"></span><h3>Entry 2000</h3>")), "{href}");
    // Every entry and every page break is still there.
    let mut entries = 0;
    let mut breaks = 0;
    for i in 1..=files {
        let p = read_zip(&epub, &format!("OEBPS/part{i:04}.xhtml"));
        entries += p.matches("<h3>Entry ").count();
        breaks += p.matches("page-break-before:always").count();
    }
    assert_eq!(entries, 2100);
    assert_eq!(breaks + files, 2101);
}

/// Text of a two-page book where the first page links to `filepos` = the
/// byte offset of `marker` in the text.
fn with_link_to(template: &str, marker: &str) -> Vec<u8> {
    let pos = template.find(marker).expect("marker missing");
    template.replace("XXXXXXXXXX", &format!("{pos:010}")).into_bytes()
}

#[test]
fn a_target_at_the_end_of_a_page_opens_the_next_page() {
    // The link points at the spacing just before the page break, as real files do.
    let text = with_link_to(
        "<html><body><p>Contents: <a filepos=XXXXXXXXXX>Chapter Two</a></p><p>End of one.</p>\
<br><br><hr><mbp:pagebreak/><h1>Chapter Two</h1><p>Text.</p></body></html>",
        "<br><br><hr>",
    );
    let (epub, p1) = convert_text("trailing", &text);
    let href = p1.split("href=\"").nth(2).unwrap().split('"').next().unwrap().to_string();
    assert!(href.starts_with("part0002.xhtml#filepos"), "{href}");
    let anchor = href.split('#').nth(1).unwrap();
    let p2 = read_zip(&epub, "OEBPS/part0002.xhtml");
    assert!(p2.contains(&format!("<span id=\"{anchor}\"></span><h1>Chapter Two</h1>")), "{p2}");
    assert!(!p1.contains(&format!("id=\"{anchor}\"")), "{p1}");
}

#[test]
fn prose_containing_filepos_or_recindex_is_untouched() {
    let (_, p) = convert_text(
        "markers",
        b"<html><body><p>Use filepos=300 and recindex=1 in your markup.</p>\
<p><img recindex=\"1\"></p></body></html>",
    );
    assert!(p.contains("Use filepos=300 and recindex=1 in your markup."), "{p}");
    // An unresolvable position attribute is dropped, not written into the page.
    let (_, p2) = convert_text(
        "placeholder",
        b"<html><body><p><a href=\"https://example.org/\" filepos=XXXXXXXXXX>site</a></p></body></html>",
    );
    assert!(p2.contains("<a href=\"https://example.org/\">site</a>"), "{p2}");
    assert!(p.contains("src=\"images/img0001.png\""), "{p}");
}

#[test]
fn a_book_cannot_point_an_image_outside_itself() {
    let (_, p) = convert_text(
        "inject",
        b"<html><body><p><img data-bookconv-src=\"http://evil.example/t.png?id=1\">\
<img data-bookconv-src=\"../../etc/passwd\"><img data-bookconv-src=\"images/../x.png\">\
<img data-bookconv-src=\"http://evil.example/t.png\" recindex=\"1\"></p></body></html>",
    );
    assert!(!p.contains("evil.example") && !p.contains("passwd") && !p.contains(".."), "{p}");
    // The last image has a real resource; it resolves to that and nothing else.
    assert_eq!(p.matches("<img").count(), 1, "{p}");
    assert!(p.contains("<img src=\"images/img0001.png\"/>"), "{p}");
}

#[test]
fn links_survive_in_their_less_common_forms() {
    let text = with_link_to(
        "<html><body><p><a href=\"stale.html#x\" filepos=XXXXXXXXXX>first</a> \
<a href=\"#named\">by name</a> <a href=\"//example.org/a\">relative scheme</a> \
<a href=\"www.example.org\">bare</a> <a href=\"#nowhere\">dangling</a></p>\
<mbp:pagebreak/><h1>Two</h1><p><a name=\"named\"></a>Target.</p>\
<p id=\"dup\">one</p><p id=\"dup\">two</p><p id=\"has space\">three</p></body></html>",
        "<h1>Two</h1>",
    );
    let (epub, p1) = convert_text("linkforms", &text);
    let p2 = read_zip(&epub, "OEBPS/part0002.xhtml");
    // `filepos` wins over a stale file name written before it.
    assert!(p1.contains("href=\"part0002.xhtml#filepos") && !p1.contains("stale.html"), "{p1}");
    // A link to a named anchor on another page follows it there.
    assert!(p1.contains("<a href=\"part0002.xhtml#named\">by name</a>"), "{p1}");
    assert!(p2.contains("id=\"named\""), "{p2}");
    assert!(p1.contains("href=\"https://example.org/a\""), "{p1}");
    assert!(p1.contains("href=\"http://www.example.org\""), "{p1}");
    // A link to an id that does not exist stops being a link but keeps its text.
    assert!(p1.contains("<a>dangling</a>"), "{p1}");
    // Repeated ids keep the first; ids cannot contain spaces.
    assert_eq!(p2.matches("id=\"dup\"").count(), 1, "{p2}");
    assert!(p2.contains("id=\"has_space\""), "{p2}");
}

#[test]
fn an_unclosed_guide_does_not_swallow_the_book() {
    let mut text = String::from("<html><body><guide><reference type=\"toc\" title=\"Contents\">");
    for i in 0..200 {
        text.push_str(&format!("<p>Paragraph number {i} of the real book text.</p>"));
    }
    text.push_str("</body></html>");
    let (_, p) = convert_text("guide", text.as_bytes());
    assert!(p.contains("Paragraph number 0 of") && p.contains("Paragraph number 199 of"), "{}", &p[..p.len().min(600)]);
}

#[test]
fn tag_soup_with_many_unclosed_formatting_tags_stays_fast() {
    // Without a nesting cap the parser re-opens every unclosed tag around each
    // paragraph: 400 x 2,000 here, which took many seconds and hundreds of MB.
    let mut text = String::from("<html><body>");
    for i in 0..400 {
        text.push_str(&format!("<font size={}>", i % 7 + 1));
    }
    for i in 0..2000 {
        text.push_str(&format!("<p>para {i}"));
    }
    text.push_str("</body></html>");
    let start = std::time::Instant::now();
    let (_, p) = convert_text("soup", text.as_bytes());
    assert!(start.elapsed().as_secs() < 20, "took {:?}", start.elapsed());
    assert!(p.contains("para 0") && p.contains("para 1999"));

    // One tag with tens of thousands of attributes is dropped, not parsed.
    let mut text = String::from("<html><body><p ");
    for i in 0..40_000 {
        text.push_str(&format!("a{i}=\"1\" "));
    }
    text.push_str(">after</p><p>kept</p></body></html>");
    let start = std::time::Instant::now();
    let (_, p) = convert_text("attrs", text.as_bytes());
    assert!(start.elapsed().as_secs() < 20, "took {:?}", start.elapsed());
    assert!(p.contains("after") && p.contains("<p>kept</p>"), "{p}");
}
