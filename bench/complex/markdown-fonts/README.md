# Embedded body fonts through Markdown

Bookconv carries a chapter’s embedded body typeface through EPUB → Markdown → EPUB. The Markdown records the family and face declarations in front matter and places the font files in its companion asset directory. The rebuilt EPUB declares and packages the font resources and applies the family to the corresponding text. Bookconv restores IDPF-obfuscated font bytes using the source publication’s identifier. [CSS font selection](https://www.w3.org/TR/css-fonts-4/) · [EPUB font obfuscation](https://www.w3.org/TR/epub-33/#sec-font-obfuscation)

| *The Waste Land* edition | Expected font files | Bookconv | Calibre 9.20.0 | Previous Bookconv |
| --- | ---: | ---: | ---: | ---: |
| OpenType | 3 | 3 | 0 | 0 |
| Obfuscated OpenType | 3 | 3 | 0 | 0 |
| WOFF | 3 | 3 | 0 | 0 |
| Obfuscated WOFF | 3 | 3 | 0 | 0 |

The audit counts matching SHA-256 hashes for the three original faces in each edition. For the obfuscated editions, it uses the corresponding unobfuscated IDPF edition as the reference. Chrome 158.0.8127.108 checked the actual OpenType PostScript name used for three text samples per edition. Bookconv matched all 12 regular, bold, and italic samples. Calibre and the previous Bookconv build matched zero. A second Bookconv round trip preserved the same 12 font files and all 12 font selections. [Per-file and per-face results](results.csv) · [Pinned source editions](../manifest.csv)

EPUBCheck 5.4.0 found zero errors or warnings across all eight Bookconv outputs from the two passes. A three-chapter authored EPUB also confirmed root inheritance, a return to the reader default, and an important rule overriding an inline family. The authored round trip passed EPUBCheck. This comparison covers the default chapter typeface and the face chosen for regular, bold, and italic text. Descendant font-family overrides and alternate stylesheets remain outside this comparison. [Validation](validation.csv)

Across the 47 available complex EPUBs, 36 rebuilt packages had identical entry bytes to the previous Bookconv build after normalizing the modification timestamp. The other 11 gained embedded fonts and passed EPUBCheck with zero errors or warnings. [Corpus regression results](corpus.csv)

## Reproduce locally

Restore the four *Waste Land* editions from the complex corpus. Set `PRIOR_BOOKCONV` to a build of `bec9ba5` and `EPUBCHECK_JAR` to the validator JAR. Use Calibre 9.20.0 for the comparison and install Python Playwright and Google Chrome.

```sh
cargo build --locked --release
bin=target/release/bookconv
proof=target/proof-markdown-fonts
mkdir -p "$proof"/{bookconv,calibre,baseline,bookconv-repeat}

for variant in otf otf-obf woff woff-obf; do
  name="wasteland-$variant"
  source_epub="corpus/complex/epub/$name.epub"
  "$bin" convert "$source_epub" "$proof/bookconv/$name.md"
  "$bin" convert "$proof/bookconv/$name.md" "$proof/bookconv/$name.epub"
  "$bin" convert "$proof/bookconv/$name.epub" "$proof/bookconv-repeat/$name.md"
  "$bin" convert "$proof/bookconv-repeat/$name.md" "$proof/bookconv-repeat/$name.epub"
  "$PRIOR_BOOKCONV" convert "$source_epub" "$proof/baseline/$name.md"
  "$PRIOR_BOOKCONV" convert "$proof/baseline/$name.md" "$proof/baseline/$name.epub"
  ebook-convert "$source_epub" "$proof/calibre/$name.txt" --txt-output-formatting markdown
  ebook-convert "$proof/calibre/$name.txt" "$proof/calibre/$name.epub" --formatting-type markdown --epub-version 3
  java -jar "$EPUBCHECK_JAR" "$proof/bookconv/$name.epub"
  java -jar "$EPUBCHECK_JAR" "$proof/bookconv-repeat/$name.epub"
done

python3 -B bench/complex/markdown-fonts/audit.py "$proof" corpus/complex/epub --repeat
scope=bench/complex/markdown-fonts/scope_fixture.py
python3 -B "$scope" create corpus/complex/epub/wasteland-otf.epub "$proof/scopes.epub"
"$bin" convert "$proof/scopes.epub" "$proof/scopes.md"
"$bin" convert "$proof/scopes.md" "$proof/scopes-roundtrip.epub"
python3 -B "$scope" compare "$proof/scopes.epub" "$proof/scopes-roundtrip.epub"
java -jar "$EPUBCHECK_JAR" "$proof/scopes-roundtrip.epub"
python3 -B bench/complex/markdown-fonts/audit_corpus.py "$bin" "$PRIOR_BOOKCONV" "$EPUBCHECK_JAR" corpus/complex/epub
```
