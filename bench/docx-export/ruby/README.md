# Editable ruby pronunciation guides in Word

PageMink maps EPUB ruby base text and its reading to a native Word phonetic guide. DOCX import restores the pair as XHTML ruby. The regression covers consecutive guides, separate legacy `rb` bases, inline emphasis, language tags, links around guides, and a heading whose navigation label uses only the base text. [Word phonetic guide markup](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.ruby?view=openxml-3.0.1)

| Output for five pinned EPUBs | Matched base and reading pairs in order |
| --- | ---: |
| PageMink DOCX | 9,605/9,605 |
| PageMink EPUB rebuilt from DOCX | 9,605/9,605 |
| Calibre 9.20.0 DOCX | 0/9,605 |
| Calibre 9.20.0 EPUB rebuilt from the same PageMink DOCX | 0/9,605 |
| Previous PageMink DOCX, commit `4dc1396` | 0/9,605 |

These were the five readable EPUBs with ruby in the spine of the 47-book complex corpus. All three converters produced a DOCX for each input. Both importers produced EPUBs from the five PageMink DOCX files. Calibre used EPUB 3 with size-based splitting and default cover insertion disabled. The [audit](audit.py) compares each base and its reading in order, with whitespace normalized. It measures readable text and native markup. It does not measure guide position, type size, or vertical page layout. [Per-book results](results.csv) · [Corpus provenance](../../complex/manifest.csv)

All five PageMink DOCX files passed Microsoft Open XML SDK 3.3.0 validation. All five rebuilt EPUBs passed EPUBCheck 5.4.0 with zero errors or warnings. [Checksums and validation results](validation.csv)

The other 42 inputs in the complex corpus produced the same DOCX archive members as the previous PageMink build after normalizing package creation and modification timestamps.

## Reproduce locally

Restore the [complex EPUB corpus](../../complex/) and build PageMink. Use the same source basenames for each output directory.

```sh
cargo build --locked --release
mkdir -p target/ruby-proof/pagemink target/ruby-proof/calibre target/ruby-proof/roundtrip target/ruby-proof/calibre-reimport
for book in hefty-water kusamakura-japanese-vertical-writing kusamakura-preview-embedded kusamakura-preview mymedia_lite; do
  target/release/pagemink convert "corpus/complex/epub/$book.epub" "target/ruby-proof/pagemink/$book.docx"
  ebook-convert "corpus/complex/epub/$book.epub" "target/ruby-proof/calibre/$book.docx"
  target/release/pagemink convert "target/ruby-proof/pagemink/$book.docx" "target/ruby-proof/roundtrip/$book.epub"
  ebook-convert "target/ruby-proof/pagemink/$book.docx" "target/ruby-proof/calibre-reimport/$book.epub" \
    --epub-version 3 --flow-size 0 --no-default-epub-cover
done
python3 -B bench/docx-export/ruby/audit.py corpus/complex/epub \
  target/ruby-proof/pagemink target/ruby-proof/calibre target/ruby-proof/roundtrip target/ruby-proof/calibre-reimport
dotnet "$OPENXML_VALIDATOR" target/ruby-proof/pagemink/*.docx
for rebuilt in target/ruby-proof/roundtrip/*.epub; do
  java -jar "$EPUBCHECK_JAR" "$rebuilt"
done
```

The validator commands use the [Open XML SDK validator DLL](../README.md#reproduce) and an EPUBCheck JAR. To reproduce the historical DOCX results, build `4dc1396`, convert the five books, and pass its output directory to the audit.
