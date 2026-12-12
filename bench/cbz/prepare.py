#!/usr/bin/env python3
"""Build deterministic CBZ albums from the pinned Gutenberg EPUBs and an authored fixture."""

import argparse
import csv
from pathlib import Path, PurePosixPath
import sys
from zipfile import ZIP_STORED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from corpus.fetch import matches, read_manifest, sha256

BOOK_IDS = ("34508", "14836", "19163", "39472", "31479", "19868", "33275", "27927")
SUFFIXES = {".jpg", ".jpeg", ".png", ".gif", ".webp"}


def build(path, pages):
    with ZipFile(path, "w") as archive:
        for name, data in pages:
            entry = ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            entry.compress_type = ZIP_STORED
            archive.writestr(entry, data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-dir", type=Path, default=ROOT / "corpus/books")
    parser.add_argument("--output-dir", type=Path, default=ROOT / "corpus/cbz")
    parser.add_argument("--manifest", type=Path, required=True)
    args = parser.parse_args()
    args.output_dir.mkdir(parents=True, exist_ok=True)
    sources = {row["id"]: row for row in read_manifest()}
    rows = []

    def record(path, language):
        rows.append((path.stem, path.name, language, path.stat().st_size, sha256(path)))

    fixture = ROOT / "tests/fixtures/cbz"
    target = args.output_dir / "night-signals.cbz"
    build(target, [(name, (fixture / name).read_bytes())
                   for name in ("page10.png", "ComicInfo.xml", "page2.png", "page1.png")])
    record(target, "en")

    for book_id in BOOK_IDS:
        row = sources[book_id]
        source = args.source_dir / row["filename"]
        if not matches(source, row):
            parser.error(f"missing or changed source: {source}")
        target = args.output_dir / f"pg{book_id}.cbz"
        with ZipFile(source) as archive:
            image_names = sorted(name for name in archive.namelist()
                                 if PurePosixPath(name).suffix.lower() in SUFFIXES)
            build(target, ((f"{i}{PurePosixPath(name).suffix.lower()}", archive.read(name))
                           for i, name in enumerate(image_names, 1)))
        record(target, row["language"])

    with args.manifest.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("id", "filename", "language", "bytes", "sha256"))
        writer.writerows(rows)


if __name__ == "__main__":
    main()
