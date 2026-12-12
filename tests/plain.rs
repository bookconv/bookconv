use bookconv::{convert_file, epub::Book, md2epub::Options};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::process::Command;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

#[test]
fn utf16_plain_text_preserves_punctuation_lines_and_navigation() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("notes.TXT");
    let epub = directory.path().join("notes.epub");
    let output = directory.path().join("again.txt");
    let source = "CHAPTER I\r\n\r\n  私の本 & <ink>\r\n  # literally — a second line.\r\n\r\nCHAPTER II\r\n\r\nFine.\r\n";
    let bytes = [0xff, 0xfe]
        .into_iter()
        .chain(source.encode_utf16().flat_map(u16::to_le_bytes))
        .collect::<Vec<_>>();
    fs::write(&input, bytes).unwrap();
    let options = Options {
        title: Some("Field notes".into()),
        author: Some("Ada".into()),
        language: Some("ja".into()),
    };
    convert_file(&input, &epub, &options).unwrap();
    let book = Book::open(&epub).unwrap();
    assert_eq!(book.title.as_deref(), Some("Field notes"));
    assert_eq!(book.authors, ["Ada"]);
    assert_eq!(book.language.as_deref(), Some("ja"));
    assert_eq!(book.spine.len(), 2);

    let mut zip = ZipArchive::new(File::open(&epub).unwrap()).unwrap();
    let mut nav = String::new();
    zip.by_name("OEBPS/nav.xhtml")
        .unwrap()
        .read_to_string(&mut nav)
        .unwrap();
    assert!(nav.contains("text-0001.xhtml\">CHAPTER I</a>"));
    assert!(nav.contains("text-0002.xhtml\">CHAPTER II</a>"));
    convert_file(&epub, &output, &Options::default()).unwrap();
    assert_eq!(
        fs::read_to_string(output).unwrap(),
        source.replace("\r\n", "\n")
    );
}

#[test]
fn exports_spine_order_without_hidden_content_or_markup() {
    let directory = tempfile::tempdir().unwrap();
    let epub = directory.path().join("source.epub");
    let output = directory.path().join("source.txt");
    let mut zip = ZipWriter::new(File::create(&epub).unwrap());
    let files = [
        ("META-INF/container.xml", r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#),
        ("OPS/book.opf", r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata/><manifest><item id="late" href="late.xhtml" media-type="application/xhtml+xml"/><item id="early" href="early.xhtml" media-type="application/xhtml+xml"/><item id="sheet" href="style.css" media-type="text/css"/></manifest><spine><itemref idref="early"/><itemref idref="late"/></spine></package>"#),
        ("OPS/style.css", ".hidden { display: none; }"),
        ("OPS/late.xhtml", "<html><body><table><tr><td>A</td> <td>B</td></tr></table><pre>  code\n    line</pre></body></html>"),
        ("OPS/early.xhtml", r#"<html><head><title>Ignore this title</title><link rel="stylesheet" href="style.css"/></head><body>
            <h1>Prologue</h1><p>Two <i>words</i>&nbsp;&amp; three<br/>a second line <img src="irrelevant.png" alt="printed map"/> remains.</p>
            <p><span class="hidden">„É</span>coute la mer.</p>
            <p><em><span style="display: none">H</span>ans</em> Andersen.</p>
            <p><span><span class="hidden">M</span></span><span>ost</span> readers.</p>
            <p><span class="hidden">Z</span><span aria-hidden="true">ebra</span> Keep.</p>
            <p><span class="hidden">A</span> separate word <span class="hidden">X</span>follows.</p>
            <p><span hidden>H</span>as hidden content.</p>
            <div><img src="initial.png" alt="I"/></div>
            <p><br/><span class="hidden">I</span> suppose.</p>
            <div><img src="letter.png" alt="B"/></div>
            <p><span class="hidden">A</span> different word.</p>
            <figure><img src="lake.png" alt="Wide lake"/><figcaption>The lake at dawn.</figcaption></figure>
            <p class="hidden">Suppressed.</p><script>Hidden script.</script></body></html>"#),
    ];
    for (name, content) in files {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        if name == "OPS/late.xhtml" {
            let bytes: Vec<_> = [0xff, 0xfe]
                .into_iter()
                .chain(content.encode_utf16().flat_map(u16::to_le_bytes))
                .collect();
            zip.write_all(&bytes).unwrap();
        } else {
            zip.write_all(content.as_bytes()).unwrap();
        }
    }
    zip.finish().unwrap();

    convert_file(&epub, &output, &Options::default()).unwrap();
    assert_eq!(
        fs::read_to_string(output).unwrap(),
        "Prologue\n\nTwo words\u{a0}& three\na second line printed map remains.\n\n„Écoute la mer.\n\nHans Andersen.\n\nMost readers.\n\nKeep.\n\nseparate word follows.\n\nas hidden content.\n\nI\n\nsuppose.\n\nB\n\ndifferent word.\n\nWide lake\n\nThe lake at dawn.\n\nA\tB\n\n  code\n    line\n"
    );

    let body = directory.path().join("body.txt");
    let cli = env!("CARGO_BIN_EXE_bookconv");
    let converted = Command::new(cli)
        .arg("convert")
        .arg(&epub)
        .arg(&body)
        .arg("--omit-image-descriptions")
        .output()
        .unwrap();
    assert!(converted.status.success(), "{converted:?}");
    let expected = "Prologue\n\nTwo words\u{a0}& three\na second line remains.\n\n„Écoute la mer.\n\nHans Andersen.\n\nMost readers.\n\nKeep.\n\nseparate word follows.\n\nas hidden content.\n\nI suppose.\n\ndifferent word.\n\nThe lake at dawn.\n\nA\tB\n\n  code\n    line\n";
    assert_eq!(fs::read_to_string(body).unwrap(), expected);

    let out = directory.path().join("batch");
    let batch = Command::new(cli)
        .arg("batch")
        .arg(directory.path())
        .args(["--to", "txt", "--omit-image-descriptions", "--out"])
        .arg(&out)
        .output()
        .unwrap();
    assert!(batch.status.success(), "{batch:?}");
    assert_eq!(
        fs::read_to_string(out.join("source.txt")).unwrap(),
        expected
    );
}

#[test]
fn accepts_windows_1252_and_rejects_control_bytes() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("notes.txt");
    let epub = directory.path().join("notes.epub");
    let output = directory.path().join("again.txt");
    fs::write(&input, b"Caf\xe9 \x96 dated paper.").unwrap();
    convert_file(&input, &epub, &Options::default()).unwrap();
    convert_file(&epub, &output, &Options::default()).unwrap();
    assert_eq!(fs::read_to_string(output).unwrap(), "Café – dated paper.\n");
    fs::write(&input, b"not\0text").unwrap();
    assert!(convert_file(&input, &epub, &Options::default()).is_err());
}
