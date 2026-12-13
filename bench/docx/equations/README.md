# Word equations in DOCX → EPUB

The [Worked equations fixture](../../../tests/fixtures/docx-equations/document.xml) contains nine authored Office Math examples, including fractions, radicals, matrices, limits, accents, and prescripts. The local audit checks each EPUB spine document for native MathML, its manifest declaration, the expected expression structure and tokens, and the displayed layout in Chrome 158.

| Converter | Equations with matching structure and tokens | Visible in Chrome in the expected inline or display mode | EPUBCheck 5.4.0 errors / warnings |
| --- | ---: | ---: | ---: |
| Bookconv | 9/9 | 9/9 | 0 / 0 |
| Calibre 9.20.0 | 0/9 | 0/9 | 1 / 0 |
| Bookconv 2ec4b12 | 0/9 | 0/9 | 0 / 0 |

Calibre's validation error was an empty navigation list (`RSC-005`). The [per-equation measurements](mathml.csv) test structure and browser layout across the nine authored cases. The audit does not measure Word-specific typography, spacing, or page layout. [Office Math to MathML mapping](https://learn.microsoft.com/en-us/office/math/mathml#omml-to-mathml-element-mapping) · [MathML Core](https://www.w3.org/TR/mathml-core/)

The two [existing DOCX benchmark inputs](../inputs.csv) also produced matching EPUB archive members before and after this change, after accounting for the package modification timestamp.

## Reproduce locally

From the repository root, use a current Bookconv build, Calibre 9.20.0, EPUBCheck 5.4.0, Google Chrome, and Python with Playwright installed. Build the DOCX by inserting the equation document body into the checked-in Field journal package.

```sh
mkdir -p target/equation-proof
python3 - <<'PY'
from pathlib import Path
from zipfile import ZipFile

body = Path("tests/fixtures/docx-equations/document.xml").read_bytes()
with ZipFile("tests/fixtures/field-journal.docx") as source:
    with ZipFile("target/equation-proof/equations.docx", "w") as output:
        for name in sorted(source.namelist()):
            output.writestr(name, body if name == "word/document.xml" else source.read(name))
PY
cargo build --locked --release
target/release/bookconv convert target/equation-proof/equations.docx target/equation-proof/bookconv.epub
ebook-convert target/equation-proof/equations.docx target/equation-proof/calibre.epub \
  --epub-version 3 --flow-size 0 --no-default-epub-cover
python3 bench/docx/equations/audit.py target/equation-proof/bookconv.epub target/equation-proof/calibre.epub
java -jar "$EPUBCHECK_JAR" target/equation-proof/bookconv.epub
java -jar "$EPUBCHECK_JAR" target/equation-proof/calibre.epub
```

To include the baseline, build commit `2ec4b12` in a separate worktree, use it to convert the same input to `prior.epub`, and add that EPUB to the audit command.
