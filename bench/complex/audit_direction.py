#!/usr/bin/env python3
"""Compare EPUB spine progression and the base direction of visible text."""
import argparse
from collections import Counter
import csv
from hashlib import sha256
from pathlib import Path
import posixpath
import re
import sys
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

DIRECTIONS = ("rtl", "ltr", "auto")
SKIP = {"script", "style", "template"}


def words_by_direction(node, direction, counts):
    tag = node.tag.split("}")[-1]
    if tag in SKIP:
        return
    own = node.get("dir", "").strip().lower()
    if own in DIRECTIONS:
        direction = own
    if node.text:
        counts[direction].update(re.findall(r"[^\W_]+", node.text.casefold()))
    for child in node:
        words_by_direction(child, direction, counts)
        if child.tail:
            counts[direction].update(re.findall(r"[^\W_]+", child.tail.casefold()))


def inspect(path):
    words = {value: Counter() for value in ("", *DIRECTIONS)}
    unreadable = 0
    with ZipFile(path) as book:
        container = ET.fromstring(book.read("META-INF/container.xml"))
        opf_path = container.find(".//{*}rootfile").attrib["full-path"]
        opf = ET.fromstring(book.read(opf_path))
        manifest = {item.attrib["id"]: item for item in opf.findall("./{*}manifest/{*}item")}
        spine = opf.find("{*}spine")
        for entry in spine.findall("{*}itemref"):
            item = manifest[entry.attrib["idref"]]
            if item.get("media-type") != "application/xhtml+xml":
                continue
            name = posixpath.normpath(posixpath.join(posixpath.dirname(opf_path), unquote(item.attrib["href"])))
            try:
                root = ET.fromstring(book.read(name))
            except ET.ParseError:
                unreadable += 1
                continue
            body = root.find("{*}body")
            if body is not None:
                direction = root.get("dir", "").strip().lower()
                words_by_direction(body, direction if direction in DIRECTIONS else "", words)
        return spine.get("page-progression-direction", ""), words, unreadable


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("outputs", type=Path, nargs="+")
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("file", "source_sha256", "tool", "status", "source_spine_progression", "output_spine_progression",
                     "source_unreadable_xhtml", "output_unreadable_xhtml",
                     *(f"{direction}_{measure}" for direction in DIRECTIONS
                       for measure in ("source_words", "retained_words", "with_original_direction"))))
    for path in sorted(args.source.glob("*.epub")):
        progression, source_words, source_unreadable = inspect(path)
        if source_unreadable:
            raise ValueError(f"{path}: {source_unreadable} unreadable XHTML spine items")
        digest = sha256(path.read_bytes()).hexdigest()
        for folder in args.outputs:
            target = folder / path.name
            if not target.is_file():
                writer.writerow((path.name, digest, folder.name, "missing", progression, "", source_unreadable, "",
                                 *(field for direction in DIRECTIONS for field in (source_words[direction].total(), "", ""))))
                continue
            output_progression, output_words, unreadable = inspect(target)
            total_output = sum(output_words.values(), Counter())
            writer.writerow((path.name, digest, folder.name, "converted", progression, output_progression,
                             source_unreadable, unreadable, *(value for direction in DIRECTIONS for value in (
                                 source_words[direction].total(),
                                 (source_words[direction] & total_output).total(),
                                 (source_words[direction] & output_words[direction]).total()))))


if __name__ == "__main__":
    main()
