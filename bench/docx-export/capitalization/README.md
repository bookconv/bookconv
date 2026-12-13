# Editable small caps and uppercase

Bookconv exports EPUB small caps and uppercase as native Word run formatting. It preserves the original letter case in the run text. EPUB import applies Word document defaults, paragraph and character styles, and direct run overrides before writing CSS. When both capitalization modes are effective, Bookconv uses uppercase. [CSS font variants](https://www.w3.org/TR/css-fonts-4/#font-variant-caps-prop) · [Word small caps](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.smallcaps)

| Input and route | Expected | Bookconv | Calibre 9.20.0 | Previous Bookconv |
| --- | ---: | ---: | ---: | ---: |
| *Children's Literature*, EPUB → DOCX | 16 | 16 | 16 | 0 |
| *Moby-Dick*, EPUB → DOCX | 1,131 | 1,131 | 1,131 | 0 |
| *A Brief Commentary on the Apocalypse*, EPUB → DOCX | 195 | 195 | 195 | 0 |
| Authored EPUB → DOCX | 5 | 5 | 4 | 1 |
| Authored DOCX → EPUB | 8 | 8 | 7 | 3 |

The published-book check counts visible source word occurrences with uppercase or small-caps CSS in Chrome 158.0.8127.108. It compares those counts by original spelling and capitalization mode with the effective Word run formatting. The authored fixtures check individually named text. Calibre kept small caps on EPUB text with an explicit reset and on Word text whose paragraph style toggles inherited small caps off. [Per-case results](results.csv) · [Complex corpus manifest](../../complex/manifest.csv) · [Gutenberg corpus manifest](../../../corpus/manifest.csv)

Microsoft Open XML SDK 3.3.0 validated the authored DOCX input and all four Bookconv DOCX outputs. EPUBCheck 5.4.0 validated all four Bookconv EPUB reimports and the authored DOCX → EPUB conversion. [Validation results](validation.csv)

## Reproduce locally

Restore the three EPUBs from the corpus manifests. Set `PRIOR_BOOKCONV` to a build of `0efddc5`, `OPENXML_VALIDATOR` to the Open XML validator DLL, and `EPUBCHECK_JAR` to the EPUBCheck JAR. The audit uses Python 3.10 or newer, Playwright, and Google Chrome. Run from the repository root.

```sh
cargo build --locked --release
bin=target/release/bookconv
proof=target/proof-word-caps
audit=bench/docx-export/capitalization
mkdir -p "$proof"/{source,bookconv,calibre,baseline,roundtrip}
"$bin" convert "$audit/authored.xhtml" "$proof/source/authored.epub"
python3 -B "$audit/audit.py" fixture "$proof/source/word-authored.docx"

for name in authored childrens-literature moby-dick pg26639; do
  case "$name" in
    authored) src="$proof/source/$name.epub";;
    pg*) src="corpus/books/$name.epub";;
    *) src="corpus/complex/epub/$name.epub";;
  esac
  "$bin" convert "$src" "$proof/bookconv/$name.docx"
  ebook-convert "$src" "$proof/calibre/$name.docx"
  "$PRIOR_BOOKCONV" convert "$src" "$proof/baseline/$name.docx"
  "$bin" convert "$proof/bookconv/$name.docx" "$proof/roundtrip/$name.epub"
  java -jar "$EPUBCHECK_JAR" "$proof/roundtrip/$name.epub"
done

"$bin" convert "$proof/source/word-authored.docx" "$proof/bookconv/word-authored.epub"
"$PRIOR_BOOKCONV" convert "$proof/source/word-authored.docx" "$proof/baseline/word-authored.epub"
ebook-convert "$proof/source/word-authored.docx" "$proof/calibre/word-authored.epub" --epub-version 3
java -jar "$EPUBCHECK_JAR" "$proof/bookconv/word-authored.epub"
dotnet "$OPENXML_VALIDATOR" "$proof/source/word-authored.docx" "$proof"/bookconv/*.docx
python3 -B "$audit/audit.py" report "$proof" corpus/books corpus/complex/epub
```
