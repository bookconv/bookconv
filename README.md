<p align="center">
  <img src="docs/banner.jpg" alt="Bookconv: fast, local ebook conversion for EPUB, Kindle, Markdown, DOCX, KEPUB, FB2, HTML, CBZ and TXT, shown with a folder of books" width="100%">
</p>

<p align="center">
  <a href="https://github.com/bookconv/bookconv/releases/tag/v0.1.0"><img alt="Release v0.1.0" src="https://img.shields.io/badge/release-v0.1.0-f97316?style=flat-square"></a>
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-blue?style=flat-square"></a>
  <img alt="Written in Rust" src="https://img.shields.io/badge/built_with-Rust-b7410e?style=flat-square&logo=rust&logoColor=white">
  <img alt="Runs on macOS, Linux and Windows" src="https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows-475569?style=flat-square">
  <a href="https://github.com/bookconv/bookconv/actions/workflows/conversion-checks.yml"><img alt="Conversion checks" src="https://github.com/bookconv/bookconv/actions/workflows/conversion-checks.yml/badge.svg"></a>
  <a href="https://github.com/bookconv/bookconv/actions/workflows/web-checks.yml"><img alt="Browser interface checks" src="https://github.com/bookconv/bookconv/actions/workflows/web-checks.yml/badge.svg"></a>
</p>

<p align="center">
  <b>Convert EPUB, Markdown, Word documents, comics, and DRM-free Kindle ebooks on your own computer.</b><br>
  A single native CLI for one book or a whole folder at once, plus an optional local browser interface.
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#supported-formats">Formats</a> ·
  <a href="#browser-interface">Browser interface</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#limitations">Limitations</a> ·
  <a href="DEVELOPMENT.md">Development</a>
</p>

---

## Why Bookconv

