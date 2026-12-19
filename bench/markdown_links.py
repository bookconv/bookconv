#!/usr/bin/env python3
"""Compare resolution of chapter fragment links in two PageMink EPUB output sets."""

import argparse
import csv
import posixpath
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urlsplit
from zipfile import ZipFile

class Chapter(HTMLParser):
    def __init__(self, html):
        super().__init__()
        self.ids = set()
        self.links = []
        self.feed(html)
        self.close()

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if attrs.get("id"):
            self.ids.add(attrs["id"])
        if tag == "a" and attrs.get("href"):
            self.links.append(attrs["href"])


def audit(path):
    with ZipFile(path) as archive:
        pages = {
            name: Chapter(archive.read(name).decode("utf-8"))
            for name in archive.namelist()
            if name.startswith("OEBPS/ch") and name.endswith(".xhtml")
        }
    if not pages:
        raise ValueError(f"No chapter XHTML found in {path}")
    links = broken = 0
    for name, page in pages.items():
        for href in page.links:
            uri = urlsplit(href)
            if uri.scheme or uri.netloc or not uri.fragment:
                continue
            links += 1
            target = name
            if uri.path:
                target = posixpath.normpath(posixpath.join(posixpath.dirname(name), unquote(uri.path)))
            broken += target not in pages or unquote(uri.fragment) not in pages[target].ids
    return links, broken


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("report", type=Path)
    args = parser.parse_args()
    names = sorted(path.name for path in args.after.glob("*.epub"))
    if not names or set(names) != {path.name for path in args.before.glob("*.epub")}:
        parser.error("Both directories must contain matching sets of EPUB filenames.")
    rows = [(name, *audit(args.before / name), *audit(args.after / name)) for name in names]
    with args.report.open("w", newline="", encoding="utf-8") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("input", "before_links", "before_broken", "after_links", "after_broken"))
        writer.writerows(rows)
    before, before_broken, after, after_broken = map(sum, zip(*(row[1:] for row in rows)))
    print(f"{len(rows)} books. Broken chapter fragment links: {before_broken}/{before} before, {after_broken}/{after} after.")


if __name__ == "__main__":
    main()
