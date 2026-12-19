# EPUB to editable Word DOCX

PageMink writes a WordprocessingML package from the EPUB spine. Headings are Word paragraph styles, lists use Word numbering, tables use Word cells and merge properties, and internal links target Word bookmarks. JPEG, PNG, and GIF images are embedded without re-encoding and retain available alternative text. An SVG wrapper can supply a linked raster cover. The writer uses a reflowable page layout and preserves common semantic formatting. [WordprocessingML structure](https://learn.microsoft.com/en-us/office/open-xml/word/structure-of-a-wordprocessingml-document)

The comparison uses the 300 checksum-pinned Gutenberg EPUBs. A release build of PageMink and Calibre 9.20.0 ran on an Apple M4 with macOS 27.0. The harness ran conversions serially in fresh processes, alternated the order within each input pair, and included startup and output writing. Both tools used their default DOCX settings. Separate fidelity and test processes ran during portions of the measurement. [Corpus provenance](../../corpus/README.md) · [Calibre DOCX options](https://manual.calibre-ebook.com/generated/en/ebook-convert.html#docx-output-options)

## Performance

| Converter | Completed | Total wall time | Median peak RSS | Total output size |
| --- | ---: | ---: | ---: | ---: |
| PageMink | 300/300 | 6.772 s | 6.8 MiB | 215,370,390 bytes |
| Calibre | 300/300 | 304.853 s | 131.5 MiB | 198,271,801 bytes |

PageMink was **45.0× faster** in this run. The timing build uses the writer implemented in `8987588`. A separate 300-book check produced byte-identical DOCX files from the timing and committed builds. [Per-book timings](results.csv) · [Summary](summary.json) · [Run metadata and hashes](run.json)

## Fidelity

| Measure | PageMink | Calibre |
| --- | ---: | ---: |
| Exact normalized word sequence in the main Word document | 300/300 books | 17/300 books |
| Source words retained in the main document | 21,293,104/21,293,104 | 21,286,840/21,293,104 |
| Source five-word sequences retained in the main document | 21,291,904/21,291,904 | 21,283,802/21,291,904 |
| Source images retained byte for byte | 2,534/2,535 | 2,533/2,535 |
| Emitted links with defined destinations or external relationships | 27,660/27,660 | 39,436/39,436 |
| Open XML SDK validation with zero errors | 300/300 books | — |

The PageMink column uses the current export. The Calibre column uses the original 300-book comparison, with a fresh Calibre 9.20.0 run on Gutenberg 38352 confirming the missing image. PageMink now preserves the illustrated initial in that book. The remaining image is an unreferenced title border in Gutenberg 24366. The other 299 normalized Word packages matched the previous PageMink build entry by entry after timestamp normalization. [Current PageMink audit](artwork/pagemink-gutenberg.csv) · [Calibre and historical PageMink audit](fidelity.csv) · [Normalized package comparison](artwork/gutenberg-packages.csv)

### Illustrated initials and JPEG-spine pages

PageMink places a CSS illustrated initial next to the rest of its word as a Word drawing with alternative text. The source letter stays in a hidden text run, and macOS `textutil` extracted the complete opening word from Gutenberg 38352. The audit matched the original image bytes and checked the drawing’s relationship and its position between the hidden initial and the rest of the word. [Per-converter initial audit](artwork/drop-cap.csv) · [Word hidden text](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.vanish?view=openxml-3.0.1)

For JPEGs stored directly in the EPUB spine, the Word export places one centered drawing in each image-page paragraph and inserts page boundaries between them. PageMink retained **22/22** images in order and without re-encoding across *Haruko* and *Page Blanche*. Both rebuilt DOCX files passed Open XML SDK validation. Calibre 9.20.0 removed the JPEGs from the spine and then reported an empty spine on both inputs. Across the 47 available complex corpus EPUBs, the other 45 normalized Word packages matched the previous build. This check measures image bytes, drawing order, and Word page-break elements. [Image-page audit](artwork/spine-images.csv) · [Conversion exits and validator results](artwork/spine-conversions.csv) · [Complex corpus comparison](artwork/complex-packages.csv)


The audit independently parsed the main Word XML part, joined runs within paragraphs, normalized words, and compared the resulting sequence with visible XHTML text in the EPUB spine. It also compared unique manifest image SHA-256 hashes against DOCX media bytes and checked every emitted bookmark and external relationship reference. Reference images include unreferenced raster files and standalone SVG files. The Word text counts include generated text in the main document, such as Calibre’s inserted table of contents. The notes audit below reads the native note parts separately. Word pagination and on-screen layout remain unmeasured.

The included validator runs Microsoft’s Open XML SDK 3.3.0 against PageMink’s exported files. An authored fixture exercises native list formats, merged table cells, linked chapters, and accessible artwork. The fixture and a Gutenberg specimen also reopened through macOS `textutil` and exposed their text.

### Editable equations

PageMink exports Presentation MathML as native Word equations. The comparison covers seven authored examples and 10,281 equations from *A First Course in Linear Algebra*. [Results and reproduction](equations/)

### Reading direction

PageMink preserved the right-to-left setting on 266 matching Word text blocks across two published EPUBs. The authored fixture also exercises lists, tables, inline direction, and overrides. [Results and reproduction](reading-direction/)

### EPUB page breaks

PageMink preserved 108 CSS-forced heading starts across three published EPUBs as native Word page breaks. The audit also checks print rules, lists, tables, inline breaks, and odd- and even-page section starts. [Results and reproduction](pagination/)

### Editable small caps and uppercase

Across three published EPUBs, PageMink and Calibre both kept all **1,342** checked word occurrences in native Word capitalization formatting. PageMink matched **13/13** authored cases across both directions. Calibre 9.20.0 matched **11/13**. [Capitalization comparison and reproduction](capitalization/)

### Native SVG artwork

PageMink embeds static SVG art as native Word drawings with PNG fallbacks. The comparison covers authored linked illustrations, inline SVG artwork, and two books with SVG pages in the spine. [Results and reproduction](vector/)

### Ruby pronunciation guides

PageMink preserved **9,605/9,605** base-and-reading pairs as native Word guides and through a round trip back to EPUB. Calibre 9.20.0 produced zero native guides on the same five inputs. [Results and reproduction](ruby/)

### Native footnotes and endnotes

PageMink exports linked EPUB notes with explicit EPUB or ARIA semantics as native Word footnotes and endnotes. Each source reference gets its own Word note, with the source marker preserved even when several references share one EPUB destination. [Word note elements](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.footnote?view=openxml-3.0.1) · [Word custom reference marks](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.footnoteendnotereferencetype.custommarkfollows?view=openxml-3.0.1)

| Measure across nine EPUBs | PageMink | Calibre 9.20.0 | Previous PageMink |
|---|---:|---:|---:|
| Native Word footnote references (50 in source) | 50 | 282 | 0 |
| Native Word endnote references (250 in source) | 250 | 0 | 0 |
| Source references with matching note body, type, and marker | 300/300 | 32/300 | 0/300 |
| Books with every note matching in source order | 9/9 | 2/9 | 0/9 |

The nine inputs contain every typed note reference resolving to a typed note body among the 347 available EPUBs in the Gutenberg and complex corpora. Across five editions of *The Waste Land*, PageMink exported all 250 references as endnotes, while Calibre exported them as footnotes. The two Georgia samples contained 48 source reference occurrences, and PageMink emitted 48 native references to Calibre’s 30. Both reproduced the two *Moby Dick* references. The audit normalizes whitespace and checks each note’s full body text, type, and visible reference marker. [PageMink results](notes/pagemink.csv) · [Calibre results](notes/calibre.csv) · [Previous PageMink results](notes/baseline.csv)

Microsoft Open XML SDK 3.3.0 reported zero errors in all nine PageMink DOCX files. Both PageMink builds converted all 347 available inputs. The other 338 DOCX packages matched entry by entry after normalizing the creation and modification timestamps. Two Wikisource files in the manifest were unavailable for this run. [Validation](notes/openxml.csv) · [Corpus comparison and source hashes](notes/corpus.csv) · [Run metadata](notes/run.json)

### List numbering

PageMink preserves decimal, Roman, and alphabetic markers, common bullet shapes, and intentionally unmarked items. It uses native Word numbering with independent starts for separate lists. It preserves reversed lists and explicit item values with numbering restarts. Alphabetic labels beyond Z use literal Word numbering labels because EPUB and Word generate different letter sequences. These literal labels and reversed markers retain their exported values when items are reordered in Word. [HTML list numbering](https://html.spec.whatwg.org/multipage/grouping-content.html#the-ol-element) · [Word numbering formats](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/ea3612c8-a099-46c3-99a9-93658a30cb01)

| Measure | PageMink | Calibre 9.20.0 | Previous PageMink |
|---|---:|---:|---:|
| Converted inputs in the focused comparison | 47/47 | 46/47 | 47/47 |
| List items with matching markers on successful pairs | 7,901/7,901 | 6,600/7,901 | 6/7,901 |
| Alphabetic quiz answers with the source label | 40/40 | 4/40 | 0/40 |

Both PageMink builds converted 347 available corpus EPUBs. The comparison used the 47 books whose DOCX packages changed after timestamp normalization. Of those, 45 had Roman, alphabetic, or intentionally unmarked list items with text. The audit used Chromium’s computed list styles and derived ordinals from the HTML. It paired source items with Word paragraphs in document order and resolved the Word numbering definitions. Calibre’s successful files contained 66 items with a different ordinal and 1,235 items the audit could not pair to a Word paragraph. Calibre exited with an error on the EPUB 3 specification. PageMink matched the 877 audited items in that book. [Per-book marker results](lists/markers.csv) · [Conversion exits](lists/conversions.csv) · [Corpus package comparison](lists/corpus.csv)

Microsoft Open XML SDK 3.3.0 reported zero errors in all 47 changed PageMink documents and the authored fixture. The fixture exercises descending labels, an item without a marker between numbered items, a restart, and alphabetic labels across Z. [Validation results](lists/openxml.csv) · [Run metadata](lists/run.json)

## Reproduce

Restore the pinned EPUBs, build the release binary, and use the Python dependencies from the [fidelity guide](../FIDELITY.md#reproduce). The optional schema validator requires .NET 10.

```sh
cargo build --release --locked
python3 -B corpus/fetch.py
python3 -B bench/run.py --docx-export --out-dir bench/runs/epub-docx
dotnet build bench/docx-export/openxml/Validate.csproj --artifacts-path bench/runs/epub-docx/validator
python3 -B bench/docx-export/audit.py --books-dir corpus/books \
  --openxml-validator bench/runs/epub-docx/validator/bin/Validate/debug/Validate.dll \
  > bench/runs/epub-docx/fidelity.csv
```

The image-specific audits accept rebuilt DOCX files from any converter.

```sh
python3 -B bench/docx-export/audit_drop_cap.py corpus/books/pg38352.epub \
  OEBPS/1488190703555276323_illus-003-2.jpg M ost REBUILT.docx
python3 -B bench/docx-export/audit_spine_images.py \
  corpus/complex/epub/haruko-jpeg.epub REBUILT.docx
```

[Artwork run metadata and binary hashes](artwork/run.json)


For the note comparison, convert the nine EPUBs listed in the [results](notes/pagemink.csv) with each converter. Keep each converter’s DOCX files in a separate directory and preserve the source basenames.

```sh
python3 -B bench/docx-export/audit_notes.py corpus/complex/epub REBUILT_DOCX_DIR
```

For the list comparison, build the DOCX outputs for the files in the [conversion results](lists/conversions.csv). Supply each converter’s output directory and the corresponding EPUB paths in the same order. The audit uses Python Playwright and Chromium. Pass `--chromium` to use an existing Chromium executable.

```sh
python3 -B bench/docx-export/audit_lists.py REBUILT_DOCX_DIR INPUT.epub OTHER_INPUT.epub
```
