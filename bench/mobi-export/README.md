# EPUB to legacy MOBI

Bookconv writes MOBI 6 directly with PalmDOC compression and a native contents index. The writer flattens the EPUB spine into a legacy HTML stream with chapter breaks and byte-offset links. JPEG, PNG, and GIF images are copied into Palm database records. An SVG wrapper can supply a linked raster image. Typography, non-raster artwork and complex CSS are outside this comparison. [MOBI format reference](https://wiki.mobileread.com/wiki/MOBI)

## Performance

| Converter | Completed | Total wall time | Median peak RSS | Total output size |
| --- | ---: | ---: | ---: | ---: |
| Bookconv | 300/300 | 3.830 s | 7.3 MiB | 232,169,870 bytes |
| Calibre | 300/300 | 217.829 s | 169.6 MiB | 283,337,726 bytes |

Bookconv was **56.9× faster** on these inputs, and its MOBI files were **18.1% smaller** in total. [Per-book measurements](results.csv) · [Performance summary](summary.json) · [Run metadata and binary hashes](run.json)

The harness used the 300 checksum-pinned EPUBs from Project Gutenberg. A release Bookconv build and Calibre 9.20.0 ran on the same Apple M4 with macOS 27.0. Each conversion used a fresh process. The harness alternated tool order and recorded time through output writing and peak resident memory. Other development and verification processes ran during portions of the measurement. Calibre used `--mobi-file-type old --no-inline-toc`. [Input provenance](../../corpus/README.md) · [Calibre MOBI options](https://manual.calibre-ebook.com/generated/en/ebook-convert.html#mobi-output-options)

## Fidelity

| Measure | Bookconv | Calibre |
| --- | ---: | ---: |
| Exact normalized reading-order word sequence | 300/300 books | 289/300 books |
| Source words retained | 21,293,104/21,293,104 | 21,292,746/21,293,104 |
| Source five-word sequences retained | 21,291,904/21,291,904 | 21,290,521/21,291,904 |
| Source images retained byte for byte | 2,533/2,535 | 1,505/2,535 |
| Exact native contents labels, order, and depths | 300/300 books | 83/300 books |
| Native contents links resolved | 11,978/11,978 emitted | 11,977/11,977 emitted |
| Body links resolved | 26,188/26,188 emitted | 26,008/26,008 emitted |

The two source images missing from Bookconv’s files were an unreferenced title border in Gutenberg 24366 and a CSS background in Gutenberg 38352. The image count measures identical bytes and includes unreferenced manifest images. The link counts measure resolution of emitted links. [Per-book fidelity results](fidelity.csv)

The audit used `mobitool` from libmobi 0.12 at commit `906274205c11944b628da1c553b255acb1af7c55` to unpack both tools’ outputs. It compared normalized reading-order words and five-word sequences, unique original-image SHA-256 hashes, and the normalized labels and depths in the source and recovered native contents. It checked whether unpacked link destinations existed. These checks cover the content and container behavior measured by the tools. Physical Kindle devices and exact rendered layout are outside this audit. [libmobi source](https://github.com/bfabiszewski/libmobi/tree/906274205c11944b628da1c553b255acb1af7c55)

For Gutenberg title 1012, Calibre and Bookconv both read the Bookconv MOBI. Calibre inferred four entries on EPUB reimport. Libmobi and Bookconv read all 105 entries from the native index. The Bookconv reimport passed EPUBCheck 5.4.0 with zero errors or warnings.

## Print-page navigation

The MOBI writer stores EPUB print labels with offsets into the decompressed legacy HTML stream. It reads EPUB 3 page lists, EPUB 2 NCX page targets, and labelled chapter markers when there is no declared list. It resolves supported EPUB CFIs before rendering. [Kindle PAGE record format](https://wiki.mobileread.com/wiki/APNX#An_example)

| Source EPUBs | Source print pages | Matching Bookconv page entries | Calibre 9.20.0 PAGE entries |
| --- | ---: | ---: | ---: |
| 69 Gutenberg EPUB 2 books with NCX page lists | 15,422 | 15,422 | 0 |
| Four complex EPUBs | 269 | 269 | 0 |
| Total | 15,691 | 15,691 | 0 |

Both tools completed all 73 exports. KindleUnpack decoded the PAGE labels and decompressed the MOBI text. The audit matched text on both sides of 15,684 fragment destinations. A separate comparison verified the seven Georgia CFI destinations at their exact character boundaries after reimport. Bookconv recovered the complete ordered page list with resolving targets on all 73 EPUB round trips. These tests cover embedded records and file round trips. Kindle device display was outside the test. [Per-file results](page-maps/pages.csv) · [CFI text boundaries](page-maps/cfi.csv) · [Pinned inputs and versions](page-maps/run.json)

When native PAGE records were added, EPUBCheck 5.4.0 passed 50 of the 73 reimports. The other 23 reported the same XHTML diagnostics before and after that change. The 231 Gutenberg books without page maps produced identical MOBI files. All 304 AZW3 exports stayed byte-identical, and all 710 Kindle reimports matched after normalizing the package modification timestamp. [Original EPUBCheck comparison](page-maps/epubcheck.csv) · [AZW3 regression](page-maps/azw3-regression.csv) · [Kindle reimport regression](page-maps/kindle-regression.csv)

Export each input with Bookconv and with Calibre using `--mobi-file-type old --no-inline-toc`. Run the audit against both MOBI files. [Pinned KindleUnpack revision](https://github.com/kevinhendricks/KindleUnpack/tree/bf0ca6ece4e73494625e7950be3e259b6260774c)

```sh
python3 -B bench/complex/audit_mobi_pages.py INPUT.epub BOOKCONV.mobi CALIBRE.mobi \
  --kindleunpack /path/to/KindleUnpack
```

### Legacy MOBI reimport conformance

All three runs completed the same 73 legacy MOBI inputs. The older Bookconv build at `1a950373` wrote the input MOBIs. Calibre 9.20.0 imported them with `--epub-version 3 --flow-size 0`. EPUBCheck 5.4.0 reported the following results.

| MOBI importer | EPUBs without errors or warnings | EPUBs with errors | Errors | Warnings |
| --- | ---: | ---: | ---: | ---: |
| Bookconv with the repair | 73/73 | 0 | 0 | 0 |
| Bookconv before the repair | 50/73 | 23 | 26 | 0 |
| Calibre 9.20.0 | 21/73 | 23 | 27 | 171 |

The Bookconv outputs matched across the two builds for normalized text in all 920 chapters, per-chapter ID sets, and the ordered values of all 13,760 body links. All 15,691 print-page links retained their exact labels, order, and resolving targets. Packaged assets and navigation matched byte for byte. In the separate 710-file Kindle regression corpus, every EPUB package matched after normalizing its modification timestamp. [Per-book validation and fidelity](page-maps/reimport-conformance.csv)

To reproduce the validation, use the 73 source EPUBs pinned in [pages.csv](page-maps/pages.csv). Export with Bookconv, reimport each MOBI to a separate EPUB output directory, and run the batch wrapper over that directory.

```sh
mkdir -p reimported reports
bookconv convert source.epub book.mobi
bookconv convert book.mobi reimported/book.epub
java -cp /path/to/epubcheck.jar bench/EpubCheckBatch.java reimported reports 0 1
```

For the Calibre comparison, use `ebook-convert book.mobi calibre-output/book.epub --epub-version 3 --flow-size 0` and run the validator with separate output and reports directories.

## Images listed directly in the EPUB spine

On the published raster-spine editions of *Haruko* and *Page Blanche*, Bookconv completed all four exports to legacy MOBI and AZW3. Calibre 9.20.0 returned “Spine is empty” on all four attempts. The previous Bookconv build at `15b0ff2` also rejected all four. [Input provenance](../complex/manifest.csv) · [Per-file validation](spine-images.csv)

On each route, the rebuilt EPUB kept all **22/22 pages** in order and preserved each image byte for byte. It also retained all **4/4 contents links** and **22/22 print-page links** to the corresponding pages. Libmobi 0.12 independently recovered the same ordered images from the Kindle containers. EPUBCheck 5.4.0 reported zero errors or warnings in all four Bookconv reimports. The export writes image pages as reflowable Kindle chapters. This audit covers file order, image payloads, and navigation. Kindle device paging and fixed-layout spreads remain unverified.

The regression comparison covered 347 source EPUBs per route. All 345 previously successful MOBI files and all 345 previously successful AZW3 files matched byte for byte. The only new outputs were the two raster-spine editions on each route.

To reproduce with either route, replace `book.mobi` with `book.azw3` for KF8.

```sh
bookconv convert source.epub book.mobi
bookconv convert book.mobi rebuilt.epub
mkdir -p unpacked
mobitool -e -o unpacked book.mobi
python3 -B bench/mobi-export/audit_spine_images.py source.epub rebuilt.epub \
  --libmobi-epub unpacked/book.epub
```

The Calibre comparison used `ebook-convert source.epub book.mobi --mobi-file-type old --no-inline-toc` and `ebook-convert source.epub book.azw3 --no-inline-toc`.

## Reproduce

Restore the pinned EPUBs and use the Python dependencies listed in the fidelity guide. Build `mobitool` from the revision above. [Fidelity audit dependencies](../FIDELITY.md#reproduce)

```sh
cargo build --release --locked
python3 -B corpus/fetch.py
python3 -B bench/run.py --mobi-export --keep-outputs --out-dir bench/runs/epub-mobi
python3 -B bench/mobi-export/audit.py --books-dir corpus/books \
  --outputs bench/runs/epub-mobi/outputs --mobitool /path/to/mobitool \
  > bench/runs/epub-mobi/fidelity.csv
```
