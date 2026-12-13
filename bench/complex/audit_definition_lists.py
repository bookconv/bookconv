#!/usr/bin/env python3
"""Compare definition lists in source EPUBs and their Markdown round trips."""

import argparse
from collections import Counter
import csv
from pathlib import Path
import sys

from audit_annotations import XHTML, spine_documents

DL = XHTML + "dl"
ENTRIES = {XHTML + name for name in ("dt", "dd")}


def structure(node):
    return (
        node.tag,
        " ".join("".join(node.itertext()).split()) if node.tag in ENTRIES else "",
        tuple(structure(child) for child in node if child.tag in ENTRIES or child.tag == XHTML + "div"),
    )


def inspect(path):
    return Counter(structure(node) for _, body in spine_documents(path) for node in body.iter(DL))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="directory of source EPUBs")
    parser.add_argument("converted", type=Path, help="directory of outputs with the same filenames")
    args = parser.parse_args()
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(("file", "status", "source_lists", "rebuilt_lists", "matched_lists"))
    for source in sorted(args.source.glob("*.epub")):
        expected = inspect(source)
        if not expected:
            continue
        path = args.converted / source.name
        if not path.is_file():
            out.writerow((source.name, "missing", expected.total(), "", ""))
            continue
        rebuilt = inspect(path)
        out.writerow((source.name, "ok", expected.total(), rebuilt.total(), (expected & rebuilt).total()))


if __name__ == "__main__":
    main()
