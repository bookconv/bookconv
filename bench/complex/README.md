# Complex-layout corpus

The other benchmarks here use Project Gutenberg editions, which share one production pipeline. This one uses books made by other tools: fixed-layout comics, MathML, vertical Japanese, Arabic and Hebrew, footnotes and endnotes, large specification tables, syntax-highlighted code, media overlays, SVG and image-only pages, and Wikisource exports. It records every conversion and every EPUBCheck message, including the failures.

Bookconv does not fully support everything in these books. [What still goes wrong](#what-still-goes-wrong) lists the gaps this corpus shows.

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

For the Calibre-built Kindle files, "only after conversion" means Calibre or bookconv introduced it. The two cannot be told apart from the output, so those are counted against bookconv.

The summary places each file in one of these groups: `clean`, `only_source_errors`, `errors_not_in_source`, or the stage that failed (`convert_error`, `timeout`, `checker_error`). Warnings are recorded in `messages.csv` and do not change the group.

## Results

Both runs use the same inputs, EPUBCheck 5.4.0 and Calibre 9.20.0. "Before" is `main` at the commit named in its `run.json`; "after" is this change merged with that commit.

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
| Content fidelity audit, 900 inputs ([method](../FIDELITY.md)), Calibre scores reused from the pinned baseline | bookconv's word, phrase and image figures are identical to the [release audit](../fidelity-release/summary.json) on all three routes |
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

## What still goes wrong

These are open. None is hidden from the results above.

**EPUB → Markdown → EPUB, errors not in the source (3 books)**

- `horizontally-scrollable-emakimono`: 30 links are relative to a remote `<base href>` in the source. The Markdown keeps them relative, so they point at files that do not exist.
- `svg-in-spine` and `sous-le-vent_svg-in-spine`: the pages are SVG files that reference images and fonts. The SVG is exported as an image, but the files it references are not, so the rebuilt EPUB has 18 dangling references.

**Kindle → EPUB, errors also in the source (4 books, 8 files)**

`cc-shared-culture`, `eloquent-javascript` and both Wikisource exports produce invalid EPUBs because the source markup is invalid (heading content models, ARIA roles, RDFa attributes, a remote font). Bookconv passes that markup through unchanged and does not repair it.

**Markdown fidelity**

The [known-answer fixture](fixtures/known-answer.md) records what bookconv produces today, including these wrong or lossy renderings:

- Tables with block content in cells, and nested tables, are flattened into paragraphs. A table with no header row is kept as raw HTML.
- `rowspan` and `colspan` are lost: the cells that follow shift left.
- MathML becomes its bare text (`x2+1` for x² + 1); structure and `alttext` are lost.
- Ruby annotations are run into the base text (`漢kan字ji`).
- Text hidden with `display: none` is exported.
- Definition lists become plain paragraphs.
- Leading spaces in verse lines are lost.
- Text inside an inline SVG is placed after its image as loose text.

Not measured at all: fixed-layout positioning, media overlays (audio synchronisation), embedded fonts, and scripted interactivity. Markdown has no place for them and Kindle → EPUB carries the files without checking that they still work. Vertical writing and right-to-left text are carried as text; page direction is not checked.

The retention figures count letters and words without regard to order, so they detect lost text, not misplaced text.
