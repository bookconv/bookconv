//! Checks against real Kindle files made by KindleGen (the libmobi sample set).
//!
//! These run only when `BOOKCONV_SAMPLES` points at a checkout of
//! libmobi's `tests/samples` directory, as CI does. Without it they pass
//! without doing anything, so `cargo test` works offline.

use bookconv::{convert_file, epub::Book, md2epub::Options, mobi};
use std::io::Read;
use std::path::{Path, PathBuf};

fn samples() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("BOOKCONV_SAMPLES")?);
    assert!(dir.is_dir(), "BOOKCONV_SAMPLES is not a directory: {}", dir.display());
    Some(dir)
}

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bookconv-samples-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn entry(epub: &Path, name: &str) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(std::fs::File::open(epub).unwrap()).unwrap();
    let mut out = Vec::new();
    z.by_name(name)
        .unwrap_or_else(|_| panic!("{name} missing from {}", epub.display()))
        .read_to_end(&mut out)
        .unwrap();
    out
}

fn names(epub: &Path) -> Vec<String> {
    let z = zip::ZipArchive::new(std::fs::File::open(epub).unwrap()).unwrap();
    z.file_names().map(String::from).collect()
}

fn convert(sample: &Path, dir: &Path) -> PathBuf {
    let out = dir.join("out.epub");
    convert_file(sample, &out, &Options::default())
        .unwrap_or_else(|e| panic!("{} failed: {e:#}", sample.display()));
    out
}

/// A combo file (old MOBI plus KF8): images, video and audio must each
/// resolve to a file of the right kind.
#[test]
fn combo_file_resolves_images_video_and_audio() {
    let Some(dir) = samples() else { return };
    let epub = convert(&dir.join("sample-multimedia.mobi"), &tmp("multimedia"));
    assert_eq!(mobi::info(&dir.join("sample-multimedia.mobi")).unwrap().kind, "MOBI + KF8 (combo)");

    let page = String::from_utf8(entry(&epub, "OEBPS/part0001.xhtml")).unwrap();
    let src_of = |tag: &str| -> String {
        let at = page.find(&format!("<{tag} ")).unwrap_or_else(|| panic!("no <{tag}> in page"));
        let rest = &page[at..];
        let s = rest.find("src=\"").expect("no src") + 5;
        rest[s..s + rest[s..].find('"').unwrap()].to_string()
    };
    let (img, video, audio) = (src_of("img"), src_of("video"), src_of("audio"));
    assert!(img.starts_with("images/"), "{img}");
    assert!(video.starts_with("media/") && video.ends_with(".mp4"), "{video}");
    assert!(audio.starts_with("media/") && audio.ends_with(".mp3"), "{audio}");
    assert!(entry(&epub, &format!("OEBPS/{img}")).starts_with(&[0xff, 0xd8, 0xff]));
    assert_eq!(&entry(&epub, &format!("OEBPS/{video}"))[4..8], b"ftyp");
    assert!(entry(&epub, &format!("OEBPS/{audio}")).starts_with(b"ID3"));
}

/// A dictionary breaks the page after every entry. It must be grouped into a
/// sensible number of files without losing any entry.
#[test]
fn dictionary_is_grouped_without_losing_entries() {
    let Some(dir) = samples() else { return };
    let epub = convert(&dir.join("sample-dict-fileversion4.mobi"), &tmp("dict"));
    let parts: Vec<String> = names(&epub)
        .into_iter()
        .filter(|n| n.starts_with("OEBPS/part"))
        .collect();
    assert!(parts.len() > 20 && parts.len() < 400, "{} files", parts.len());
    let breaks: usize = parts
        .iter()
        .map(|p| String::from_utf8_lossy(&entry(&epub, p)).matches("page-break-before:always").count())
        .sum();
    // Every page break survives, either as a file boundary or as CSS.
    assert!(breaks + parts.len() > 13_000, "{breaks} breaks in {} files", parts.len());
}

#[test]
fn old_palmdoc_converts_and_drm_samples_are_refused() {
    let Some(dir) = samples() else { return };
    let epub = convert(&dir.join("sample-textread.mobi"), &tmp("textread"));
    assert!(Book::open(&epub).unwrap().spine.len() >= 1);
    let page = String::from_utf8(entry(&epub, "OEBPS/part0001.xhtml")).unwrap();
    assert!(page.contains("This is a sample for testing libmobi project."), "{page}");
    assert!(!page.contains("dc-metadata"), "OPF debris leaked into the page");
    assert!(page.contains("images/img0001.png"), "{page}");
    let png = entry(&epub, "OEBPS/images/img0001.png");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(imagesize::blob_size(&png).unwrap(), imagesize::ImageSize { width: 239, height: 239 });

    for name in ["sample-drm-v1.mobi", "sample-drm_pidLTKULBB^5V-v2.mobi"] {
        let path = dir.join(name);
        assert!(mobi::info(&path).unwrap().drm, "{name} not reported as DRM");
        let err = format!("{:#}", mobi::read(&path).err().expect("DRM file converted"));
        assert!(err.contains("DRM-protected"), "{name}: {err}");
    }
}

