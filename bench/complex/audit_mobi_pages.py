#!/usr/bin/env python3
"""Compare legacy MOBI PAGE entries and text positions with the source EPUB."""

import argparse
from contextlib import redirect_stdout
import csv
from hashlib import sha256
import io
from pathlib import Path
import re
import sys
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from audit_azw3_pages import read_page_map, source_pages
from audit_kindle_page_navigation import read_package, resolve

NON_WORD = re.compile(r"[^\w]+", re.UNICODE)
BODY_TYPES = {"application/xhtml+xml", "text/html"}
SKIP = {"script", "style", "template", "head", "iframe", "object", "noscript"}


def text_positions(body):
    """Count letters and digits before each element ID in the chapter."""
    positions = {}
    chunks = []
    length = 0

    def add(text):
        nonlocal length
        if text:
            compact = NON_WORD.sub("", text)
            chunks.append(compact)
            length += len(compact)

    def walk(node):
        if node.tag.rsplit("}", 1)[-1] in SKIP or "hidden" in node.attrib:
            return
        identifier = node.get("id") or node.get("name")
        if identifier:
            positions.setdefault(identifier, length)
        add(node.text)
        for child in node:
            walk(child)
            add(child.tail)

    walk(body)
    return "".join(chunks), positions


def context(text, position):
    if position is None:
        return None
    return text[max(0, position - 24):position], text[position:position + 24]


def source_contexts(source, pages):
    with ZipFile(source) as book:
        package, _, spine = read_package(book)
        offsets = {}
        chunks = []
        start = 0
        for item in spine:
            if item.get("media-type") not in BODY_TYPES:
                continue
            member, _ = resolve(package, item.get("href"))
            body = ET.fromstring(book.read(member)).find("{*}body")
            if body is not None:
                content, ids = text_positions(body)
                offsets[member] = (start, ids)
                chunks.append(content)
                start += len(content)
    reading_order = "".join(chunks)
    points = []
    for index, (label, (path, fragment)) in enumerate(pages, 1):
        if path in offsets:
            start, anchors = offsets[path]
            position = anchors.get(fragment) if fragment else 0
            if position is not None:
                points.append((index, label, context(reading_order, start + position)))
    return points


def native_markup(header):
    with redirect_stdout(io.StringIO()):
        return header.getRawML()


def audit(source, mobi):
    expected = source_pages(source)
    pages, header = read_page_map(mobi)
    labels_match = [label for label, _ in expected] == [label for label, _ in pages]
    if not pages:
        return len(expected), 0, labels_match, 0, 0

    raw = native_markup(header)
    offsets = [offset for _, offset in pages]
    assert offsets == sorted(offsets) and offsets[-1] < len(raw)
    chunks = []
    cursor = 0
    for index, offset in enumerate(offsets, 1):
        chunks.extend((raw[cursor:offset], f'<audit id="audit-{index}"/>'.encode()))
        cursor = offset
    chunks.append(raw[cursor:])
    marked = b"".join(chunks).replace(b"<mbp:pagebreak", b"<mbp-pagebreak")
    body = ET.fromstring(marked).find("{*}body")
    content, anchors = text_positions(body)
    points = source_contexts(source, expected)
    matches = 0
    for index, label, source_context in points:
        if index <= len(pages) and pages[index - 1][0] == label:
            matches += context(content, anchors.get(f"audit-{index}")) == source_context
    return len(expected), len(pages), labels_match, len(points), matches


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("mobi", type=Path, nargs="+")
    parser.add_argument("--kindleunpack", type=Path, required=True)
    args = parser.parse_args()
    sys.path.insert(0, str(args.kindleunpack))
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("source", "source_sha256", "mobi", "source_pages", "native_pages", "ordered_labels_match",
                     "source_text_contexts", "matching_native_text_contexts"))
    digest = sha256(args.source.read_bytes()).hexdigest()
    for mobi in args.mobi:
        writer.writerow((args.source.name, digest, str(mobi), *audit(args.source, mobi)))


if __name__ == "__main__":
    main()
