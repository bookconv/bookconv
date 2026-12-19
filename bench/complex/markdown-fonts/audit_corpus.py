#!/usr/bin/env python3
"""Check EPUB packages for changes after the Markdown font round trip."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import csv
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from zipfile import ZipFile


def entries(path):
    with ZipFile(path) as archive:
        package = {}
        for name in archive.namelist():
            data = archive.read(name)
            if name.endswith(".opf"):
                data = re.sub(rb'(<meta property="dcterms:modified">)[^<]+',
                              rb'\1normalized', data)
            package[name] = data
        return package


def roundtrip(binary, source, directory):
    markdown = directory / "book.md"
    epub = directory / "book.epub"
    subprocess.run([binary, "convert", source, markdown], check=True, capture_output=True)
    subprocess.run([binary, "convert", markdown, epub], check=True, capture_output=True)
    return epub


def audit(args, source):
    with TemporaryDirectory() as temp:
        work = Path(temp)
        old = work / "old"
        old.mkdir()
        current = roundtrip(args.pagemink, source, work)
        previous = roundtrip(args.prior, source, old)
        if entries(previous) == entries(current):
            return source.name, "identical", "", ""
        check = subprocess.run(["java", "-jar", args.epubcheck, current],
                               capture_output=True, text=True)
        diagnostics = check.stdout + check.stderr
        counts = re.search(r"Messages: (\d+) fatals / (\d+) errors / (\d+) warnings", diagnostics)
        if not counts:
            raise RuntimeError(diagnostics)
        fatal, error, warning = map(int, counts.groups())
        return source.name, "changed", fatal + error, warning


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pagemink", type=Path)
    parser.add_argument("prior", type=Path)
    parser.add_argument("epubcheck", type=Path)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("--workers", type=int, default=4)
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("input", "package", "epubcheck_errors", "epubcheck_warnings"))
    with ThreadPoolExecutor(args.workers) as pool:
        writer.writerows(pool.map(lambda source: audit(args, source),
                                  sorted(args.corpus.glob("*.epub"))))
