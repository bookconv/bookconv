#!/usr/bin/env python3
"""Time Bookconv and Calibre device transfer on the fixed-layout EPUB subset."""
import argparse
import csv
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from run import convert, executable  # noqa: E402


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="directory of verified fixed-layout source EPUBs")
    parser.add_argument("bookconv", type=Path)
    parser.add_argument("scratch", type=Path, help="directory for failed converter logs")
    parser.add_argument("--repeats", type=int, default=3)
    args = parser.parse_args()
    inputs = sorted(args.source.resolve().glob("*.epub"))
    if not inputs or args.repeats < 1:
        parser.error("provide input EPUBs and at least one repeat")
    root = args.scratch.resolve()
    (root / "failures").mkdir(parents=True, exist_ok=True)
    tools = [("bookconv", executable(args.bookconv)), ("calibre-kobo", executable("calibre-debug"))]
    writer = None
    for repeat in range(1, args.repeats + 1):
        for position, source in enumerate(inputs):
            book = {"id": source.stem, "filename": source.name, "bytes": source.stat().st_size, "language": ""}
            order = tools if (position + repeat) % 2 else reversed(tools)
            for name, binary in order:
                with TemporaryDirectory(dir=root) as temporary:
                    row = convert(name, binary, book, source, Path(temporary), root, repeat, position,
                                  timeout=90, kepub_export=True)
                if writer is None:
                    writer = csv.DictWriter(sys.stdout, fieldnames=row.keys(), lineterminator="\n")
                    writer.writeheader()
                writer.writerow(row)
                sys.stdout.flush()


if __name__ == "__main__":
    main()
