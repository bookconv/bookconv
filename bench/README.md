# Conversion benchmarks

See [content fidelity](FIDELITY.md) for the text and image retention comparison and [Kindle corpus and EPUBCheck](KINDLE.md) for the paired Gutenberg Kindle editions and output conformance results. The [complex-layout corpus](complex/README.md) covers books that are not Gutenberg editions (fixed layout, MathML, vertical text, footnotes, large tables, code) and lists what still goes wrong on them.

Run from the repository root with Python 3.10 or later on macOS or Linux. Build bookconv in release mode and install [Calibre](https://calibre-ebook.com/download) for its `ebook-convert` CLI.

```sh
cargo build --release --locked
python3 corpus/fetch.py
python3 bench/run.py
```

See the [corpus README](../corpus/README.md) for the exact GitHub release snapshot and provenance. Use `--bookconv` and `--calibre` to point at specific binaries. On macOS the runner also checks the default Calibre application path when the CLI is absent from PATH.

```sh
python3 bench/run.py --limit 5
python3 bench/run.py --repeats 3 --timeout 120 --out-dir bench/runs/baseline
```

Both converters get the same checksum-verified EPUB. The runner starts a fresh process for each conversion and runs one conversion at a time. It alternates which tool starts each pair and reverses that order on the next repeat. Bookconv writes Markdown. Calibre uses its [TXT output with Markdown formatting](https://manual.calibre-ebook.com/generated/en/ebook-convert.html#txt-output-options) through `--txt-output-formatting markdown`. Output size is recorded. Conversion success means a zero exit code and a nonempty output. Comparing the content or quality of those outputs is outside this benchmark.

Wall time includes process startup and output writing. The OS reports peak RSS for each command via `wait4`, normalized to bytes (macOS reports bytes and Linux reports KiB). This metric is the process peak and should not be read as the simultaneous sum of a converter's process tree. The run uses the existing filesystem cache and records each attempt, including failures.

Each run writes to a new directory under `bench/runs/` by default.

| File | Contents |
| --- | --- |
| `results.csv` | One row per tool, book, and repeat with status, exit code, wall time, peak RSS, and output size |
| `summary.json` | Per-tool counts, summed wall time, successful-run medians, and max peak RSS |
| `run.json` | Platform, tool versions, binary and corpus fingerprints, and run settings |
| `failures/` | Captured stdout and stderr for failures, referenced by the corresponding CSV row |

Exit status 0 means all conversions succeeded. Status 1 means one or more conversions failed. Status 2 means preflight failed or a converter executable changed during the run. A timeout terminates the command's process group, records a failure, and continues. The CSV is flushed after each attempt.

## Baseline

One pass over all 300 EPUBs on an Apple M4 with macOS 27.0, using the original bookconv 0.1.0 release build and Calibre 9.20.0. Total wall time is the sum of the individual conversions for each tool.

| Tool | Successful | Failures | Total wall time | Median wall time | Median peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| bookconv | 300 | 0 | 8.01 s | 20.6 ms | 6.9 MiB |
| Calibre | 300 | 0 | 322.01 s | 920.4 ms | 103.4 MiB |

[Per-book results](baseline/results.csv) · [Run metadata](baseline/run.json) · [Summary](baseline/summary.json)

## MOBI and AZW3 to EPUB

```sh
mkdir -p bench/runs
python3 corpus/fetch_kindle.py bench/runs/kindle-inputs.csv --expect bench/kindle-baseline/inputs.csv
python3 bench/run.py --kindle
```

The runner verifies all 600 files against the pinned [Kindle input checksums](kindle-baseline/inputs.csv). Gutenberg uses the `.mobi` extension for both downloads. The file headers identify 300 as legacy MOBI and 300 as standalone KF8/AZW3. Both tools receive the original files and write EPUB using their default settings. Tool order alternates within each format.

The Kindle summary reports each format separately. It calculates the speed ratio by dividing Calibre's summed wall time by bookconv's for the same successful input and repeat pairs. The conversion status measures exit code and output size. See the [separate EPUBCheck run](KINDLE.md#conformance-rerun) for bookconv output conformance.

### Kindle baseline

One pass over 600 inputs on an Apple M4 running macOS 27.0, using bookconv 0.1.0 built from `5448444` and Calibre 9.20.0. Other workloads on the Mac varied during the run. The figures describe this run under shared load.

| Input | Converted (bookconv / Calibre) | Matched total time (bookconv / Calibre) | Calibre / bookconv time | Median peak RSS (bookconv / Calibre) |
| --- | ---: | ---: | ---: | ---: |
| MOBI | 300/300 · 299/300 | 14.24 s · 725.43 s | 51.0× | 9.8 MiB · 149.5 MiB |
| AZW3 | 300/300 · 300/300 | 12.32 s · 691.02 s | 56.1× | 8.9 MiB · 132.4 MiB |

The MOBI timing covers the 299 inputs both tools converted. Calibre's default EPUB output reported a `SplitError` on Project Gutenberg title 22167, and bookconv converted that input successfully. The bookconv binary and input checksums also match the separate EPUBCheck run, which reported zero errors and warnings for all 600 bookconv outputs. [Calibre failure log](kindle-performance/failures/1-pg22167-images-calibre.log) · [Bookconv conformance](KINDLE.md#conformance-rerun)

[Per-input results](kindle-performance/results.csv) · [Run metadata](kindle-performance/run.json) · [Summary](kindle-performance/summary.json)

### Kindle reader integration spot check

After the reader bounds and legacy navigation changes, the same harness timed the first 12 pairs in the pinned manifest with `--kindle --limit 24`. Bookconv from `6ce1ae9` and Calibre 9.20.0 converted every file. The full-corpus baseline above used earlier executables.

| Input | Successful, Bookconv / Calibre | Total wall time, Bookconv / Calibre | Calibre / Bookconv time | Median peak RSS, Bookconv / Calibre |
| --- | ---: | ---: | ---: | ---: |
| Legacy MOBI | 12/12 · 12/12 | 0.282 s · 6.243 s | 22.1× | 11.1 MiB · 153.8 MiB |
| KF8/AZW3 | 12/12 · 12/12 | 0.231 s · 5.803 s | 25.2× | 10.0 MiB · 132.5 MiB |

[Timings](kindle-reader-integration/timing/results.csv) · [Run metadata](kindle-reader-integration/timing/run.json) · [Full-corpus conformance and link audit](KINDLE.md#kindle-reader-integration)


## Markdown to EPUB

Run `python3 bench/run.py --markdown --out-dir bench/runs/markdown` after restoring the pinned EPUB corpus and building Bookconv in release mode. The harness first derives one Markdown manuscript and its local images from each source EPUB. This preparation is outside the timed region. Both converters take the same Markdown files and receive the same companion assets. The report records SHA-256 and sizes for the derived files in `inputs.csv`.

Calibre runs with Markdown formatting, paragraph detection disabled, and its footnotes, tables, TOC, fenced code and heading attribute extensions enabled. Both converters write EPUB 3. The run stores startup-inclusive wall time, peak RSS and successful output counts in the same format as the other benchmarks. Use `--limit 3` for a smoke run.

The recorded Apple M4 run used Bookconv `b24206a` and Calibre 9.20.0. Each converted all 300 manuscripts. Bookconv used 12.06 s of total wall time and 6.3 MiB median peak RSS. Calibre used 1,219.44 s and 175.3 MiB. Other conversion and validation workloads ran on the host during parts of the benchmark. The 101.1× wall-time ratio describes this run under variable load. [Per-book results](markdown-performance/results.csv) · [Summary](markdown-performance/summary.json) · [Input fingerprints](markdown-performance/inputs.csv) · [Run metadata](markdown-performance/run.json)

## DOCX to EPUB

The comparison uses the repository’s authored [field journal fixture](../tests/fixtures/field-journal.docx) and the [DOCX demo distributed by Calibre](https://manual.calibre-ebook.com/conversion.html#convert-microsoft-word-documents). The files are pinned by byte count and SHA-256. The authored fixture can be regenerated with `python3 tests/docx_fixture.py <path>`. Both converters write EPUB 3. Calibre runs with its generated cover disabled so the comparison focuses on the supplied document.

```sh
mkdir -p bench/runs/docx-inputs
cp tests/fixtures/field-journal.docx bench/runs/docx-inputs/
curl --fail --location https://calibre-ebook.com/downloads/demos/demo.docx \
  --output bench/runs/docx-inputs/calibre-demo.docx
python3 bench/run.py --docx --books-dir bench/runs/docx-inputs \
  --repeats 5 --out-dir bench/runs/docx-performance
```

The repetitions compare startup-inclusive wall time and process peak memory on these two inputs. They do not measure coverage across Word document collections.

The recorded release build from `2a1b024` and Calibre 9.20.0 each finished 10 of 10 conversions. On the Apple M4 host, total wall time was 0.108 s for Bookconv and 22.762 s for Calibre. Median peak RSS was 4.7 MiB and 133.4 MiB, respectively. Other workloads shared the host. [Inputs](docx/inputs.csv) · [Per-attempt results](docx/results.csv) · [Summary](docx/summary.json) · [Run metadata](docx/run.json)

[EPUBCheck and fixture results](docx/CONFORMANCE.md)

## FictionBook to EPUB

The benchmark uses eight full-length Project Gutenberg books from the pinned EPUB corpus. Calibre 9.20.0 generated the corresponding FB2 inputs before timing. The repository’s authored Russian field journal adds two inputs, an UTF-8 FB2 and the same text in a Windows-1251 FB2.ZIP. [Inputs and hashes](fb2/inputs.csv) · [Gutenberg corpus provenance](../corpus/README.md)

Restore the pinned EPUB inputs, then run the following commands with Calibre 9.20.0 and a release build of Bookconv. The preparation script normalizes the date and random ID that Calibre writes to its FB2 document metadata and sorts its embedded binary blocks by ID. Resource export can vary with the Calibre build and its rendering environment. The harness verifies all input hashes before timing.

```sh
mkdir -p bench/runs
python3 bench/fb2/prepare.py bench/runs/fb2-inputs > bench/runs/fb2-inputs.csv
python3 bench/run.py --fb2 --books-dir bench/runs/fb2-inputs \
  --repeats 3 --out-dir bench/runs/fb2-performance
python3 bench/fb2/audit.py --epubcheck /path/to/epubcheck.jar \
  --books-dir bench/runs/fb2-inputs --out-dir bench/runs/fb2-audit
```

The benchmark times fresh processes, including startup and writing the EPUB. Calibre runs with EPUB 3 selected and its default generated cover disabled. Each converter receives the same input bytes. The audit separately converts each input once, checks EPUB conformance and compares the outputs against the FB2 source.

The Bookconv release build from `5c19dc6` and Calibre 9.20.0 each finished 30 of 30 conversions on the Apple M4 host. Bookconv took 0.949 s total and 7.2 MiB median peak RSS. Calibre took 95.250 s total and 171.4 MiB. The ratio was 100.3× across these inputs. [Raw measurements](fb2/results.csv) · [Summary](fb2/summary.json) · [Run metadata](fb2/run.json)

[EPUBCheck and content fidelity results](fb2/CONFORMANCE.md)

## EPUB to legacy MOBI

The release benchmark compares Bookconv’s native MOBI 6 writer with Calibre 9.20.0 on all 300 pinned Gutenberg EPUBs. The fidelity audit independently unpacks both sets of timed outputs using libmobi. [Results, fidelity comparison, and reproduction](mobi-export/)

## EPUB to editable DOCX

The native Word export comparison covers all 300 pinned Gutenberg EPUBs. The separate audit checks extracted text, embedded images, link targets, and Open XML conformance. [Results and reproduction](docx-export/)

## EPUB to Kobo KEPUB

The 300-book comparison measures Bookconv against Calibre's direct Kobo device-transfer converter and its full KEPUB export. The audit checks word order, original chapter and archive bytes, and EPUBCheck conformance. [Results and reproduction](kepub-export/)

## EPUB to AZW3

The standalone KF8 comparison covers all 300 pinned Gutenberg EPUBs. Both tools converted every input. The benchmark records speed and memory, and the audit compares the text, raster images, native navigation, and links recovered by libmobi. [Results, fidelity comparison, and reproduction](azw3-export/)

## HTMLZ to EPUB

The pinned set contains eight Gutenberg books exported from the corpus EPUBs by Calibre 9.20.0, plus an authored HTMLZ book with linked chapters, an illustration and a stylesheet. Preparation uses stable ZIP metadata, normalizes the generated OPF identifiers, sorts Calibre's emitted HTML class tokens and fixes the position of its default page-margin rule. The benchmark verifies input bytes before each run. [Input names and hashes](html/inputs.csv) · [Gutenberg corpus provenance](../corpus/README.md)

Restore the pinned EPUB corpus and build Bookconv in release mode. The audit also uses the Python dependencies listed for the [content fidelity audit](FIDELITY.md#reproduce).

```sh
mkdir -p bench/runs
python3 -B bench/html/prepare.py bench/runs/html-inputs > bench/runs/html-inputs.csv
python3 -B bench/run.py --html --books-dir bench/runs/html-inputs \
  --repeats 3 --out-dir bench/runs/html-performance
python3 -B bench/html/audit.py --epubcheck /path/to/epubcheck.jar \
  --books-dir bench/runs/html-inputs --out-dir bench/runs/html-audit
```

Both tools receive identical HTMLZ bytes. Calibre uses EPUB 3 and has its default generated cover disabled. The audit checks each EPUB once in a separate run. It compares visible body text in reading order and hashes local raster illustrations referenced in HTML along with the declared OPF cover.

The Bookconv release build from `7cd6287` and Calibre 9.20.0 each finished 27 of 27 conversions on the Apple M4 host. Bookconv took 1.093 s total and 10.8 MiB median peak RSS. Calibre took 86.615 s and 131.2 MiB. The ratio was 79.2× across this set. [Raw timings](html/results.csv) · [Summary](html/summary.json) · [Run metadata](html/run.json)

[EPUBCheck and content fidelity results](html/CONFORMANCE.md)

[Static SVG fidelity and EPUBCheck comparison](html/vector/)

## CBZ to EPUB

The inputs are eight artwork albums derived from the checksum-pinned Project Gutenberg EPUBs and the authored Night Signals fixture. The generator copies raster files in sorted EPUB archive path order, giving each a numeric CBZ filename. Gutenberg covers included as raster files in the source also become pages. Night Signals exercises a landscape spread, numeric filenames in shuffled ZIP order, a marked cover, right-to-left progression, two writers, other credits, and page bookmarks. The Gutenberg albums contain 20 to 349 pages each. See the [source corpus and rights information](../corpus/README.md) and [derived input checksums](cbz/inputs.csv).

```sh
cargo build --release --locked
python3 corpus/fetch.py
mkdir -p bench/runs
python3 bench/cbz/prepare.py --manifest bench/runs/cbz-inputs.csv
cmp bench/cbz/inputs.csv bench/runs/cbz-inputs.csv
python3 bench/run.py --cbz --repeats 3 --out-dir bench/runs/cbz
```

Bookconv 0.1.0 from commit `9a8a6d3` and Calibre 9.20.0 ran on an Apple M4 with macOS 27.0. Calibre received `--no-process --epub-version 3 --no-default-epub-cover` so the comparison uses its original artwork bytes. Each invocation writes a fresh EPUB. Total time includes process startup and output writing. Median peak RSS is per process. The 50.5× wall-time ratio describes these inputs under these settings.

| Tool | Converted | Total wall time | Median peak RSS |
| --- | ---: | ---: | ---: |
| Bookconv | 27/27 | 0.355 s | 4.3 MiB |
| Calibre | 27/27 | 17.927 s | 105.1 MiB |

The artwork audit walks the EPUB spine, resolves the image path on every page, and compares ordered SHA-256 digests to the source. Both outputs preserve all 861 images in order. Bookconv provides a fixed viewport for every page, fixed-layout rendition metadata in every book, and right-to-left page progression on the authored fixture. Calibre used reflowable EPUB with these flags.

Official EPUBCheck 5.4.0 found zero errors and warnings in all nine Bookconv outputs. In the Calibre outputs from this run, it flagged an empty navigation list in each book and literal spaces in image paths. Artwork byte retention and EPUBCheck conformance are measured separately from conversion success.

```sh
proof=bench/runs/cbz-proof
mkdir -p "$proof/bookconv" "$proof/calibre" "$proof/bookconv-check" "$proof/calibre-check"
for input in corpus/cbz/*.cbz; do
  name=$(basename "$input" .cbz)
  target/release/bookconv convert "$input" "$proof/bookconv/$name.epub"
  ebook-convert "$input" "$proof/calibre/$name.epub" --no-process --epub-version 3 --no-default-epub-cover
done
python3 bench/cbz/audit.py corpus/cbz "$proof/bookconv" "$proof/calibre" "$proof/artwork.csv"
# Set EPUBCHECK_JAR to the path to epubcheck.jar in the unpacked 5.4.0 distribution.
java -cp "$EPUBCHECK_JAR" bench/EpubCheckBatch.java "$proof/bookconv" "$proof/bookconv-check" 0 1
java -cp "$EPUBCHECK_JAR" bench/EpubCheckBatch.java "$proof/calibre" "$proof/calibre-check" 0 1
```

[Per-conversion timing](cbz/results.csv) · [Run metadata](cbz/run.json) · [Summary](cbz/summary.json) · [Artwork and layout audit](cbz/artwork.csv) · [Per-file EPUBCheck counts](cbz/epubcheck.csv)

### Plain text and EPUB

The two manifests pin TXT and EPUB editions of the same 12 Project Gutenberg titles in six languages. The harness checks each input's SHA-256 before measuring. Each tool runs three conversions per title in a fresh process. Wall time includes startup and output writing. Median peak RSS is per process. [Project Gutenberg](https://www.gutenberg.org/about/)

```sh
cargo build --release --locked
python3 corpus/fetch.py
python3 bench/plain/fetch.py
python3 bench/run.py --txt-import --repeats 3 --out-dir bench/runs/txt-import
python3 bench/run.py --txt-export --repeats 3 --out-dir bench/runs/txt-export
```

Bookconv 0.1.0 (commit `0e018b3`) and Calibre 9.20.0 ran on an Apple M4 with macOS 27.0. The two routes ran sequentially on a shared workstation. Both tools completed every attempt.

| Conversion | Successful, Bookconv / Calibre | Total wall time, Bookconv / Calibre | Calibre time ÷ Bookconv time | Median peak RSS, Bookconv / Calibre |
| --- | ---: | ---: | ---: | ---: |
| TXT → EPUB | 36/36 · 36/36 | 1.107 s · 104.660 s | 94.5× | 6.6 MiB · 111.9 MiB |
| EPUB → TXT | 36/36 · 36/36 | 0.647 s · 55.950 s | 86.5× | 6.6 MiB · 105.0 MiB |

The fidelity audit reads EPUB content in spine order and compares normalized word tokens and sequences of five tokens. For TXT import it also checks the order and exact characters of every nonblank line, including indentation. Counts below combine all 12 titles.

| Conversion | Tool | Word tokens retained | Five-token phrases retained | Exact nonblank lines |
| --- | --- | ---: | ---: | ---: |
| TXT → EPUB | Bookconv | 894,088 / 894,088 | 894,040 / 894,040 | 12/12 books |
| TXT → EPUB | Calibre | 894,088 / 894,088 | 894,040 / 894,040 | 0/12 books |
| EPUB → TXT | Bookconv | 893,555 / 893,572 | 893,367 / 893,524 | |
| EPUB → TXT | Calibre | 893,554 / 893,572 | 893,424 / 893,524 | |

EPUBCheck 5.4.0 reported zero errors and warnings for all 12 Bookconv EPUBs. Under the settings below, every Calibre EPUB had one `RSC-005` error from an empty table of contents list in `nav.xhtml`. Install the audit's Python dependencies and download the validator before running the proof. [Python setup](FIDELITY.md) · [EPUBCheck 5.4.0](https://github.com/w3c/epubcheck/releases/tag/v5.4.0)

```sh
proof=bench/runs/plain-proof
mkdir -p "$proof"/{bookconv,calibre}/{import,export,epubcheck}
tail -n +2 bench/plain/txt-inputs.csv | while IFS=, read -r name filename rest; do
  input="corpus/plain/$filename"
  epub="corpus/books/$name.epub"
  target/release/bookconv convert "$input" "$proof/bookconv/import/$name.epub"
  target/release/bookconv convert "$epub" "$proof/bookconv/export/$name.txt"
  ebook-convert "$input" "$proof/calibre/import/$name.epub" \
    --input-encoding utf-8 --formatting-type plain --paragraph-type block \
    --preserve-spaces --epub-version 3 --no-default-epub-cover
  ebook-convert "$epub" "$proof/calibre/export/$name.txt" \
    --txt-output-formatting plain --newline unix --txt-output-encoding utf-8 --max-line-length 0
done
# Set EPUBCHECK_JAR to epubcheck.jar in the unpacked 5.4.0 distribution.
for tool in bookconv calibre; do
  java -cp "$EPUBCHECK_JAR" bench/EpubCheckBatch.java "$proof/$tool/import" "$proof/$tool/epubcheck" 0 1
done
python3 bench/plain/audit.py corpus/plain corpus/books "$proof" "$proof/fidelity.csv" \
  --epubcheck-report "$proof/epubcheck.csv"
```

[TXT timings](plain/import/results.csv) · [EPUB timings](plain/export/results.csv) · [Per-title fidelity](plain/fidelity.csv) · [Per-title EPUBCheck results](plain/epubcheck.csv)

#### EPUB-to-TXT drop caps

Illustrated drop caps can leave their initial letters in CSS-hidden spans. In Gutenberg title 19163, for example, the initial `H` in `Hilfe` is stored separately from `ilfe`. Bookconv restores hidden initials that begin a line and continue directly into the first word. EPUB markup that explicitly hides content with `hidden` or `aria-hidden` still applies.

All three builds converted all 300 pinned EPUBs. The fix restored opening letters in three books and left the other 297 TXT files byte-identical. Bookconv recovered all reference word tokens in every book. Calibre retained more five-token sequences and produced more exact whole-book word sequences across the full corpus.

| Converter | Completed | Word tokens retained | Five-token sequences retained | Exact word sequence |
| --- | ---: | ---: | ---: | ---: |
| Previous Bookconv | 300/300 | 21,293,075 / 21,293,104 | 21,288,816 / 21,291,904 | 228/300 |
| Bookconv with fix | 300/300 | 21,293,104 / 21,293,104 | 21,288,903 / 21,291,904 | 228/300 |
| Calibre 9.20.0 | 300/300 | 21,293,064 / 21,293,104 | 21,291,702 / 21,291,904 | 295/300 |

On the original 12-title subset, Bookconv now retains all 893,572 reference tokens and 893,437 of 893,524 five-token sequences. Calibre retained 893,554 tokens and 893,424 sequences with the same export settings.

Reproduce the full-corpus comparison with the previous Bookconv release build at `BOOKCONV_BEFORE` and the current release build at `target/release/bookconv`. The audit verifies the pinned EPUB SHA-256 values and compares the UTF-8 text to the source EPUB body in spine order. It counts normalized word tokens, consecutive five-token sequences, and books whose full normalized sequence matches. Image descriptions included in TXT exports can interrupt a source sequence. The audit measures fidelity only.

```sh
cargo build --release --locked
python3 corpus/fetch.py
proof=bench/runs/txt-export-full
mkdir -p "$proof"/{baseline,candidate,calibre}
"$BOOKCONV_BEFORE" batch corpus/books --to txt --out "$proof/baseline"
target/release/bookconv batch corpus/books --to txt --out "$proof/candidate"
tail -n +2 corpus/manifest.csv | while IFS=, read -r id filename rest; do
  ebook-convert "corpus/books/$filename" "$proof/calibre/${filename%.epub}.txt" \
    --txt-output-formatting plain --newline unix --txt-output-encoding utf-8 --max-line-length 0 || exit
done
python3 bench/plain/export-audit.py corpus/books "$proof/fidelity.csv" --jobs 4 \
  --output baseline "$proof/baseline" --output bookconv "$proof/candidate" --output calibre "$proof/calibre"
```

[Per-title EPUB-to-TXT fidelity](plain/full-export.csv) · [Run metadata and checksums](plain/full-export-run.json)

#### EPUB-to-TXT body text

Use `--omit-image-descriptions` to export body text and visible captions without image alternative text. Bookconv uses a matching illustrated drop cap as context when a CSS-hidden fallback supplies a whole word such as “I”. The default export includes image descriptions.

All 300 source EPUBs converted in each mode. Bookconv's body output matched the entire normalized source word sequence in **300/300 books**, preserving all 21,293,104 word tokens and all 21,291,904 five-token sequences. Calibre 9.20.0 matched 295/300 books and missed 40 word tokens and 202 five-token sequences. Bookconv's default output with image descriptions matched 228/300 source sequences, and all 300 default TXT files matched the previous release build byte for byte.

The timing run used Bookconv 0.1.0 from commit `52ad8d1` and Calibre 9.20.0 on an Apple M4 with macOS 27.0. Each conversion ran in a fresh process with startup and output writing included. The harness alternated tool order and measured one process at a time. Bookconv finished **42.7× faster** on these inputs.

| Converter | Completed | Total wall time | Median peak RSS |
| --- | ---: | ---: | ---: |
| Bookconv | 300/300 | 3.078 s | 6.4 MiB |
| Calibre | 300/300 | 131.362 s | 104.6 MiB |

```sh
cargo build --release --locked
python3 corpus/fetch.py
python3 bench/run.py --txt-export-corpus --omit-image-descriptions --out-dir bench/runs/txt-body-timing

proof=bench/runs/txt-body-proof
mkdir -p "$proof"/{body,described,calibre}
target/release/bookconv batch corpus/books --to txt --omit-image-descriptions --out "$proof/body"
target/release/bookconv batch corpus/books --to txt --out "$proof/described"
tail -n +2 corpus/manifest.csv | while IFS=, read -r id filename rest; do
  ebook-convert "corpus/books/$filename" "$proof/calibre/${filename%.epub}.txt" \
    --txt-output-formatting plain --newline unix --txt-output-encoding utf-8 --max-line-length 0 || exit
done
python3 bench/plain/export-audit.py corpus/books "$proof/fidelity.csv" --jobs 4 \
  --output bookconv "$proof/body" --output calibre "$proof/calibre" --output with-descriptions "$proof/described"
```

[Per-title fidelity](plain/body/fidelity.csv) · [Per-conversion timing](plain/body/results.csv) · [Run metadata](plain/body/run.json) · [Timing summary](plain/body/summary.json)

### EPUB to HTMLZ

Bookconv exports a linked HTMLZ package with a root `index.html`, a metadata sidecar, and each local EPUB manifest file under `book/`. The index lists the spine in reading order and reproduces available EPUB 3 navigation or EPUB 2 NCX entries. Calibre 9.20.0 generates a single HTML reading document and accompanying assets with the CSS settings below. [Calibre HTMLZ options](https://manual.calibre-ebook.com/generated/en/ebook-convert.html#htmlz-output-options)

Bookconv 0.1.0 from commit `f0780ba` and Calibre 9.20.0 ran on an Apple M4 with macOS 27.0. Both completed all 300 inputs. The harness alternated tool order and measured one fresh process at a time, including startup and output writing.

| Converter | Completed | Total wall time | Median peak RSS | Total archive size |
| --- | ---: | ---: | ---: | ---: |
| Bookconv | 300/300 | 5.458 s | 4.5 MiB | 202.4 MiB |
| Calibre | 300/300 | 167.438 s | 160.5 MiB | 223.5 MiB |

Bookconv finished **30.7× faster**, and its archives were **9.4% smaller** in total.

Bookconv preserved all **7,138** local manifest files byte for byte, including all **2,535** per-book unique source images. The index reproduced the source order of all **3,650** spine entries, and all **15,628** generated local links and fragments resolved.

The audit reads Bookconv's linked chapters in index order and Calibre's consolidated HTML document, then compares normalized body text. Bookconv retained all **21,293,104** source words and **21,291,904** five-word sequences. Calibre retained **21,293,103** words, **21,291,899** sequences, and **2,534** byte-identical source images.

Gutenberg title 31479 also round-tripped through the Bookconv and Calibre HTMLZ importers with all 115,335 normalized source words retained. EPUBCheck 5.4.0 reported zero errors and warnings for the Bookconv reimport. Calibre's EPUB 3 reimport had four navigation warnings. Its default EPUB 2 reimport reported three validation errors for HTML5 elements. [Reimport validation results](htmlz-export/reimport.csv)

```sh
cargo build --release --locked
python3 corpus/fetch.py
python3 bench/run.py --htmlz-export --out-dir bench/runs/htmlz-export

proof=bench/runs/htmlz-export-proof
mkdir -p "$proof"/{bookconv,calibre}
target/release/bookconv batch corpus/books --to htmlz --out "$proof/bookconv"
tail -n +2 corpus/manifest.csv | while IFS=, read -r id filename rest; do
  ebook-convert "corpus/books/$filename" "$proof/calibre/${filename%.epub}.htmlz" \
    --htmlz-css-type class --htmlz-class-style external || exit
done
python3 bench/htmlz-export/audit.py corpus/books "$proof" "$proof/fidelity.csv" --jobs 4
```

[Per-conversion timing](htmlz-export/results.csv) · [Run metadata](htmlz-export/run.json) · [Summary](htmlz-export/summary.json) · [Per-title fidelity](htmlz-export/fidelity.csv)
