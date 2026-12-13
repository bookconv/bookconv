# SVG artwork in HTML and HTMLZ

The authored River Navigation Symbols fixture uses two local SVGs and reuses one as a CSS background. The drawings contain paths, a gradient, and a symbol referenced within its own SVG. The HTMLZ contains the same files as the loose HTML input. [Fixture](../../../tests/fixtures/html-vector)

| Converter | Input | SVGs packaged | Original bytes | Rendered pixels matched | EPUBCheck errors and warnings |
| --- | --- | ---: | ---: | ---: | --- |
| Bookconv | HTML | 2/2 | 2/2 | 2/2 | 0 errors, 0 warnings |
| Bookconv | HTMLZ | 2/2 | 2/2 | 2/2 | 0 errors, 0 warnings |
| Calibre 9.20.0 | HTML | 2/2 | 0/2 | 2/2 | 1 error, 0 warnings |
| Calibre 9.20.0 | HTMLZ | 2/2 | 0/2 | 2/2 | 1 error, 0 warnings |

Calibre prepended an XML declaration to each SVG. EPUBCheck 5.4.0 reported an empty navigation list in both Calibre outputs (`RSC-005` in `nav.xhtml`). The rendered-pixel comparison loads the individual SVG files as images and hashes their 240 × 120 RGBA canvas bytes. The hashes match within both Chromium and WebKit. [Asset hashes](assets.csv) · [Pixel hashes](pixels.csv)

These are conformance and artwork checks on one authored book in two containers. The drawing comparison measures the isolated assets. The HTML and HTMLZ regression tests also verify the image references, alternative text, and the remapped CSS background URL. A separate regression test verifies that an SVG data URL retains static geometry and drops external references and active content. [Rust integration tests](../../../tests/htmlbook.rs)

## Reproduce

Run from the repository root with Calibre 9.20.0 and a Java runtime.

```sh
cargo build --locked
mkdir -p target/vector-proof
python3 - <<'PY'
from pathlib import Path
from zipfile import ZipFile, ZipInfo

with ZipFile("target/vector-proof/river-symbols.htmlz", "w") as archive:
    for file in sorted(Path("tests/fixtures/html-vector").iterdir()):
        archive.writestr(ZipInfo(file.name), file.read_bytes())
PY

for input in tests/fixtures/html-vector/index.html target/vector-proof/river-symbols.htmlz; do
    kind=${input##*.}
    target/debug/bookconv convert "$input" "target/vector-proof/bookconv-$kind.epub"
    ebook-convert "$input" "target/vector-proof/calibre-$kind.epub" \
        --epub-version 3 --no-default-epub-cover
done

for output in target/vector-proof/*.epub; do
    java -jar /path/to/epubcheck.jar "$output"
done
```

The generated HTMLZ SHA-256 is `5c6882f113c96b4be40331491b68c06021f1e601965ee5d4d76a416c3c938cae`.

## Inline SVG drawings

The *Quayside diagrams* fixture has two inline drawings with visible SVG text, titles and descriptions, gradients, clipping, symbol references, and styling from both SVG and linked CSS. Bookconv writes these drawings in the XHTML with their SVG namespace, fragment targets, and package declaration. The same file set is tested as loose HTML and wrapped as HTMLZ. [Fixture](../../../tests/fixtures/html-inline-svg/) · [EPUB 3.3 embedded SVG rules](https://www.w3.org/TR/epub-33/#sec-xhtml-svg)

| Measure across both input formats | Bookconv | Calibre 9.20.0 | Bookconv at `e717861` |
| --- | ---: | ---: | ---: |
| Inline SVG drawings with exact vector text | 4/4 | 4/4 | 0/4 |
| Drawing pixels and dimensions identical in Chrome 158 | 4/4 | 0/4 | 0/4 |
| EPUBs with a resolving link to the harbour drawing | 2/2 | 2/2 | 0/2 |
| EPUBCheck 5.4.0 passes without errors or warnings | 2/2 | 0/2 | 2/2 |

The Chrome check hashes RGBA pixels from each individual SVG element as rendered at an 800 × 650 viewport. Calibre changed the displayed dimensions by applying automatic width and height, and its CSS referred to an unpackaged `diagrams.css`. EPUBCheck also reported an empty contents list in both Calibre exports. A separate Rust test verifies that HTML and SVG scripts, event handlers, embedded HTML, and remote SVG references are removed from inline drawings. [Per-drawing checks](inline.csv) · [Browser audit](audit_inline.py) · [Rust integration tests](../../../tests/htmlbook.rs)

All nine EPUB outputs from the existing HTMLZ corpus matched the prior build after normalizing the modification timestamp. [Checksum-pinned HTMLZ inputs](../inputs.csv)

Run the browser audit with Google Chrome and Python with Playwright and Pillow installed. Prepare the input archive as in the example above, using the files from `tests/fixtures/html-inline-svg/`. For the Calibre outputs, use `--epub-version 3 --flow-size 0 --no-default-epub-cover`.

```sh
python3 -B bench/html/vector/audit_inline.py tests/fixtures/html-inline-svg path/to/output-directory/*.epub
```
