# Per-element font choices through Markdown

Bookconv keeps the EPUB's embedded font choices for headings, prose spans, inline code, and code blocks through EPUB → Markdown → EPUB. It applies the static `font-family` cascade, including inheritance, explicit resets, and author-specified weight and style. The Markdown uses inline HTML for individual font runs and a companion directory for the font files. When different chapters use the same CSS family name for different font files, the rebuilt EPUB gives the definitions separate names so each chapter can use its own files. [CSS font family and face selection](https://www.w3.org/TR/css-fonts-4/)

The audit reads the PostScript names Chromium actually uses for the selected heading and code samples. It compares Bookconv with the prior build and Calibre 9.20.0’s Markdown round trip. The authored EPUB also tests an inherited body font, a descendant override, the browser default after a reset, preserved preformatted indentation, and two chapters that use the same CSS name for different faces. The second Bookconv pass starts from the rebuilt EPUB. Alternate stylesheet selection and media-dependent typefaces remain outside this audit. [Per-sample results](results.csv) · [Pinned published editions](../manifest.csv)

Bookconv matched all **6/6** published samples on both passes. Calibre 9.20.0 and the prior build each matched **0/6**. All **7/7** authored cases passed on both Bookconv passes, including indentation. EPUBCheck 5.4.0 reported zero errors and warnings in all **8** rebuilt EPUBs. [EPUBCheck results](validation.csv)

Across the 47 complex EPUB round trips, 31 rebuilt packages had identical entry bytes to the prior build after normalizing the OPF modification timestamp. All 16 changed packages passed EPUBCheck with zero errors and warnings. The four *Waste Land* editions also kept all 12 font files byte for byte and matched all 12 browser-checked body-font selections on both passes. [Corpus comparison](corpus.csv) · [Body-font audit method](../markdown-fonts/)

## Reproduce locally

Restore the three published EPUBs and the unobfuscated OpenType edition of *The Waste Land* from the complex corpus. Set `PRIOR_BOOKCONV` to a build of `9637496` and `EPUBCHECK_JAR` to EPUBCheck 5.4.0. Use Calibre 9.20.0 and install Python Playwright and Google Chrome.

```sh
cargo build --locked --release
bin=target/release/bookconv
proof=target/proof-markdown-inline-fonts
audit=bench/complex/markdown-inline-fonts/audit.py
mkdir -p "$proof"/{candidate,repeat,calibre,baseline}

python3 -B "$audit" fixture corpus/complex/epub/wasteland-otf.epub "$proof/authored.epub"
for name in accessible_epub_3 eloquent-javascript progit authored; do
  source_epub="corpus/complex/epub/$name.epub"
  if [ "$name" = authored ]; then
    source_epub="$proof/authored.epub"
  else
    "$PRIOR_BOOKCONV" convert "$source_epub" "$proof/baseline/$name.md"
    "$PRIOR_BOOKCONV" convert "$proof/baseline/$name.md" "$proof/baseline/$name.epub"
    ebook-convert "$source_epub" "$proof/calibre/$name.txt" --txt-output-formatting markdown
    ebook-convert "$proof/calibre/$name.txt" "$proof/calibre/$name.epub" --formatting-type markdown --epub-version 3
  fi
  "$bin" convert "$source_epub" "$proof/candidate/$name.md"
  "$bin" convert "$proof/candidate/$name.md" "$proof/candidate/$name.epub"
  "$bin" convert "$proof/candidate/$name.epub" "$proof/repeat/$name.md"
  "$bin" convert "$proof/repeat/$name.md" "$proof/repeat/$name.epub"
  java -jar "$EPUBCHECK_JAR" "$proof/candidate/$name.epub"
  java -jar "$EPUBCHECK_JAR" "$proof/repeat/$name.epub"
done

python3 -B "$audit" report "$proof" corpus/complex/epub accessible_epub_3 eloquent-javascript progit authored
python3 -B bench/complex/markdown-fonts/audit_corpus.py "$bin" "$PRIOR_BOOKCONV" "$EPUBCHECK_JAR" corpus/complex/epub
```
