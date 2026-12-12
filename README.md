# bookconv

A fast Rust CLI for converting DRM-free Kindle books to EPUB or Markdown and converting between EPUB and Markdown. It runs locally and supports parallel folder conversion.

## Verified benchmarks against Calibre

bookconv completed all 900 conversion attempts across three benchmark routes. On the inputs both tools converted, bookconv was **40.2× as fast for EPUB to Markdown, 51.0× for MOBI to EPUB, and 56.1× for AZW3 to EPUB** in the recorded runs.

| Conversion | Successful, bookconv / Calibre | Matched total time, bookconv / Calibre | Calibre time ÷ bookconv time | Median peak RSS, bookconv / Calibre |
| --- | ---: | ---: | ---: | ---: |
| EPUB → Markdown | 300/300 · 300/300 | 8.01 s · 322.01 s | 40.2× | 6.9 MiB · 103.4 MiB |
| MOBI → EPUB | 300/300 · 299/300 | 14.24 s · 725.43 s | 51.0× | 9.8 MiB · 149.5 MiB |
| AZW3 → EPUB | 300/300 · 300/300 | 12.32 s · 691.02 s | 56.1× | 8.9 MiB · 132.4 MiB |

The harness ran release builds of bookconv 0.1.0 and Calibre 9.20.0 on an Apple M4 with macOS 27.0. It ran one conversion at a time in a fresh process, alternated tool order, and included startup and output writing in wall time. Background load varied during the Kindle run. Success means a zero exit code and nonempty output. The timings compare these conversion routes on this corpus. [Method and reproduction](bench/README.md)

Calibre's default EPUB conversion hit a reproducible splitting error on Gutenberg title 22167 in legacy MOBI. bookconv converted that input successfully. The MOBI time ratio uses the 299 inputs both tools converted. [Calibre failure log](bench/kindle-performance/failures/1-pg22167-images-calibre.log)

The timed paths use bookconv's own readers and exporters. EPUB chapters are read in spine order and rendered to Markdown with local image exports. The Kindle reader decodes MOBI or KF8 records into a publication, which the EPUB writer packages directly. Calibre runs only as the comparison tool. [EPUB reader](src/epub.rs) · [Kindle reader](src/mobi/mod.rs) · [EPUB writer](src/epubwrite.rs)

[EPUB per-book results](bench/baseline/results.csv) · [Kindle per-book results](bench/kindle-performance/results.csv) · [Kindle summary](bench/kindle-performance/summary.json)

## What has been verified

| Work | Evidence |
| --- | --- |
| Reproducible corpus | 300 Project Gutenberg titles across eight languages. The benchmark pins 300 EPUBs, 300 legacy MOBIs, and 300 standalone AZW3s by byte count and SHA-256. [Corpus and restore instructions](corpus/README.md) · [Kindle input checksums](bench/kindle-baseline/inputs.csv) |
| EPUB conformance | Official EPUBCheck 5.4.0 found zero errors and zero warnings in all 600 bookconv Kindle-to-EPUB outputs. The run used the same bookconv binary and inputs as the Kindle performance benchmark. [Conformance results](bench/KINDLE.md#conformance-rerun) |
| Nested tables of contents | EPUB navigation and NCX match the hierarchy in the original EPUB carried by a KindleGen fixture. NCX links resolve to existing chapters and anchors. [Fixture verification](tests/KINDLE.md) |
| HUFF/CDIC | The XHTML bodies from a real compressed MOBI fixture match those from its uncompressed counterpart byte for byte. [Fixture verification](tests/KINDLE.md) |
| MOBI/KF8 combo files | The combo fixture's XHTML matches the standalone KF8 rendition. Both split renditions preserve the original navigation hierarchy. [Fixture verification](tests/KINDLE.md) |
| Embedded fonts | A font extracted from a DRM-free AZW3 matches libmobi's decoded bytes. The EPUB manifest identifies the font and the stylesheet references the packaged file. [Fixture verification](tests/KINDLE.md) |

The Gutenberg Kindle corpus uses PalmDOC. The separate libmobi fixtures exercise HUFF/CDIC, combo packaging, nested navigation, and embedded fonts.

The [fidelity rerun](bench/KINDLE.md#fidelity-rerun) verified cover images on all 300 KF8 outputs, table anchor placement in all 300 legacy MOBI outputs, and contributor credits and headerless tables in the Markdown corpus.

The [integrated content fidelity audit](bench/FIDELITY.md#integrated-build) measured 100% retention of normalized text tokens and five-token phrases on all 900 inputs. It also records byte-identical image retention and the comparison with Calibre.

## Build and use

```sh
cargo build --release --locked
./target/release/bookconv convert book.epub book.md
./target/release/bookconv convert book.azw3 book.epub
./target/release/bookconv convert draft.md draft.epub --title "My Book"
./target/release/bookconv info book.mobi
./target/release/bookconv batch ./books --to epub --out ./converted
```

EPUB exports to Markdown, Markdown exports to EPUB, and compatible DRM-free MOBI, AZW, AZW3, and PRC files export to either EPUB or Markdown. `info` shows metadata for EPUB and Kindle files. KFX, DRM-protected Kindle conversion, and Kindle output are outside the current format support.

## Repository guide

- [`src/`](src/) contains the Rust CLI and converters. [`src/mobi/`](src/mobi/) contains the Kindle parser, decompression, and navigation code.
- [`tests/`](tests/) contains round-trip and Kindle coverage. Run the Rust suite with `cargo test --locked`.
- [GitHub Actions](https://github.com/bookconv/bookconv/actions/workflows/conversion-checks.yml) runs the Rust suite and pinned Kindle fixture checks on pull requests and pushes to `main`.
- [`bench/`](bench/) contains the benchmark runners, conformance tooling, and recorded results.
- [`corpus/`](corpus/) contains the manifests and fetch scripts.

The [Cargo package](Cargo.toml) declares MIT in its license metadata.
