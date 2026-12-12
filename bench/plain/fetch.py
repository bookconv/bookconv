#!/usr/bin/env python3
"""Restore the pinned Project Gutenberg UTF-8 TXT editions for the plain-text benchmark."""

import argparse
import csv
import sys
from pathlib import Path
from urllib.request import urlopen

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from corpus.fetch import matches, sha256

MANIFEST = Path(__file__).with_name("txt-inputs.csv")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out-dir", type=Path, default=ROOT / "corpus/plain")
    args = parser.parse_args()
    args.out_dir.mkdir(parents=True, exist_ok=True)
    with MANIFEST.open(encoding="utf-8", newline="") as stream:
        for row in csv.DictReader(stream):
            target = args.out_dir / row["filename"]
            if matches(target, row):
                continue
            with urlopen(row["url"], timeout=30) as response:
                data = response.read(int(row["bytes"]) + 1)
            temporary = target.with_suffix(".download")
            temporary.write_bytes(data)
            if len(data) != int(row["bytes"]) or sha256(temporary) != row["sha256"]:
                temporary.unlink()
                raise ValueError(f"Project Gutenberg edition changed: {target.name}")
            temporary.replace(target)
            print(target.name)


if __name__ == "__main__":
    main()
