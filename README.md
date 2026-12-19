<p align="center">
  <img src="docs/pagemink-banner.jpg" alt="PageMink: fast, local ebook conversion for EPUB, Kindle, Markdown, DOCX, KEPUB, FB2, HTML, CBZ, and TXT" width="100%">
</p>

<p align="center">
  <a href="https://github.com/pagemink/PageMink/releases/tag/v0.2.0"><img alt="Release v0.2.0" src="https://img.shields.io/badge/release-v0.2.0-f97316?style=flat-square"></a>
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-blue?style=flat-square"></a>
  <img alt="Written in Rust" src="https://img.shields.io/badge/built_with-Rust-b7410e?style=flat-square&logo=rust&logoColor=white">
  <img alt="Platforms: macOS, Linux, Windows" src="https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows-475569?style=flat-square">
  <a href="https://github.com/pagemink/PageMink/actions/workflows/conversion-checks.yml"><img alt="Conversion checks" src="https://github.com/pagemink/PageMink/actions/workflows/conversion-checks.yml/badge.svg"></a>
</p>

<p align="center">
  <b>Fast, local ebook conversion for EPUB, Markdown, Word, comics, and DRM-free Kindle files.</b><br>
  A single native Rust CLI for single books or parallel folders.
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#usage">Usage</a> ·
  <a href="#supported-formats">Formats</a> ·
  <a href="#check-a-book-and-a-conversion">Checks</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="#limitations">Limitations</a> ·
  <a href="DEVELOPMENT.md">Development</a>
</p>

---

## Highlights

- **Fast and lightweight:** On a 300-book Project Gutenberg corpus, PageMink runs **23× to 59× faster** than Calibre 9.20.0 with median peak RSS **under 12 MiB** (vs. 98–175 MiB).
- **Validated fidelity:** Zero EPUBCheck 5.4.0 errors or warnings across all 600 Kindle-to-EPUB outputs in the release audit; preserves print-page maps, MathML, ruby, RTL/vertical text, embedded fonts, and synchronized narration where Calibre drops them.
- **In the browser too:** The [web app](web/README.md) runs the same converter in a browser tab. Books are not uploaded and no account is needed.
- **Local by default:** Runs entirely on your machine as a single native binary with no runtime dependencies.
- **Nothing lost quietly:** `--report` counts what a conversion kept and names what it lost. `pagemink check` finds missing pictures, broken links, and damaged files in an EPUB.
- **Batch-ready:** `pagemink batch` converts entire directories in parallel.

## Install

### Prebuilt binaries

