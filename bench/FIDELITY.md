# Content fidelity

The audit covers 300 EPUB-to-Markdown conversions, 300 legacy MOBI-to-EPUB conversions, and 300 AZW3-to-EPUB conversions. The corpus pins each input by SHA-256.

## Markdown roundtrip links and footnotes

The roundtrip audit exported the 300 pinned Gutenberg EPUBs to Markdown and converted those same manuscripts to EPUB with two Bookconv builds. The previous writer left **13,616 of 26,185 chapter fragment links unresolved**. The updated writer retained all **26,185**, with **zero unresolved targets**. The audit opens each output chapter, follows links with fragment identifiers to the named chapter, and checks that chapter for the referenced ID. It covers body links and their targets. [Per-book link audit](markdown-roundtrip/links.csv) · [Build and fixture details](markdown-roundtrip/run.json)

The manuscript fixture exercises shared references, repeated footnote numbering, an encoded Unicode anchor inside a raw HTML table, Setext headings, and heading-like text in a code fence. EPUBCheck 5.4.0 reported **zero errors and warnings** for Bookconv's fixture output. For Calibre 9.20.0 with the [benchmark Markdown options](README.md#markdown-to-epub), it reported **three unresolved fragments and two navigation order warnings**. This conformance comparison uses one targeted fixture. [Bookconv EPUBCheck log](markdown-roundtrip/bookconv-epubcheck.log) · [Calibre EPUBCheck log](markdown-roundtrip/calibre-epubcheck.log)

EPUBCheck also validated all 300 Bookconv roundtrip outputs. **256 passed with zero issues**. The other **44** had a total of **183 XHTML errors**, primarily obsolete HTML attributes and duplicate IDs. This run used the same derived manuscripts and companion files as the timing benchmark, verified by SHA-256 for all 2,838 files. [Per-book conformance](markdown-roundtrip/epubcheck.csv)

