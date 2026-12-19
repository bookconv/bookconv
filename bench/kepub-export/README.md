# EPUB to Kobo KEPUB

PageMink adds Kobo reading-position spans to the reflowable XHTML chapters inside the original EPUB. It keeps the original EPUB package, links, navigation, images, fonts, and stylesheets. Spine entries marked as fixed layout are copied unchanged. The tests exercise prefixed XHTML, UTF-16, fixed-layout entries, nested inline formatting, and existing anchors. Physical Kobo rendering and reading-position sync remain untested. [KEPUB markup reference](https://pkg.go.dev/github.com/pgaskin/kepubify/v5/kepub)

## Comparison

The benchmark uses 300 checksum-pinned Gutenberg EPUBs and Calibre 9.20.0 on an Apple M4 running macOS 27.0. The harness runs one conversion at a time and rotates the three commands across input positions. Wall time includes application startup and output writes. Other test and validation processes ran concurrently during parts of the run. [Corpus provenance](../../corpus/README.md) · [Per-book timings](results.csv) · [Summary](summary.json) · [Run metadata and binary hashes](run.json)

Calibre's device-transfer path invokes `calibre-debug --kepubify INPUT.epub`. The default full conversion invokes `ebook-convert INPUT.epub OUTPUT.kepub` and can rebuild the package and change the document structure. The device-transfer comparison measures the equivalent route. [Calibre device-transfer CLI](https://manual.calibre-ebook.com/generated/en/calibre-debug.html) · [Calibre full KEPUB export](https://manual.calibre-ebook.com/generated/en/ebook-convert.html#kepub-output-options)

## Performance

| Converter | Completed | Total wall time | Median peak RSS | Output bytes |
| --- | ---: | ---: | ---: | ---: |
| PageMink | 300/300 | 6.102 s | 5.5 MiB | 216,050,035 |
| Calibre device transfer | 300/300 | 163.341 s | 97.6 MiB | 214,829,560 |
| Calibre full conversion | 300/300 | 286.184 s | 115.0 MiB | 220,483,990 |

PageMink was **26.8× faster** than Calibre's device-transfer path and **46.9× faster** than its full conversion. The benchmark used the writer introduced in `f6a2e87`. The tested final build produced byte-identical KEPUBs for all 300 inputs.

## Fidelity and validation

The audit compares normalized word order in the XHTML spine and SHA-256 hashes of unique manifest images. It also checks each source TOC's original path and bytes, the OPF bytes, and all archive resources outside the XHTML spine. To verify that the Kobo markup leaves the original chapter bytes intact, the audit removes the generated spans, wrappers, and styles from PageMink's exported chapters and compares what remains with the original bytes. [Per-book fidelity and EPUBCheck results](fidelity.csv)

| Measure | PageMink | Calibre device transfer | Calibre full conversion |
| --- | ---: | ---: | ---: |
| Exact normalized word order | 300/300 books | 300/300 books | 300/300 books |
| Original EPUB image hashes retained | 2,535/2,535 | 2,535/2,535 | 2,534/2,535 |
| Byte-identical OPF | 300/300 | 0/300 | 0/300 |
| Byte-identical TOC files at their original paths | 300/300 | 300/300 | 0/300 |
| Identical resource bytes and paths outside the XHTML spine | 4,088/4,088 | 3,788/4,088 | 2,538/4,088 |
| Original chapter bytes recovered by removing PageMink's KEPUB markup | 3,650/3,650 | — | — |
| EPUBCheck with zero errors | 296/300 books | 0/300 books | 0/300 books |
| EPUBCheck with new errors | 0/300 books | 300/300 books | 300/300 books |

Each route preserved the order of all 21,293,104 normalized source words. PageMink added 1,388,485 Kobo locations. PageMink's four failing EPUBCheck reports match the input errors in Gutenberg books 463, 16314, 23209, and 30514. Its 300 output reports have zero warnings.
Calibre's device-transfer outputs triggered EPUB 2 schema errors on inserted attributes. Its full conversions triggered `OPF-014` for missing `scripted` declarations. EPUBCheck evaluates EPUB conformance, while Kobo firmware behavior requires separate device testing.

EPUBCheck 5.4.0 validates the files against their declared EPUB version. A pre-existing error is matched by message ID and text within the same book, with repeated messages counted. The JSON reports use the Gutenberg filenames for the source and numeric benchmark IDs for the output.

## Fixed-layout comparison

The fixed-layout run covers ten checksum-pinned publisher EPUBs from the complex corpus. They contain 96 pre-paginated XHTML, SVG, or raster spine items. Four also contain reflowable chapters. The audit compares the original and exported page bytes and hashes screenshots made in Chromium at each source page's own viewport, with scripts disabled and remote requests blocked. It pairs pages by archive path and falls back to spine order when both spines have the same length. Physical Kobo rendering remains untested. [Source provenance](../complex/README.md#what-is-in-it) · [Per-book results and input hashes](fixed-layout/books.csv) · [Per-page render and archive hashes](fixed-layout/pages.csv)

| Measure | PageMink | Calibre device transfer | Calibre full conversion |
| --- | ---: | ---: | ---: |
| Books converted | 10/10 | 9/10 | 6/10 |
| Original fixed pages paired | 96/96 | 83/96 | 55/96 |
| Paired pages with identical bytes | 96/96 | 28/83 | 0/55 |
| Paired pages still marked fixed layout | 96/96 | 83/83 | 0/55 |
| Paired pages with identical Chromium screenshots | 96/96 | 79/83 | 7/55 |
| Converted books with zero EPUBCheck errors | 8/10 | 0/9 | 0/6 |

PageMink preserved the package document in all ten EPUBs and changed only the nine reflowable chapters. The two output errors already occurred in the source files, and all ten outputs had zero warnings. Calibre's device-transfer path failed on the JPEG-spine edition of *Haruko*. Its full converter failed on that edition and three other raster- or SVG-spine books. [EPUBCheck results](fixed-layout/epubcheck.csv) · [Conversion failures](fixed-layout/failures.csv)

PageMink now resolves declared aliases for the EPUB rendition vocabulary in the global layout declaration and in individual spine overrides. An alias-only variant of *The Voyage of Life* used `page:` in place of `rendition:` throughout its OPF. The previous build changed all four fixed pages and matched none of their original screenshots. The updated build added Kobo positions to the reflowable introduction and preserved all four pages byte for byte, with four exact screenshot matches. All 300 Gutenberg KEPUBs were byte-identical across the two builds. [EPUB 3.3 layout definitions](https://www.w3.org/TR/epub-33/) · [Build and tool versions](fixed-layout/run.json) · [Gutenberg regression results](fixed-layout/gutenberg.csv)

### Fixed-layout timing

On the Apple M4, PageMink completed 30/30 attempts and Calibre device transfer completed 27/30 across three passes through the ten books. Calibre failed on the same JPEG-spine input in each pass. For the 27 paired successes, PageMink took **0.173 s** total at **4.0 MiB** median peak RSS. Calibre took **8.497 s** at **93.1 MiB**. The **49.0×** wall-time ratio includes process startup and output writes. The run was serial and alternated tool order across input positions and repeats. [Per-attempt timings](fixed-layout/timing.csv) · [Run metadata](fixed-layout/run.json)

### Reproduce the fixed-layout comparison

Download the complex sources with `python3 -B bench/complex/fetch.py`. Place the ten EPUBs listed under PageMink in [books.csv](fixed-layout/books.csv) in an empty source directory and verify their SHA-256 values. Install Google Chrome and Pillow, and run `npm --prefix web ci` for Playwright.

```sh
cargo build --release --locked
run=bench/runs/kepub-fixed
mkdir -p "$run/pagemink" "$run/calibre-kobo" "$run/calibre"
for file in "$run"/source/*.epub; do
  name=$(basename "$file" .epub)
  target/release/pagemink convert "$file" "$run/pagemink/$name.kepub.epub"
  if calibre-debug --kepubify "$file"; then
    mv "$run/source/$name.kepub.epub" "$run/calibre-kobo/$name.kepub.epub"
  fi
  if ebook-convert "$file" "$run/calibre/$name.kepub"; then
    mv "$run/calibre/$name.kepub" "$run/calibre/$name.kepub.epub"
  fi
done
node bench/kepub-export/audit_fixed_layout.mjs "$run/source" \
  "$run/pagemink" "$run/calibre-kobo" "$run/calibre" > "$run/render.json"
for tool in source pagemink calibre-kobo calibre; do
  mkdir -p "$run/check/$tool"
  java -cp "$EPUBCHECK_JAR" bench/EpubCheckBatch.java "$run/$tool" "$run/check/$tool" 0 1
done
python3 -B bench/kepub-export/benchmark.py "$run/source" \
  target/release/pagemink "$run/timing" > "$run/timing.csv"
```

## Synchronized narration comparison

The narration run uses the four checksum-pinned EPUBs in the complex corpus with chapter-linked media overlays. It covers three editions of *Kusamakura* and one edition of *Moby-Dick*. The audit follows the OPF manifest links to SMIL files, then resolves each cue's text fragment and audio file. It compares text with whitespace normalized, audio by SHA-256, and the recorded start and end offsets. It also checks each chapter's cue order, original SMIL bytes, and package metadata for narration. One publisher archive contains an extra SMIL file that the manifest does not attach to any chapter. The audit counts the cues a compliant reading system can discover through the manifest. [EPUB 3.3 media overlays](https://www.w3.org/TR/epub-33/#sec-media-overlays) · [Per-book results and input hashes](media-overlays/overlays.csv)

| Measure | PageMink | Calibre device transfer | Calibre full conversion |
| --- | ---: | ---: | ---: |
| Books converted | 4/4 | 4/4 | 4/4 |
| Original ordered chapter sequences matched | 7/7 | 7/7 | 0/7 |
| Cues with matching text, audio and offsets | 1,137/1,137 | 1,137/1,137 | 0/1,137 |
| Original linked SMIL files matched by bytes | 7/7 | 7/7 | 0/7 |
| Original audio assets matched by bytes per book | 6/6 | 6/6 | 0/6 |
| Original narration metadata records matched | 16/16 | 16/16 | 0/16 |
| Outputs with zero EPUBCheck errors | 4/4 | 0/4 | 0/4 |

PageMink and Calibre's device-transfer path kept the complete chapter-linked narration. Calibre's full conversion removed the media-overlay links, SMIL files, and audio assets. EPUBCheck 5.4.0 found zero new errors or warnings in PageMink's outputs. Each Calibre device-transfer output reported `OPF-014` for an XHTML document missing a scripted declaration. Three PageMink outputs retain the same `OPF-086c` warning as their corresponding source book. Audio playback and highlighting on Kobo hardware remain untested. [Per-file EPUBCheck results](media-overlays/epubcheck.csv)

On the Apple M4, both PageMink and Calibre device transfer completed **12/12** attempts across three serial passes with alternating tool order. PageMink took **0.586 s** total at **5.9 MiB** median peak RSS. Calibre took **9.555 s** at **182.7 MiB**. PageMink was **16.3× faster** at this sample size, including startup and output writes. [Per-attempt timings](media-overlays/timing.csv) · [Run metadata](media-overlays/run.json)

To reproduce, use the [fixed-layout procedure](#reproduce-the-fixed-layout-comparison) with the four source files from [overlays.csv](media-overlays/overlays.csv) in a new run directory. Replace the Chromium audit with this command. The converter, EPUBCheck, and timing commands apply to both runs.

```sh
python3 -B bench/kepub-export/audit_media_overlays.py "$run/source" \
  "$run/pagemink" "$run/calibre-kobo" "$run/calibre" > "$run/overlays.csv"
```

## Reproduce

Install Calibre, EPUBCheck 5.4.0 with Java, and the [fidelity audit's Python dependencies](../FIDELITY.md#reproduce). Set `EPUBCHECK_JAR` to the absolute path of EPUBCheck's JAR.

```sh
cargo build --release --locked
python3 -B corpus/fetch.py
python3 -B bench/run.py --kepub-export --keep-outputs --out-dir bench/runs/epub-kepub

run=bench/runs/epub-kepub
mkdir -p "$run/check/source"
java -cp "$EPUBCHECK_JAR" bench/EpubCheckBatch.java corpus/books "$run/check/source" 0 1
for tool in pagemink calibre-kobo calibre; do
  mkdir -p "$run/check/$tool"
  java -cp "$EPUBCHECK_JAR" bench/EpubCheckBatch.java \
    "$run/outputs/$tool/1" "$run/check/$tool" 0 1
done
python3 -B bench/kepub-export/audit.py --outputs "$run/outputs" \
  --source-reports "$run/check/source" --output-reports "$run/check" > "$run/fidelity.csv"
```
