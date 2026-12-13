#!/usr/bin/env python3
"""Audit one EPUB background image and its attached DOCX initial."""

import argparse
import csv
import posixpath
import sys
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile

WORD = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
DRAW = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
WP = "{http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing}"
REL = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"


def audit(path, image, initial, continuation):
    with ZipFile(path) as book:
        media = {
            member for member in book.namelist()
            if member.startswith("word/media/") and not member.endswith("/") and book.read(member) == image
        }
        relationships = ET.fromstring(book.read("word/_rels/document.xml.rels"))
        image_ids = {
            rel.get("Id") for rel in relationships
            if not rel.get("TargetMode")
            and posixpath.normpath(posixpath.join("word", rel.get("Target"))) in media
        }
        document = ET.fromstring(book.read("word/document.xml"))
        drawings, descriptive_alt, hidden_initial, following_text = 0, 0, 0, 0
        for paragraph in document.iter(WORD + "p"):
            runs = list(paragraph.iter(WORD + "r"))
            for index, run in enumerate(runs):
                if not any(blip.get(REL + "embed") in image_ids for blip in run.iter(DRAW + "blip")):
                    continue
                drawings += 1
                descriptive_alt += any(props.get("descr") == initial for props in run.iter(WP + "docPr"))
                if index:
                    previous = runs[index - 1]
                    hidden_initial += (
                        previous.find(f"{WORD}rPr/{WORD}vanish") is not None
                        and previous.findtext(WORD + "t") == initial
                    )
                following_text += "".join(
                    value.text or "" for following in runs[index + 1:] for value in following.iter(WORD + "t")
                ).startswith(continuation)
        return bool(media), drawings, descriptive_alt, hidden_initial, following_text


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("epub", type=Path)
    parser.add_argument("image_member")
    parser.add_argument("initial")
    parser.add_argument("continuation")
    parser.add_argument("docx", nargs="+", type=Path)
    args = parser.parse_args()
    with ZipFile(args.epub) as book:
        image = book.read(args.image_member)
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("file", "exact_image_bytes", "referencing_drawings", "matching_alt",
                     "preceding_hidden_initial", "following_text_match"))
    for path in args.docx:
        writer.writerow((path.name, *audit(path, image, args.initial, args.continuation)))


if __name__ == "__main__":
    main()
