# Per-element font choices through Markdown

PageMink keeps the EPUB's embedded font choices for headings, prose spans, inline code, and code blocks through EPUB → Markdown → EPUB. It applies the static `font-family` cascade, including inheritance, explicit resets, and author-specified weight and style. The Markdown uses inline HTML for individual font runs and a companion directory for the font files. When different chapters use the same CSS family name for different font files, the rebuilt EPUB gives the definitions separate names so each chapter can use its own files. [CSS font family and face selection](https://www.w3.org/TR/css-fonts-4/)

The audit reads the PostScript names Chromium actually uses for the selected heading and code samples. It compares PageMink with the prior build and Calibre 9.20.0’s Markdown round trip. The authored EPUB also tests an inherited body font, a descendant override, the browser default after a reset, preserved preformatted indentation, and two chapters that use the same CSS name for different faces. The second PageMink pass starts from the rebuilt EPUB. Alternate stylesheet selection and media-dependent typefaces remain outside this audit. [Per-sample results](results.csv) · [Pinned published editions](../manifest.csv)

PageMink matched all **6/6** published samples on both passes. Calibre 9.20.0 and the prior build each matched **0/6**. All **7/7** authored cases passed on both PageMink passes, including indentation. EPUBCheck 5.4.0 reported zero errors and warnings in all **8** rebuilt EPUBs. [EPUBCheck results](validation.csv)

Across the 47 complex EPUB round trips, 31 rebuilt packages had identical entry bytes to the prior build after normalizing the OPF modification timestamp. All 16 changed packages passed EPUBCheck with zero errors and warnings. The four *Waste Land* editions also kept all 12 font files byte for byte and matched all 12 browser-checked body-font selections on both passes. [Corpus comparison](corpus.csv) · [Body-font audit method](../markdown-fonts/)

## Reproduce locally

Restore the three published EPUBs and the unobfuscated OpenType edition of *The Waste Land* from the complex corpus. Set `PRIOR_PAGEMINK` to a build of `9637496` and `EPUBCHECK_JAR` to EPUBCheck 5.4.0. Use Calibre 9.20.0 and install Python Playwright and Google Chrome.

```sh
cargo build --locked --release
bin=target/release/pagemink
proof=target/proof-markdown-inline-fonts
audit=bench/complex/markdown-inline-fonts/audit.py
mkdir -p "$proof"/{candidate,repeat,calibre,baseline}

python3 -B "$audit" fixture corpus/complex/epub/wasteland-otf.epub "$proof/authored.epub"
for name in accessible_epub_3 eloquent-javascript progit authored; do
  source_epub="corpus/complex/epub/$name.epub"
  if [ "$name" = authored ]; then
    source_epub="$proof/authored.epub"
  else
    "$PRIOR_PAGEMINK" convert "$source_epub" "$proof/baseline/$name.md"
    "$PRIOR_PAGEMINK" convert "$proof/baseline/$name.md" "$proof/baseline/$name.epub"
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
python3 -B bench/complex/markdown-fonts/audit_corpus.py "$bin" "$PRIOR_PAGEMINK" "$EPUBCHECK_JAR" corpus/complex/epub
```

## Font shorthand

