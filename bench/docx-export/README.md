# EPUB to editable Word DOCX

Bookconv writes a WordprocessingML package from the EPUB spine. Headings are Word paragraph styles, lists use Word numbering, tables use Word cells and merge properties, and internal links target Word bookmarks. JPEG, PNG, and GIF images are embedded without re-encoding and retain available alternative text. An SVG wrapper can supply a linked raster cover. The writer uses a reflowable page layout and preserves common semantic formatting. [WordprocessingML structure](https://learn.microsoft.com/en-us/office/open-xml/word/structure-of-a-wordprocessingml-document)

The comparison uses the 300 checksum-pinned Gutenberg EPUBs. A release build of Bookconv and Calibre 9.20.0 ran on an Apple M4 with macOS 27.0. The harness ran conversions serially in fresh processes, alternated the order within each input pair, and included startup and output writing. Both tools used their default DOCX settings. Separate fidelity and test processes ran during portions of the measurement. [Corpus provenance](../../corpus/README.md) · [Calibre DOCX options](https://manual.calibre-ebook.com/generated/en/ebook-convert.html#docx-output-options)

## Performance

| Converter | Completed | Total wall time | Median peak RSS | Total output size |
| --- | ---: | ---: | ---: | ---: |
| Bookconv | 300/300 | 6.772 s | 6.8 MiB | 215,370,390 bytes |
| Calibre | 300/300 | 304.853 s | 131.5 MiB | 198,271,801 bytes |

Bookconv was **45.0× faster** in this run. The timing build uses the writer implemented in `8987588`. A separate 300-book check produced byte-identical DOCX files from the timing and committed builds. [Per-book timings](results.csv) · [Summary](summary.json) · [Run metadata and hashes](run.json)

## Fidelity

| Measure | Bookconv | Calibre |
| --- | ---: | ---: |
| Exact normalized word sequence in the main Word document | 300/300 books | 17/300 books |
| Source words retained in the main document | 21,293,104/21,293,104 | 21,286,840/21,293,104 |
| Source five-word sequences retained in the main document | 21,291,904/21,291,904 | 21,283,802/21,291,904 |
| Source images retained byte for byte | 2,533/2,535 | 2,533/2,535 |
| Emitted links with defined destinations or external relationships | 27,660/27,660 | 39,436/39,436 |
| Open XML SDK validation with zero errors | 300/300 books | — |

The two source images omitted by both tools were an unreferenced title border in Gutenberg 24366 and a CSS background in Gutenberg 38352. [Per-book fidelity and validation results](fidelity.csv)



The audit independently parsed the main Word XML part, joined runs within paragraphs, normalized words, and compared the resulting sequence with visible XHTML text in the EPUB spine. It also compared unique manifest image SHA-256 hashes against DOCX media bytes and checked every emitted bookmark and external relationship reference. Reference images include unreferenced raster files and standalone SVG files. The Word text counts include generated text in the main document, such as Calibre’s inserted table of contents. Native note parts are separate from the main document. The audit does not compare pagination, on-screen layout, or native note placement.

The included validator runs Microsoft’s Open XML SDK 3.3.0 against Bookconv’s exported files. An authored fixture exercises native list formats, merged table cells, linked chapters, and accessible artwork. The fixture and a Gutenberg specimen also reopened through macOS `textutil` and exposed their text.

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
