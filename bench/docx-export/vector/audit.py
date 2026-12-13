#!/usr/bin/env python3
"""Audit Word SVG relationships, raster fallbacks, and EPUB reimport."""
import argparse
import csv
from hashlib import sha256
from pathlib import Path
import posixpath
import sys
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "complex"))
from audit_annotations import XHTML, spine_documents

WORD = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
DRAW = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
SVG = "{http://www.w3.org/2000/svg}"
OFFICE_SVG = "{http://schemas.microsoft.com/office/drawing/2016/SVG/main}"
REL = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"


def word_images(path):
    with ZipFile(path) as archive:
        document = ET.fromstring(archive.read("word/document.xml"))
        rels = ET.fromstring(archive.read("word/_rels/document.xml.rels"))
        types = ET.fromstring(archive.read("[Content_Types].xml"))
        svg_type = any(node.get("Extension") == "svg" and node.get("ContentType") == "image/svg+xml"
                       for node in types)
        targets = {rel.get("Id"): rel.get("Target") for rel in rels if rel.get("TargetMode") != "External"}
        vectors = []
        fallbacks = 0
        for blip in document.iter(DRAW + "blip"):
            vector = blip.find(f".//{OFFICE_SVG}svgBlip")
            if vector is None:
                continue
            assert svg_type
            target = targets[vector.get(REL + "embed")]
            data = archive.read(posixpath.join("word", target))
            assert ET.fromstring(data).tag == SVG + "svg"
            vectors.append(data)
            raster = archive.read(posixpath.join("word", targets[blip.get(REL + "embed")]))
            if raster.startswith(b"\x89PNG\r\n\x1a\n"):
                fallbacks += 1
        breaks = sum(1 for _ in document.iter(WORD + "pageBreakBefore"))
        return vectors, fallbacks, breaks


def reimported_vectors(path):
    with ZipFile(path) as archive:
        container = ET.fromstring(archive.read("META-INF/container.xml"))
        opf_path = container.find(".//{*}rootfile").attrib["full-path"]
        package = ET.fromstring(archive.read(opf_path))
        chapter_paths = {
            item.get("id"): posixpath.join(posixpath.dirname(opf_path), unquote(item.get("href")))
            for item in package.findall("./{*}manifest/{*}item")
        }
        for item, body in spine_documents(path):
            chapter = chapter_paths[item.get("id")]
            for image in body.iter(XHTML + "img"):
                src = unquote(image.attrib["src"])
                if src.endswith(".svg"):
                    data = archive.read(posixpath.normpath(posixpath.join(posixpath.dirname(chapter), src)))
                    yield sha256(data).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("outputs", type=Path, help="Directory with bookconv, calibre, prior, and roundtrip directories")
    parser.add_argument("books", nargs="+", help="Input basenames without extension")
    args = parser.parse_args()
    table = csv.writer(sys.stdout, lineterminator="\n")
    table.writerow(("book", "converter", "conversion", "native_svg_drawings", "png_fallbacks",
                    "page_breaks", "same_svg_after_reimport"))
    for name in args.books:
        for converter in ("bookconv", "calibre", "prior"):
            path = args.outputs / converter / (name + ".docx")
            if not path.is_file():
                log = path.with_suffix(".log")
                status = "empty spine" if log.is_file() and "Spine is empty" in log.read_text() else "missing"
                table.writerow((name, converter, status, "", "", "", ""))
                continue
            vectors, fallbacks, breaks = word_images(path)
            rebuilt = args.outputs / "roundtrip" / (name + ".epub")
            matched = ""
            if converter == "bookconv" and rebuilt.is_file():
                reimported = list(reimported_vectors(rebuilt))
                assert len(vectors) == len(reimported), name
                matched = sum(sha256(a).hexdigest() == b for a, b in zip(vectors, reimported))
            table.writerow((name, converter, "ok", len(vectors), fallbacks, breaks, matched))


if __name__ == "__main__":
    main()
