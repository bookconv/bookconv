#!/usr/bin/env python3
"""Compare TXT exports to the body text of all 300 pinned EPUBs."""

import argparse
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
import csv
from pathlib import Path
import sys

BENCH = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BENCH))
from fidelity import epub_content, phrases, words
from run import matches, read_manifest


def audit(work):
    book, books, outputs = work
    epub = books / book["filename"]
    if not matches(epub, book):
        raise ValueError(f"Missing or changed source EPUB: {epub}")
    reference, _ = epub_content(epub)
    reference_words = Counter(reference)
    reference_phrases = phrases(reference)
    count_phrases = sum(reference_phrases.values())
    rows = []
    for tool, folder in outputs:
        output = folder / (epub.stem + ".txt")
        if not output.is_file() or output.stat().st_size == 0:
            rows.append((book["id"], tool, len(reference), count_phrases, "", "", "", "", "missing"))
            continue
        exported = words(output.read_text(encoding="utf-8"))
        matched_words = sum((reference_words & Counter(exported)).values())
        matched_phrases = sum((reference_phrases & phrases(exported)).values())
        rows.append((book["id"], tool, len(reference), count_phrases, len(exported),
                     matched_words, matched_phrases, reference == exported, "ok"))
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("books", type=Path, help="directory with the pinned EPUB files")
    parser.add_argument("report", type=Path, help="path to the per-book CSV")
    parser.add_argument("--output", nargs=2, action="append", metavar=("TOOL", "DIRECTORY"), required=True)
    parser.add_argument("--jobs", type=int, default=1)
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    if len({tool for tool, _ in args.output}) != len(args.output):
        parser.error("Each tool label must be unique")

    outputs = [(tool, Path(folder)) for tool, folder in args.output]
    work = [(book, args.books, outputs) for book in read_manifest()]
    with ProcessPoolExecutor(max_workers=args.jobs) as pool, args.report.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("id", "tool", "reference_tokens", "reference_five_token_phrases", "output_tokens",
                         "matched_tokens", "matched_five_token_phrases", "exact_word_sequence", "status"))
        for rows in pool.map(audit, work):
            writer.writerows(rows)


if __name__ == "__main__":
    main()
