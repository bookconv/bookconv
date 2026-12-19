# Reading direction in Word

PageMink carries EPUB `dir` through paragraphs, headings, list items, and table cells. It uses native Word paragraph direction and table column order. Inline spans use Word direction scopes, and HTML `bdo` uses a Word directional override. For `dir="auto"` and `bdi`, PageMink resolves the first strong Unicode character outside nested directional scopes. Word import reads paragraph and run settings, including inherited styles, and writes EPUB direction attributes. [HTML direction](https://html.spec.whatwg.org/multipage/dom.html#the-dir-attribute) · [Word paragraph direction](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.bidi) · [Word inline direction](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.bidirectionalembedding)

| EPUB input | Source RTL blocks | PageMink matches in Word | Calibre 9.20.0 matches in Word | Previous PageMink matches in Word |
| --- | ---: | ---: | ---: | ---: |
| *Israel Sailing Directions* | 120 | 120 | 0 | 120 |
| *Régime anticancer*, Arabic edition | 146 | 146 | 0 | 146 |
| Authored mixed-direction fixture | 6 | 6 | 0 | 1 |

Both converters retained the text of all 266 matching blocks in the published books. PageMink also exported the authored fixture's four inline direction scopes, one override, and RTL table with native Word markup. Calibre emitted zero native instances of those properties on that fixture. [Input hashes and licenses](../../complex/manifest.csv) · [Per-file results](results.csv)

When both tools imported the same three PageMink DOCX files, both restored the RTL setting on **272/272** text blocks. Previous PageMink restored **0/272**. PageMink also restored the fixture's **4/4** inline direction scopes and **1/1** override. Calibre restored **0/4** and **0/1**, respectively. [Import comparison](results.csv)

The audit pairs identical text blocks after normalizing whitespace and counts repeated blocks once per occurrence. It checks effective paragraph direction in Word and inherited XHTML `dir` in EPUB, plus native scopes and overrides in the authored fixture. The benchmark measures markup and logical text order. CSS-driven direction, line wrapping, and visual text order in Word are outside its scope. Inline Word direction scopes require Office 2010 or later. [Word inline direction](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.bidirectionalembedding)

All three PageMink exports passed Microsoft Open XML SDK 3.3.0 validation targeting Office 2010. The three reimported EPUBs passed EPUBCheck 5.4.0 with zero errors or warnings. [Validation](validation.csv)

## Reproduce locally

Restore the two published editions with the [complex corpus downloader](../../complex/). Set `PRIOR_PAGEMINK` to a build of `7701573` and `EPUBCHECK_JAR` to the validator JAR.

```sh
cargo build --locked --release
proof=target/word-direction-proof
corpus=corpus/complex/epub
mkdir -p "$proof"/{pagemink,calibre,baseline,roundtrip,calibre-import,baseline-import}
target/release/pagemink convert bench/docx-export/reading-direction/authored.xhtml "$proof/authored.epub"
for book in authored israelsailing regime-anticancer-arabic; do
  input="$corpus/$book.epub"
  if [ "$book" = authored ]; then input="$proof/authored.epub"; fi
  word="$proof/pagemink/$book.docx"
  target/release/pagemink convert "$input" "$word"
  ebook-convert "$input" "$proof/calibre/$book.docx"
  "$PRIOR_PAGEMINK" convert "$input" "$proof/baseline/$book.docx"
  target/release/pagemink convert "$word" "$proof/roundtrip/$book.epub"
  ebook-convert "$word" "$proof/calibre-import/$book.epub" --epub-version 3
  "$PRIOR_PAGEMINK" convert "$word" "$proof/baseline-import/$book.epub"
  java -jar "$EPUBCHECK_JAR" "$proof/roundtrip/$book.epub"
done
python3 -B bench/docx-export/reading-direction/audit.py "$proof" "$corpus"
dotnet run --project bench/docx-export/openxml/Validate.csproj -- --office2010 "$proof"/pagemink/*.docx
```
