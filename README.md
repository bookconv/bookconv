# Bookconv

Bookconv converts ebooks and manuscripts on your own computer: EPUB, Markdown, Kindle, Word, plain text, FictionBook, HTML, comics, and Kobo. It is one small native program with a command line and an optional browser interface. Nothing is uploaded anywhere.

## Download and install

Download the archive for your computer under **Assets** on the [Bookconv v0.2.0 release](https://github.com/bookconv/bookconv/releases/tag/v0.2.0). There are builds for Apple silicon and Intel Macs, Linux ARM64 and x64, and Windows x64. `SHA256SUMS.txt` on the same page lists the archive checksums. You do not need Rust or any other runtime for the command line.

Extract the archive and open a terminal in the extracted folder. Run `./bookconv --help` on macOS or Linux, or `.\bookconv.exe --help` in Windows PowerShell.

## Convert a book

Bookconv picks the conversion from the two file extensions. In Windows PowerShell, replace `./bookconv` with `.\bookconv.exe`.

```sh
./bookconv convert book.epub book.md
./bookconv convert book.azw3 book.epub
./bookconv convert book.epub book.kepub.epub
./bookconv convert draft.md draft.epub --title "My Book" --author "A. Writer"
./bookconv info book.mobi
./bookconv batch ./books --to epub --out ./converted
```

| Input | Output |
| --- | --- |
| EPUB | Markdown, plain text, HTMLZ, legacy MOBI, AZW3, DOCX, or Kobo KEPUB |
| Kobo KEPUB (`.kepub.epub`, `.kepub`) | Markdown, plain text, HTMLZ, legacy MOBI, AZW3, or DOCX |
| DRM-free Kindle (`.mobi`, `.azw`, `.azw3`, `.prc`) | EPUB or Markdown |
| Markdown (`.md`, `.markdown`) | EPUB |
| Plain text (`.txt`) | EPUB |
| Word (`.docx`) | EPUB |
| FictionBook 2 (`.fb2`, `.fb2.zip`) | EPUB |
| HTML (`.html`, `.htm`, `.xhtml`, `.htmlz`) | EPUB |
| Comic Book ZIP (`.cbz`) | Fixed-layout EPUB |

`batch` converts every matching file under a folder in parallel. Its `--to` value is one of `epub`, `md`, `txt`, `htmlz`, `mobi`, `azw3`, `docx`, or `kepub`. It skips outputs that already exist unless you add `--force`. If two files would produce the same output name, such as `book.md` and `book.txt`, the first is converted and the second is reported as failed, so one book never replaces another.

`info` prints the title, author, language, and format details of any supported input.

`--title`, `--author`, and `--lang` set the metadata when the input is Markdown, TXT, DOCX, FB2, HTML, or CBZ. `--omit-image-descriptions` leaves image alternative text out of EPUB-to-TXT output.

A Markdown export with illustrations writes the images to a folder next to the `.md` file. An HTMLZ export is a ZIP: extract it and open `index.html`.

## Browser interface

The archive includes a local browser interface for choosing books or folders, converting a queue, and saving the results. It needs Node.js 24 or later. Run this from the extracted folder and open the address it prints, usually `http://127.0.0.1:4173/`.

```sh
node web/server.mjs
```

The server listens only on your own computer. Keep the terminal open while converting. [Browser interface guide](web/README.md)

![Bookconv browser interface with a completed EPUB conversion and Kindle and Markdown files queued](docs/web-ui.png)

## What Bookconv does not do

- It does not remove DRM. Protected books are refused.
- KFX, AZW4, and PDF are not supported. Bookconv does not write FictionBook, standalone HTML, or CBZ.
- Markdown and plain-text exports keep the text, structure, and images of a book, and drop its styling, fonts, and layout.
- Legacy MOBI and DOCX exports are reflowable and do not carry embedded fonts, vector drawings, fixed layout, or the full EPUB stylesheet. AZW3 export keeps stylesheets, SVG, and unobfuscated fonts.
- Kindle-to-EPUB rebuilds the book. Legacy MOBI styling and pagination can change, and a page whose markup is too damaged to parse safely is written as plain text with its links and images kept. Bookconv prints a warning when that happens. Scripts, and anything that would load from outside the book, are removed.
- Imports from DOCX, FB2, HTML, TXT, and CBZ produce a clean EPUB with Bookconv's own stylesheet. Page layout, headers and footers, equations in DOCX, inline SVG and scripts in HTML, and remote resources are not carried over.

[Full list of what each conversion keeps and drops](docs/CONVERSIONS.md)

## Speed and correctness

Bookconv is measured against [Calibre](https://calibre-ebook.com/) on a pinned set of 300 Project Gutenberg titles in eight languages, in EPUB, legacy MOBI, and AZW3 editions. Each conversion runs alone in a fresh process, and the time includes startup and writing the output.

| Conversion | Completed, Bookconv / Calibre | Total time, Bookconv / Calibre | Calibre time ÷ Bookconv time | Median peak memory, Bookconv / Calibre |
| --- | ---: | ---: | ---: | ---: |
| EPUB → Markdown | 300/300 · 300/300 | 8.01 s · 322.01 s | 40.2× | 6.9 MiB · 103.4 MiB |
| MOBI → EPUB | 300/300 · 299/300 | 14.24 s · 725.43 s | 51.0× | 9.8 MiB · 149.5 MiB |
| AZW3 → EPUB | 300/300 · 300/300 | 12.32 s · 691.02 s | 56.1× | 8.9 MiB · 132.4 MiB |
| Markdown → EPUB | 300/300 · 300/300 | 12.06 s · 1,219.44 s | 101.1× | 6.3 MiB · 175.3 MiB |

These timings are from Bookconv 0.1.0 and Calibre 9.20.0 on an Apple M4. Background load varied during the Kindle and Markdown runs, so read the ratios as an order of magnitude for this corpus on this machine.

All 600 Kindle-to-EPUB outputs pass the official EPUBCheck 5.4.0 validator with zero errors and zero warnings. The text of every converted book is compared with its source, because a validator cannot tell when words have gone missing.

- [What was rerun on the v0.2.0 release build](bench/RELEASE-0.2.0.md)
- [All published results, including the other formats and the fidelity audits](bench/RESULTS.md)
- [How to reproduce the benchmarks](bench/README.md)

## Development

See the [development guide](DEVELOPMENT.md) for building from source, running tests, and reproducing benchmarks.

## License

Bookconv is available under the [MIT License](LICENSE). The release archives include the notices of the open-source libraries built into the program.
