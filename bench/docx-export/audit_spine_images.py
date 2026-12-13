#!/usr/bin/env python3
"""Compare a raster-only EPUB spine with the ordered Word drawings and page breaks."""

import argparse
import csv
from hashlib import sha256
import posixpath
from pathlib import Path
import sys
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from audit_drop_cap import WORD, DRAW, REL


def source_spine(path):
    with ZipFile(path) as book:
        container = ET.fromstring(book.read("META-INF/container.xml"))
        package = container.find(".//{*}rootfile").get("full-path")
        opf = ET.fromstring(book.read(package))
        manifest = {item.get("id"): item for item in opf.find("{*}manifest")}
        images = [manifest[ref.get("idref")] for ref in opf.find("{*}spine")]
        for image in images:
            assert image.get("media-type") in {"image/jpeg", "image/png", "image/gif"}
            member = posixpath.normpath(posixpath.join(posixpath.dirname(package), unquote(image.get("href"))))
            yield sha256(book.read(member)).hexdigest()


def drawings(path):
    with ZipFile(path) as docx:
        parts = ET.fromstring(docx.read("word/_rels/document.xml.rels"))
        relationships = {
            part.get("Id"): posixpath.normpath(posixpath.join("word", part.get("Target")))
            for part in parts if not part.get("TargetMode")
        }
        document = ET.fromstring(docx.read("word/document.xml"))
        for paragraph in document.findall(f"{WORD}body/{WORD}p"):
            for image in paragraph.iter(DRAW + "blip"):
                media = relationships[image.get(REL + "embed")]
                yield sha256(docx.read(media)).hexdigest(), paragraph.find(f"{WORD}pPr/{WORD}pageBreakBefore") is not None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("epub", type=Path)
    parser.add_argument("docx", type=Path)
    parser.add_argument("--no-header", action="store_true")
    args = parser.parse_args()
    source = list(source_spine(args.epub))
    output = list(drawings(args.docx))
    actual = [digest for digest, _ in output]
    writer = csv.writer(sys.stdout, lineterminator="\n")
    if not args.no_header:
        writer.writerow(("file", "source_pages", "output_drawings", "ordered_image_bytes_match",
                         "page_breaks_before_drawings", "expected_page_breaks_match"))
    writer.writerow((args.epub.name, len(source), len(output), source == actual,
                     sum(page_break for _, page_break in output),
                     [page_break for _, page_break in output] == [i > 0 for i in range(len(source))]))


if __name__ == "__main__":
    main()
