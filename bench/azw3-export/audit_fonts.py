#!/usr/bin/env python3
"""Compare embedded AZW3 sfnt tables with the plain EPUB edition's font tables."""

import argparse
from collections import Counter
from hashlib import sha256
from io import BytesIO
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from fontTools.ttLib.sfnt import SFNTReader


def tables(data):
    font = SFNTReader(BytesIO(data), checkChecksums=2)
    result = []
    for tag in sorted(font.keys()):
        table = font[tag]
        if tag == "head":
            # The checksum adjustment depends on the sfnt directory and table offsets.
            table = table[:8] + b"\0\0\0\0" + table[12:]
        result.append((tag, sha256(table).hexdigest()))
    return tuple(result)


def audit(source, output, mobitool):
    with ZipFile(source) as book:
        fonts = [
            book.read(name)
            for name in book.namelist()
            if name.lower().endswith((".otf", ".ttf", ".woff"))
        ]
    if not fonts:
        raise ValueError("the plain reference EPUB has no supported fonts")
    with TemporaryDirectory() as scratch:
        subprocess.run(
            [mobitool, "-s", "-o", scratch, output],
            capture_output=True,
            check=True,
        )
        recovered = [
            path.read_bytes()
            for path in Path(scratch).rglob("*")
            if path.is_file() and path.suffix.lower() in (".otf", ".ttf")
        ]
    return {
        "source_fonts": len(fonts),
        "embedded_fonts": len(recovered),
        "matching_font_tables": sum(
            (Counter(map(tables, fonts)) & Counter(map(tables, recovered))).values()
        ),
        "byte_identical_fonts": sum(
            (Counter(map(sha256_bytes, fonts)) & Counter(map(sha256_bytes, recovered))).values()
        ),
    }


def sha256_bytes(data):
    return sha256(data).digest()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path, help="plain EPUB edition with intact font bytes")
    parser.add_argument("azw3", type=Path)
    parser.add_argument("--mobitool", type=Path, required=True)
    args = parser.parse_args()
    print(json.dumps(audit(args.reference, args.azw3, args.mobitool.resolve()), sort_keys=True))
