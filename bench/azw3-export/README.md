# EPUB to AZW3

Bookconv writes standalone KF8 with PalmDOC compression. The writer carries across reading-order XHTML, native nested navigation, internal links, linked CSS, SVG, JPEG, PNG, GIF, and unobfuscated TrueType and OpenType fonts. [KF8 format reference](https://wiki.mobileread.com/wiki/KF8)

## Performance

| Converter | Completed | Total wall time | Median peak RSS | Total output size |
| --- | ---: | ---: | ---: | ---: |
| Bookconv | 300/300 | 3.035 s | 5.9 MiB | 238,499,685 bytes |
| Calibre | 300/300 | 159.029 s | 151.7 MiB | 246,598,628 bytes |

Bookconv was **52.4× faster** across the 300 checksum-pinned Gutenberg EPUBs, with **3.3% smaller** total output. The release build of the writer from commit `a3e11aa` and Calibre 9.20.0 ran on the same Apple M4 with macOS 27.0. Each conversion ran in a fresh process. The harness alternated tool order and included startup and output writing. Other development and verification processes ran during portions of the measurement. Calibre used `--no-inline-toc`. [Per-book measurements](results.csv) · [Summary](summary.json) · [Run metadata and hashes](run.json) · [Corpus provenance](../../corpus/README.md) · [Calibre options](https://manual.calibre-ebook.com/generated/en/ebook-convert.html#azw3-output-options)

## Fidelity

| Measure | Bookconv | Calibre |
| --- | ---: | ---: |
| Exact normalized reading-order word sequence | 300/300 books | 300/300 books |
| Source words retained | 21,293,104/21,293,104 | 21,293,104/21,293,104 |
| Source five-word sequences retained | 21,291,904/21,291,904 | 21,291,904/21,291,904 |
| Source images retained byte for byte | 2,535/2,535 | 2,534/2,535 |
| Exact native contents labels, order, and depths | 300/300 books | 295/300 books |
| Native contents links resolved | 11,978/11,978 emitted | 11,978/11,978 emitted |
| Body links resolved | 26,185/26,185 emitted | 26,184/26,184 emitted |

Libmobi 0.12 independently unpacked all 600 files. The image count includes unreferenced manifest raster images. The one missing from Calibre’s files was a title border from Gutenberg title 24366. Link counts cover emitted destinations. [Per-book fidelity results](fidelity.csv) · [Libmobi source revision](https://github.com/bfabiszewski/libmobi/tree/906274205c11944b628da1c553b255acb1af7c55)

An authored fixture exercises text, styled XHTML, nested navigation, an accented link destination, CSS imports, SVG, raster images, and an embedded TrueType font. Bookconv and Calibre read its AZW3, and libmobi recovered identical font bytes. Bookconv’s reimport passed EPUBCheck 5.4.0 without errors or warnings. Libmobi leaves a nested CSS-to-CSS import in Kindle form when the imported stylesheet has no direct XHTML reference. Physical Kindle devices and pixel-level layout are outside the audit.

## EPUBCheck conformance

Bookconv reimported all 300 Bookconv AZW3 outputs as EPUB. EPUBCheck 5.4.0 reported **zero errors and zero warnings across all 300** using the reimport code from `fc663ac`. The first reimport converted every file but only 72 passed. Most validation findings came from EPUB 2 presentation carried into EPUB 3, such as legacy table attributes and document headers. The reimport now translates those attributes to CSS, carries table summaries into accessible names, and normalizes document headers. The same validator passed 296 of the original Gutenberg EPUBs. [Per-book counts](epubcheck.csv)

The same build converted all 600 pinned Gutenberg Kindle files to EPUB without EPUBCheck errors or warnings. Compared with the reader in the timing build, all 600 EPUBs retained identical normalized reading-order body text and byte-identical packaged assets. Every internal body and navigation link resolved. [Kindle regression audit](kindle-regression.csv) · [Pinned Kindle inputs](../kindle-baseline/inputs.csv)

## Reproduce

Restore the pinned EPUBs and build `mobitool` from the revision above. [Fidelity audit dependencies](../FIDELITY.md#reproduce)

```sh
cargo build --release --locked
python3 -B corpus/fetch.py
python3 -B bench/run.py --azw3-export --keep-outputs --out-dir bench/runs/epub-azw3
python3 -B bench/mobi-export/audit.py --extension azw3 --books-dir corpus/books \
  --outputs bench/runs/epub-azw3/outputs --mobitool /path/to/mobitool \
  > bench/runs/epub-azw3/fidelity.csv
```

Reimport the timed Bookconv outputs with the current release build. Use Java 17 or later and EPUBCheck 5.4.0 to reproduce the conformance run.

```sh
bookconv_bin=target/release/bookconv
run_dir=bench/runs/epub-azw3
mkdir -p "$run_dir/reimport" "$run_dir/epubcheck"
"$bookconv_bin" batch "$run_dir/outputs/bookconv/1" --to epub --out "$run_dir/reimport"
java -cp /path/to/epubcheck.jar bench/EpubCheckBatch.java   "$run_dir/reimport" "$run_dir/epubcheck" 0 1
```