| Highlight | Details |
| --- | --- |
| ⚡ **Fast** | In the v0.2.0 audit, Calibre 9.20.0 took **22.4× to 64.2× as much total time** across the ten measured routes. [Benchmarks](#benchmarks) |
| 🪶 **Light** | Bookconv v0.2.0 used **5.0 to 11.4 MiB** median peak process memory across the ten measured routes. |
| 🔒 **Local** | Conversion runs on your machine. The browser interface listens only on loopback, and the server needs no npm packages at runtime. |
| ✅ **Checked** | EPUBCheck 5.4.0 found **zero errors or warnings** in all 600 Kindle-to-EPUB outputs from the release audit. Every figure links to its method and raw results. |
| 📚 **Faithful** | Navigation, print-page maps, MathML, ruby, verse indentation, right-to-left and vertical text, fonts, and narration survive routes where Calibre drops them. [Fidelity audits](BENCHMARKS.md#content-fidelity) |
| 🗂️ **Batch-ready** | `bookconv batch` converts a whole folder of books in parallel. |

## Install

Download the archive for your computer under **Assets** on the [Bookconv v0.1.0 release](https://github.com/bookconv/bookconv/releases/tag/v0.1.0). Builds are available for Apple silicon and Intel Macs, Linux ARM64 and x64, and Windows x64. The CLI runs without Rust or Cargo. The release page also provides `SHA256SUMS.txt`.

Extract the archive and open a terminal in the extracted folder. Run `./bookconv --help` on macOS or Linux, or `.\bookconv.exe --help` in Windows PowerShell.

> [!NOTE]
> The v0.1.0 archives convert **EPUB ↔ Markdown** and **Kindle → EPUB or Markdown**. Every other route in the [format table](#supported-formats) is newer than that release. The [development guide](DEVELOPMENT.md#build-from-source) has the build instructions for those routes.

## Quick start

Run these from the extracted release folder. In Windows PowerShell, replace `./bookconv` with `.\bookconv.exe`.

```sh
./bookconv convert book.epub book.md                         # EPUB → Markdown
./bookconv convert book.azw3 book.epub                       # Kindle → EPUB
./bookconv convert draft.md draft.epub --title "My Book"     # Markdown → EPUB
./bookconv info book.mobi                                    # show metadata
./bookconv batch ./books --to epub --out ./converted         # convert a folder in parallel
```

From a [source build](DEVELOPMENT.md#build-from-source) you can also run these:

```sh
bookconv convert book.epub book.mobi           # legacy MOBI (batch: --to mobi)
bookconv convert book.epub book.azw3           # standalone KF8 (batch: --to azw3)
bookconv convert book.epub book.docx           # editable Word document (batch: --to docx)
bookconv convert book.epub book.kepub.epub     # Kobo KEPUB (batch: --to kepub)
bookconv convert book.epub book.htmlz          # linked HTML archive; extract it and open index.html
bookconv convert book.epub book.txt            # plain text (batch: --to txt)
bookconv convert manuscript.docx manuscript.epub
bookconv convert novel.fb2.zip novel.epub
bookconv convert index.html book.epub
bookconv convert comic.cbz comic.epub
bookconv convert book.txt book.epub
```

Add `--omit-image-descriptions` to EPUB → TXT conversions, including `batch --to txt`, to keep body text and captions without image alternative text. Markdown exports with illustrations or embedded fonts write a companion asset folder next to the `.md` file.

## Supported formats

| Input | Output | In v0.1.0 release |
| --- | --- | :---: |
| EPUB | Markdown | ✅ |
| EPUB | Plain text, HTMLZ, legacy MOBI, AZW3, DOCX, Kobo KEPUB | Source build |
| Kobo KEPUB (`.kepub.epub`, `.kepub`) | Markdown, plain text, HTMLZ, legacy MOBI, AZW3, DOCX | Source build |
| Markdown (`.md`, `.markdown`) | EPUB | ✅ |
| Compatible DRM-free Kindle MOBI, AZW, AZW3, PRC | EPUB or Markdown | ✅ |
| Plain text (`.txt`) | EPUB | Source build |
| Word (`.docx`) | EPUB | Source build |
| FictionBook 2 (`.fb2`, `.fb2.zip`) | EPUB | Source build |
| HTML (`.html`, `.htm`, `.xhtml`, `.htmlz`) | EPUB | Source build |
| Comic Book ZIP (`.cbz`) | Fixed-layout EPUB | Source build |

The current source reads EPUB, KEPUB, TXT, DOCX, FictionBook, HTML, CBZ, and Kindle metadata with `info`. KFX, AZW4, PDF, and DRM-protected books are not supported.

## Browser interface

The local browser interface lets you choose individual books or folders, convert a queue, and save the results separately or as one archive. It runs on your computer and ships with the release. Install Node.js 24 or later and run this command from the extracted release folder:

```sh
node web/server.mjs
```

Open the address printed in your terminal, usually `http://127.0.0.1:4173/`. Keep the terminal open while converting. [Browser interface guide](web/README.md)

<p align="center">
  <img src="docs/web-ui.png" alt="Bookconv browser interface with a completed EPUB conversion and Kindle and Markdown files queued" width="85%">
</p>

## Benchmarks

The exact macOS arm64 executable packaged for v0.2.0 converted all 3,000 inputs on an Apple M4 with macOS 27.0. Each timing includes process startup and output writing. The harness ran one conversion at a time and alternated tool order. [Release benchmark results and provenance](bench/release-v0.2.0/) · [Historical measurements](BENCHMARKS.md)

**Calibre 9.20.0 total time divided by Bookconv v0.2.0 total time on matched successful inputs**

```mermaid
%%{init: {"xyChart": {"width": 760, "height": 460, "showDataLabel": true}, "themeVariables": {"xyChart": {"plotColorPalette": "#f97316"}}}}%%
xychart-beta horizontal
    x-axis ["EPUB → legacy MOBI", "EPUB → AZW3", "EPUB → TXT (body text)", "Markdown → EPUB", "EPUB → DOCX", "EPUB → HTMLZ", "EPUB → Markdown", "AZW3 → EPUB", "MOBI → EPUB", "EPUB → Kobo KEPUB"]
    y-axis "Calibre time ÷ Bookconv time" 0 --> 70
    bar [64.2, 57.1, 46.0, 43.1, 38.1, 33.7, 27.1, 24.2, 22.6, 22.4]
```

| Conversion (300 inputs per route) | Succeeded, Bookconv · Calibre | Matched total time, Bookconv · Calibre | Calibre time ÷ Bookconv time | Median peak RSS, Bookconv · Calibre |
| --- | ---: | ---: | ---: | ---: |
| EPUB → Markdown | 300 · 300 | 4.97 s · 134.88 s | **27.1×** | 9.8 MiB · 103.0 MiB |
| MOBI → EPUB | 300 · 299 | 6.54 s · 147.69 s | **22.6×** | 11.4 MiB · 147.7 MiB |
| AZW3 → EPUB | 300 · 300 | 5.73 s · 138.60 s | **24.2×** | 10.5 MiB · 131.3 MiB |
| Markdown → EPUB | 300 · 300 | 4.76 s · 205.18 s | **43.1×** | 7.3 MiB · 175.0 MiB |
| EPUB → legacy MOBI | 300 · 300 | 3.43 s · 220.32 s | **64.2×** | 8.0 MiB · 169.8 MiB |
| EPUB → AZW3 | 300 · 300 | 2.63 s · 150.01 s | **57.1×** | 6.5 MiB · 151.7 MiB |
| EPUB → DOCX | 300 · 300 | 5.95 s · 226.53 s | **38.1×** | 8.4 MiB · 131.3 MiB |
| EPUB → TXT (body text) | 300 · 300 | 2.55 s · 117.17 s | **46.0×** | 7.0 MiB · 104.3 MiB |
| EPUB → HTMLZ | 300 · 300 | 3.95 s · 133.18 s | **33.7×** | 5.0 MiB · 160.4 MiB |
| EPUB → Kobo KEPUB | 300 · 300 | 3.93 s · 88.12 s | **22.4×** | 5.9 MiB · 97.8 MiB |

The KEPUB row uses Calibre's direct Kobo transfer. Wall-time ratios use inputs that both tools converted successfully. Calibre again reported a splitting error on the legacy MOBI edition of Gutenberg title 22167. Bookconv converted it successfully. Peak RSS measures the process high-water mark. [Calibre failure log](bench/release-v0.2.0/kindle/failures/1-pg22167-images-calibre.log)

Smaller authored and published sets also cover DOCX, FictionBook, HTMLZ, CBZ, plain text, complex Kindle editions, fonts, narration, and right-to-left and vertical layouts.

<details>
<summary><b>Fidelity highlights</b></summary>
<br>

| What was checked | Bookconv | Calibre 9.20.0 |
| --- | ---: | ---: |
| Print-page labels written into AZW3 PAGE records (73 books) | 15,691 / 15,691 | 0 |
| MathML equations through EPUB → Markdown → EPUB | 10,281 / 10,281 | 0 |
| Ruby annotations through EPUB → Markdown → EPUB | 9,605 / 9,605 | 0 |
| Roman, alphabetic, and unmarked list items in DOCX export | 7,901 / 7,901 | 6,600 / 7,901 |
| Synchronized narration cues through AZW3 round trips | 1,137 / 1,137 | 0 / 1,137 |
| Vertical-writing text blocks in five Japanese EPUBs via Markdown | 1,971 / 1,971 | 0 |
| Native Word footnote and endnote references (nine EPUBs) | 300 / 300 | 32 / 300 |
| Right-to-left text blocks preserved via Markdown | 255 / 255 | 0 / 255 |
| Illustrated table grids (complex corpus) via Markdown | 128 / 128 | 0 |
| Definition lists through EPUB → Markdown → EPUB | 97 / 97 | 0 / 97 |
| Embedded fonts in *The Waste Land* through EPUB → AZW3 | 12 / 12 | 6 / 12 |
| Complex EPUB → AZW3 → EPUB round trips with zero EPUBCheck errors | 47 / 47 | 8 / 43 |

The full record, with links to each method and dataset, is in [BENCHMARKS.md](BENCHMARKS.md#content-fidelity).

</details>

<details>
<summary><b>Verification and reproducibility</b></summary>
<br>

The corpus pins 300 Project Gutenberg titles across eight languages, with 300 EPUBs, 300 legacy MOBIs, and 300 standalone AZW3s identified by byte count and SHA-256 ([corpus and restore instructions](corpus/README.md)). Real libmobi fixtures cover HUFF/CDIC compression, MOBI/KF8 combo files, nested navigation, embedded fonts, and bitmap artwork ([fixture verification](tests/KINDLE.md)). The release audit kept **100% of normalized text tokens and five-token phrases** on all **900 pinned Gutenberg inputs**. EPUBCheck reported zero errors or warnings across the 600 Kindle imports and a further 300 Markdown round trips. All 26,185 Markdown chapter fragment links resolved. Commit `442585c` reproduced those results. [Fidelity results](bench/FIDELITY.md#release-candidate-audit) · [Kindle conformance](bench/KINDLE.md#release-candidate-conformance-audit) · [Markdown conformance](bench/markdown-roundtrip/CONFORMANCE.md#release-candidate-audit)

The timed paths use Bookconv's own readers and exporters; Calibre runs only as the comparison tool. [Method and reproduction](bench/README.md) · [EPUB per-book results](bench/baseline/results.csv) · [Kindle per-book results](bench/kindle-performance/results.csv) · [Markdown per-book results](bench/markdown-performance/results.csv)

</details>

**[→ Full benchmark and fidelity record](BENCHMARKS.md)**

## Limitations

- KFX, AZW4, and PDF are unsupported. Bookconv cannot convert DRM-protected books or write FictionBook, standalone HTML, or CBZ files.
- The browser accepts Markdown as a single-file upload. Use the CLI to include locally referenced companion images or fonts.
- Complex page layout, conditional CSS, scripting, narration, and interactive elements can be lost during a Markdown round trip.

<details>
<summary><b>Notes for each conversion route</b></summary>
<br>

- **Unsupported formats.** KFX, AZW4, and PDF are unsupported. Bookconv cannot convert DRM-protected books or write FictionBook, standalone HTML, or CBZ files.
- **EPUB ↔ Markdown round trips.** Markdown exports store supported embedded text fonts in a companion asset folder. Complex page layout, conditional CSS, scripting, narration, and interactive elements can be lost during a Markdown round trip. Chapter navigation becomes document links and anchors, with missing destinations sometimes falling back to the start of a chapter.
- **EPUB → legacy MOBI.** EPUB-to-MOBI export produces a reflowable legacy MOBI 6 file with PalmDOC compression. It carries across reading order, native nested navigation, print-page maps, internal links, common HTML formatting, and linked JPEG, PNG, and GIF images. WebP artwork is converted to PNG or animated PNG. Embedded fonts, vector drawing, fixed layout, and the full EPUB stylesheet cascade are outside this route.
- **EPUB → AZW3.** EPUB-to-AZW3 export writes standalone KF8 with PalmDOC compression. It preserves reading-order XHTML, nested navigation, linked stylesheets, SVG, supported raster images (including WebP converted to PNG or animated PNG), and TrueType and OpenType fonts, including WOFF 1, WOFF2, and IDPF-obfuscated fonts. It also carries MP3 and MP4 audio, MP4 and WebM video, and UTF-8 WebVTT and TTML captions through EPUB round trips. Bookconv also restores UTF-8 SMIL media overlays with local MP3 or MP4 narration when it reimports the AZW3. Native Kindle narration, scripts, and fixed-layout device behavior are outside this route.
- **Kindle → EPUB.** Kindle-to-EPUB conversion rebuilds the EPUB and restores page navigation from binary PAGE records, an embedded page list, or labelled chapter markers. Legacy MOBI styling and pagination can change, and only recognized resource types are carried over. Embedded BMP artwork is converted losslessly to PNG. Unreadable bitmaps and those beyond the decoding limits are skipped.
- **EPUB → Kobo KEPUB.** EPUB-to-KEPUB adds Kobo reading positions to reflowable XHTML in the reading order and retains the EPUB package, navigation, images, stylesheets, and fonts. Fixed-layout pages stay intact. Export requires DRM-free, unsigned EPUB input.
- **EPUB → DOCX.** EPUB-to-DOCX uses native Word paragraphs, headings, lists, tables, and links. It embeds linked JPEG, PNG, and GIF images and exports static SVG as native Word artwork with PNG fallbacks. It retains available image descriptions. It preserves Roman and alphabetic list markers, HTML reading direction, and explicit CSS page breaks. It exports MathML and ruby as native Word equations and phonetic guides, and turns explicitly typed EPUB notes into native Word footnotes and endnotes. Full EPUB stylesheet layout and Word font embedding are outside this route.
- **DOCX → EPUB.** DOCX import preserves the main story, heading navigation, common inline styles, links, numbered and bulleted lists, accessible image descriptions, tables with merged cells, and linked notes. It preserves explicit page breaks and section starts, restores reading direction and native SVG pictures, and converts Word phonetic guides to ruby. It preserves Word equations as native MathML, including fractions, roots, matrices, and limits. It keeps embedded TrueType and OpenType outlines marked for installable or editable embedding, including explicit font selections inherited from Word styles. Theme font resolution, page layout, page headers and footers, and decorative picture bullets are outside this route’s current coverage.
- **FictionBook 2 → EPUB.** FictionBook 2 import preserves nested chapter navigation, linked notes, verse, tables, contributor metadata, and embedded raster images. Each ZIP must contain a single FB2 book. This route uses its own stylesheet and skips unsupported binary assets.
- **HTML and HTMLZ → EPUB.** HTML import follows local HTML links within the input directory or HTMLZ archive. It preserves linked stylesheets, local CSS imports, supported raster images, linked and inline static SVG drawings, and fonts. HTMLZ is a ZIP containing a root `index.html` or a single HTML file, plus its resources. Use HTMLZ in the browser for books with multiple files. Scripts and remote resources are outside this conversion route.
- **EPUB → HTMLZ.** HTMLZ export keeps the original EPUB chapters, stylesheets, and local resources in their existing directory layout. The root index provides reading order and the source table of contents when available. Remote resources keep their source URLs. The export copies embedded font files as packaged.
- **CBZ → EPUB.** CBZ import preserves JPEG, PNG, GIF, and WebP pages in natural filename order, keeping wide spreads on one canvas. A root `ComicInfo.xml` can supply credits, the cover, bookmarks, and right-to-left reading direction. The output includes page labels and preserves any bookmark text. Artwork descriptions require separate authoring. Other comic archive formats are outside this route.
- **Plain text ↔ EPUB.** TXT import accepts UTF-8, BOM-marked UTF-16, and Windows-1252. It keeps hard line breaks and indentation inside paragraphs, uses form feeds as section boundaries, and recognizes standalone numbered chapter headings. EPUB-to-TXT writes UTF-8 in spine order with image descriptions where available. It omits linked destinations, artwork, and ebook styling.
- **Markdown → EPUB.** Markdown-to-EPUB generates chapters from headings and applies its own stylesheet. Scripted and interactive manuscripts are outside the supported conversion profile. Use the CLI to include supported local images referenced by a Markdown manuscript.

</details>

## Project layout

| Path | Contents |
| --- | --- |
| [`src/`](src/) | The Rust CLI, readers, and exporters. [`src/mobi/`](src/mobi/) holds the Kindle parser, decompression, and navigation code. |
| [`web/`](web/) | The local browser interface and its server. |
| [`tests/`](tests/) | Round-trip, Kindle, and per-format coverage. Run `cargo test --locked`. |
| [`bench/`](bench/) | Benchmark runners, conformance tooling, and recorded results. |
| [`corpus/`](corpus/) | Corpus manifests and fetch scripts. |

See the [development guide](DEVELOPMENT.md) for building from source, running the Rust and browser test suites, and reproducing the benchmarks.

## License

Bookconv is available under the [MIT License](LICENSE).
