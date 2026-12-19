#!/usr/bin/env python3
"""Download the complex-layout corpus listed in manifest.csv and verify every checksum.

usage: python3 bench/complex/fetch.py [--dest corpus/complex]

Nothing here is redistributed by this repository: each file is fetched from
its publisher. A file whose checksum no longer matches is kept but reported,
because three sources (Eloquent JavaScript, both Wikisource exports) are
served from unversioned URLs and can change.
"""
import argparse
import csv
import hashlib
import sys
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--dest", default=str(HERE.parent.parent / "corpus" / "complex"))
    args = parser.parse_args()
    dest = Path(args.dest)
    drifted, failed = [], []
    with open(HERE / "manifest.csv", newline="", encoding="utf-8") as fh:
        rows = list(csv.DictReader(fh))
    for row in rows:
        target = dest / row["kind"] / row["file"]
        target.parent.mkdir(parents=True, exist_ok=True)
        if not target.exists():
            request = urllib.request.Request(row["url"], headers={"User-Agent": "pagemink-bench"})
            try:
                with urllib.request.urlopen(request, timeout=600) as response:
                    target.write_bytes(response.read())
            except Exception as error:  # noqa: BLE001
                failed.append(f"{row['file']}: {error}")
                continue
        digest = hashlib.sha256(target.read_bytes()).hexdigest()
        if digest != row["sha256"]:
            drifted.append(f"{row['file']}: expected {row['sha256'][:16]}, got {digest[:16]}")
    print(f"{len(rows) - len(failed)} of {len(rows)} files present in {dest}")
    for line in drifted:
        print("CHECKSUM DIFFERS", line)
    for line in failed:
        print("DOWNLOAD FAILED", line)
    sys.exit(1 if drifted or failed else 0)


if __name__ == "__main__":
    main()
