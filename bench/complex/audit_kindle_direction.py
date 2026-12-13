#!/usr/bin/env python3
"""Inspect the original, native Kindle, and rebuilt EPUB spine directions."""

import argparse
import json
from pathlib import Path
import sys
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from audit_kindle_page_navigation import read_package


def epub_direction(path):
    with ZipFile(path) as book:
        package, _, _ = read_package(book)
        return ET.fromstring(book.read(package)).find("{*}spine").get("page-progression-direction")


def native_direction(path):
    from lib.mobi_header import MobiHeader
    from lib.mobi_sectioner import Sectionizer

    metadata = MobiHeader(Sectionizer(str(path)), 0).getMetaData()
    return (metadata.get("page-progression-direction", [None])[0],
            metadata.get("primary-writing-mode", [None])[0])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("kindle", type=Path, help="standalone MOBI or AZW3")
    parser.add_argument("rebuilt", type=Path)
    parser.add_argument("--kindleunpack", type=Path, required=True)
    args = parser.parse_args()
    sys.path.insert(0, str(args.kindleunpack))
    direction, writing_mode = native_direction(args.kindle)
    print(json.dumps({
        "source_direction": epub_direction(args.source),
        "native_direction": direction,
        "native_writing_mode": writing_mode,
        "rebuilt_direction": epub_direction(args.rebuilt),
    }, sort_keys=True))