/// Damaged copies of real KF8, combo, HUFF/CDIC, font and PalmDoc files must
/// give an error or a book, never a panic. This reaches code the synthetic
/// old-MOBI stress test cannot: index tables, skeleton/fragment assembly,
/// Huffman decoding, font decoding and combo resource ranges.
#[test]
fn damaged_real_files_never_panic() {
    let Some(dir) = samples() else { return };
    let work = tmp("stress");
    let seeds = [
        ("sample-ncx.mobi", 120),
        ("sample-unicode-huffdic.mobi", 120),
        ("sample-unicode-uncompressed.mobi", 80),
        ("sample-obfuscated-fonts.mobi", 120),
        ("sample-multimedia.mobi", 120),
        ("sample-textread.mobi", 80),
        ("sample-cp1252.mobi", 80),
    ];
    let edges = [0u32, 1, 0x7f, 0xff, 0x7fff, 0xffff, 0x10000, 0x7fff_ffff, 0x8000_0000, 0xffff_fffe, 0xffff_ffff];
    let magics: [&[u8]; 9] = [b"INDX", b"FDST", b"HUFF", b"CDIC", b"FONT", b"AUDI", b"VIDE", b"RESC", b"PAGE"];
    let mut state = 0x1234_5678_9abc_def1u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for (name, count) in seeds {
        let good = std::fs::read(dir.join(name)).unwrap();
        // Regions worth damaging: the first record (headers) and every structural record.
        let n = u16::from_be_bytes([good[76], good[77]]) as usize;
        let mut offsets: Vec<usize> = (0..n)
            .map(|i| u32::from_be_bytes(good[78 + 8 * i..82 + 8 * i].try_into().unwrap()) as usize)
            .collect();
        offsets.push(good.len());
        let regions: Vec<(usize, usize)> = (0..n)
            .filter(|&i| {
                let start = &good[offsets[i]..offsets[i + 1]];
                i == 0
                    || magics.iter().any(|m| start.starts_with(m))
                    || start.get(16..20) == Some(b"MOBI")
            })
            .map(|i| (offsets[i], offsets[i + 1].min(offsets[i] + 4096)))
            .filter(|(a, b)| b - a >= 8)
            .collect();
        let path = work.join(name);
        for _ in 0..count {
            let mut m = good.clone();
            for _ in 0..(1 + next() % 4) {
                let (a, b) = regions[(next() as usize) % regions.len()];
                let at = a + (next() as usize) % (b - a - 4);
                match next() % 4 {
                    0 => m[at] = next() as u8,
                    1 | 2 => m[at..at + 4].copy_from_slice(&edges[(next() % 11) as usize].to_be_bytes()),
                    _ => {
                        m.truncate(at.max(100));
                        break;
                    }
                }
            }
            std::fs::write(&path, &m).unwrap();
            let _ = mobi::read(&path);
            let _ = mobi::info(&path);
        }
    }
}

#[test]
fn kindle_markdown_batch_cleans_scratch_after_success_and_failure() {
    let Some(samples) = samples() else { return };
    let temp = tempfile::tempdir().unwrap();
    let inputs = temp.path().join("books");
    let outputs = temp.path().join("markdown");
    let scratch = temp.path().join("scratch");
    std::fs::create_dir_all(&inputs).unwrap();
    std::fs::create_dir_all(outputs.join("second.md")).unwrap();
    std::fs::create_dir(&scratch).unwrap();
    let fixture = samples.join("sample-textread.mobi");
    for name in ["first.mobi", "second.mobi"] {
        std::fs::copy(&fixture, inputs.join(name)).unwrap();
    }

    let result = std::process::Command::new(env!("CARGO_BIN_EXE_bookconv"))
        .arg("batch")
        .arg(inputs)
        .args(["--to", "md", "--out"])
        .arg(&outputs)
        .arg("--force")
        .env("TMPDIR", &scratch)
        .env("TMP", &scratch)
        .env("TEMP", &scratch)
        .output()
        .unwrap();
    assert!(!result.status.success(), "{result:?}");
    assert!(outputs.join("first.md").is_file(), "{result:?}");
    assert!(outputs.join("second.md").is_dir());
    assert!(std::fs::read_dir(&scratch).unwrap().next().is_none());
}
