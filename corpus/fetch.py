#!/usr/bin/env python3
"""Fetch and verify the pinned Project Gutenberg EPUB corpus."""

import argparse
import csv
import hashlib
import re
import shutil
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

CORPUS = Path(__file__).resolve().parent
MANIFEST = CORPUS / "manifest.csv"


def read_manifest():
    with MANIFEST.open(encoding="utf-8", newline="") as stream:
        books = list(csv.DictReader(stream))
    names = set()
    for book in books:
        name = book["filename"]
        if not re.fullmatch(r"[1-9][0-9]*", book["id"]) or name != f"pg{book['id']}.epub" or name in names:
            raise ValueError(f"Invalid or duplicate manifest filename: {name}")
        names.add(name)
    if not books:
        raise ValueError("The corpus manifest is empty")
    return books


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def matches(path, book):
    return (path.is_file() and path.stat().st_size == int(book["bytes"])
            and sha256(path) == book["sha256"])


def download(path, book):
    request = urllib.request.Request(book["url"], headers={"User-Agent": "bookconv-corpus/1.0"})
    # Publish only complete, verified bytes. The temporary directory is on the same filesystem.
    with tempfile.TemporaryDirectory(dir=path.parent) as scratch:
        partial = Path(scratch) / path.name
        with urllib.request.urlopen(request, timeout=30) as response, partial.open("wb") as stream:
            shutil.copyfileobj(response, stream)
        if not matches(partial, book):
            raise ValueError("download differs from pinned size or SHA-256")
        partial.replace(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--books-dir", type=Path, default=CORPUS / "books")
    parser.add_argument("--verify-only", action="store_true", help="check local files without downloading")
    args = parser.parse_args()
    books = read_manifest()
    if not args.verify_only:
        args.books_dir.mkdir(parents=True, exist_ok=True)

    failed = 0
    for book in books:
        path = args.books_dir / book["filename"]
        try:
            if matches(path, book):
                continue
            if args.verify_only:
                raise ValueError("missing or different from pinned size or SHA-256")
            for attempt in range(3):
                try:
                    download(path, book)
                except OSError:
                    if attempt == 2:
                        raise
                    time.sleep(2 ** attempt)
                else:
                    print(f"Downloaded {path.name}", flush=True)
                    time.sleep(1)
                    break
        except (OSError, ValueError) as error:
            print(f"{path.name}: {error}", file=sys.stderr)
            failed += 1
    print(f"Verified {len(books) - failed}/{len(books)} EPUBs")
    return int(failed > 0)


if __name__ == "__main__":
    sys.exit(main())
