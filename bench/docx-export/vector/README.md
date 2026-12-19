# Native SVG artwork in Word

PageMink embeds static SVG illustrations as Office SVG drawings alongside PNG fallbacks. It bundles supported local styles, raster images, and TrueType or OpenType font faces. Text in drawings that require normalization becomes vector outlines so its appearance can travel with the file. DOCX import picks up the SVG part when available. SVG spine pages get individual Word page breaks. [Office SVG drawing extension](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.office2019.drawing.svg.svgblip)

| Input | SVG drawings in PageMink DOCX | SVG drawings in Calibre 9.20.0 DOCX | SVG parts carried back to EPUB by PageMink |
| --- | ---: | ---: | ---: |
| Authored linked illustrations | 2/2 | 2/2 | 2/2 |
| *Sous le Vent*, inline edition | 12/12 | 0/12 | 12/12 |
| *SVG in spine* | 6/6 | Empty spine | 6/6 |
| *Sous le Vent*, SVG-spine edition | 13/13 | Empty spine | 13/13 |

The [audit](audit.py) checks the DrawingML relationship targets, PNG fallback presence, Word page breaks, and the hashes of the SVGs carried back to EPUB in reading order. Every PageMink drawing had a PNG fallback. The two SVG-spine books had five and twelve Word page breaks, respectively. Previous PageMink completed all four inputs and produced zero native SVG drawings. [Per-file results](results.csv) · [Complex corpus manifest](../../complex/manifest.csv)

Both tools matched the two authored drawings pixel for pixel in Chrome 158. The browser check renders the embedded SVG parts. Word layout and complex-book pixel equivalence were outside this comparison. [Pixel results](pixels.csv)

Microsoft Open XML SDK 3.3.0 validated the four PageMink DOCX files. All four reimported EPUBs passed EPUBCheck 5.4.0 with zero errors or warnings. [Validation results](validation.csv)

## Reproduce locally

Restore the [complex corpus](../../complex/) and install Python with Playwright and Pillow for the browser comparison.

```sh
cargo build --locked --release
mkdir -p target/svg-word-proof/pagemink target/svg-word-proof/calibre target/svg-word-proof/roundtrip
target/release/pagemink convert tests/fixtures/html-vector/index.html target/svg-word-proof/authored.epub
for name in authored sous-le-vent svg-in-spine sous-le-vent_svg-in-spine; do
  input="corpus/complex/epub/$name.epub"
  if [ "$name" = authored ]; then input=target/svg-word-proof/authored.epub; fi
  target/release/pagemink convert "$input" "target/svg-word-proof/pagemink/$name.docx"
  ebook-convert "$input" "target/svg-word-proof/calibre/$name.docx" > "target/svg-word-proof/calibre/$name.log" 2>&1
  target/release/pagemink convert "target/svg-word-proof/pagemink/$name.docx" "target/svg-word-proof/roundtrip/$name.epub"
done
python3 -B bench/docx-export/vector/audit.py target/svg-word-proof authored sous-le-vent svg-in-spine sous-le-vent_svg-in-spine
python3 -B bench/docx-export/vector/pixels.py tests/fixtures/html-vector \
  target/svg-word-proof/pagemink/authored.docx target/svg-word-proof/calibre/authored.docx
dotnet "$OPENXML_VALIDATOR" target/svg-word-proof/pagemink/*.docx
for rebuilt in target/svg-word-proof/roundtrip/*.epub; do
  java -jar "$EPUBCHECK_JAR" "$rebuilt"
done
```

The validator commands use the [Open XML SDK validator DLL](../README.md#reproduce) and an EPUBCheck JAR. For the historical comparison, convert the same inputs with `f4b37ed` and place the DOCX files in the proof directory’s `prior` subdirectory.
