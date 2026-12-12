#!/usr/bin/env python3
"""Compare the ordered artwork bytes and fixed-layout metadata of converted CBZ books."""

import argparse
import csv
import hashlib
from pathlib import Path
import posixpath
import re
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

NS = {"opf": "http://www.idpf.org/2007/opf", "x": "http://www.w3.org/1999/xhtml",
      "c": "urn:oasis:names:tc:opendocument:xmlns:container"}
IMAGE_SUFFIXES = {".jpg", ".jpeg", ".png", ".gif", ".webp"}


def join(base, relative):
    return posixpath.normpath(posixpath.join(posixpath.dirname(base), unquote(relative)))


def artwork(archive, paths):
    return [hashlib.sha256(archive.read(path)).digest() for path in paths]


def input_pages(path):
    with ZipFile(path) as archive:
        names = [name for name in archive.namelist() if Path(name).suffix.lower() in IMAGE_SUFFIXES]
        names.sort(key=lambda name: [int(p) if p.isdecimal() else p
                                    for p in re.split(r"([0-9]+)", name.lower())])
        return artwork(archive, names)


def output_pages(path):
    with ZipFile(path) as archive:
        container = ET.fromstring(archive.read("META-INF/container.xml"))
        opf_name = container.find(".//c:rootfile", NS).attrib["full-path"]
        package = ET.fromstring(archive.read(opf_name))
        manifest = {item.attrib["id"]: join(opf_name, item.attrib["href"])
                    for item in package.findall("opf:manifest/opf:item", NS)}
        spine = package.find("opf:spine", NS)
        layout = package.find("opf:metadata/opf:meta[@property='rendition:layout']", NS)
        images = []
        viewports = 0
        for page in spine:
            name = manifest[page.attrib["idref"]]
            document = ET.fromstring(archive.read(name))
            viewports += document.find("x:head/x:meta[@name='viewport']", NS) is not None
            images.extend(join(name, img.attrib["src"]) for img in document.findall(".//x:img", NS))
        return (artwork(archive, images), len(spine), viewports,
                layout.text if layout is not None else "",
                spine.attrib.get("page-progression-direction", ""))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", type=Path)
    parser.add_argument("bookconv_epubs", type=Path)
    parser.add_argument("calibre_epubs", type=Path)
    parser.add_argument("report", type=Path)
    args = parser.parse_args()
    with args.report.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("id", "tool", "input_images", "spine_pages", "output_images",
                         "exact_order_and_bytes", "viewports", "rendition_layout", "direction"))
        for path in sorted(args.inputs.glob("*.cbz")):
            expected = input_pages(path)
            for tool, output in (("bookconv", args.bookconv_epubs), ("calibre", args.calibre_epubs)):
                result, pages, viewports, layout, direction = output_pages(output / f"{path.stem}.epub")
                writer.writerow((path.stem, tool, len(expected), pages, len(result),
                                 result == expected, viewports, layout, direction))
                if tool == "bookconv":
                    assert result == expected and pages == viewports == len(expected)
                    assert layout == "pre-paginated"
                    assert direction == ("rtl" if path.stem == "night-signals" else "ltr")


if __name__ == "__main__":
    main()
