#!/usr/bin/env python3
"""Package the checked-in equation chapter as an EPUB 3 test book."""
import argparse
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

CONTAINER = """<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0">
  <rootfiles>
    <rootfile full-path="book.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"""

PACKAGE = """<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="id">urn:bookconv:equations</dc:identifier>
    <dc:title>Equation exercise</dc:title>
    <dc:language>en</dc:language>
    <meta property="dcterms:modified">2026-12-13T00:00:00Z</meta>
  </metadata>
  <manifest>
    <item id="main" href="chapter.xhtml" media-type="application/xhtml+xml" properties="mathml"/>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
  </manifest>
  <spine><itemref idref="main"/></spine>
</package>"""

NAV = """<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="en">
<head><title>Contents</title></head>
<body><nav epub:type="toc"><h1>Contents</h1><ol><li><a href="chapter.xhtml">Equation exercise</a></li></ol></nav></body>
</html>"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("epub", type=Path)
    args = parser.parse_args()
    chapter = Path("tests/fixtures/epub-equations/chapter.xhtml").read_bytes()
    with ZipFile(args.epub, "w") as book:
        book.writestr("mimetype", "application/epub+zip")
        for name, data in (("META-INF/container.xml", CONTAINER), ("book.opf", PACKAGE),
                           ("chapter.xhtml", chapter), ("nav.xhtml", NAV)):
            book.writestr(name, data, compress_type=ZIP_DEFLATED)


if __name__ == "__main__":
    main()
