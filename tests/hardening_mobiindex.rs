//! Hostile and damaged Kindle index tables (skeleton, fragment, contents).
//!
//! Every book here is written by the AZW3 exporter and then has one index
//! replaced, so each test changes exactly the table it is about.

use bookconv::{convert_file, md2epub::Options, mobi, publication::Publication};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use zip::{write::SimpleFileOptions, ZipWriter};

const NCX: usize = 0xf4;
const FRAGMENT: usize = 0xf8;
const SKELETON: usize = 0xfc;

/// A three-chapter EPUB. Chapter one has an id in its head, chapter two links
/// to chapter one and carries `second` in its body.
fn epub(path: &Path, second: &str) {
    let mut zip = ZipWriter::new(std::fs::File::create(path).unwrap());
    let opts = SimpleFileOptions::default();
    let chapter = |head: &str, body: &str| {
        format!(r#"<html xmlns="http://www.w3.org/1999/xhtml"><head>{head}</head><body>{body}</body></html>"#)
    };
    let files = [
        ("mimetype", "application/epub+zip".to_string()),
        ("META-INF/container.xml", r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#.to_string()),
        ("book.opf", r#"<package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/" version="3.0" unique-identifier="id"><metadata><dc:title>Index tables</dc:title><dc:language>en</dc:language><dc:identifier id="id">urn:bookconv:hardening-mobiindex</dc:identifier><meta property="dcterms:modified">2026-01-01T00:00:00Z</meta></metadata><manifest><item id="one" href="one.xhtml" media-type="application/xhtml+xml"/><item id="two" href="two.xhtml" media-type="application/xhtml+xml"/><item id="three" href="three.xhtml" media-type="application/xhtml+xml"/><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/></manifest><spine><itemref idref="one"/><itemref idref="two"/><itemref idref="three"/></spine></package>"#.to_string()),
        ("one.xhtml", chapter(r#"<title id="head-id">One</title>"#, "<h1>One</h1><p>First text.</p>")),
        ("two.xhtml", chapter("<title>Two</title>", &format!(r#"<h1>Two</h1><p><a href="one.xhtml">Back</a></p>{second}"#))),
        ("three.xhtml", chapter("<title>Three</title>", "<h1>Three</h1><p>Third text.</p>")),
        ("nav.xhtml", r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><ol><li><a href="one.xhtml">One</a></li><li><a href="two.xhtml">Two</a></li><li><a href="three.xhtml">Three</a></li></ol></nav></body></html>"#.to_string()),
    ];
    for (name, text) in files {
        zip.start_file(name, opts).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

fn u32at(bytes: &[u8], at: usize) -> usize {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

fn put32(bytes: &mut [u8], at: usize, value: usize) {
    bytes[at..at + 4].copy_from_slice(&(value as u32).to_be_bytes());
}

/// Forward variable-width integer, as index tables store numbers.
fn vwi(mut value: u64) -> Vec<u8> {
    let mut out = vec![(value & 0x7f) as u8 | 0x80];
    value >>= 7;
    while value != 0 {
        out.insert(0, (value & 0x7f) as u8);
        value >>= 7;
    }
    out
}

type Table = Vec<(u8, u8, u8, u8)>;

/// One index entry holding `tags`, encoded for the index's tag table.
fn entry(table: &Table, text: &[u8], tags: &[(u8, &[u64])]) -> Vec<u8> {
    let mut control = 0u8;
    let mut values = Vec::new();
    for &(tag, per_entry, mask, end) in table {
        let Some((_, list)) = tags.iter().find(|(t, _)| *t == tag && end != 1) else {
            continue;
        };
        if mask.count_ones() == 1 {
            assert_eq!(list.len(), per_entry as usize);
            control |= mask;
        } else {
            control |= ((list.len() / per_entry as usize) as u8) << mask.trailing_zeros() & mask;
        }
        for &value in *list {
            values.extend(vwi(value));
        }
    }
    let mut out = vec![text.len() as u8];
    out.extend_from_slice(text);
    out.push(control);
    out.extend(values);
    out
}

/// An index data record. `slots` replaces the entry offsets in its IDXT table.
fn data_record(entries: &[Vec<u8>], slots: Option<Vec<usize>>) -> Vec<u8> {
    let mut body = Vec::new();
    let mut offsets = Vec::new();
    for entry in entries {
        offsets.push(192 + body.len());
        body.extend_from_slice(entry);
    }
    while body.len() % 4 != 0 {
        body.push(0);
    }
    let offsets = slots.unwrap_or(offsets);
    let mut record = vec![0u8; 192];
    record[..4].copy_from_slice(b"INDX");
    put32(&mut record, 4, 192);
    put32(&mut record, 20, 192 + body.len());
    put32(&mut record, 24, offsets.len());
    record.extend(body);
    record.extend_from_slice(b"IDXT");
    for offset in offsets {
        record.extend_from_slice(&(offset as u16).to_be_bytes());
    }
    record
}

fn records_of(entries: &[Vec<u8>]) -> Vec<Vec<u8>> {
    entries.chunks(4000).map(|chunk| data_record(chunk, None)).collect()
}

/// The records of a Kindle file, so one of them can be replaced.
struct Book {
    head: Vec<u8>,
    info: Vec<[u8; 4]>,
    records: Vec<Vec<u8>>,
    dir: tempfile::TempDir,
}

impl Book {
    /// The fixture exported to AZW3.
    fn new(second: &str) -> Book {
        let dir = tempfile::tempdir().unwrap();
        let (source, azw3) = (dir.path().join("book.epub"), dir.path().join("book.azw3"));
        epub(&source, second);
        convert_file(&source, &azw3, &Options::default()).unwrap();
        let bytes = std::fs::read(&azw3).unwrap();
        let count = u16::from_be_bytes(bytes[76..78].try_into().unwrap()) as usize;
        let offset = |i: usize| if i < count { u32at(&bytes, 78 + 8 * i) } else { bytes.len() };
        Book {
            head: bytes[..76].to_vec(),
            info: (0..count).map(|i| bytes[82 + 8 * i..86 + 8 * i].try_into().unwrap()).collect(),
            records: (0..count).map(|i| bytes[offset(i)..offset(i + 1)].to_vec()).collect(),
            dir,
        }
    }

    /// Record number, tag table, data record count and label record count of an index.
    fn index(&self, field: usize) -> (usize, Table, usize, usize) {
        let at = u32at(&self.records[0], field);
        let main = &self.records[at];
        assert_eq!(&main[..4], b"INDX");
        let tagx = u32at(main, 4);
        assert_eq!(&main[tagx..tagx + 4], b"TAGX");
        let table = (12..u32at(main, tagx + 4))
            .step_by(4)
            .map(|i| (main[tagx + i], main[tagx + i + 1], main[tagx + i + 2], main[tagx + i + 3]))
            .collect();
        (at, table, u32at(main, 24), u32at(main, 52))
    }

    fn table(&self, field: usize) -> Table {
        self.index(field).1
    }

    /// Offsets of the contents labels, in the order the exporter wrote them.
    fn labels(&self) -> Vec<u64> {
        let (at, _, count, _) = self.index(NCX);
        let ctoc = &self.records[at + count + 1];
        let mut offsets = Vec::new();
        let mut offset = 0;
        while ctoc.get(offset).is_some_and(|&length| length > 0x80) {
            offsets.push(offset as u64);
            offset += 1 + (ctoc[offset] & 0x7f) as usize;
        }
        offsets
    }

    /// Append a copy of an index with new data records and point the header at it.
    fn replace(&mut self, field: usize, data: Vec<Vec<u8>>, patch: impl FnOnce(&mut Vec<u8>)) {
        let (at, _, count, labels) = self.index(field);
        let mut main = self.records[at].clone();
        put32(&mut main, 24, data.len());
        patch(&mut main);
        let ctoc = self.records[at + count + 1..at + count + 1 + labels].to_vec();
        let first = self.records.len();
        self.records.push(main);
        self.records.extend(data);
        self.records.extend(ctoc);
        self.info.resize(self.records.len(), self.info[at]);
        put32(&mut self.records[0], field, first);
    }

    /// Put `markup` where the book text has `filler`, storing the text uncompressed.
    fn replace_text(&mut self, filler: &[u8], markup: &[u8]) {
        assert_eq!(filler.len(), markup.len());
        let header = &self.records[0];
        assert_eq!(header[..2], [0, 2], "the exporter writes PalmDOC text");
        let count = u16::from_be_bytes(header[8..10].try_into().unwrap()) as usize;
        let mut text = Vec::new();
        for record in &self.records[1..=count] {
            let trailing = (record[record.len() - 1] & 3) as usize + 1;
            let record = &record[..record.len() - trailing];
            let mut i = 0;
            while i < record.len() {
                let byte = record[i] as usize;
                i += 1;
                match byte {
                    1..=8 => {
                        text.extend_from_slice(&record[i..i + byte]);
                        i += byte;
                    }
                    0x80..=0xbf => {
                        let pair = byte << 8 | record[i] as usize;
                        i += 1;
                        for _ in 0..(pair & 7) + 3 {
                            text.push(text[text.len() - (pair >> 3 & 0x7ff)]);
                        }
                    }
                    0xc0..=0xff => text.extend([b' ', (byte ^ 0x80) as u8]),
                    _ => text.push(byte as u8),
                }
            }
        }
        let at = text.windows(filler.len()).position(|window| window == filler).unwrap();
        text[at..at + filler.len()].copy_from_slice(markup);
        self.records[0][..2].copy_from_slice(&[0, 1]);
        for (record, chunk) in self.records[1..=count].iter_mut().zip(text.chunks(4096)) {
            *record = [chunk, &[0]].concat();
        }
    }

    fn write(&self) -> PathBuf {
        let mut out = self.head.clone();
        out.extend_from_slice(&(self.records.len() as u16).to_be_bytes());
        let mut offset = 78 + 8 * self.records.len() + 2;
        for (record, info) in self.records.iter().zip(&self.info) {
            out.extend_from_slice(&(offset as u32).to_be_bytes());
            out.extend_from_slice(info);
            offset += record.len();
        }
        out.extend_from_slice(&[0, 0]);
        for record in &self.records {
            out.extend_from_slice(record);
        }
        let path = self.dir.path().join("crafted.azw3");
        std::fs::write(&path, out).unwrap();
        path
    }

    fn read(&self) -> anyhow::Result<Publication> {
        mobi::read(&self.write())
    }

    fn error(&self) -> String {
        match self.read() {
            Ok(book) => panic!(
                "a corrupt book was read as {} parts and {} contents entries",
                book.parts.len(),
                book.toc.len()
            ),
            Err(error) => format!("{error:#}"),
        }
    }
}

/// Make the first tag of the contents index one whose values are counted in bytes.
fn first_tag_counts_bytes(main: &mut Vec<u8>) {
    let tagx = u32at(main, 4);
    main[tagx + 12 + 2] = 0x03;
}

#[test]
fn index_offsets_that_repeat_are_rejected() {
    // Fifty offsets naming one entry would each read its values again.
    let mut book = Book::new("");
    let mut run = vec![0, 0x03];
    run.extend(vwi(600));
    run.extend(vec![0x80; 610]);
    book.replace(NCX, vec![data_record(&[run], Some(vec![192; 50]))], first_tag_counts_bytes);
    assert!(book.error().contains("index table is corrupt"));
}

#[test]
fn index_values_cannot_run_past_their_entry() {
    // The first entry claims 6000 bytes of values although the next entry starts 8 bytes on.
    let mut book = Book::new("");
    let mut run = vec![0, 0x03];
    run.extend(vwi(6000));
    run.extend(vec![0x80; 6010]);
    book.replace(NCX, vec![data_record(&[run], Some(vec![192, 200]))], first_tag_counts_bytes);
    assert!(book.error().contains("index table is corrupt"));
}

#[test]
fn oversized_tag_table_is_rejected() {
    let mut book = Book::new("");
    book.replace(NCX, vec![data_record(&[vec![0, 0]], None)], |main| {
        let tagx = u32at(main, 4);
        main.truncate(tagx + 12);
        main.extend([1, 1, 1, 0].repeat(2000));
        main.extend([0, 0, 0, 1]);
        put32(main, tagx + 4, 12 + 4 * 2001);
    });
    assert!(book.error().contains("index table is corrupt"));
}

#[test]
fn overlapping_child_ranges_are_not_followed_again_and_again() {
    // Every entry claims every entry as its child.
    const ENTRIES: usize = 3000;
    let mut book = Book::new("");
    let table = book.table(NCX);
    let label = book.labels()[0];
    let claim_all = entry(
        &table,
        b"",
        &[(3, &[label]), (6, &[0, 1]), (22, &[0]), (23, &[ENTRIES as u64 - 1])],
    );
    book.replace(NCX, records_of(&vec![claim_all; ENTRIES]), |_| {});
    let started = Instant::now();
    let toc = book.read().unwrap().toc;
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(toc.len(), ENTRIES);
    assert!(toc.iter().all(|entry| entry.depth <= 1), "one entry's children nested under each other");
}

#[test]
fn stored_contents_depth_is_bounded_by_the_entry_count() {
    let mut book = Book::new("");
    let table = book.table(NCX);
    let label = book.labels()[0];
    let deep = entry(&table, b"", &[(3, &[label]), (4, &[2_000_000]), (6, &[0, 1])]);
    book.replace(NCX, records_of(&[deep]), |_| {});
    let toc = book.read().unwrap().toc;
    assert_eq!(toc.len(), 1);
    assert_eq!(toc[0].depth, 0);
}

#[test]
fn unlinked_label_takes_its_first_linked_descendant() {
    // One > Two (no target) > [Three (no target), One (chapter three)].
    let mut book = Book::new("");
    let table = book.table(NCX);
    let labels = book.labels();
    assert_eq!(labels.len(), 3);
    let entries = [
        entry(&table, b"", &[(3, &[labels[0]]), (4, &[0]), (6, &[1, 0]), (22, &[1]), (23, &[1])]),
        entry(&table, b"", &[(3, &[labels[1]]), (4, &[1]), (6, &[0, 0]), (21, &[0]), (22, &[2]), (23, &[3])]),
        entry(&table, b"", &[(3, &[labels[2]]), (4, &[2]), (6, &[0, 0]), (21, &[1])]),
        entry(&table, b"", &[(3, &[labels[0]]), (4, &[2]), (6, &[2, 0]), (21, &[1])]),
    ];
    book.replace(NCX, records_of(&entries), |_| {});
    let toc = book.read().unwrap().toc;
    let seen: Vec<(&str, &str, usize)> = toc
        .iter()
        .map(|entry| (entry.label.as_str(), entry.href.as_str(), entry.depth))
        .collect();
    assert_eq!(
        seen,
        [
            ("One", "part0002.xhtml", 0),
            ("Two", "part0003.xhtml", 1),
            ("Three", "part0003.xhtml", 2),
            ("One", "part0003.xhtml", 2),
        ]
    );
}

#[test]
fn unreadable_fragment_index_is_an_error() {
    let mut book = Book::new("");
    let at = book.index(FRAGMENT).0;
    book.records[at][..4].copy_from_slice(b"XXXX");
    assert!(book.error().contains("fragment table"));
}

#[test]
fn unreadable_skeleton_index_is_an_error() {
    let mut book = Book::new("");
    let at = book.index(SKELETON).0;
    book.records[at][..4].copy_from_slice(b"XXXX");
    assert!(book.error().contains("skeleton table"));
}

#[test]
fn missing_fragment_index_is_an_error() {
    let mut book = Book::new("");
    book.records[0][FRAGMENT..FRAGMENT + 4].copy_from_slice(&[0xff; 4]);
    assert!(book.error().contains("skeleton or fragment table is missing"));
}

#[test]
fn unreadable_contents_index_is_an_error() {
    let mut book = Book::new("");
    let at = book.index(NCX).0;
    // The data record promises far more entries than it holds.
    put32(&mut book.records[at + 1], 24, 60_000);
    assert!(book.error().contains("contents table"));
}

#[test]
fn skeleton_entries_that_overlap_are_rejected() {
    // Two files that each claim the whole text: the book would come out twice.
    let mut book = Book::new("");
    let table = book.table(SKELETON);
    let whole = entry(&table, b"SKEL0", &[(1, &[0]), (6, &[0, 0x0fff_ffff])]);
    book.replace(SKELETON, records_of(&[whole.clone(), whole]), |_| {});
    assert!(book.error().contains("skeleton entries overlap"));
}

#[test]
fn skeleton_entries_without_text_are_rejected() {
    let mut book = Book::new("");
    let table = book.table(SKELETON);
    let empty = entry(&table, b"", &[(1, &[0]), (6, &[0, 0])]);
    book.replace(SKELETON, records_of(&vec![empty; 50]), |_| {});
    assert!(book.error().contains("skeleton entry is empty"));
}

#[test]
fn links_to_a_file_do_not_land_on_an_id_in_its_head() {
    let book = Book::new("").read().unwrap();
    assert_eq!(book.parts.len(), 3);
    assert!(book.parts[0].xhtml.contains(r#"<title id="head-id">"#));
    assert!(book.parts[1].xhtml.contains(r#"<a href="part0001.xhtml">Back</a>"#));
    let toc: Vec<(&str, &str)> = book
        .toc
        .iter()
        .map(|entry| (entry.label.as_str(), entry.href.as_str()))
        .collect();
    assert_eq!(
        toc,
        [("One", "part0001.xhtml"), ("Two", "part0002.xhtml"), ("Three", "part0003.xhtml")]
    );
}

#[test]
fn resolving_many_links_does_not_rescan_the_file() {
    // Each link points into a long run of text with no tag after it.
    let links = vec!["kindle:pos:fid:0000:off:0000000100"; 20_000].join(" ");
    let book = Book::new(&format!("<p>{links}</p>"));
    let started = Instant::now();
    let read = book.read().unwrap();
    assert!(started.elapsed() < Duration::from_secs(8), "took {:?}", started.elapsed());
    assert_eq!(read.parts.len(), 3);
}

#[test]
fn deeply_nested_markup_is_an_error_not_a_stack_overflow() {
    let nested = |depth: usize, close: bool| {
        let filler = "x".repeat(if close { 7 } else { 3 } * depth);
        let mut book = Book::new(&format!("<p>{filler}</p>"));
        let markup = [b"<i>".repeat(depth), b"</i>".repeat(if close { depth } else { 0 })].concat();
        book.replace_text(filler.as_bytes(), &markup);
        book
    };
    assert_eq!(nested(250, true).read().unwrap().parts.len(), 3);
    assert!(nested(20_000, false).error().contains("nested more than 256 elements deep"));
}
