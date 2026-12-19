# Gutenberg Kindle corpus and EPUBCheck

The Kindle corpus uses both editions that Project Gutenberg publishes for each of the [300 pinned titles](../corpus/manifest.csv). It attempts 300 older-Kindle downloads and 300 KF8 downloads. The edition label tracks the download link. The conversion results record the actual container and compression that pagemink detected.

For a wall-time and memory comparison with Calibre on these inputs, see the [MOBI and AZW3 to EPUB benchmark](README.md#mobi-and-azw3-to-epub).

Run from the repository root with Python 3.10+, Java 17+ and the [official EPUBCheck distribution](https://www.w3.org/publishing/epubcheck/docs/installation/). Extract the complete distribution so its `lib` folder sits next to `epubcheck.jar`.

```sh
cargo build --release --locked
mkdir -p bench/runs
python3 corpus/fetch_kindle.py bench/runs/kindle-inputs.csv --expect bench/kindle-baseline/inputs.csv
python3 bench/kindle.py bench/runs/kindle-inputs.csv bench/runs/kindle-repeat \
  --epubcheck /path/to/epubcheck.jar
```

Pass `--java /path/to/java` to use the runtime bundled with Android Studio. The download script verifies SHA-256 for available editions from the reference run. Gutenberg can regenerate these files, so each checksum mismatch appears in the download manifest.

The runner checks every downloaded file against the manifest, inspects the declared DRM status, and converts each DRM-free file to EPUB. Conversion time and peak RSS use the same measurement as the [EPUB benchmark](README.md). The output directory retains generated EPUBs, any conversion logs, and the official JSON reports. The batch wrapper calls EPUBCheck's [Java API](https://www.w3.org/publishing/epubcheck/docs/java-library/) and uses its JSON report implementation. It reuses one JVM per worker. Use `--workers` to set the number of independent JVMs, or `--resume-validation` to retain completed reports and continue validation on an existing run.

A successful conversion produces a nonempty EPUB and exits zero. EPUBCheck results distinguish clean files, warnings, errors or fatal errors, and unavailable reports. Exit status 1 indicates a conversion failure, an EPUBCheck error, or an unavailable report.

## Baseline results

The run used pagemink 0.1.0 built from `1fbae64` and EPUBCheck 5.4.0 on macOS arm64. All 600 inputs were DRM-free and used PalmDOC compression. The older-Kindle downloads were legacy MOBI, and the newer downloads were standalone KF8/AZW3. The separate [libmobi fixtures](../tests/KINDLE.md) cover HUFF/CDIC, combo files, nested navigation and embedded fonts.

| Edition | Converted | Clean | Warnings only | Errors |
| --- | ---: | ---: | ---: | ---: |
| Older Kindle (MOBI) | 300 / 300 | 0 | 0 | 300 |
| Kindle KF8 (AZW3) | 300 / 300 | 71 | 155 | 74 |
| Total | 600 / 600 | 71 | 155 | 374 |

EPUBCheck reported no fatal errors. It flagged XHTML parsing or schema errors (`RSC-005`) in all 300 legacy MOBI EPUBs and 52 KF8 EPUBs. Legacy markup in the MOBI outputs included obsolete `align`, `height`, and `width` attributes. Fragment-reference errors (`RSC-012`) occurred in 36 KF8 EPUBs. Some KF8 outputs had both errors.

[Input checksums](kindle-baseline/inputs.csv) · [Per-file results](kindle-baseline/results.csv) · [Run metadata](kindle-baseline/run.json) · [Summary](kindle-baseline/summary.json)

## Conformance rerun

PageMink built from `d601f53` converted the same 600 pinned editions. Official EPUBCheck 5.4.0 reported zero errors and zero warnings on all 600 EPUBs.

| Edition | Converted | Clean | Warnings only | Errors |
| --- | ---: | ---: | ---: | ---: |
| Older Kindle (MOBI) | 300 / 300 | 300 | 0 | 0 |
| Kindle KF8 (AZW3) | 300 / 300 | 300 | 0 | 0 |

The legacy markup and TOC fixes brought the initial rerun to 597 clean EPUBs. The final three KF8 failures were `RSC-005` errors involving tables in paragraphs, a page-break marker directly inside a table row, and nested anchors. The targeted repairs preserve their text and link targets. A separate EPUBCheck pass also found zero errors or warnings in the four [libmobi fixture outputs](../tests/KINDLE.md).

[Per-file results](kindle-conformance/results.csv) · [Run metadata](kindle-conformance/run.json) · [Summary](kindle-conformance/summary.json)

## Fidelity rerun

The conversion fixes were checked against the pinned inputs with pagemink built from `e48da57`.

| Check | Result |
| --- | --- |
| KF8 cover pages | All 300 pages reference the original packaged JPEG directly. The new image bytes match the raster in each previous SVG wrapper. |
| Legacy MOBI table anchors | The source-offset audit checked 29,723 anchors across all 300 books. It found zero misplaced anchors, down from 149 across 17 books. |
| EPUB conformance | EPUBCheck 5.4.0 reported zero warnings or errors on all 600 Kindle conversions. |
| EPUB to Markdown | All 300 books converted. Source comparison verified 297 author entries, including three books with multiple authors, plus 18 translator and 13 editor credits. |
| Headerless tables | The Markdown corpus contains 358 HTML tables and zero synthetic empty pipe-table headers. Tables with a usable source header can still use pipe syntax. |

The [Calibre timings](README.md) describe the earlier benchmark builds. The fidelity checks use the updated converter.

[Per-file EPUBCheck results](kindle-fidelity/results.csv) · [Run metadata](kindle-fidelity/run.json) · [Summary](kindle-fidelity/summary.json)

## Release candidate conformance audit

PageMink built from source commit `6ec21f9d9938f052042f246c8668725def8b8d48` converted all 600 pinned Kindle editions to EPUB. The binary SHA-256 was `4f54718c0d052d354b8fadb68dc6d020e261f53654e4ccb5421e2869c808aae9`. The frozen audit source has `src` Git tree `6cc77e81fe709a2f3b61df61263bfd183fc92679`. Official EPUBCheck 5.4.0 marked every output valid with **zero warnings, errors, or fatal errors**.

| Edition | Converted | EPUBCheck valid | Warnings | Errors |
| --- | ---: | ---: | ---: | ---: |
| Legacy MOBI | 300 / 300 | 300 | 0 | 0 |
| KF8/AZW3 | 300 / 300 | 300 | 0 | 0 |

The corpus manifest pins all 600 inputs by SHA-256. The [run metadata](kindle-release/run.json) records the converter, EPUBCheck, and input hashes. [Per-input results](kindle-release/results.csv) · [Summary](kindle-release/summary.json) · [Content fidelity audit](FIDELITY.md#release-candidate-audit)

Conversions and validation ran alongside other work. Their recorded elapsed times are audit metadata and do not replace the sequential [performance benchmark](README.md).

## Integrated build

PageMink built from `bc8f0f4` converted all 600 pinned Kindle editions. EPUBCheck 5.4.0 reported zero warnings or errors in all 600 outputs. The cover check found all 300 KF8 covers pointing to the original packaged JPEG. The legacy MOBI source-offset audit found zero missing or misplaced anchors across 29,723 targets.

[Per-file EPUBCheck results](kindle-integrated/results.csv) · [Run metadata](kindle-integrated/run.json) · [Summary](kindle-integrated/summary.json) · [Integrated content fidelity results](FIDELITY.md#integrated-build)

## Kindle reader integration

PageMink built from `6ce1ae9` converted all 600 pinned inputs after integrating the Kindle resource bounds and legacy MOBI navigation fixes. EPUBCheck 5.4.0 found **zero errors and warnings** across all 600 outputs.

| Check | Legacy MOBI | KF8/AZW3 |
| --- | ---: | ---: |
| Converted and passed EPUBCheck | 300/300 | 300/300 |
| Reading-order body text matches the preceding build after whitespace normalization | 300/300 | 300/300 |
| Manifest assets match byte for byte | 300/300 | 300/300 |
| Source-offset links that now point to another page | 1,820 body links and 30 contents links | 0 |
| Unresolved internal links or duplicate IDs | 0 | 0 |

The preceding build came from `292dfb1` with the same conversion source as `b0ac5b8`. The audit hashes the text in reading order and compares each packaged manifest asset. It matches source-offset links by their containing document, position, and fragment, then checks changes to the destination document. The unit test for a target at a page boundary verifies that it lands on the following page. This link audit covers the EPUB content and navigation documents. The mixed-compression libmobi fixture checks also passed.

Use `pagemink batch <kindle-dir> --to epub --out <previous-epubs>` with the preceding build. Use the corpus validation command above with the integrated build to produce `<current-run>/epubs`.

```sh
python3 bench/kindle_links.py bench/kindle-baseline/inputs.csv \
  <previous-epubs> <current-run>/epubs <links.csv>
```

[Per-file EPUBCheck results](kindle-reader-integration/results.csv) · [Run metadata](kindle-reader-integration/run.json) · [Summary](kindle-reader-integration/summary.json) · [Per-book preservation and link audit](kindle-reader-integration/links.csv)

## Embedded bitmap artwork

The pinned libmobi fixture `sample-textread.mobi` contains a 239 × 239 paletted BMP. The decoder preserves every pixel in PNG, and PageMink updates the manifest and XHTML reference. PNG is a [core EPUB media type](https://www.w3.org/TR/epub-33/#sec-core-media-types). EPUBCheck 5.4.0 flagged the original PageMink and Calibre 9.20.0 outputs because both referenced BMP directly without a fallback. PageMink from `68927a2` passes with zero errors and warnings.

| Output | Artwork format | Decoded pixels match | EPUBCheck errors | Warnings |
| --- | --- | ---: | ---: | ---: |
| PageMink before, `2b4493a` | BMP | Yes | 1 | 0 |
| PageMink after, `68927a2` | PNG | Yes | 0 | 0 |
| Calibre 9.20.0 | BMP | Yes | 1 | 1 |

To reproduce, install Pillow for the independent pixel comparison, obtain the pinned [libmobi fixture](../tests/KINDLE.md), and set `PAGEMINK_BEFORE` and `EPUBCHECK_JAR` to the previous executable and the validator JAR.

```sh
audit=target/bitmap-audit
fixture=target/libmobi-reference/tests/samples/sample-textread.mobi
mkdir -p "$audit/before" "$audit/after" "$audit/calibre"
"$PAGEMINK_BEFORE" convert "$fixture" "$audit/before/sample-textread.epub"
target/release/pagemink convert "$fixture" "$audit/after/sample-textread.epub"
ebook-convert "$fixture" "$audit/calibre/sample-textread.epub" --epub-version 3 --no-default-epub-cover
for tool in before after calibre; do
  java -cp "$EPUBCHECK_JAR" bench/EpubCheckBatch.java "$audit/$tool" "$audit/$tool" 0 1
done
python3 bench/kindle_bitmap.py "$fixture" "$audit" "$audit/pixels.csv"
```

[Pixel hashes and validator results](kindle-bitmap/pixels.csv)

The updated reader also reuses the file data it already loaded when reading Kindle headers. All 600 Gutenberg corpus outputs had identical EPUB members compared with `2b4493a` after excluding the generated OPF modification timestamp. All 600 corpus outputs and all nine convertible libmobi fixtures had zero EPUBCheck errors and warnings. [600-file results](kindle-bitmap/corpus/results.csv) · [Corpus run metadata](kindle-bitmap/corpus/run.json) · [libmobi fixture results](kindle-bitmap/libmobi-epubcheck.csv)
