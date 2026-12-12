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
