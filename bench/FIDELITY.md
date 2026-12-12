# Content fidelity

This run compares the Bookconv and Calibre executables used in the [performance benchmarks](README.md). It covers 300 EPUB-to-Markdown conversions, 300 legacy MOBI-to-EPUB conversions, and 300 AZW3-to-EPUB conversions. The binary hashes in the fidelity run match the performance run records. The corpus pins each input by SHA-256. [EPUB run](baseline/run.json) · [Kindle run](kindle-performance/run.json)

## Results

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
