# Bookconv

Convert EPUB, Markdown, Word documents, and DRM-free Kindle ebooks on your computer. The CLI supports single books and parallel folder conversion.

## Download and install

Precompiled CLI downloads will appear under **Assets** on [GitHub Releases](https://github.com/bookconv/bookconv/releases). The packages are planned for Apple silicon and Intel Macs, Linux ARM64 and x64, and Windows x64. The packaged CLI runs without Rust or Cargo.

For a build you can use today, see [Build from source](DEVELOPMENT.md#build-from-source).

## Convert a book

Run these commands with `bookconv` on your PATH. For a source build, use the executable path in the [development guide](DEVELOPMENT.md#build-from-source).

```sh
bookconv convert book.epub book.md
bookconv convert book.azw3 book.epub
bookconv convert draft.md draft.epub --title "My Book"
bookconv convert manuscript.docx manuscript.epub
bookconv info book.mobi
bookconv batch ./books --to epub --out ./converted
```

| Input | Output |
| --- | --- |
| EPUB | Markdown |
| Markdown (`.md`, `.markdown`) | EPUB |
| Word (`.docx`) | EPUB |
| Compatible DRM-free Kindle MOBI, AZW, AZW3, and PRC | EPUB or Markdown |

`info` reads EPUB, DOCX, and Kindle metadata. Markdown exports with illustrations use a companion image folder.

## Browser interface

The local browser interface lets you choose individual books or folders, convert a queue, and save the results separately or as one archive. It runs on your computer. Once the CLI has been built or installed, start the browser interface from the project or release folder with Node.js 24 or later.

```sh
node web/server.mjs
```

Open the address printed in your terminal. [Browser interface guide](web/README.md)

![Bookconv browser interface with a completed EPUB conversion and Kindle and Markdown files queued](docs/web-ui.png)

## Limitations

- KFX, AZW4, and PDF are unsupported. Bookconv cannot convert DRM-protected books or write Kindle or DOCX files.
- Markdown exports drop ebook styles, embedded fonts, scripting, and complex layouts. CSS background images, standalone SVG artwork, media overlays, and interactive elements can be lost. Chapter navigation becomes document links and anchors, with missing destinations sometimes falling back to the start of a chapter.
- Kindle-to-EPUB conversion rebuilds the EPUB. Legacy MOBI styling and pagination can change, and only recognized resource types are carried over.
- DOCX import preserves the main story, heading navigation, common inline styles, links, numbered and bulleted lists, accessible image descriptions, tables with merged cells, and linked notes. It produces reflowable EPUB. Page layout, page headers and footers, embedded fonts, equations, and decorative picture bullets are outside this route’s current coverage.
- Markdown-to-EPUB generates chapters from headings and applies its own stylesheet. Use the CLI to include supported local images referenced by a Markdown manuscript.

## Verified benchmarks against Calibre

Bookconv completed all **1,200** conversion attempts across four benchmark routes. It used less total wall time and lower median peak memory than Calibre on every recorded route.

| Conversion | Successful, bookconv / Calibre | Matched total time, bookconv / Calibre | Calibre time ÷ bookconv time | Median peak RSS, bookconv / Calibre |
| --- | ---: | ---: | ---: | ---: |
| EPUB → Markdown | 300/300 · 300/300 | 8.01 s · 322.01 s | 40.2× | 6.9 MiB · 103.4 MiB |
| MOBI → EPUB | 300/300 · 299/300 | 14.24 s · 725.43 s | 51.0× | 9.8 MiB · 149.5 MiB |
| AZW3 → EPUB | 300/300 · 300/300 | 12.32 s · 691.02 s | 56.1× | 8.9 MiB · 132.4 MiB |
| Markdown → EPUB | 300/300 · 300/300 | 12.06 s · 1,219.44 s | 101.1× | 6.3 MiB · 175.3 MiB |

The harness ran release builds of bookconv 0.1.0 and Calibre 9.20.0 on an Apple M4 with macOS 27.0. It ran one conversion at a time in a fresh process, alternated tool order, and included startup and output writing in wall time. Background load varied during the Kindle and Markdown runs. The Markdown ratio reflects that loaded run. Success means a zero exit code and nonempty output. The timings compare these conversion routes on this corpus. [Method and reproduction](bench/README.md)

Calibre's default EPUB conversion hit a reproducible splitting error on Gutenberg title 22167 in legacy MOBI. bookconv converted that input successfully. The MOBI time ratio uses the 299 inputs both tools converted. [Calibre failure log](bench/kindle-performance/failures/1-pg22167-images-calibre.log)

The timed paths use bookconv's own readers and exporters. EPUB chapters are read in spine order and rendered to Markdown with local image exports. The Kindle reader decodes MOBI or KF8 records into a publication, which the EPUB writer packages directly. Calibre runs only as the comparison tool. [EPUB reader](src/epub.rs) · [Kindle reader](src/mobi/mod.rs) · [EPUB writer](src/epubwrite.rs)

[EPUB per-book results](bench/baseline/results.csv) · [Kindle per-book results](bench/kindle-performance/results.csv) · [Kindle summary](bench/kindle-performance/summary.json) · [Markdown per-book results](bench/markdown-performance/results.csv) · [Markdown run conditions](bench/markdown-performance/run.json)

## Content fidelity

The [integrated-build audit](bench/FIDELITY.md#integrated-build) measured **100% retention of normalized text tokens and five-token phrases on each of 900 inputs**. EPUBCheck 5.4.0 reported zero errors or warnings across all 600 Kindle-to-EPUB outputs. The audit also verified that all 300 AZW3 covers referenced the original JPEG and found zero missing or misplaced targets across 29,723 legacy MOBI anchors. [Integrated conformance results](bench/KINDLE.md#integrated-build)

The Markdown roundtrip audit resolved all 26,185 chapter fragment links across 300 Gutenberg titles. Bookconv's targeted Markdown footnote fixture passed EPUBCheck with zero errors or warnings. Calibre 9.20.0 reported three unresolved fragments and two navigation warnings on that fixture. [Markdown roundtrip audit](bench/FIDELITY.md#markdown-roundtrip-links-and-footnotes)

The [audit of the timed builds](bench/FIDELITY.md#performance-build-baseline) found 99.98% EPUB text token retention and 100% text token retention on matched Kindle conversions. The audits also report byte-identical image retention. Layout and visual fidelity are outside these measurements.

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

## Development

See the [development guide](DEVELOPMENT.md) for building from source, running tests, and reproducing benchmarks.

## License

Bookconv is available under the [MIT License](LICENSE).