An authored EPUB exercises font family, weight, slant, and stretch specified together with the CSS `font` shorthand. It covers resetting omitted longhands, explicit inheritance, a reader-default reset, malformed declarations, source order, and precedence for `!important`. PageMink matched the source typeface at **13/13** text samples in Chrome 158.0.8127.108 on both passes through Markdown. Calibre 9.20.0 and the previous PageMink build each matched **1/13**, the reader-default case. The comparison measures face selection in Chromium. Font size, line height, small caps, system font keywords, relative weights, and conditional stylesheets are outside its scope. [Per-sample results](shorthand.csv) · [CSS font shorthand](https://www.w3.org/TR/css-fonts-4/#font-prop)

EPUBCheck 5.4.0 reported zero errors or warnings in both PageMink outputs. For all **47/47** complex corpus EPUBs, the rebuilt package entries matched the prior build after normalizing the OPF modification timestamp. [Corpus comparison](shorthand-corpus.csv)

To reproduce, use `PRIOR_PAGEMINK` built at `9bf335d` with the same corpus, compiler, and local validation tools as above.

```sh
cargo build --locked --release
proof=target/proof-font-shorthand
bin=target/release/pagemink
audit=bench/complex/markdown-inline-fonts/audit.py
mkdir -p "$proof"/{candidate,repeat,calibre,baseline}

python3 -B "$audit" fixture corpus/complex/epub/wasteland-otf.epub "$proof/shorthand.epub" --shorthand
"$PRIOR_PAGEMINK" convert "$proof/shorthand.epub" "$proof/baseline/shorthand.md"
"$PRIOR_PAGEMINK" convert "$proof/baseline/shorthand.md" "$proof/baseline/shorthand.epub"
ebook-convert "$proof/shorthand.epub" "$proof/calibre/shorthand.txt" --txt-output-formatting markdown
ebook-convert "$proof/calibre/shorthand.txt" "$proof/calibre/shorthand.epub" --formatting-type markdown --epub-version 3
"$bin" convert "$proof/shorthand.epub" "$proof/candidate/shorthand.md"
"$bin" convert "$proof/candidate/shorthand.md" "$proof/candidate/shorthand.epub"
"$bin" convert "$proof/candidate/shorthand.epub" "$proof/repeat/shorthand.md"
"$bin" convert "$proof/repeat/shorthand.md" "$proof/repeat/shorthand.epub"

python3 -B "$audit" report "$proof" corpus/complex/epub shorthand
for run in candidate repeat; do
  java -jar "$EPUBCHECK_JAR" "$proof/$run/shorthand.epub"
done
python3 -B bench/complex/markdown-fonts/audit_corpus.py "$bin" "$PRIOR_PAGEMINK" "$EPUBCHECK_JAR" corpus/complex/epub
```

## Screen and print typefaces

PageMink preserves embedded face selection for simple CSS screen and print media types through EPUB → Markdown → EPUB. The authored EPUB uses nested `@media` rules, a conditional `@import`, linked and inline stylesheets, and a chapter that uses a custom typeface only in print. Two code samples test when the text inherits the chapter family and when it uses the reader's monospace face. The match count includes reader-default cases. [CSS media queries](https://www.w3.org/TR/mediaqueries-4/)

Chrome 158.0.8127.108 matched **22/22** source font selections on each PageMink pass. Calibre 9.20.0 matched **3/22**, and the previous PageMink build matched **4/22**. Both rebuilt PageMink EPUBs preserved all three font files byte for byte and passed EPUBCheck 5.4.0 with zero errors or warnings. Viewport, color scheme, and other media features remain outside the supported media-type rules. [Per-sample results](media.csv)

All **47** complex corpus round trips matched the prior build after normalizing OPF timestamps. All **26** earlier font samples still matched on both PageMink passes. [Corpus comparison](media-corpus.csv)

Set `PRIOR_PAGEMINK` to a build of `b8f9512`. Use the same local validation tools as above.

```sh
cargo build --locked --release
proof=target/proof-font-media
bin=target/release/pagemink
audit=bench/complex/markdown-inline-fonts/audit.py
mkdir -p "$proof"/{candidate,repeat,calibre,baseline}

python3 -B "$audit" fixture corpus/complex/epub/wasteland-otf.epub "$proof/media.epub" --media
"$PRIOR_PAGEMINK" convert "$proof/media.epub" "$proof/baseline/media.md"
"$PRIOR_PAGEMINK" convert "$proof/baseline/media.md" "$proof/baseline/media.epub"
ebook-convert "$proof/media.epub" "$proof/calibre/media.txt" --txt-output-formatting markdown
ebook-convert "$proof/calibre/media.txt" "$proof/calibre/media.epub" --formatting-type markdown --epub-version 3
"$bin" convert "$proof/media.epub" "$proof/candidate/media.md"
"$bin" convert "$proof/candidate/media.md" "$proof/candidate/media.epub"
"$bin" convert "$proof/candidate/media.epub" "$proof/repeat/media.md"
"$bin" convert "$proof/repeat/media.md" "$proof/repeat/media.epub"
python3 -B "$audit" report "$proof" corpus/complex/epub media
for run in candidate repeat; do
  java -jar "$EPUBCHECK_JAR" "$proof/$run/media.epub"
done
python3 -B bench/complex/markdown-fonts/audit_corpus.py "$bin" "$PRIOR_PAGEMINK" "$EPUBCHECK_JAR" corpus/complex/epub
```
