# Local CSS imports through HTML and HTMLZ

Bookconv packages local imported CSS and resolves each asset against the source stylesheet that references it. It preserves the order of imports and their cascade layer, media, and feature conditions. It drops circular import edges and references to unavailable or external sheets. The authored *Field notes* fixture exercises linked CSS, an inline stylesheet, relative image paths, shared dependencies, and both quoted and `url()` import syntax. [Fixture](../../../tests/fixtures/html-imports/) · [CSS Cascading and Inheritance Level 5](https://www.w3.org/TR/css-cascade-5/#at-import)

| Output | Matching Chrome checks | EPUBCheck 5.4.0 errors and warnings |
| --- | ---: | ---: |
| Bookconv from HTML | 21/21 | 0 |
| Bookconv from HTMLZ | 21/21 | 0 |
| Calibre 9.20.0 from HTML | 7/21 | 0 |
| Calibre 9.20.0 from HTMLZ | 7/21 | 0 |
| Bookconv at `b68258c` from HTMLZ | 7/21 | 0 |

Chrome 158 compared six computed colors and one downloaded background image hash for each output at 480-pixel screen width, 800-pixel screen width, and print media. The two Calibre outputs and the previous Bookconv output lost the rules that depended on imports. The result measures one authored fixture in two input containers. [Per-check results](styles.csv) · [Audit script](audit.py)

Rebuilding the nine existing HTMLZ benchmark inputs produced identical EPUB package members after normalizing timestamps. [Checksum-pinned regression inputs](../inputs.csv)

## Reproduce

Use a local Bookconv build, Calibre, EPUBCheck, Google Chrome, and Python with Playwright installed.

```sh
cargo build --locked
mkdir -p target/html-imports
python3 - <<'PY'
from pathlib import Path
from zipfile import ZipFile, ZipInfo

root = Path("tests/fixtures/html-imports")
with ZipFile("target/html-imports/input.htmlz", "w") as archive:
    for file in sorted(root.rglob("*")):
        if file.is_file():
            archive.writestr(ZipInfo(file.relative_to(root).as_posix()), file.read_bytes())
PY

for input in tests/fixtures/html-imports/index.html target/html-imports/input.htmlz; do
    kind=${input##*.}
    target/debug/bookconv convert "$input" "target/html-imports/bookconv-$kind.epub"
    ebook-convert "$input" "target/html-imports/calibre-$kind.epub" --epub-version 3 --flow-size 0
done

for output in target/html-imports/*.epub; do
    java -jar /path/to/epubcheck.jar "$output"
done

python3 -B bench/html/imports/audit.py tests/fixtures/html-imports target/html-imports/*.epub
```