Download the archive for macOS (Apple silicon / Intel), Linux (ARM64 / x64), or Windows (x64) from the [v0.2.0 release](https://github.com/pagemink/PageMink/releases/tag/v0.2.0) (checksums in `SHA256SUMS.txt`). Extract it and run `./pagemink --help` (or `.\pagemink.exe --help` in PowerShell).

On macOS and Linux you can download and unpack it in one step. Replace `macos-arm64` with `macos-x64`, `linux-arm64`, or `linux-x64` as needed:

```sh
curl -L https://github.com/pagemink/PageMink/releases/download/v0.2.0/pagemink-0.2.0-macos-arm64.tar.gz | tar xz
./pagemink-0.2.0-macos-arm64/pagemink --help
```

The macOS binaries are not notarized. If you download the archive with a browser and macOS refuses to open it, use the command above instead.

### Build from source

Requires a stable Rust toolchain:

```sh
cargo build --release --locked
./target/release/pagemink --help
```

## Usage

From an extracted release folder, invoke `./pagemink` (macOS/Linux) or `.\pagemink.exe` (Windows).

```sh
# Single-file conversion
pagemink convert book.epub book.md                       # EPUB → Markdown
pagemink convert book.azw3 book.epub                     # Kindle → EPUB
pagemink convert draft.md draft.epub --title "My Book"   # Markdown → EPUB
pagemink convert book.epub book.azw3                     # EPUB → standalone KF8
pagemink convert book.epub book.mobi                     # EPUB → legacy MOBI
pagemink convert book.epub book.docx                     # EPUB → DOCX
pagemink convert book.epub book.kepub.epub               # EPUB → Kobo KEPUB
pagemink convert book.epub book.htmlz                    # EPUB → HTMLZ
pagemink convert book.epub book.txt                      # EPUB → plain text
pagemink convert manuscript.docx manuscript.epub         # DOCX / FB2 / HTML / CBZ / TXT → EPUB

# Inspect metadata
pagemink info book.mobi

# Convert a directory in parallel
pagemink batch ./books --to epub --out ./converted

# Find problems in EPUB files
pagemink check book.epub ./books

# Convert, then list what was kept and lost
pagemink convert book.epub book.docx --report
```

**Options:**
- `--title`, `--author`, `--lang`: override metadata when converting Markdown, TXT, DOCX, FB2, HTML, or CBZ to EPUB.
- `--omit-image-descriptions`: exclude image alt text on EPUB/KEPUB → TXT (`convert` and `batch --to txt`).
- `--out`: `batch` repeats the source folder structure there, so books that share a file name stay apart. If two formats of one book would produce the same output, the later one is named after its source format, such as `book (mobi).epub`.
- `--force`: overwrite existing outputs in `batch`. Without it, existing files are skipped.
- Markdown exports containing images or embedded fonts write a companion `<stem>_images/` folder beside the `.md` file.

## Supported formats

| Input | Output |
| --- | --- |
| EPUB (`.epub`) | Markdown, TXT, HTMLZ, MOBI, AZW3, DOCX, Kobo KEPUB |
| Kobo KEPUB (`.kepub.epub`, `.kepub`) | Markdown, TXT, HTMLZ, MOBI, AZW3, DOCX |
| Markdown (`.md`, `.markdown`) | EPUB |
| Kindle (`.mobi`, `.azw`, `.azw3`, `.prc`, DRM-free) | EPUB, Markdown |
| Plain text (`.txt`) | EPUB |
| Word (`.docx`) | EPUB |
| FictionBook 2 (`.fb2`, `.fb2.zip`) | EPUB |
| HTML (`.html`, `.htm`, `.xhtml`, `.htmlz`) | EPUB |
| Comic Book ZIP (`.cbz`) | Fixed-layout EPUB |

`pagemink info` inspects EPUB, KEPUB, TXT, DOCX, FictionBook, HTML/HTMLZ, CBZ, and Kindle files.

## Check a book and a conversion

### `pagemink check`

Reads every file in an EPUB and lists:

- pictures, stylesheets, fonts, and pages that are missing or not listed in the book
- pictures that are damaged, cut short, or declared as the wrong type
- links and contents entries that lead nowhere
- invalid XHTML, repeated ids, and faults in the package file

`--json` prints the results for scripts. The command fails if it finds an error, or with `--strict` a warning.

It does not replace [EPUBCheck](https://www.w3.org/publishing/epubcheck/), which also checks the full EPUB rules. On 350 books (300 from Project Gutenberg, 49 with complex layouts, and one broken on purpose) the two agreed on 339. EPUBCheck alone found errors in the other 11, and `pagemink check` raised no false alarms.

### `--report`

Reads the converted book back and compares it with the original: words, headings, contents, links, pictures, tables, lists, footnotes, equations, ruby, languages, right-to-left text, bold, italics, and more. Use `--report=json` for scripts. A loss can come from writing the book or from reading it back.

Kept after converting 300 Project Gutenberg books (21.3 million words) from EPUB and reading the result back:

| | Markdown | DOCX | HTMLZ | AZW3 | MOBI | KEPUB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Words lost | 33 | 32 | 0 | 0 | 33 | 0 |
| Pictures, headings, tables | 100% | 100% | 100% | 100% | 100% | 100% |
| Links inside the book | 99.98% | 99.79% | 100% | 100% | 100% | 100% |
| Bold words | 99.6% | 100% | 99.7% | 100% | 99.6% | 99.99% |
| Italic words | 94.4% | 100% | 99.8% | 100% | 94.7% | 100% |
| Contents entries | 85.4% | 89.7% | 100% | 100% | 100% | 100% |
| Words marked as another language | 100% | 100% | 100% | 100% | 73.5% | 100% |
| Definition list entries | 100% | as paragraphs | 100% | 100% | 100% | 100% |

## Benchmarks

Measured with the v0.2.0 code on an Apple M4 (macOS 27.0), running one conversion per fresh process in alternating tool order, including process startup and disk I/O. Full datasets and methodology are documented in [BENCHMARKS.md](BENCHMARKS.md) and [bench/README.md](bench/README.md).

```mermaid
%%{init: {"xyChart": {"width": 760, "height": 440, "showDataLabel": true}, "themeVariables": {"xyChart": {"plotColorPalette": "#f97316"}}}}%%
xychart-beta horizontal
    x-axis ["EPUB → MOBI", "EPUB → AZW3", "EPUB → TXT", "Markdown → EPUB", "EPUB → DOCX", "EPUB → HTMLZ", "AZW3 → EPUB", "EPUB → Markdown", "EPUB → KEPUB", "MOBI → EPUB"]
    y-axis "Calibre 9.20.0 time ÷ PageMink time" 0 --> 60
    bar [58.7, 58.6, 42.1, 41.1, 39.4, 31.2, 27.1, 26.3, 24.5, 23.0]
```

| Route (300 books) | PageMink | Calibre 9.20.0 | Speedup | Median Peak RSS (PageMink / Calibre) |
| --- | ---: | ---: | ---: | ---: |
| EPUB → legacy MOBI | 3.92 s | 230.24 s | **58.7×** | 7.9 / 169.6 MiB |
| EPUB → AZW3 | 2.84 s | 166.56 s | **58.6×** | 6.4 / 151.7 MiB |
| EPUB → TXT | 3.09 s | 129.88 s | **42.1×** | 6.9 / 104.2 MiB |
| Markdown → EPUB | 5.83 s | 239.57 s | **41.1×** | 7.2 / 175.3 MiB |
| EPUB → DOCX | 6.35 s | 250.47 s | **39.4×** | 8.4 / 131.1 MiB |
| EPUB → HTMLZ | 4.96 s | 154.65 s | **31.2×** | 4.9 / 160.5 MiB |
| AZW3 → EPUB | 6.66 s | 180.71 s | **27.1×** | 10.5 / 131.7 MiB |
| EPUB → Markdown | 5.33 s | 140.18 s | **26.3×** | 9.8 / 103.0 MiB |
| EPUB → Kobo KEPUB† | 5.02 s | 122.95 s | **24.5×** | 5.8 / 97.8 MiB |
| MOBI → EPUB\* | 8.30 s | 190.85 s | **23.0×** | 11.6 / 148.1 MiB |

<sub>\*MOBI → EPUB compares the 299 titles both tools converted; Calibre failed on Gutenberg #22167 ([log](bench/release-v0.2.0/kindle/failures/1-pg22167-images-calibre.log)). †KEPUB compares Calibre's direct Kobo transfer (its full conversion took 42.0× as long). [Raw results](bench/release-v0.2.0/).</sub>

<details>
<summary><b>Fidelity highlights & verification</b></summary>
<br>

| Metric | PageMink | Calibre 9.20.0 |
| --- | ---: | ---: |
| Print-page labels in AZW3 PAGE records (73 books) | 15,691 / 15,691 | 0 |
| MathML equations (EPUB → Markdown → EPUB) | 10,281 / 10,281 | 0 |
| Ruby annotations (EPUB → Markdown → EPUB) | 9,605 / 9,605 | 0 |
| Roman, alphabetic, and unmarked list items (DOCX export) | 7,901 / 7,901 | 6,600 / 7,901 |
| Vertical-writing text blocks (5 Japanese EPUBs via Markdown) | 1,971 / 1,971 | 0 |
| Synchronized narration cues (AZW3 round trips) | 1,137 / 1,137 | 0 / 1,137 |
| Native Word footnote & endnote references (9 EPUBs) | 300 / 300 | 32 / 300 |
| Right-to-left text blocks via Markdown | 255 / 255 | 0 / 255 |
| Illustrated table grids via Markdown | 128 / 128 | 0 |
| Definition lists (EPUB → Markdown → EPUB) | 97 / 97 | 0 / 97 |
| Complex EPUB → AZW3 → EPUB round trips with 0 EPUBCheck errors | 47 / 47 | 8 / 43 |

Corpus and fixture verification: [corpus/README.md](corpus/README.md) · [tests/KINDLE.md](tests/KINDLE.md) · [bench/FIDELITY.md](bench/FIDELITY.md) · [BENCHMARKS.md](BENCHMARKS.md)

</details>

## Limitations

- **Unsupported formats:** KFX, AZW4, PDF, and DRM-protected books are not supported. Writing FB2, standalone HTML, or CBZ is not supported.
- **Markdown round trips:** Complex page layout, conditional CSS, scripting, narration, and interactive widgets are not preserved through Markdown.

<details>
<summary><b>Per-route conversion details</b></summary>
<br>

| Route | Preserved | Out of scope |
| --- | --- | --- |
| **EPUB ↔ Markdown** | Headings, nested contents, links/anchors, footnotes, languages, tables, MathML, ruby, verse, RTL/vertical text, print-page markers, embedded text fonts (in `<stem>_images/`) | Complex layout, conditional CSS, scripts, narration, interactivity |
| **EPUB → MOBI** | Reflowable MOBI 6 (PalmDOC), nested TOC, print-page maps, internal links, JPEG/PNG/GIF (WebP → PNG/APNG) | Embedded fonts, SVG, fixed layout, full CSS cascade |
| **EPUB → AZW3** | Standalone KF8 (PalmDOC), XHTML, nested TOC, CSS, SVG, raster images, TTF/OTF/WOFF/WOFF2/obfuscated fonts, MP3/MP4/WebM media, WebVTT/TTML captions, SMIL overlays (on reimport) | Native Kindle narration, scripts, fixed-layout device quirks |
| **Kindle → EPUB** | Rebuilt EPUB with PAGE records / page lists / chapter markers; BMP → lossless PNG | Exact legacy pagination; unreadable/oversized bitmaps skipped |
| **EPUB → KEPUB** | Kobo spans on reflowable XHTML; retains package, TOC, assets, fonts, and fixed-layout pages | Signed or DRM-protected EPUBs |
| **EPUB ↔ DOCX** | Native paragraphs, headings, lists (incl. Roman/alpha), tables/merges, images, static SVG + PNG fallback, alt text, languages, RTL, bold and italics set by CSS, page breaks, MathML ↔ Word equations, ruby ↔ phonetic guides, footnotes/endnotes, embedded TTF/OTF outlines (DOCX → EPUB) | Full EPUB stylesheet layout; Word headers/footers, theme fonts, decorative picture bullets |
| **FB2 → EPUB** | Nested TOC, notes, verse, tables, contributor metadata, embedded raster images (single FB2 per `.fb2.zip`) | Unsupported binary assets; uses built-in stylesheet |
| **HTML / HTMLZ → EPUB** | Local linked HTML chapters, CSS & `@import`, raster images, linked/inline static SVG, fonts | Scripts, remote resources |
| **EPUB → HTMLZ** | Original chapters, stylesheets, fonts, and directory layout with root `index.html` and TOC | Remote resource bundling |
| **CBZ → EPUB** | JPEG/PNG/GIF/WebP pages in natural order, wide spreads, `ComicInfo.xml` metadata/cover/bookmarks/RTL | Non-CBZ comic formats |
| **TXT ↔ EPUB** | UTF-8, UTF-16 (BOM), Windows-1252; line breaks, indentation, form-feed splits, numbered headings; spine-order UTF-8 export with optional alt text | Styling, links, artwork |

</details>

## Project layout

| Path | Contents |
| --- | --- |
| [`src/`](src/) | Rust CLI, library, format readers, and exporters ([`src/mobi/`](src/mobi/) holds the Kindle parser) |
| [`tests/`](tests/) | Integration, round-trip, and Kindle fixture tests (`cargo test --locked`) |
| [`web/`](web/) | Web app that runs the converter in the browser |
| [`bench/`](bench/) | Benchmark harnesses, conformance checks, and recorded datasets |
| [`corpus/`](corpus/) | Pinned corpus manifest and fetch scripts |

See [DEVELOPMENT.md](DEVELOPMENT.md) for build instructions, test suites, and benchmark reproduction.

## License

MIT — see [LICENSE](LICENSE).
