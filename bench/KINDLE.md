# Gutenberg Kindle corpus and EPUBCheck

The Kindle corpus uses both editions that Project Gutenberg publishes for each of the [300 pinned titles](../corpus/manifest.csv). It attempts 300 older-Kindle downloads and 300 KF8 downloads. The edition label tracks the download link. The conversion results record the actual container and compression that bookconv detected.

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

The run used bookconv 0.1.0 built from `1fbae64` and EPUBCheck 5.4.0 on macOS arm64. All 600 inputs were DRM-free and used PalmDOC compression. The older-Kindle downloads were legacy MOBI, and the newer downloads were standalone KF8/AZW3. The separate [libmobi fixtures](../tests/KINDLE.md) cover HUFF/CDIC, combo files, nested navigation and embedded fonts.

| Edition | Converted | Clean | Warnings only | Errors |
| --- | ---: | ---: | ---: | ---: |
| Older Kindle (MOBI) | 300 / 300 | 0 | 0 | 300 |
| Kindle KF8 (AZW3) | 300 / 300 | 71 | 155 | 74 |
| Total | 600 / 600 | 71 | 155 | 374 |

EPUBCheck reported no fatal errors. It flagged XHTML parsing or schema errors (`RSC-005`) in all 300 legacy MOBI EPUBs and 52 KF8 EPUBs. Legacy markup in the MOBI outputs included obsolete `align`, `height`, and `width` attributes. Fragment-reference errors (`RSC-012`) occurred in 36 KF8 EPUBs. Some KF8 outputs had both errors.

[Input checksums](kindle-baseline/inputs.csv) · [Per-file results](kindle-baseline/results.csv) · [Run metadata](kindle-baseline/run.json) · [Summary](kindle-baseline/summary.json)

## Conformance rerun

Bookconv built from `d601f53` converted the same 600 pinned editions. Official EPUBCheck 5.4.0 reported zero errors and zero warnings on all 600 EPUBs.

| Edition | Converted | Clean | Warnings only | Errors |
| --- | ---: | ---: | ---: | ---: |
| Older Kindle (MOBI) | 300 / 300 | 300 | 0 | 0 |
| Kindle KF8 (AZW3) | 300 / 300 | 300 | 0 | 0 |

The legacy markup and TOC fixes brought the initial rerun to 597 clean EPUBs. The final three KF8 failures were `RSC-005` errors involving tables in paragraphs, a page-break marker directly inside a table row, and nested anchors. The targeted repairs preserve their text and link targets. A separate EPUBCheck pass also found zero errors or warnings in the four [libmobi fixture outputs](../tests/KINDLE.md).

[Per-file results](kindle-conformance/results.csv) · [Run metadata](kindle-conformance/run.json) · [Summary](kindle-conformance/summary.json)
