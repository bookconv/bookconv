use bookconv::{convert_file, epub::Book, md2epub::Options};
use std::{fs, io::Read, path::Path, process::Command};

fn convert(input: &Path, output: &Path) {
    convert_file(input, output, &Options::default()).unwrap();
}

fn sample(dir: &Path) -> std::path::PathBuf {
    let source = dir.join("source.txt");
    let epub = dir.join("source.epub");
    fs::write(
        &source,
        "Chapter 1\n\nCafé & tea — Привет {hello} \\ test\n\nLast line.",
    )
    .unwrap();
    let opts = Options {
        title: Some("A & B".into()),
        author: Some("Ada".into()),
        language: Some("en".into()),
    };
    convert_file(&source, &epub, &opts).unwrap();
    epub
}

#[test]
fn text_documents_roundtrip_unicode_and_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let epub = sample(dir.path());
    for ext in ["PDF", "rtf", "odt"] {
        let file = epub.with_extension(ext);
        convert(&epub, &file);
        let result = dir.path().join("again.epub");
        convert(&file, &result);
        let mut book = Book::open(&result).unwrap();
        assert_eq!(book.title.as_deref(), Some("A & B"));
        assert_eq!(book.authors, ["Ada"]);
        let mut body = Vec::new();
        book.write_plain_text(&mut body).unwrap();
        let text = String::from_utf8(body).unwrap();
        assert!(
            text.contains(r"Café & tea — Привет {hello} \ test"),
            "{ext}: {text}"
        );
        assert!(text.contains("Last line."));
        let md = file.with_extension("md");
        convert(&file, &md);
        assert!(fs::read_to_string(md).unwrap().contains("Привет"));
    }
}

#[test]
fn pdf_text_and_fixed_layout_are_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let epub = sample(dir.path());
    let pdf = epub.with_extension("pdf");
    convert(&epub, &pdf);
    let txt = dir.path().join("extracted.txt");
    convert(&pdf, &txt);
    assert!(fs::read_to_string(txt).unwrap().contains("Café"));
    let fixed = dir.path().join("fixed.epub");
    assert!(Command::new(env!("CARGO_BIN_EXE_bookconv"))
        .arg("convert")
        .arg(&pdf)
        .arg(&fixed)
        .arg("--fixed-layout")
        .status()
        .unwrap()
        .success());
    let mut archive = zip::ZipArchive::new(fs::File::open(fixed).unwrap()).unwrap();
    let mut opf = String::new();
    archive
        .by_name("OEBPS/content.opf")
        .unwrap()
        .read_to_string(&mut opf)
        .unwrap();
    assert!(opf.contains("pre-paginated"));
    assert!(archive.by_name("OEBPS/image-0001.png").unwrap().size() > 1000);
}

#[test]
fn bad_inputs_preserve_existing_output() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("old.epub");
    fs::write(&output, b"old").unwrap();
    for ext in ["pdf", "rtf", "odt", "tcr", "cbt"] {
        let file = output.with_extension(ext);
        fs::write(&file, b"invalid").unwrap();
        assert!(convert_file(&file, &output, &Options::default()).is_err());
        assert_eq!(fs::read(&output).unwrap(), b"old");
    }
}

#[test]
fn tcr_expands_dictionary_entries() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("story.tcr");
    let mut bytes = b"!!8-Bit!!\x05Hello\x06 world".to_vec();
    bytes.extend([0; 254]);
    bytes.extend([0, 1, 1]);
    fs::write(&input, bytes).unwrap();
    let output = input.with_extension("md");
    convert(&input, &output);
    assert!(fs::read_to_string(output)
        .unwrap()
        .contains("Hello world world"));
}

#[test]
fn cbt_sorts_pages_and_preserves_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("comic.cbt");
    let first = include_bytes!("fixtures/cbz/page2.png").as_slice();
    let mut tar = tar::Builder::new(fs::File::create(&input).unwrap());
    for (name, data) in [
        (
            "10.png",
            include_bytes!("fixtures/cbz/page10.png").as_slice(),
        ),
        ("2.png", first),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_cksum();
        tar.append_data(&mut header, name, data).unwrap();
    }
    tar.finish().unwrap();
    let output = input.with_extension("epub");
    convert(&input, &output);
    let mut zip = zip::ZipArchive::new(fs::File::open(output).unwrap()).unwrap();
    let mut data = Vec::new();
    zip.by_name("OEBPS/image-0001.png")
        .unwrap()
        .read_to_end(&mut data)
        .unwrap();
    assert_eq!(data, first);
}

#[test]
fn pdf_without_text_reports_the_layout_option() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("blank.pdf");
    let mut doc = krilla::Document::new();
    doc.start_page().finish();
    fs::write(&input, doc.finish().unwrap()).unwrap();
    let error =
        convert_file(&input, &input.with_extension("epub"), &Options::default()).unwrap_err();
    assert!(format!("{error:#}").contains("--fixed-layout"));
}

#[test]
fn batch_exports_and_info_read_back_multiple_pages() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("long.txt");
    fs::write(&source, "Some sample text.\n\n".repeat(65) + "End marker").unwrap();
    convert(&source, &source.with_extension("epub"));
    let cli = env!("CARGO_BIN_EXE_bookconv");
    for ext in ["pdf", "rtf", "odt"] {
        let result = Command::new(cli)
            .arg("batch")
            .arg(dir.path())
            .args(["--to", ext])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let output = source.with_extension(ext);
        let info = Command::new(cli).arg("info").arg(&output).output().unwrap();
        assert!(info.status.success(), "{info:?}");
        assert!(String::from_utf8(info.stdout)
            .unwrap()
            .contains(&ext.to_uppercase()));
        if ext == "pdf" {
            assert!(bookconv::pdf::info(&output, &Options::default()).unwrap().1 > 1);
            let text = dir.path().join("check.txt");
            convert(&output, &text);
            assert!(fs::read_to_string(text).unwrap().contains("End marker"));
        }
    }
}
