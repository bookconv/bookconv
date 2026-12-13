# Editable Word equations from EPUB

Bookconv converts EPUB Presentation MathML into native Office Math paragraphs and inline equations. The [authored fixture](../../../tests/fixtures/epub-equations/chapter.xhtml) exercises fractions, roots, fences, matrices, limits, accents, scripts, display equations, and an equation inside a hyperlink. The published comparison uses Robert A. Beezer's *A First Course in Linear Algebra*, pinned as `linear-algebra.epub` in the [complex corpus manifest](../../complex/manifest.csv). [Microsoft's MathML mappings](https://learn.microsoft.com/en-us/office/math/mathml)

The [audit](audit.py) reads MathML in source spine order and Office Math in exported Word paragraph order. It compares whitespace-normalized mathematical characters, counts of the supported structural elements within each equation, and inline or display placement. The check does not measure Word rendering, equation spacing, or font metrics. [Raw counts](results.csv)

| Input | Bookconv equations passing all checks | Calibre 9.20.0 native equations | Previous Bookconv native equations |
| --- | ---: | ---: | ---: |
| Authored fixture | 7/7 | 0/7 | 0/7 |
| *A First Course in Linear Algebra* | 10,281/10,281 | 0/10,281 | 0/10,281 |

All three converters produced a DOCX for both inputs.

Microsoft Open XML SDK 3.3.0 reported zero errors in both Bookconv DOCX files. The authored fixture and the EPUB regenerated from its Bookconv DOCX passed EPUBCheck 5.4.0 with zero errors or warnings. The round trip retained all seven equations, including the five displayed equations.

For the 46 other available complex EPUBs, the DOCX archive members matched the previous Bookconv build after normalizing creation and modification timestamps.

## Reproduce locally

From the repository root, use Calibre 9.20.0, Python 3, and the optional [Open XML SDK validator](../README.md#reproduce). Restore the complex EPUB corpus with `python3 bench/complex/fetch.py`.

```sh
cargo build --locked --release
mkdir -p target/docx-equations
python3 bench/docx-export/equations/make_fixture.py target/docx-equations/equations.epub
target/release/bookconv convert target/docx-equations/equations.epub target/docx-equations/fixture.docx
ebook-convert target/docx-equations/equations.epub target/docx-equations/fixture-calibre.docx
python3 bench/docx-export/equations/audit.py target/docx-equations/equations.epub \
  target/docx-equations/fixture.docx target/docx-equations/fixture-calibre.docx
target/release/bookconv convert corpus/complex/epub/linear-algebra.epub target/docx-equations/bookconv.docx
ebook-convert corpus/complex/epub/linear-algebra.epub target/docx-equations/calibre.docx
python3 bench/docx-export/equations/audit.py corpus/complex/epub/linear-algebra.epub \
  target/docx-equations/bookconv.docx target/docx-equations/calibre.docx
```

To check the package and the round trip, point `OPENXML_VALIDATOR` and `EPUBCHECK_JAR` to the built validator DLL and the EPUBCheck JAR.

```sh
dotnet "$OPENXML_VALIDATOR" target/docx-equations/fixture.docx target/docx-equations/bookconv.docx
target/release/bookconv convert target/docx-equations/fixture.docx target/docx-equations/reimported.epub
java -jar "$EPUBCHECK_JAR" target/docx-equations/reimported.epub
```

For the historical comparison, build commit `a22d8ab` separately, convert the same inputs, and pass those DOCX files to the corresponding audit commands.
