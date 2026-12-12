#!/usr/bin/env python3
"""Fetch both published Kindle editions for each pinned Gutenberg title."""

import argparse
import csv
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from fetch import CORPUS, matches, read_manifest, sha256

MIRRORS = (
    "https://mirror.cs.odu.edu/gutenberg-epub",
    "https://gutenberg.pglaf.org/cache/epub",
)
EDITIONS = {"legacy": "images.mobi", "kf8": "images-kf8.mobi"}
FIELDS = ("id", "edition", "filename", "url", "bytes", "sha256", "status")


def fetch(pair, directory, pinned):
    book_id, edition = pair
    filename = f"pg{book_id}-{EDITIONS[edition]}"
    path = directory / filename
    row = dict(id=book_id, edition=edition, filename=filename, url="", bytes="", sha256="", status="")
    expected = pinned.get(pair)
    if expected and matches(path, expected):
        return expected

    relative = f"{book_id}/{filename}"
    urls = [f"{mirror}/{relative}" for mirror in MIRRORS]
    if expected:
        urls = list(dict.fromkeys([expected["url"], *urls]))
    with tempfile.TemporaryDirectory(dir=directory) as scratch:
        partial = Path(scratch) / filename
        for url in urls:
            result = subprocess.run(
                ["curl", "--fail", "--silent", "--show-error", "--location",
                 "--retry", "1", "--connect-timeout", "8", "--max-time", "40",
                 "--output", str(partial), url],
                capture_output=True,
            )
            if result.returncode:
                row.update(url=url, status=f"download_error_{result.returncode}")
                continue
            with partial.open("rb") as stream:
                header = stream.read(68)
            if header[60:68] != b"BOOKMOBI":
                row.update(url=url, status="not_mobi")
                continue
            row.update(url=url, bytes=partial.stat().st_size, sha256=sha256(partial), status="ok")
            if expected and not matches(partial, expected):
                row["status"] = "checksum_mismatch"
                continue
            partial.replace(path)
            return row
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path, help="new CSV path for downloaded files")
    parser.add_argument("--books-dir", type=Path, default=CORPUS / "kindle")
    parser.add_argument("--expect", type=Path, help="verify against a previous run's successful downloads")
    parser.add_argument("--workers", type=int, default=6)
    args = parser.parse_args()
    books = read_manifest()
    pinned = {}
    if args.expect:
        with args.expect.open(newline="", encoding="utf-8") as stream:
            pinned = {(row["id"], row["edition"]): row for row in csv.DictReader(stream)
                      if row["status"] == "ok"}
    pairs = [(book["id"], edition) for book in books for edition in EDITIONS]
    args.books_dir.mkdir(parents=True, exist_ok=True)
    failures = 0
    with args.manifest.open("x", newline="", encoding="utf-8") as stream:
        writer = csv.DictWriter(stream, fieldnames=FIELDS, lineterminator="\n")
        writer.writeheader()
        with ThreadPoolExecutor(max_workers=args.workers) as pool:
            for i, row in enumerate(pool.map(lambda pair: fetch(pair, args.books_dir, pinned), pairs), 1):
                writer.writerow(row)
                stream.flush()
                if row["status"] != "ok":
                    failures += 1
                    print(f"{row['filename']}: {row['status']} ({row['url']})", flush=True)
                if i % 25 == 0 or i == len(pairs):
                    print(f"{i}/{len(pairs)} attempted, {failures} unavailable", flush=True)
    return int(failures != 0)


if __name__ == "__main__":
    raise SystemExit(main())
