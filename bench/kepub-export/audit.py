#!/usr/bin/env python3
"""Compare EPUB text, package, navigation, images and EPUBCheck results with KEPUB output."""

import argparse
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
import csv
from functools import partial
import json
from pathlib import Path
import re
import sys
from xml.etree import ElementTree as ET
from zipfile import ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from fidelity import archive_path, epub_content
from run import ROOT, read_manifest

TOOLS = ("bookconv", "calibre-kobo", "calibre")
# Match the Bookconv writer's generated markup. This audit covers the pinned UTF-8
# corpus. The authored Rust fixture separately covers prefixed XHTML and UTF-16.
WRAPPER = re.compile(rb'(<div id="book-columns"><div id="book-inner">)(.*)(</div></div>)(?=</body>)', re.S)
SPAN = re.compile(rb'<span class="koboSpan" id="kobo\.\d+\.\d+">(.*?)</span>', re.S)
STYLE = re.compile(rb'<style type="text/css">(?:#book-inner \{ margin-top: 0; margin-bottom: 0; \}|'
                   rb'\.koboSpan \{ -webkit-text-combine: inherit; \})</style>')


def bookconv_xhtml(source, result, reading_paths):
    exact, annotated, locations = 0, 0, 0
    for path in reading_paths:
        original = source.read(path)
        output = result.read(path)
        if output != original:
            wrapper = WRAPPER.search(output)
            if wrapper:
                annotated += 1
                inner, count = SPAN.subn(rb"\1", wrapper[2])
                locations += count
                output = STYLE.sub(b"", output[:wrapper.start()]) + inner + output[wrapper.end():]
        exact += output == original
    return exact, annotated, locations



def resources(book):
    container = ET.fromstring(book.read("META-INF/container.xml"))
    package_path = container.find(".//{*}rootfile").attrib["full-path"]
    package = ET.fromstring(book.read(package_path))
    manifest = {item.attrib["id"]: item.attrib for item in package.findall("./{*}manifest/{*}item")}
    reading_paths = {
        archive_path(package_path, manifest[item.attrib["idref"]]["href"])
        for item in package.findall("./{*}spine/{*}itemref")
        if manifest[item.attrib["idref"]]["media-type"] in ("application/xhtml+xml", "text/html")
    }
    toc_paths = {
        archive_path(package_path, item["href"]) for item in manifest.values()
        if "nav" in item.get("properties", "").split()
        or item["media-type"] == "application/x-dtbncx+xml"
    }
    return package_path, reading_paths, toc_paths


def check_report(path):
    if not path:
        return None, None
    messages = json.loads(path.read_text(encoding="utf-8"))["messages"]
    errors = Counter((message["ID"], message["message"]) for message in messages
                     if message["severity"] in ("ERROR", "FATAL"))
    warnings = sum(message["severity"] == "WARNING" for message in messages)
    return errors, warnings


def score(item, *, books_dir, outputs, source_reports, output_reports):
    source_path = books_dir / item["filename"]
    name = item["id"] + ".kepub.epub"
    words, images = epub_content(source_path)
    source_errors, _ = check_report(source_reports / (source_path.name + ".json") if source_reports else None)
    rows = []
    with ZipFile(source_path) as source:
        package_path, reading_paths, toc_paths = resources(source)
        assets = {path for path in source.namelist() if not path.endswith("/")} - reading_paths - {"mimetype"}
        for tool in TOOLS:
            path = outputs / tool / "1" / name
            result_words, result_images = epub_content(path)
            errors, warnings = check_report(output_reports / tool / (name + ".json") if output_reports else None)
            with ZipFile(path) as result:
                members = set(result.namelist())
                same = {member for member in assets if member in members
                        and source.read(member) == result.read(member)}
                result_package = resources(result)[0]
                package_match = source.read(package_path) == result.read(result_package)
                toc_match = bool(toc_paths) and all(
                    member in members and result.read(member) == source.read(member)
                    for member in toc_paths
                )
                exact_xhtml, annotated, locations = (
                    bookconv_xhtml(source, result, reading_paths) if tool == "bookconv"
                    else (None, None, None)
                )
            rows.append(dict(id=item["id"], tool=tool, exact_words=int(words == result_words),
                             source_words=len(words), output_words=len(result_words),
                             source_images=len(images), retained_images=len(images & result_images),
                             exact_package=int(package_match), exact_toc=int(toc_match),
                             unchanged_nonreading_members=len(same), source_nonreading_members=len(assets),
                             source_reading_xhtml=len(reading_paths), exact_reading_xhtml=exact_xhtml,
                             annotated_reading_xhtml=annotated, kobo_locations=locations,
                             epubcheck_errors=None if errors is None else sum(errors.values()),
                             epubcheck_warnings=warnings,
                             new_errors=None if source_errors is None or errors is None
                             else sum((errors - source_errors).values())))
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--books-dir", type=Path, default=ROOT / "corpus/books")
    parser.add_argument("--outputs", type=Path, required=True, help="benchmark run's outputs directory")
    parser.add_argument("--source-reports", type=Path)
    parser.add_argument("--output-reports", type=Path, help="EPUBCheck reports grouped by tool")
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument("--limit", type=int)
    args = parser.parse_args()
    scorer = partial(score, books_dir=args.books_dir, outputs=args.outputs,
                     source_reports=args.source_reports, output_reports=args.output_reports)
    writer = None
    with ProcessPoolExecutor(max_workers=args.workers) as pool:
        for rows in pool.map(scorer, read_manifest()[:args.limit]):
            if writer is None:
                writer = csv.DictWriter(sys.stdout, fieldnames=list(rows[0]), lineterminator="\n")
                writer.writeheader()
            writer.writerows(rows)


if __name__ == "__main__":
    main()
