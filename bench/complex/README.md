# Complex-layout corpus

The other benchmarks here use Project Gutenberg editions, which share one production pipeline. This one uses books made by other tools: fixed-layout comics, MathML, vertical Japanese, Arabic and Hebrew, footnotes and endnotes, large specification tables, syntax-highlighted code, media overlays, SVG and image-only pages, and Wikisource exports. It records every conversion and every EPUBCheck message, including the failures.

The [remaining gaps](#remaining-gaps) include Markdown structure and ebook layout. The current and historical measurements below record the affected routes.

## Current integration

The release comparison uses PageMink from `1519c70` and the integrated converter from `8a7a921`, with Calibre 9.20.0 and EPUBCheck 5.4.0. This rerun includes 47 hash-verified source EPUBs and 110 Kindle files. The two pinned Wikisource exports returned HTTP 503. The results below use the same available inputs for both PageMink builds. The original 49-EPUB and 116-Kindle run remains in the historical tables. [Current input coverage](results/integrated-current/run.json) · [Verified Kindle build manifest](results/current-kindle-comparison/calibre-inputs.csv)

The integrated build completed every conversion in the table. The error columns distinguish EPUBCheck diagnostics that also occur in the source EPUB. The comparison matches severity, code, and normalized message text, including repeated messages. A clean output has zero errors. Warnings remain in the per-file reports.

| Route and build | Clean | Only source errors | New errors | Failed |
| --- | ---: | ---: | ---: | ---: |
| EPUB → Markdown → EPUB, previous main | 41 | 1 | 1 | 4 |
| EPUB → Markdown → EPUB, integrated | 47 | 0 | 0 | 0 |
| Kindle → EPUB, previous main | 48 | 0 | 62 | 0 |
| Kindle → EPUB, integrated | 106 | 4 | 0 | 0 |

[Previous main results](results/baseline-current/summary.json) · [Integrated EPUB results](results/integrated-current/epub.csv) · [Integrated Kindle results](results/integrated-current/kindle.csv) · [EPUBCheck messages](results/integrated-current/messages.csv)

PageMink resolves the Japanese scroll sample's off-book links against the remote HTML base. The two SVG-spine samples export with their linked raster images, stylesheet, and fonts inside the SVGs. Chromium produced identical pixels for the source and exported origami, cartography, and styled text pages at 800 × 1200 pixels. The regular and italic source fonts loaded in both text renders. [SVG comparison with file hashes](results/current-svg/chromium.json)

All 600 pinned Gutenberg Kindle editions and all 300 Gutenberg Markdown round trips completed. All 900 rebuilt EPUBs passed EPUBCheck with zero errors and zero warnings. [Per-file Gutenberg regression results](results/gutenberg-current/epubcheck.csv)

### Current Kindle comparison against Calibre

The shared harness alternates converters within each edition group and measures elapsed time and peak RSS in fresh processes. Calibre used its default EPUB 2 output settings. PageMink wrote EPUB 3. The conformance comparison checks each output against its declared EPUB version. Other local test and validation processes ran during parts of this benchmark. Only successful pairs contribute to the speed ratios. [Raw measurements](results/current-kindle-comparison/results.csv) · [Timing summary](results/current-kindle-comparison/summary.json) · [Per-file fidelity and validation](results/current-kindle-comparison/fidelity.csv)

| Kindle input | Completed, PageMink vs Calibre | Total s, PageMink / Calibre | Calibre time ÷ PageMink time | Median peak RSS MiB, PageMink / Calibre | EPUBs with zero errors, PageMink / Calibre |
| --- | ---: | ---: | ---: | ---: | ---: |
| AZW3 | 36/36 vs 34/36 | 3.555 / 150.709 | 42.4× | 10.6 / 131.9 | 34 / 0 |
| MOBI | 37/37 vs 37/37 | 2.692 / 114.307 | 42.5× | 10.7 / 138.0 | 37 / 0 |
| MOBI + KF8 | 37/37 vs 35/37 | 4.704 / 159.014 | 33.8× | 11.1 / 134.6 | 35 / 0 |

Calibre’s default EPUB export raised a splitting error on both the English and Japanese JLREQ samples in AZW3 and MOBI + KF8. PageMink converted all four and each output passed EPUBCheck. [English diagnostics](results/current-kindle-comparison/failures/1-jlreq-in-english.azw3-calibre.log) · [Japanese diagnostics](results/current-kindle-comparison/failures/1-jlreq-in-japanese.azw3-calibre.log)

Character retention counted the letters and digits shared with the publisher EPUB, ignoring order. The comparison covered 103 successful pairs with text in the publisher EPUB. PageMink and Calibre tied on 97 files. PageMink retained more on both KF8 editions of `figure-gallery-bindings` and `quiz-bindings`. Calibre retained five additional characters on each of the two KF8 editions of `hefty-water`. The per-file audit records the source and output counts.

To reproduce the comparison, build the complex Kindle editions using `make_kindle.py`, set `EPUBCHECK_JAR` to EPUBCheck 5.4.0, and run these commands after the source and PageMink audit described below. The `calibre.csv` from your rebuilt corpus pins the inputs for your timing run.

```sh
run=bench/runs/complex-kindle
python3 -B bench/run.py --complex-kindle --keep-outputs --out-dir "$run"
for tool in pagemink calibre; do
  mkdir -p "$run/check/$tool/1"
  java -cp "$EPUBCHECK_JAR" bench/EpubCheckBatch.java \
    "$run/outputs/$tool/1" "$run/check/$tool/1" 0 1
done
python3 -B bench/complex/audit_kindle.py --timing "$run" \
  --source-reports bench/runs/complex/work/reports --output-reports "$run/check" \
  > "$run/fidelity.csv"
```

### Calibre EPUB 3 comparison

An explicit `--calibre-epub-version 3` run used the same 110 Kindle inputs, Calibre 9.20.0, and the same pre-fix PageMink executable as the default EPUB 2 run. Calibre again hit its size-based HTML splitting limit on the four KF8 JLREQ editions. Build jobs were also active during part of this run. Times include converter startup and use only pairs that completed successfully. [Run metadata](results/calibre-epub3/run.json) · [Raw timings](results/calibre-epub3/results.csv) · [Timing summary](results/calibre-epub3/summary.json)

| Kindle input | Completed, PageMink vs Calibre | Total s, PageMink / Calibre | Calibre time ÷ PageMink time | Median peak RSS MiB, PageMink / Calibre | EPUBs with zero errors, PageMink / Calibre |
| --- | ---: | ---: | ---: | ---: | ---: |
| AZW3 | 36/36 vs 34/36 | 2.973 / 78.200 | 26.3× | 10.3 / 131.5 | 34 / 6 |
| MOBI | 37/37 vs 37/37 | 2.419 / 47.126 | 19.5× | 10.8 / 138.0 | 37 / 19 |
| MOBI + KF8 | 37/37 vs 35/37 | 2.751 / 69.039 | 25.1× | 11.1 / 133.2 | 35 / 7 |

The [per-file fidelity and EPUBCheck comparison](results/calibre-epub3/fidelity.csv) has the error codes and the number of retained source characters. In a separate retry with EPUB 3 and `--flow-size 0`, Calibre converted all four JLREQ editions and each passed EPUBCheck with zero errors and warnings. [JLREQ retry validation](results/calibre-epub3/jlreq-no-size-split.csv)

### KF8 switches and the Hefty Water sample

The two KF8 editions of `hefty-water` store a Chemical Markup Language branch and an XHTML fallback in a flattened EPUB switch. PageMink restores both branches and declares the `switch` manifest property. The repaired outputs match the source chapter’s normalized token order and retain all **2,429 scored characters**, the same count as Calibre. Both repaired EPUBs have zero errors and the same single deprecation warning as the source. The warning follows from preserving the legacy mechanism described by the EPUB specification. [Per-edition verification](results/kf8-switch/hefty-water.csv) · [EPUB 3.3 switching specification](https://www.w3.org/TR/epub-33/#sec-xhtml-content-switch)

Across the 103 paired outputs with source body text, PageMink tied Calibre on 99 and retained more on four after the switch repair. The other 108 complex Kindle packages and all 600 pinned Gutenberg Kindle packages matched their previous entries byte for byte after normalizing the package modification timestamp. [Complex package comparison](results/kf8-switch/complex-package-diff.csv) · [Gutenberg package comparison](results/kf8-switch/gutenberg-package-diff.csv)

### KF8 source conformance repairs

PageMink converts additional headings in legacy title groups to subtitle paragraphs, retains empty paragraph link targets without their self-links, and lists supported remote font references in the EPUB manifest. The HTML title-group content model allows a primary heading alongside subtitle paragraphs. EPUB 3 requires remotely hosted publication resources and their referencers to be declared in the manifest. [HTML title groups](https://html.spec.whatwg.org/multipage/sections.html#the-hgroup-element) · [EPUB 3.3 manifest requirements](https://www.w3.org/TR/epub-33/#sec-pkg-manifest)

All **110 complex Kindle inputs** and **600 pinned Gutenberg Kindle inputs** converted and passed EPUBCheck 5.4.0 with zero errors. Only four normalized packages changed. The repaired packages preserved normalized word order, image hashes, chapter IDs, and navigation. The 706 comparison packages matched every archive entry after normalizing the package timestamp. [EPUBCheck results](results/kf8-conformance/epubcheck.csv) · [Per-file package comparison](results/kf8-conformance/packages.csv)

| Repaired Kindle inputs | Previous PageMink error locations per edition | Updated PageMink | Calibre 9.20.0 |
| --- | ---: | ---: | ---: |
| *Creative Commons: A Shared Culture*, AZW3 and MOBI + KF8 | 2 | 0 | 29 |
| *Eloquent JavaScript*, AZW3 and MOBI + KF8 | 36 | 0 | 37 |

Calibre used EPUB 3 with HTML flow splitting disabled. Chromium measured identical title and subtitle positions before and after repair in the *Creative Commons* cover page. For each *Eloquent JavaScript* edition, EPUBCheck recorded 10 HTTP font warnings and 10 warnings about the remote-resources declaration, even though the source SVG stylesheets contain the font URL. The original URL and SVG bytes are preserved. The two *Hefty Water* editions retain their prior switch deprecation warnings. [Comparison](results/kf8-conformance/comparison.csv) · [Diagnostics](results/kf8-conformance/messages.csv) · [Cover positions](results/kf8-conformance/subtitle.json) · [Versions and options](results/kf8-conformance/run.json)

### Kindle page navigation

PageMink restores the EPUB page list from links embedded in the Kindle reading order. Where an embedded list is unavailable, it builds one from labelled EPUB or ARIA page markers, assigning an anchor to a labelled marker that lacks one. This comparison covers XHTML page navigation. [EPUB accessibility techniques for page navigation](https://www.w3.org/TR/2025/NOTE-epub-a11y-tech-111-20250502/)

| Inputs | Page links in the source EPUBs | Rebuilt PageMink | Calibre 9.20.0 with EPUB 3 |
|---|---:|---:|---:|
| Three standalone KF8 AZW3 editions | 262 | 262 | 0 |
| Three MOBI+KF8 combo editions | 262 | 262 | 0 |

The audit compares each output navigation document with the corresponding original EPUB. It checks labels and target IDs in order and resolves each link against the output spine. All six inputs converted in both tools. The previous PageMink build emitted no page list. The original lists identified 24 destinations without semantic markers in the Kindle XHTML, including page 14 in both WCAG editions. [PageMink](page-navigation/pagemink.csv) · [Calibre](page-navigation/calibre.csv) · [Previous PageMink](page-navigation/baseline.csv)

The regression run used 710 hash-verified Kindle inputs. Only the six benchmarked editions changed after normalizing the package modification timestamp. In all six, the navigation document was the only changed ZIP entry. PageMink also retained all 524 links through Kindle → Markdown → EPUB. EPUBCheck 5.4.0 reported zero errors and warnings across all twelve direct and round-trip outputs. [Corpus diff](page-navigation/packages.csv) · [Markdown audit](page-navigation/markdown-roundtrip.csv) · [EPUBCheck results](page-navigation/epubcheck.csv) · [Run metadata](page-navigation/run.json)

To reproduce, use the input names and hashes in the corpus diff. Rebuild the six EPUBs with PageMink and with Calibre’s `--epub-version 3` option, then pass the corresponding original EPUB and the rebuilt files to the audit.

```sh
python3 -B bench/complex/audit_kindle_page_navigation.py \
  corpus/complex/epub/WCAG.epub PAGEMINK_OUTPUT.epub CALIBRE_OUTPUT.epub
```

### Kindle binary page maps

PageMink reads Kindle PAGE records, resolves their offsets against the decompressed chapter markup, and writes EPUB 3 page navigation with labelled anchors. The authored MOBI test exercises 32-bit offsets, Roman and Arabic numbering, a custom Unicode label, a chapter break, and a page marker between list items. [Kindle PAGE record reader reference](https://github.com/kevinhendricks/KindleUnpack/blob/master/lib/mobi_pagemap.py) · [KF8 offset reference](https://github.com/kevinhendricks/KindleUnpack/blob/master/lib/mobi_k8proc.py)

| Edition | Page links in the binary records | PageMink | Previous PageMink | Calibre 9.20.0 with EPUB 3 |
|---|---:|---:|---:|---:|
| Three KindleGen MOBI+KF8 combos | 3 | 3 | 0 | 0 |
| Three standalone MOBI editions | 3 | 3 | 0 | 0 |
| Three standalone KF8 AZW3 editions | 3 | 3 | 0 | 0 |

The nine inputs represent three distinct DRM-free libmobi test fixtures. Each PAGE record supplies one link labelled `1`. The audit verified that each PageMink link resolves at the first heading of its output chapter. EPUBCheck 5.4.0 reported zero errors and warnings across the nine PageMink outputs. All 710 hash-verified Kindle inputs in the regression set produced identical EPUB entries after normalizing the modification timestamp. [Page links and input hashes](binary-page-maps/pages.csv) · [EPUBCheck](binary-page-maps/epubcheck.csv) · [Corpus diff](binary-page-maps/packages.csv) · [Run metadata](binary-page-maps/run.json) · [Pinned libmobi fixtures](https://github.com/bfabiszewski/libmobi/tree/906274205c11944b628da1c553b255acb1af7c55/tests/samples)

To reproduce, prepare the original combo files and legacy-only editions with the audit. Use libmobi’s `mobitool -t -o INPUTS ORIGINAL.mobi` for each fixture, rename each resulting `-split.azw3` to `-kf8.azw3`, and place only the nine audited editions in the input directory. Convert each input to an EPUB of the same stem with both tools, using `--epub-version 3` for Calibre.

```sh
python3 -B bench/complex/audit_kindle_binary_pages.py INPUTS --prepare-from LIBMOBI_SAMPLES
python3 -B bench/complex/audit_kindle_binary_pages.py INPUTS PAGEMINK_OUTPUTS CALIBRE_OUTPUTS
```

### Kindle page progression

Ten of the 347 available source EPUBs explicitly declare right-to-left page turns. PageMink carries that declaration into the native Kindle metadata and restores it on reimport. On import it also recognizes older Kindle writing-mode metadata that signals right-to-left page turns. The audit reads the source and rebuilt EPUB spines and uses KindleUnpack to inspect the Kindle header. [EPUB spine direction](https://www.w3.org/TR/epub-33/#attrdef-spine-page-progression-direction) · [Pinned KindleUnpack decoder](https://github.com/kevinhendricks/KindleUnpack/blob/bf0ca6ece4e73494625e7950be3e259b6260774c/lib/mobi_header.py)

| Route | PageMink exports | PageMink native RTL | PageMink rebuilt EPUB RTL | Calibre 9.20.0 exports | Calibre native RTL | Calibre rebuilt EPUB RTL |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Legacy MOBI | 10/10 | 10/10 | 10/10 | 9/10 | 0/9 | 2/9 |
| AZW3 | 10/10 | 10/10 | 10/10 | 9/10 | 9/9 | 9/9 |

The previous PageMink build (`9e0c2a3`) wrote no page-turn declaration in either format. Calibre returned an empty-spine error on the raster-spine `haruko-jpeg.epub` in both formats. EPUBCheck 5.4.0 reported zero errors and warnings on all ten PageMink MOBI round trips and eight of the ten AZW3 round trips at the time of this audit. The later AZW3 resource repairs resolved the relative web links in the scroll sample and the missing font reference in `israelsailing`. Both outputs now pass EPUBCheck without errors or warnings. [Page progression results](results/kindle-page-progression.csv) · [AZW3 resource repairs](../azw3-export/#relative-web-links-and-invalid-font-sources)

Both export formats were byte identical to the previous build for all 337 source EPUBs without a declared direction. On 710 hash-verified Kindle inputs, the only change after normalizing the EPUB modification timestamp was the addition of `rtl` to 16 complex KF8 and combo package spines.

To reproduce, repeat the commands with the source and route in each CSV row. For Calibre, use `--no-inline-toc` on both Kindle exports, adding `--mobi-file-type old` for legacy MOBI. Reimport with `--epub-version 3 --flow-size 0`.

```sh
pagemink convert INPUT.epub OUTPUT.azw3
pagemink convert OUTPUT.azw3 REBUILT.epub
python3 -B bench/complex/audit_kindle_direction.py INPUT.epub OUTPUT.azw3 REBUILT.epub \
  --kindleunpack /path/to/KindleUnpack
```

### Tables through Markdown

PageMink uses pipe tables for simple grids with a single header row. It keeps HTML for features that pipe tables cannot represent, including merged cells, captions, row headers and complex cells in data tables. A link to a table row stays on that row. The EPUB writer packages images inside HTML tables alongside images written with ordinary Markdown syntax.

| Input corpus and converter | Round trips | EPUBCheck zero errors and warnings | Matched tables with merged cells | Captions kept | Table image references matched by file bytes |
| --- | ---: | ---: | ---: | ---: | ---: |
| Gutenberg, previous PageMink | 300/300 | 300 | 95/111 | N/A | 0/85 |
| Gutenberg, current PageMink | 300/300 | 300 | 111/111 | N/A | 85/85 |
| Complex EPUBs, previous PageMink | 47/47 | 47 | 31/33 | 2/10 | 0/247 |
| Complex EPUBs, current PageMink | 47/47 | 47 | 33/33 | 10/10 | 16/247 |
| Complex EPUBs, Calibre 9.20.0 | 43/47 | 13 | 0/33 | 0/10 | 0/247 |

The table audit matches the ordered rows, header and data cell types, and each cell's row and column spans. It counts image references per book using matching SHA-256 hashes of the source and packaged image bytes. The image column measures images that remain inside tables. The count of retained source letters and digits stayed the same in all 347 books. [Per-book text comparison](results/markdown-tables/text-retention.csv) Unlabelled tables used for layout can still become blocks, leaving some of their images outside tables. The authored fixture checks nested tables, a link to a specific row, merged cells, a list, literal code line breaks, and shared image bytes. [Audit command](audit_tables.py) · [PageMink EPUBCheck results](results/markdown-tables/pagemink-epubcheck.csv) · [Complex before](results/markdown-tables/complex-baseline.csv) · [Complex after](results/markdown-tables/complex-candidate.csv) · [Gutenberg before](results/markdown-tables/gutenberg-baseline.csv) · [Gutenberg after](results/markdown-tables/gutenberg-candidate.csv)

Calibre exported Markdown as text with image references enabled and reimported it as EPUB 3 with its Markdown table extension enabled. Four image or SVG spine inputs failed at Markdown export with an empty-spine error. The 43 paired inputs cover all 33 spanning tables and 10 captions in the complex corpus. [Converter options and fingerprints](results/markdown-tables/run.json) · [Calibre EPUBCheck results](results/markdown-tables/calibre-epubcheck.csv) · [Calibre table audit](results/markdown-tables/complex-calibre.csv) · [Verified input hashes](results/markdown-tables/inputs.csv)

To reproduce the table audit, export each EPUB to Markdown and rebuild it as an EPUB with the original filename in a separate output directory. Use `python3 -B bench/complex/audit_tables.py SOURCE_DIR REBUILT_DIR` to compare the two directories.

### Illustrated tables through Markdown

PageMink retains illustrated tables as HTML in Markdown. Keeping the cell grid preserves the association between icons and adjacent values, including when the source has no header row and uses explicit empty cells. The audit pairs tables by ordered rows and cells, cell types and spans, normalized cell text, image alternatives, and packaged image SHA-256 hashes. [Audit script](audit_tables.py) · [Run metadata](results/illustrated-tables/run.json)

| Inputs and converter | Completed | Matching illustrated grids | Matching image references inside tables |
| --- | ---: | ---: | ---: |
| Complex EPUBs, previous PageMink | 47/47 | 6/128 | 16/247 |
| Complex EPUBs, updated PageMink | 47/47 | 128/128 | 247/247 |
| Complex EPUBs, Calibre 9.20.0 | 43/47 | 0/128 | 0/247 |
| Gutenberg EPUBs, updated PageMink | 300/300 | 65/65 | 85/85 |

All 128 illustrated grids are in the 43 complex titles both tools converted. In the French wine guide, `GhV-oeb-page.epub`, the updated PageMink preserved all 122 illustrated grids and all 231 image references in their original cells. Both the previous build and Calibre preserved zero illustrated grids in that book. In the fresh Calibre run of the guide, EPUBCheck reported 285 missing resource locations. [Complex previous](results/illustrated-tables/complex-baseline.csv) · [Complex updated](results/illustrated-tables/complex-candidate.csv) · [Complex Calibre](results/illustrated-tables/complex-calibre.csv)

All 347 updated PageMink outputs passed EPUBCheck 5.4.0 with zero errors and zero warnings. The wine guide was the only book with changed output. The other 346 Markdown files matched byte for byte, and their rebuilt EPUB entries matched after normalizing the OPF modification timestamp. The wine guide retained the same count of source letters and digits as the previous build. Two unavailable Wikisource titles are recorded in the corpus comparison. [Output comparison and source hashes](results/illustrated-tables/outputs.csv) · [EPUBCheck results](results/illustrated-tables/epubcheck.csv) · [Gutenberg grid results](results/illustrated-tables/gutenberg-candidate.csv)

To reproduce, use the same Markdown round-trip procedure and Calibre options from [Tables through Markdown](#tables-through-markdown). Run `audit_tables.py` on the source and rebuilt EPUB directories. The `matched_illustrated_grids` column verifies the grid and cell contents. The comparison covers table structure, with visual styling outside its scope.

### Reading direction through Markdown

PageMink records EPUB spine progression in the Markdown `page-progression-direction` front matter and restores it in the rebuilt EPUB. It carries explicit HTML or body text direction in `<!-- pagemink:dir=rtl -->` comments, with `ltr` and `auto` for other directions and `default` to reset the scope. The text stays editable as Markdown. The EPUB writer reopens directional groups after heading-based chapter splits. Directional HTML blocks and spans, plus `bdi` and `bdo` elements, are carried as HTML. [EPUB 3.3 spine and rendering properties](https://www.w3.org/TR/epub-33/) · [Per-book audit](results/reading-direction/direction.csv)

| Measure | PageMink | Calibre 9.20.0 |
| --- | ---: | ---: |
| Books converted | 10/10 | 9/10 |
| Original right-to-left spine declarations retained | 10/10 | 0/9 |
| Source word occurrences retaining explicit right-to-left direction | 16,155/16,155 | 0/16,155 |
| Paired Hebrew and Arabic text blocks with the source's computed Chromium direction | 255/255 | 0/255 |
| Converted books with zero EPUBCheck errors and warnings | 10/10 | 0/9 |

The ten inputs are the complex-corpus books with explicit spine progression. The word audit compares occurrences under inherited XHTML direction in the Hebrew and Arabic books. Both converters retained all the scored words. Chromium paired text blocks with identical whitespace-normalized text in both outputs and checked their computed CSS direction. The browser run covers text direction in those two books. The separate [vertical-writing comparison](#vertical-japanese-through-markdown) covers CSS writing modes. Device page turns remain untested. [Chromium measurements](results/reading-direction/chromium.json) · [EPUBCheck results](results/reading-direction/epubcheck.csv)

The JPEG-spine *Haruko* edition failed in Calibre's Markdown export with an empty-spine error. PageMink completed all 347 available corpus round trips, and the other 337 matched the previous Markdown bytes and every rebuilt EPUB entry after normalization of the OPF modification timestamp. [Input coverage and package comparisons](results/reading-direction/corpus.csv) · [Versions and Calibre options](results/reading-direction/run.json)

To reproduce, use the same round-trip commands as in [Tables through Markdown](#tables-through-markdown). Run `python3 -B bench/complex/audit_direction.py SOURCE_DIR PAGEMINK_DIR CALIBRE_DIR` on the ten inputs. For either Hebrew or Arabic sample, run `node bench/complex/render_direction.mjs SOURCE.epub PAGEMINK.epub CALIBRE.epub` after installing Chrome and running `npm --prefix web ci`.

### Vertical Japanese through Markdown

PageMink reads the default screen stylesheet and inline declarations for CSS writing mode, text orientation, and upright text combination. It resolves matching rules in cascade order, including important declarations and legacy EPUB aliases. It records the document settings in a Markdown layout comment and preserves scoped values on supported local HTML blocks and spans. The EPUB writer opens the layout scope again at heading-based splits. An authored regression fixture checks an alternate stylesheet, a horizontal paragraph inside a vertical chapter, and upright inline digits. [CSS Writing Modes](https://www.w3.org/TR/css-writing-modes/) · [EPUB prefixed CSS properties](https://www.w3.org/TR/epub-33/#sec-css-prefixed-writing-modes)

| Chromium measurement on five Japanese EPUBs | PageMink | Calibre 9.20.0 |
| --- | ---: | ---: |
| Paired text blocks with the original vertical writing mode | 1,971/1,971 | 0/1,971 |
| Inline groups with the source's upright text combination | 61/61 | 0/61 |
| Completed Markdown round trips | 5/5 | 5/5 |

The sample includes three *Kusamakura* editions, the horizontally scrollable emaki, and *My Media Lite*. Chromium paired paragraphs and headings whose whitespace-normalized text occurred in both outputs, then compared their computed writing modes. It compared upright inline groups by text and occurrence count. The audit uses a temporary copy of each source with the EPUB aliases translated to the CSS names supported by Chromium. The comparison measures CSS writing behavior and leaves exact pagination and typography unverified. [Per-book Chromium results and hashes](results/vertical-writing/chromium.json) · [Run metadata](results/vertical-writing/run.json)

All five changed PageMink EPUBs passed EPUBCheck 5.4.0 with zero errors or warnings. All 347 available books completed the round trip. The other 342 matched the previous Markdown and every EPUB archive entry after normalizing the OPF modification timestamp. [Corpus comparison](results/vertical-writing/corpus.csv) · [EPUBCheck results](results/vertical-writing/epubcheck.csv)

To reproduce, use the [Markdown round-trip procedure](#tables-through-markdown) with the five books listed in the Chromium results. After installing Chrome and running `npm --prefix web ci`, invoke `node bench/complex/render_direction.mjs --writing-mode SOURCE.epub PAGEMINK.epub CALIBRE.epub` for each book.

### Print-page navigation through Markdown

PageMink reads the EPUB 3 navigation document’s page list and falls back to the EPUB 2 NCX page list. The Markdown front matter stores each label and its anchor in source order. Rebuilding the EPUB creates a page-list navigation section whose links point to the rebuilt chapters. An authored test checks duplicate source IDs across chapters, a page break inside running text, an image page’s original bytes, and the EPUB 2 fallback. [EPUB 3.3 page navigation](https://www.w3.org/TR/epub-33/#sec-nav-pagelist)

| Measurement | PageMink | Calibre 9.20.0 |
| --- | ---: | ---: |
| Completed complex Markdown round trips | 11/11 | 9/11 |
| Ordered page labels with resolving targets on the nine paired conversions | 454/454 | 0/454 |
| Semantic page-break markers with matching labels on the nine paired conversions | 396/396 | 0/396 |
| Completed complex outputs with zero EPUBCheck errors or warnings | 11/11 | 0/9 |

Across all eleven complex inputs, PageMink preserved **476/476** ordinary page links. The separately measured [Georgia CFI comparison](#character-offset-page-links-through-markdown) covers the seven links that target exact character offsets. Two image-spine inputs failed during Calibre’s Markdown export. The audit checks ordered labels, link resolution, and marker-label counts. The authored fixture checks the local position of an inline marker and an image target. [PageMink results](results/page-navigation/candidate.csv) · [Previous PageMink results](results/page-navigation/baseline.csv) · [Calibre results](results/page-navigation/calibre.csv) · [Input hashes and conversion exits](results/page-navigation/exits.csv)

All 347 available corpus books completed the PageMink round trip. The run compared Markdown bytes and all rebuilt ZIP entries after normalizing the package timestamp. The 268 matching books shared the previous output. The 69 changed Gutenberg books preserved **15,422/15,422** page labels in order with resolving targets. All 79 changed EPUBs passed EPUBCheck 5.4.0 with zero errors or warnings. Two pinned Wikisource inputs were unavailable. [Corpus comparison](results/page-navigation/corpus.csv) · [Gutenberg audit](results/page-navigation/gutenberg.csv) · [EPUBCheck results](results/page-navigation/epubcheck.csv)

To reproduce, follow the [Markdown round-trip procedure](#tables-through-markdown), then run `python3 bench/complex/audit_page_navigation.py SOURCE_DIR REBUILT_DIR` for each set of rebuilt EPUBs. [Converter options and fingerprints](results/page-navigation/run.json)

### Character-offset page links through Markdown

The Georgia CFI EPUB’s page list points to seven UTF-16 character offsets. PageMink follows the package and spine references, checks the source assertions, and places a labeled anchor at each resolved text boundary. The rebuilt EPUB links to those anchors. The audit compares the complete text on each side of the anchor within its containing element, with whitespace runs normalized. [EPUB CFI 1.1 specification](https://idpf.org/epub/linking/cfi/epub-cfi.html) · [Position audit](audit_cfi_navigation.py)

| Measured on the Georgia CFI EPUB | PageMink | Previous PageMink | Calibre 9.20.0 |
| --- | ---: | ---: | ---: |
| Page links with the original character boundary | 7/7 | 0/7 | 0/7 |

The PageMink EPUB passed EPUBCheck 5.4.0 with zero errors or warnings. Of the 347 books that completed the corpus round trip, the Georgia CFI edition was the only output that changed after normalizing the package timestamp. This support covers package-relative text points in page lists. CFI ranges and time or image coordinates are outside the comparison. [Per-page results](results/cfi-page-navigation/pagemink.csv) · [Previous PageMink results](results/cfi-page-navigation/baseline.csv) · [Calibre results](results/cfi-page-navigation/calibre.csv) · [Corpus comparison](results/cfi-page-navigation/corpus.csv) · [EPUBCheck results](results/cfi-page-navigation/epubcheck.csv) · [Run metadata](results/cfi-page-navigation/run.json)

To reproduce, rebuild `georgia-cfi.epub` through Markdown using the [round-trip commands](#tables-through-markdown), then run `python3 bench/complex/audit_cfi_navigation.py georgia-cfi.epub REBUILT.epub`.

### MathML and ruby through Markdown

PageMink keeps MathML equations and ruby annotations as inline HTML in Markdown and rebuilds them as namespaced EPUB content. The authored test also checks a link across chapters to an equation, literal TeX punctuation, and a ruby reading with fallback parentheses.

| Converter | MathML equations matched | Ruby annotations matched |
| --- | ---: | ---: |
| PageMink before this change | 0/10,281 | 0/9,605 |
| PageMink with annotation preservation | 10,281/10,281 | 9,605/9,605 |
| Calibre 9.20.0 | 0/10,281 | 0/9,605 |

Six of the 47 verified complex EPUBs contain formulas or ruby in their reading-order XHTML. The six completed both converters’ Markdown round trips. The equations appear in 71 rebuilt spine documents, all of which declare the EPUB `mathml` property. The tree audit compares elements, attributes and text, allowing regenerated IDs and resource paths, equivalent language attributes and surrounding XML whitespace. It measures structural fidelity. Font appearance and vertical layout were outside this comparison. [Audit script](audit_annotations.py) · [Previous PageMink](results/markdown-annotations/baseline.csv) · [Current PageMink](results/markdown-annotations/candidate.csv) · [Calibre](results/markdown-annotations/calibre.csv)

EPUBCheck 5.4.0 reported zero errors and warnings across all **347** PageMink round trips, comprising 300 Gutenberg EPUBs and 47 complex EPUBs. Two pinned Wikisource inputs were unavailable for this run. The Calibre comparison uses the same Markdown and EPUB 3 settings as the table audit. [EPUBCheck results](results/markdown-annotations/epubcheck.csv) · [Input hashes and conversion exits](results/markdown-annotations/inputs.csv) · [Versions and fingerprints](results/markdown-annotations/run.json)

### Definition lists through Markdown

PageMink retains definition lists as HTML in Markdown, including groups with several terms or descriptions. The regression fixture covers a nested list, an EPUB glossary role, cross-chapter links to the term and description, and an image packaged byte for byte.

| Input corpus and converter | Matched definition lists |
| --- | ---: |
| Complex EPUBs, previous PageMink | 0/93 |
| Complex EPUBs, current PageMink | 93/93 |
| Complex EPUBs, Calibre 9.20.0 | 0/93 |
| Gutenberg EPUBs, previous PageMink | 0/4 |
| Gutenberg EPUBs, current PageMink | 4/4 |
| Gutenberg EPUBs, Calibre 9.20.0 | 0/4 |

The audit matches ordered term and description groups with their whitespace-normalized text across the 12 books that contain definition lists in the verified corpus. Calibre completed all 12 Markdown round trips with its `def_list` import extension enabled. The audit measures list structure and entry text. The fixture separately checks image bytes, links and EPUB glossary semantics. [Audit script](audit_definition_lists.py) · [Per-book scores](results/markdown-definition-lists/structure.csv) · [Calibre conversion exits](results/markdown-definition-lists/calibre.csv) · [Converter settings](results/markdown-definition-lists/run.json)

EPUBCheck 5.4.0 found zero errors and warnings in all 347 PageMink round trips, including the 12 definition-list inputs. Three of those 12 Calibre outputs were EPUBCheck-clean. In the complex corpus, PageMink retained 14,470 chapter fragment links, up from 14,420, and every target resolved. All 26,185 Gutenberg fragment links still resolved. Two pinned Wikisource inputs were unavailable. [EPUBCheck results](results/markdown-definition-lists/epubcheck.csv) · [Input hashes and conversion exits](results/markdown-definition-lists/inputs.csv) · [Fragment link audit](../markdown_links.py) · [Link counts](results/markdown-definition-lists/fragment-links.csv)

### Hidden text and linked notes through Markdown

PageMink applies static `display` rules from the chapter and its active local stylesheets. It omits hidden subtrees, keeps illustrated initials needed to complete words, and retains linked notes that a reading system can reveal. The filter covers inline styles, selector specificity and importance, common selectors, the HTML `hidden` attribute, and unconditional screen rules.

| Converter | Default-visible markers retained | Default-hidden markers exported | On-demand note and its link retained |
| --- | ---: | ---: | --- |
| Previous PageMink | 12/12 | 11/11 | Yes |
| Current PageMink | 12/12 | 0/11 | Yes |
| Calibre 9.20.0 | 12/12 | 0/11 | No |

Chrome rendered the authored fixture at a 1,200 × 800 viewport and confirmed that a link reveals the otherwise hidden note. The Markdown comparison counts the 23 labelled markers and checks the note's text and fragment target. The XHTML filter uses static rules. Viewport-dependent conditions, script-controlled panels, external stylesheets and malformed source XML are outside this comparison. [Authored source](fixtures/make_visibility.py) · [Audit script](audit_visibility.mjs) · [Fixture scores](results/markdown-visibility/fixture.csv)

All 347 available PageMink round trips passed EPUBCheck 5.4.0. All 39,791 exported chapter fragment links resolved. The complex set went from 14,470 to 13,606 fragment links after filtering hidden markup. The Gutenberg count stayed at 26,185. The two illustrated Gutenberg books `pg26497` and `pg38352` produced byte-identical Markdown to the baseline, including the restored drop-cap words. Two pinned Wikisource inputs were unavailable. [Corpus EPUBCheck results](results/markdown-visibility/epubcheck.csv) · [Fragment counts](results/markdown-visibility/fragment-links.csv) · [Drop-cap comparison](results/markdown-visibility/drop-caps.csv) · [Inputs and conversion exits](results/markdown-visibility/inputs.csv) · [Versions and fingerprints](results/markdown-visibility/run.json)

### Inline SVG artwork through Markdown

PageMink exports script-free inline vector artwork as SVG image assets. It preserves the text inside the artwork, embeds local raster images and fonts, and keeps incoming links at the illustration. An SVG title or its visible text supplies the Markdown image description when available.

| Converter | SVG figures retained | SVG text elements retained |
| --- | ---: | ---: |
| Previous PageMink | 0/12 | 0/17 |
| Current PageMink | 12/12 | 17/17 |
| Calibre 9.20.0 | 0/12 | 0/17 |

The comparison used the 12 inline SVG figures in `sous-le-vent.epub`. Both raster dependencies matched the source bytes. Chrome compared each source SVG with the rebuilt EPUB's SVG rendered at the same 492 × 775 CSS pixels. Three pages matched every pixel. Seven other pages without raster art differed by at most 168 pixels each, with every channel difference at most eight levels. The two raster-backed pages had a mean maximum channel difference of 0.28 and 2.20 levels on a 0–255 scale. This comparison covers the illustrations within the page. It leaves complete fixed-layout page rendering and interactive SVG outside scope. [Per-page visual and structural comparison](results/markdown-inline-svg/pixels.json) · [Audit script](audit_inline_svg.py)

All 347 available PageMink round trips passed EPUBCheck 5.4.0 without warnings or errors, and all 39,791 chapter fragment links resolved. Two pinned Wikisource inputs were unavailable. That run rebuilt the 1.1 MiB sample to 4.3 MiB. Each SVG embeds its resources so it can render as a standalone image. [EPUBCheck results](results/markdown-inline-svg/epubcheck.csv) · [Fragment links](results/markdown-inline-svg/fragment-links.csv) · [Input hashes](results/markdown-inline-svg/inputs.csv) · [Versions and package sizes](results/markdown-inline-svg/run.json)

### Inline SVG font embedding

PageMink now omits unused top-level font faces from static inline SVG images. It retains the SVG's referenced families and leaves conditional font-face rules in place. When the font choice can depend on dynamic content or the CSS analysis is uncertain, it keeps the available faces.

The same 12 illustrations used 13 embedded font URLs, down from 48. The rebuilt `sous-le-vent.epub` dropped from **4.3 MiB to 1.7 MiB (60.4%)**. The source EPUB was 1.1 MiB. Chrome rendered all 12 optimized illustrations pixel for pixel identically to the preceding PageMink build. All 17 SVG text elements and both source raster dependencies still matched. [Pixel and asset comparison](results/markdown-svg-fonts/figures.csv) · [Rendering hashes before](results/markdown-svg-fonts/before-pixels.json) · [Rendering hashes after](results/markdown-svg-fonts/after-pixels.json)

Across 15 alternating runs per build on an Apple M4, median EPUB → Markdown → EPUB time for the sample fell from **176.2 ms to 69.7 ms**. The median of the higher peak RSS from the two conversion processes fell from **19.6 MiB to 12.4 MiB**. Both control books showed less than 0.1% change in median elapsed time. [Timing summary](results/markdown-svg-fonts/summary.json) · [Individual runs](results/markdown-svg-fonts/timings.csv) · [Benchmark script](bench_svg_fonts.py)

All 347 available EPUB round trips again passed EPUBCheck 5.4.0 with zero errors or warnings. The other 346 EPUBs had identical entry bytes after normalizing the OPF modification timestamp. Only the 12 SVG files changed within the sample. Two pinned Wikisource inputs were unavailable. [Package comparison](results/markdown-svg-fonts/packages.csv) · [EPUBCheck results](results/markdown-svg-fonts/epubcheck.csv) · [Versions and settings](results/markdown-svg-fonts/run.json)

### Verse indentation through Markdown

PageMink keeps recognized poem and stanza groups as HTML in Markdown. The group retains its line and stanza markup, meaningful spaces and supported static layout rules from the source stylesheets. Prose outside these groups continues to export as Markdown.

Chrome measured the horizontal offset between the first glyphs of two selected lines in each EPUB, using a 1,200 × 800 viewport. The updated PageMink matched the source offset and vertical order in all four published samples. The previous build and Calibre 9.20.0 each matched zero offsets in those probes. The authored fixture also retained its four leading spaces after a line break.

| EPUB | Source | Updated PageMink | Previous PageMink | Calibre |
| --- | ---: | ---: | ---: | ---: |
| The Waste Land | 48 px | 48 px | 0 px | 0 px |
| Children's Literature | 16 px | 16 px | 0 px | 251.44 px |
| Project Gutenberg 28042 | 32 px | 32 px | 0 px | −231.33 px |
| Project Gutenberg 34145 | 25.47 px | 25.47 px | −6.53 px | 253.98 px |

The probes measure relative indentation and line placement at one viewport. [Measured coordinates](results/markdown-verse/positions.csv) · [Line probes](results/markdown-verse/probes.csv) · [Audit script](audit_verse.mjs) · [Versions and options](results/markdown-verse/run.json)

All 347 available corpus round trips and the authored fixture passed EPUBCheck 5.4.0 with zero errors or warnings. All 347 had the same normalized word sequence and manifest image hashes as the previous PageMink build. Archive contents matched for 266 of those books after normalizing the OPF modification timestamp. Two pinned Wikisource inputs were unavailable. [Corpus inputs and conversion exits](results/markdown-verse/inputs.csv) · [EPUBCheck results](results/markdown-verse/epubcheck.csv) · [Per-book package comparison](results/markdown-verse/packages.csv)

## What is in it

| Set | Files | Where it comes from |
| --- | ---: | --- |
| Source EPUBs | 49 | 45 [IDPF EPUB 3 samples](https://github.com/IDPF/epub3-samples/releases/tag/20230704), [Pro Git](https://github.com/progit/progit2/releases/tag/2.1.450), [Eloquent JavaScript](https://eloquentjavascript.net/), two [Wikisource exports](https://ws-export.wmcloud.org/) |
| Publisher Kindle files | 2 | Pro Git (KindleGen, MOBI + KF8) and Eloquent JavaScript (old-format MOBI) |
| Calibre Kindle files | 114 | AZW3, old-format MOBI and MOBI + KF8 built from 38 of the EPUBs with Calibre 9.20.0 |
| Known-answer fixture | 1 | [Written for this repository](fixtures/make_fixture.py) |

[manifest.csv](manifest.csv) pins each downloaded file by URL, size and SHA-256, and copies the rights statement found inside it.

### Why no ebook is committed

The licences are mixed. Most IDPF samples declare CC BY-SA 3.0, but several declare all rights reserved (the two indexing samples, the O'Reilly sample, the W3C JLREQ documents), Eloquent JavaScript is CC BY-NC, and 18 of the EPUBs and both publisher Kindle files carry no rights statement at all. The repository therefore redistributes none of them: `fetch.py` downloads each from its publisher and checks it against the manifest. The only book committed is the known-answer fixture, which is original to this repository and built by a script.

Three sources are served from unversioned URLs (Eloquent JavaScript, and the two Wikisource exports, which are generated on request). If one of them changes, `fetch.py` reports the checksum difference and the recorded results no longer apply to that file.

The Kindle files Calibre produces are not byte-stable, so they are rebuilt locally. [calibre.csv](calibre.csv) records the checksums of the build that was measured, and the 12 conversions Calibre refused: four books whose reading order is images or SVG only ("Spine is empty"), in all three variants. Seven near-duplicate EPUBs (the same text with other fonts or media) are not converted to Kindle; `make_kindle.py` names them.

## Reproduce

```sh
python3 bench/complex/fetch.py            # 51 downloads into corpus/complex, checksums verified
python3 bench/complex/make_kindle.py      # needs Calibre's ebook-convert on PATH
cargo build --release --locked
python3 bench/complex/run.py --out bench/runs/complex \
  --epubcheck /path/to/epubcheck-5.4.0/epubcheck.jar
python3 bench/complex/fixtures/check.py   # known-answer fixture
```

`run.py` needs Java for EPUBCheck. It writes `epub.csv`, `kindle.csv`, `messages.csv`, `summary.json` and `run.json` to the output directory, and keeps the converted files under `work/`.

## How a defect is attributed

Several source books are not valid EPUBs themselves: EPUBCheck reports errors for 8 of the 49. A converter that carries the book's markup across will carry those across too. To separate the two cases, `run.py` validates every source EPUB first, then marks each message on a converted file:

- `in_source = yes`: EPUBCheck raises the same message (same code and text) for the source EPUB. The book already had this defect.
- `in_source = no`: the message appears only after conversion.

For the Calibre-built Kindle files, "only after conversion" means Calibre or pagemink introduced it. The two cannot be told apart from the output, so those are counted against pagemink.

The summary places each file in one of these groups: `clean`, `only_source_errors`, `errors_not_in_source`, or the stage that failed (`convert_error`, `timeout`, `checker_error`). Warnings are recorded in `messages.csv` and do not change the group.

## Historical results

Both original runs use the same inputs, EPUBCheck 5.4.0 and Calibre 9.20.0. "Before" is `main` at the commit named in its `run.json`; "after" is this change merged with that commit.

### EPUB → Markdown → EPUB (49 books)

| Result | Before | After |
| --- | ---: | ---: |
| Clean | 41 | 45 |
| Only errors the source also has | 1 | 1 |
| Errors not in the source | 3 | 3 |
| Markdown → EPUB failed ("the Markdown file has no content") | 4 | 0 |

All 49 EPUBs convert to Markdown in both runs.

### EPUB → Markdown audit

| Measure, summed over 49 books | Source | Before | After |
| --- | ---: | ---: | ---: |
| Lines that look like a style rule (the 11 left are JavaScript object literals in Eloquent JavaScript's code samples, which the pattern also matches) | | 135 | 11 |
| Images (source counts `<img>` and SVG `<image>`; 41 reading-order pages are bare images) | 1980 + 41 | 1985 | 2026 |
| Code blocks (before, one block was split in two by code starting with backticks) | 1643 | 1644 | 1643 |
| Tables (Markdown column counts pipe tables only; the rest are raw HTML or flattened) | 1249 | 68 | 68 |
| Books keeping every letter and digit (of 45 with text) | | 45 | 45 |
| Books keeping at least 99% of words | | 39 | 39 |

Books below 99% of words after the change: `hefty-water` (98.0% of words, 100.0% of letters and digits), `horizontally-scrollable-emakimono` (82.9% of words, 100.0% of letters and digits), `internallinks` (96.6% of words, 100.0% of letters and digits), `jlreq-in-japanese` (93.3% of words, 100.0% of letters and digits), `sous-le-vent` (90.1% of words, 100.0% of letters and digits), `vertically-scrollable-manga` (98.2% of words, 100.0% of letters and digits). The word figure drops where the Markdown joins or splits words differently from the source markup (Japanese text, ruby, line breaks inside words); these books were not examined line by line. Four books have no text at all (image-only pages).

### Kindle → EPUB (116 files)

| Files | Count | Before: clean | Before: only source errors | Before: errors not in source | After: clean | After: only source errors | After: errors not in source |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Calibre AZW3 | 38 | 5 | 0 | 33 | 34 | 4 | 0 |
| Calibre MOBI + KF8 | 38 | 5 | 0 | 33 | 34 | 4 | 0 |
| Calibre old MOBI | 38 | 38 | 0 | 0 | 38 | 0 | 0 |
| Pro Git (KindleGen) | 1 | 0 | 0 | 1 | 1 | 0 | 0 |
| Eloquent JavaScript MOBI | 1 | 1 | 0 | 0 | 1 | 0 | 0 |

Every Kindle file converts to EPUB and to Markdown in both runs.

Full records: [before](results/before-main-2b4493a/) and [after](results/after/). `messages.csv` in each lists every EPUBCheck message per file.

Text retention for the Kindle route compares letters and digits in the converted EPUB with the source EPUB. Six files are below 99%: `sous-le-vent` (AZW3 and MOBI + KF8 0%, old MOBI 0.7%), `linear-algebra` old MOBI (87.9%), `WCAG` old MOBI (95.3%) and `internallinks` old MOBI (96.7%). For `sous-le-vent` and the three old-MOBI files, Calibre's own conversion of the Kindle file back to EPUB gave the same figure, which points at text missing from the Kindle file. That comparison was done by hand once, on the earlier build, and is not part of `run.py`.

## Checks after integration

After merging with `main`, the fixed build was rerun on everything the repository already measures. Records are in [results/gutenberg-regression](results/gutenberg-regression/).

| Check | Result |
| --- | --- |
| Rust tests (`cargo test --release --locked`) | all pass |
| Gutenberg Kindle → EPUB, 600 editions, EPUBCheck 5.4.0 ([method](../KINDLE.md)) | 600 converted, 600 valid, as before |
| Gutenberg EPUB → Markdown → EPUB, 300 books, EPUBCheck 5.4.0 | 300 converted each way, 300 with no errors or warnings, as before |
| Content fidelity audit, 900 inputs ([method](../FIDELITY.md)), Calibre scores reused from the pinned baseline | pagemink's word, phrase and image figures are identical to the [release audit](../fidelity-release/summary.json) on all three routes |
| Complex corpus | the "after" column above |
| Known-answer fixture | output matches |

One regression was found this way and fixed before these results: the first version of the dead-reference clean-up removed a `<link>` that carried an ID, which broke links in one Gutenberg KF8 edition (`pg9478`).

### Speed

Seconds to convert each set, one fresh process per file, ten runs per build in two sessions, alternating which build goes first. "Before" is `main` at 2b4493a.

| Route | Before, median | After, median | Change | Before, fastest | After, fastest | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Gutenberg EPUB -> Markdown (300) | 4.89 | 4.22 | -13.7% | 3.78 | 3.91 | +3.4% |
| Gutenberg Kindle -> EPUB (600) | 14.89 | 15.09 | +1.3% | 13.30 | 13.34 | +0.3% |
| Gutenberg Markdown -> EPUB (300) | 5.10 | 4.97 | -2.6% | 4.93 | 4.94 | +0.1% |
| Complex EPUB -> Markdown (49) | 2.79 | 2.95 | +6.0% | 2.44 | 2.53 | +3.8% |
| Complex Kindle -> EPUB (116) | 6.06 | 6.73 | +11.1% | 5.36 | 6.14 | +14.5% |

The machine was running other jobs during both sessions, and single runs vary by up to a factor of two ([all runs](results/performance.json)), so the medians are not reliable and the fastest run is the steadier figure. By the fastest runs the change costs time on three routes: Kindle → EPUB on the complex corpus is about 15% slower, because every KF8 page is now parsed once more to repair it, and EPUB → Markdown is 3% to 4% slower on both corpora. Gutenberg Kindle → EPUB and Markdown → EPUB are within 1%. None of this has been optimised.

## Defects found and their tests

Each defect below was reproduced on a corpus file, fixed, and given a regression test. The counts are files in the "before" run, or the book where it was first seen.

| Defect | Seen in | Test |
| --- | --- | --- |
| Calibre's KF8 writer drops namespace prefixes: `epub:type` arrives as `type`, SSML `ssml:ph` as `ph` | 26 AZW3 files (`type`), 2 (`ph`) | `mobi::repair::tests::restores_dropped_epub_and_ssml_prefixes`, `keeps_existing_prefix_declarations` |
| Vocabulary prefixes used in `epub:type` are not declared | seen on the earlier `main` (146227b); not separately counted | `declares_vocabularies_and_resolves_links_against_a_remote_base` |
| References to style sheets, scripts, audio and caption tracks that the Kindle file does not contain | 7 AZW3 files, among them `cc-shared-culture`, `trees`, `cole-voyage-of-life-tol` | `removes_references_to_files_outside_the_book` |
| Removing a dead `<link>` also removed the ID that body links pointed at (found by the Gutenberg rerun, `pg9478`) | 1 Gutenberg KF8 | same test, second half |
| MathML without its namespace; `epub:switch` and `epub:trigger` left as unknown elements; `<object>` with missing data | `linear-algebra` and both Wikisource exports (MathML), `hefty-water` (switch), `cc-shared-culture` (trigger), the two `-bindings` samples (object) | `restores_mathml_namespace_and_switch_fallback` |
| `@font-face` rules with an empty `url()` | `israelsailing` (CSS-008) | `drops_font_faces_without_a_source` |
| KindleGen's `Content-Type` meta value is not the one XHTML permits | `progit.mobi` | `mobi::kf8::head_tests::normalizes_kindlegen_content_type_without_discarding_other_metadata` |
| Contents labels without a target were attached to the wrong chapter | `childrens-literature` | `mobi::index::tests::unlinked_labels_follow_parent_links_and_sort_into_reading_order` |
| Pages with a script were not declared `scripted`; NCX entries with one target had different `playOrder` | 5 AZW3 files (`scripted`); `childrens-literature` (`playOrder`) | `epubwrite::tests::declares_manifest_properties_and_shares_play_order_between_equal_targets` |
| Style sheet and script text exported as paragraphs; a self-closing `<script/>` swallowed the text after it | 124 leaked lines across the corpus | `mdexport::tests::scripts_and_style_sheets_are_not_book_text`, `tests/complex.rs` |
| Syntax-highlighted `<pre>` exported with link syntax inside the code and no language | Eloquent JavaScript, Pro Git | `mdexport::tests::highlighted_pre_blocks_become_clean_fences` |
| Code that starts with backticks or tildes ended the code block early, pulling later anchors into it | Eloquent JavaScript | `mdexport::tests::code_that_starts_with_fence_characters_does_not_end_the_block` |
| Reading-order pages that are a bare image were dropped; four books produced no Markdown content | `haruko-jpeg`, `page-blanche-bitmaps-in-spine`, both `svg-in-spine` | `tests/complex.rs::complex_epub_layouts_survive_markdown_and_back` |
| Images whose file name has no extension were not embedded | both Wikisource exports | `md2epub::tests::images_are_recognised_by_content`, `tests/complex.rs::markdown_with_raw_html_becomes_valid_chapters` |

`tests/complex.rs` also pins behaviour that `main` already had right when this corpus was added (links across chapters, repeated IDs, unclosed tags and escaped markup in raw HTML), so that it stays right.

## Remaining gaps

**Kindle → EPUB, errors also in the source**

The two pinned Wikisource exports were unavailable in the latest run. The earlier audit reported RDFa errors in those inputs. The [later conformance run](#kf8-source-conformance-repairs) repaired the four affected outputs from the available editions.

**Markdown fidelity**

The [known-answer fixture](fixtures/known-answer.md) records what PageMink produces today. Unlabelled layout tables can be flattened into reading-order blocks. The table audit measures data tables, captions, cell spans and table images.

The standalone SVG comparison covers three pages. The inline illustration comparison covers twelve figures in one book. The Markdown corpus still has open rendering gaps for full fixed-layout books, font choices based on viewport or device features outside the [screen and print font benchmark](markdown-inline-fonts/#screen-and-print-typefaces), alternate writing-mode themes, narrated playback, and scripted interactivity.

The retention figures count letters and words without regard to order, so they detect lost text, not misplaced text.
