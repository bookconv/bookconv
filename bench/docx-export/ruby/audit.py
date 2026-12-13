#!/usr/bin/env python3
"""Compare ordered ruby base and pronunciation pairs across EPUB and DOCX."""
import argparse
import csv
from pathlib import Path
import sys
from xml.etree import ElementTree as ET
from zipfile import ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "complex"))
from audit_annotations import XHTML, spine_documents

WORD = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"


def normalize(text):
    return " ".join(text.split())


def xhtml_pairs(node):
    # A source base consists of the phrasing content between annotations.
    base = node.text or ""
    for child in node:
        if child.tag == XHTML + "rt":
            reading = normalize("".join(child.itertext()))
            if normalize(base) and reading:
                yield normalize(base), reading
            base = ""
        elif child.tag != XHTML + "rp":
            base += "".join(child.itertext())
        base += child.tail or ""


def epub_ruby(path):
    return [
        pair
        for _, body in spine_documents(path)
        for ruby in body.iter(XHTML + "ruby")
        for pair in xhtml_pairs(ruby)
    ]


def word_ruby(path):
    def component(node, name):
        part = node.find(WORD + name)
        return "" if part is None else normalize("".join(
            text.text or "" for text in part.iter(WORD + "t")
        ))

    with ZipFile(path) as document:
        root = ET.fromstring(document.read("word/document.xml"))
    return [
        (component(ruby, "rubyBase"), component(ruby, "rt"))
        for ruby in root.iter(WORD + "ruby")
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source_dir", type=Path)
    parser.add_argument("output_dirs", type=Path, nargs="+")
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("book", "output", "source_pairs", "output_pairs", "pairs_matching_in_order"))
    for source in sorted(args.source_dir.glob("*.epub")):
        originals = epub_ruby(source)
        if not originals:
            continue
        for directory in args.output_dirs:
            word = directory / source.with_suffix(".docx").name
            epub = directory / source.name
            if word.is_file():
                rebuilt = word_ruby(word)
            elif epub.is_file():
                rebuilt = epub_ruby(epub)
            else:
                writer.writerow((source.name, directory.name, len(originals), "", ""))
                continue
            writer.writerow((source.name, directory.name, len(originals), len(rebuilt),
                             sum(a == b for a, b in zip(originals, rebuilt))))


if __name__ == "__main__":
    main()
