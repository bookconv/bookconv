#!/usr/bin/env python3
"""Validate HTMLZ conversions and measure retention of visible text and referenced images."""

import argparse
from collections import Counter, deque
from concurrent.futures import ThreadPoolExecutor
import csv
from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile

BENCH = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BENCH))
from fidelity import archive_path, epub_content, image_hashes, load_html, phrases, visible_text, words
from run import matches

MESSAGES = re.compile(r"Messages: (\d+) fatals? / (\d+) errors? / (\d+) warnings?")


def html_content(source):
    text, images = [], set()
    with ZipFile(source) as archive:
        members = set(archive.namelist())
        queue = deque(["index.html"])
        seen = {"index.html"}
        while queue:
            page = queue.popleft()
            document = load_html(archive.read(page))
            text.append(visible_text(document))
            for link in document.xpath("//a[@href]/@href"):
                url = urlsplit(link)
                if url.scheme or url.netloc or not url.path.lower().endswith((".html", ".htm", ".xhtml")):
                    continue
                target = archive_path(page, link)
                if target in members and target not in seen:
                    seen.add(target)
                    queue.append(target)
            for link in document.xpath("//img[@src]/@src"):
                url = urlsplit(link)
                if not (url.scheme or url.netloc):
                    target = archive_path(page, link)
                    if target in members:
                        images.add(target)
        if "metadata.opf" in members:
            opf = ET.fromstring(archive.read("metadata.opf"))
            cover = opf.find(".//{*}reference[@type='cover']")
            if cover is not None and cover.get("href") in members:
                images.add(cover.get("href"))
        return words(" ".join(text)), image_hashes(archive.read(path) for path in images)


def audit(executable, tool, book, books_dir, output, epubcheck):
    source = books_dir / book["filename"]
    output = output / tool
    stem = book["id"]
    converted = output / (stem + ".epub")
    args = [str(source), str(converted)]
    args = ["convert", *args] if tool == "pagemink" else [*args, "--epub-version", "3", "--no-default-epub-cover"]
    with (output / f"{stem}.convert.log").open("wb") as log:
        subprocess.run([executable, *args], stdout=log, stderr=subprocess.STDOUT, check=True, timeout=120)
    check = subprocess.run(["java", "-jar", str(epubcheck), str(converted)], text=True,
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=120)
    (output / f"{stem}.check.log").write_text(check.stdout, encoding="utf-8")
    counts = MESSAGES.search(check.stdout)
    if counts is None:
        raise ValueError(f"EPUBCheck returned no result for {converted}")
    before, images = html_content(source)
    after, emitted = epub_content(converted)
    expected = phrases(before)
    return (stem, tool, *counts.groups(), len(before), sum((Counter(before) & Counter(after)).values()),
            expected.total(), (expected & phrases(after)).total(), len(images), len(images & emitted),
            before == after)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pagemink", default=str(BENCH.parent / "target" / "release" / "pagemink"))
    parser.add_argument("--calibre", default="ebook-convert")
    parser.add_argument("--epubcheck", type=Path, required=True)
    parser.add_argument("--books-dir", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    args = parser.parse_args()
    with Path(__file__).with_name("inputs.csv").open(encoding="utf-8", newline="") as stream:
        books = list(csv.DictReader(stream))
    for book in books:
        if not matches(args.books_dir / book["filename"], book):
            raise ValueError(f"Missing or changed input: {book['filename']}")
    args.out_dir.mkdir(parents=True)
    tools = {"pagemink": args.pagemink, "calibre": args.calibre}
    for tool in tools:
        (args.out_dir / tool).mkdir()

    def check(task):
        tool, book = task
        return audit(tools[tool], tool, book, args.books_dir, args.out_dir, args.epubcheck)

    with (args.out_dir / "audit.csv").open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("input", "converter", "fatals", "errors", "warnings", "source_tokens",
                         "matched_tokens", "source_five_token_phrases", "matched_five_token_phrases",
                         "source_unique_images", "identical_images", "identical_token_sequence"))
        with ThreadPoolExecutor(max_workers=3) as pool:
            for row in pool.map(check, [(tool, book) for tool in tools for book in books]):
                writer.writerow(row)
                stream.flush()


if __name__ == "__main__":
    main()
