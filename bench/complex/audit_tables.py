#!/usr/bin/env python3
"""Compare table structure and packaged table images in paired EPUBs."""

import argparse
from collections import Counter
import csv
import hashlib
from pathlib import Path
import posixpath
import sys
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree
from zipfile import ZipFile

XHTML = "{http://www.w3.org/1999/xhtml}"


def rows(table):
    for child in table:
        if child.tag == XHTML + "tr":
            yield child
        elif child.tag in (XHTML + "thead", XHTML + "tbody", XHTML + "tfoot"):
            yield from child.findall(XHTML + "tr")


def table_shape(table):
    return tuple(
        tuple((cell.tag, cell.get("colspan", "1"), cell.get("rowspan", "1"))
              for cell in row if cell.tag in (XHTML + "td", XHTML + "th"))
        for row in rows(table)
    )


def table_image_sources(table):
    stack = list(table)
    while stack:
        child = stack.pop()
        if child.tag == XHTML + "img":
            yield child.get("src", "")
        if child.tag != XHTML + "table":
            stack.extend(child)


def inspect(epub):
    shapes = Counter()
    images = Counter()
    metrics = Counter()
    with ZipFile(epub) as archive:
        names = set(archive.namelist())
        container = ElementTree.fromstring(archive.read("META-INF/container.xml"))
        opf_path = container.find(".//{*}rootfile").attrib["full-path"]
        opf = ElementTree.fromstring(archive.read(opf_path))
        items = {item.get("id"): item for item in opf.findall("./{*}manifest/{*}item")}
        image_hashes = {}
        for item in opf.findall("./{*}spine/{*}itemref"):
            entry = items[item.get("idref")]
            if entry.get("media-type") != "application/xhtml+xml":
                continue
            document = posixpath.normpath(posixpath.join(
                posixpath.dirname(opf_path), unquote(entry.attrib["href"])
            ))
            try:
                page = ElementTree.fromstring(archive.read(document))
            except ElementTree.ParseError:
                metrics["spine_xml_failures"] += 1
                continue
            for table in page.iter(XHTML + "table"):
                metrics["tables"] += 1
                metrics["captions"] += table.find(XHTML + "caption") is not None
                shape = table_shape(table)
                if any(col != "1" or row != "1" for cells in shape for _, col, row in cells):
                    shapes[shape] += 1
                for src in table_image_sources(table):
                    path = urlsplit(src)
                    if path.scheme or path.netloc or not path.path:
                        continue
                    metrics["local_table_images"] += 1
                    target = posixpath.normpath(posixpath.join(
                        posixpath.dirname(document), unquote(path.path)
                    ))
                    if target in names:
                        if target not in image_hashes:
                            image_hashes[target] = hashlib.sha256(archive.read(target)).hexdigest()
                        images[image_hashes[target]] += 1
    return shapes, images, metrics


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="directory of source EPUBs")
    parser.add_argument("converted", type=Path, help="directory of paired outputs with the same filenames")
    args = parser.parse_args()
    fields = ("tables", "captions", "local_table_images", "spine_xml_failures")
    output = csv.writer(sys.stdout, lineterminator="\n")
    output.writerow(("file", "status", "source_spanning_tables", "matched_spanning_tables",
                     "source_packaged_table_images", "converted_packaged_table_images",
                     "matched_table_images_by_bytes",
                     *(f"{mode}_{field}" for mode in ("source", "output") for field in fields)))
    for source in sorted(args.source.glob("*.epub")):
        original_shapes, original_images, original_counts = inspect(source)
        target = args.converted / source.name
        if not target.is_file():
            output.writerow((source.name, "missing"))
            continue
        shapes, images, converted_counts = inspect(target)
        output.writerow((source.name, "ok", original_shapes.total(), (original_shapes & shapes).total(),
                         original_images.total(), images.total(), (original_images & images).total(),
                         *(counts[field] for counts in (original_counts, converted_counts)
                           for field in fields)))


if __name__ == "__main__":
    main()