All 300 books passed after the XHTML repairs. [Final Markdown roundtrip conformance](markdown-roundtrip/CONFORMANCE.md#release-candidate-audit)

To reproduce the link audit, use the updated build to run `bookconv batch corpus/books --to md --out <manuscripts>`. Convert that directory using both builds with `bookconv batch <manuscripts> --to epub --out <output>`, using a separate output directory for each build. Run `python3 bench/markdown_links.py <previous-output> <updated-output> links.csv`. The Rust test `markdown_chapters_share_references_and_footnotes` checks the fixture through the normal converter.

## Release candidate audit

Bookconv built from source commit `6ec21f9d9938f052042f246c8668725def8b8d48` converted all 900 pinned inputs. Its release binary has SHA-256 `4f54718c0d052d354b8fadb68dc6d020e261f53654e4ccb5421e2869c808aae9`. The recorded output token count matched the reference for every input. Its `src` Git tree is `6cc77e81fe709a2f3b61df61263bfd183fc92679`, allowing the frozen audit source to be matched to the merged release commit. Every normalized text token and five-token phrase was retained on all 900 inputs.

| Route | Bookconv conversions | Paired with Calibre | Normalized text tokens | Five-token phrases | Byte-identical images, Bookconv / Calibre |
| --- | ---: | ---: | ---: | ---: | ---: |
| EPUB → Markdown | 300 / 300 | 300 | 100% | 100% | 99.961% / 0% |
| Legacy MOBI → EPUB | 300 / 300 | 299 | 100% | 100% | 100% / 89.407% |
| AZW3 → EPUB | 300 / 300 | 300 | 100% | 100% | 90.431% / 80.861% |

The lone Calibre failure was Gutenberg title 22167 on the legacy MOBI route. The Calibre scores were reused from the pinned baseline after the harness verified the Calibre and libmobi executable hashes, corpus hashes, parser versions, and per-input reference counts. Bookconv was converted and scored again from fresh source and Kindle references. [Per-input scores](fidelity-release/results.csv) · [Aggregate summary](fidelity-release/summary.json) · [Audit provenance](fidelity-release/run.json)

The EPUB image score is 2,534 of 2,535 distinct manifest images across the 300 books. The remaining title border in Gutenberg 24366 appears only in the manifest. The AZW3 byte score includes one SVG cover wrapper per reference book that is replaced by a direct JPEG cover in Bookconv output. Byte retention does not measure rendered appearance, layout, navigation, font fidelity, or metadata. The [method](#method) and [observed differences](#observed-differences) explain these bounds.

The audit ran alongside other builds and validations. The concurrent audit is not a performance benchmark. The earlier [speed benchmark](README.md) used separate sequential runs and different executable hashes.

## EPUB background image follow-up

Bookconv built from `2b4c170` exported the CSS drop-cap illustration in Gutenberg title 38352 with its original bytes. EPUB-to-Markdown image retention increased from 2,533 to **2,534 of 2,535** manifest images (99.961%). The remaining asset is a title border in Gutenberg title 24366 that appears only in the package manifest.

The 900-input rerun recorded the additional image and the same text and Kindle scores as the integrated build. The Markdown output includes local images from supported class rules in linked or embedded CSS and from inline background declarations. It represents them as inline images, with the original text retained. [Per-input results](fidelity-backgrounds/results.csv) · [Summary](fidelity-backgrounds/summary.json) · [Run metadata](fidelity-backgrounds/run.json)

## Integrated build

Bookconv built from `bc8f0f4` converted all 900 inputs and retained **100% of normalized text tokens and five-token phrases on each input**. The output token counts matched the reference counts. On EPUB-to-Markdown, the benchmark build had retained every five-token phrase in 198 of 300 books. The integrated build did so in all 300.

| Conversion | Matched inputs | Five-token phrases retained, bookconv / Calibre | Byte-identical images, bookconv / Calibre |
| --- | ---: | ---: | ---: |
| EPUB → Markdown | 300 | 100% / 99.911% | 99.921% / 0% |
| MOBI → EPUB | 299 | 100% / 100% | 100% / 89.407% |
| AZW3 → EPUB | 300 | 100% / 100% | 90.431% / 80.861% |

This run scored the integrated build against fresh EPUB and libmobi references. It reused the recorded Calibre results after matching the corpus and executable hashes and verifying the reference counts for each input. The prior Calibre failure on Gutenberg title 22167 leaves 299 matched MOBI inputs. [Per-input results](fidelity-integrated/results.csv) · [Summary](fidelity-integrated/summary.json) · [Run metadata](fidelity-integrated/run.json)

The integrated build also passed EPUBCheck with zero warnings or errors on all 600 Kindle outputs. All 300 AZW3 cover pages reference the original packaged JPEG directly. The legacy MOBI audit found zero missing or misplaced anchors across 29,723 targets. [Conformance results](KINDLE.md#integrated-build)

## Performance-build baseline

The original fidelity run used the executables from the [performance benchmarks](README.md), verified by SHA-256. [EPUB run](baseline/run.json) · [Kindle run](kindle-performance/run.json)

The audit scored all 900 inputs and found one conversion failure. Calibre again hit its MOBI splitting error on Gutenberg title 22167. Bookconv's successful result for that title is in the CSV. Route comparisons use the 899 inputs both converters finished. [Per-input results](fidelity-results/results.csv) · [Summary](fidelity-results/summary.json) · [Executable and input hashes](fidelity-results/run.json) · [Calibre failure log](kindle-performance/failures/1-pg22167-images-calibre.log)

| Conversion | Matched inputs | Text tokens retained, Bookconv / Calibre | Five-token phrases retained, Bookconv / Calibre | Byte-identical images, Bookconv / Calibre |
| --- | ---: | ---: | ---: | ---: |
| EPUB → Markdown | 300 | 99.983% / 99.976% | 99.922% / 99.911% | 99.921% / 0% |
| MOBI → EPUB | 299 | 100% / 100% | 100% / 100% | 100% / 89.407% |
| AZW3 → EPUB | 300 | 100% / 100% | 100% / 100% | 90.431% / 80.861% |

All matched Kindle outputs from both converters retained every normalized text token and five-token phrase in the reference. In EPUB-to-Markdown, Bookconv retained every five-token phrase in 198 of 300 books, and seven books scored below 99%. Its lowest five-token result was 95.23% on Gutenberg title 27206.

## Method

- For EPUB input, the reference is the text in the source EPUB spine and the distinct image files in its manifest.
- For MOBI and AZW3 input, the reference is the EPUB reconstructed by libmobi 0.12 at revision `906274205c11944b628da1c553b255acb1af7c55`. The reference uses the original Kindle file for each edition.
- Markdown output is rendered to HTML with markdown-it-py. Bookconv's metadata front matter is excluded. For EPUB output, the spine determines reading order. Text is Unicode-normalized and case-folded. The tokenization preserves letters, marks, and numbers and treats punctuation as a separator.
- Token and five-token phrase retention count shared occurrences up to the number in the reference. The five-token measure accounts for local word order. The per-input CSV also records output token counts, which can reveal additions or repeated text.
- Image retention uses SHA-256 of distinct manifest images or local files referenced by Markdown. A re-encoded image can fail the byte-identical test. An unreferenced EPUB image can count as retained.
- Comparisons use inputs both tools converted and the harness could read. Failures remain in the CSV. Aggregate retention divides total shared occurrences by total reference occurrences across these matched inputs.

These measures cover text and image assets. Page layout, visual similarity, links, metadata, font rendering, navigation hierarchy, and preservation of punctuation are outside the fidelity score. [Separate navigation and font fixture checks](../tests/KINDLE.md) · [EPUB conformance](KINDLE.md)

## Observed differences

In the EPUB-to-Markdown comparison, Calibre's Markdown-formatted TXT output carried no image files. Bookconv retained all manifest image bytes in 298 of the 300 books. The two missing assets were a title border listed in the manifest (Gutenberg 24366) and an illustration used as a CSS background (Gutenberg 38352).

Across the 300 AZW3 outputs, Bookconv preserved all 2,835 non-SVG images counted across the corpus, and rewrote one SVG cover per book. The audit resolved local image references against each SVG's directory and replaced each reference path with the SHA-256 of the image it points to. All 300 source and output SVG hashes matched after that substitution. Every other byte in those SVGs was retained. [Per-book SVG audit](fidelity-results/azw3-svg-audit.csv)

## Reproduce

Restore the [pinned EPUB and Kindle inputs](../corpus/README.md). Install Calibre and build the [pinned libmobi revision](https://github.com/bfabiszewski/libmobi/tree/906274205c11944b628da1c553b255acb1af7c55) with its `mobitool` executable. Install the Python dependencies in a virtual environment.

```sh
python3 -m venv target/fidelity-venv
. target/fidelity-venv/bin/activate
python -m pip install lxml==6.0.2 markdown-it-py==4.0.0 regex==2026.1.15
python bench/fidelity.py \
  --bookconv /path/to/kindle-benchmark-bookconv \
  --bookconv-epub /path/to/epub-benchmark-bookconv \
  --calibre /path/to/ebook-convert \
  --mobitool /path/to/mobitool \
  bench/runs/fidelity
```

To score a single current build on all routes, leave out `--bookconv-epub` and point `--bookconv` at that build. Use `--limit 5` for a short run on five inputs per route. Conversions run in parallel because this harness measures retained content.

To repeat the integrated-build method, add `--reuse-calibre bench/fidelity-results`. Supply the exact Calibre and libmobi binaries recorded for the baseline. The runner verifies their hashes, the input manifests, and the per-input reference counts before carrying Calibre scores forward.
