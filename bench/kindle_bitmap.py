#!/usr/bin/env python3
"""Check the original bitmap's decoded pixels and the EPUBCheck results."""

import argparse
import csv
import hashlib
import io
import json
import struct
from pathlib import Path
from zipfile import ZipFile

from PIL import Image


FIXTURE_HASH = "151c8169b2933b1aafa60df3fd4a50c222952e891adf58d5a797a27270c23371"


def image_signature(data):
    with Image.open(io.BytesIO(data)) as image:
        pixels = hashlib.sha256(image.convert("RGBA").tobytes()).hexdigest()
        return image.size, pixels, image.format


def source_bitmap(path):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != FIXTURE_HASH:
        raise ValueError("fixture does not match the pinned libmobi sample")
    count = struct.unpack_from(">H", data, 76)[0]
    offsets = [struct.unpack_from(">I", data, 78 + 8 * i)[0] for i in range(count)] + [len(data)]
    [bitmap] = [data[a:b] for a, b in zip(offsets, offsets[1:]) if data[a:a + 2] == b"BM"]
    return image_signature(bitmap)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixture", type=Path)
    parser.add_argument("audit_dir", type=Path, help="before, after, and calibre EPUB and report directories")
    parser.add_argument("report", type=Path)
    args = parser.parse_args()
    signature = source_bitmap(args.fixture)
    with args.report.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("output", "width", "height", "rgba_sha256", "format", "exact_pixels",
                         "epubcheck_version", "fatals", "errors", "warnings", "codes"))
        for label in ("before", "after", "calibre"):
            directory = args.audit_dir / label
            with ZipFile(directory / f"{args.fixture.stem}.epub") as epub:
                # The fixture artwork is the only PNG or BMP in these renditions.
                [name] = [name for name in epub.namelist() if name.endswith((".png", ".bmp"))]
                size, pixels, image_format = image_signature(epub.read(name))
            exact_pixels = (size, pixels) == signature[:2]
            report = json.loads((directory / f"{args.fixture.stem}.epub.json").read_text(encoding="utf-8"))
            check = report["checker"]
            counts = [check[name] for name in ("nFatal", "nError", "nWarning")]
            codes = " ".join(sorted({message["ID"] for message in report["messages"]}))
            writer.writerow((label, *size, pixels, image_format, exact_pixels, check["checkerVersion"], *counts, codes))
            if label == "after" and (not exact_pixels or image_format != "PNG" or any(counts)):
                raise ValueError("updated conversion must preserve the pixels in a clean EPUB")


if __name__ == "__main__":
    main()
