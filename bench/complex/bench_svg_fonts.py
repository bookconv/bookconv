#!/usr/bin/env python3
"""Compare two PageMink builds on one or more EPUB → Markdown → EPUB routes."""

import argparse
import csv
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from run import measure

FIELDS = (
    "file", "repeat", "converter", "export_seconds", "import_seconds",
    "export_peak_rss_bytes", "import_peak_rss_bytes", "markdown_asset_bytes", "epub_bytes",
)


def round_trip(binary, source, scratch):
    md, epub = scratch / "book.md", scratch / "book.epub"
    measurements = []
    for name, src, output in (("export", source, md), ("import", md, epub)):
        log = scratch / (name + ".log")
        code, elapsed, rss, timed_out = measure(
            [str(binary), "convert", str(src), str(output)], log, timeout=60,
        )
        if code or timed_out:
            raise RuntimeError(f"{binary} failed for {source.name}\n{log.read_text()}")
        measurements.append((round(elapsed, 7), rss))
    assets = sum(file.stat().st_size for file in (scratch / "book_images").glob("*") if file.is_file())
    return (measurements[0][0], measurements[1][0], measurements[0][1], measurements[1][1],
            assets, epub.stat().st_size)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("epubs", type=Path, nargs="+")
    parser.add_argument("--repeats", type=int, default=25)
    args = parser.parse_args()
    if args.repeats < 1:
        parser.error("--repeats must be positive")
    builds = [("baseline", args.baseline.resolve()), ("candidate", args.candidate.resolve())]
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(FIELDS)
    for source in args.epubs:
        source = source.resolve()
        for _, binary in builds:
            with TemporaryDirectory() as scratch:
                round_trip(binary, source, Path(scratch))
        for repeat in range(1, args.repeats + 1):
            for name, binary in builds if repeat % 2 else reversed(builds):
                with TemporaryDirectory() as scratch:
                    writer.writerow((source.name, repeat, name, *round_trip(binary, source, Path(scratch))))


if __name__ == "__main__":
    main()
