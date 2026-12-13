#!/usr/bin/env python3
"""Compare native AZW3 page maps with their source EPUB page lists."""

import argparse
from contextlib import redirect_stdout
import csv
import hashlib
import html
import io
import json
from pathlib import Path
import re
import struct
import sys
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from audit_kindle_page_navigation import OPS, normalized, read_package, resolve, tokens

START_TAG = re.compile(br"""<[\w:.-]+(?:[^>"']|"[^"]*"|'[^']*')*>""")
ANCHOR = re.compile(br"""\s(?:xml:id|id|name)\s*=\s*(?:"([^"]*)"|'([^']*)')""")


def source_pages(path):
    with ZipFile(path) as book:
        opf, manifest, _ = read_package(book)
        nav = next((item for item in manifest.values() if "nav" in tokens(item, "properties")), None)
        if nav is not None:
            member, _ = resolve(opf, nav.get("href"))
            document = ET.fromstring(book.read(member))
            links = [
                (normalized("".join(a.itertext())), resolve(member, a.get("href")))
                for node in document.iter()
                if "page-list" in tokens(node, OPS + "type")
                for a in node.findall(".//{*}a[@href]")
            ]
            if links:
                return links
        package = ET.fromstring(book.read(opf))
        ncx = manifest.get(package.find("{*}spine").get("toc"))
        if ncx is None:
            return []
        member, _ = resolve(opf, ncx.get("href"))
        document = ET.fromstring(book.read(member))
        return [
            (normalized(node.findtext("{*}navLabel/{*}text", "")),
             resolve(member, node.find("{*}content").get("src")))
            for node in document.findall("{*}pageList/{*}pageTarget")
            if node.find("{*}content[@src]") is not None
        ]


def page_record(path):
    data = path.read_bytes()
    count, = struct.unpack_from(">H", data, 76)
    offsets = [struct.unpack_from(">I", data, 78 + i * 8)[0] for i in range(count)]
    return next((data[start:end] for start, end in zip(offsets, offsets[1:] + [len(data)])
                 if data[start:start + 4] == b"PAGE"), None)


def read_page_map(path):
    from lib.mobi_header import MobiHeader
    from lib.mobi_pagemap import PageMapProcessor
    from lib.mobi_sectioner import Sectionizer

    record = page_record(path)
    if record is None:
        return [], None
    with redirect_stdout(io.StringIO()):
        sections = Sectionizer(str(path))
        header = MobiHeader(sections, 0)
        pages = PageMapProcessor(header, record)
    names = pages.getNames()
    if pages.pmstr.startswith(b"{") and json.loads(pages.pmstr).get("labelEncoding") == "xml-entities":
        names = [html.unescape(name) for name in names]
    return list(zip(names, pages.getOffsets())), header


def native_pages(path):
    from lib.mobi_k8proc import K8Processor

    pages, header = read_page_map(path)
    if header is None:
        return [], None
    with redirect_stdout(io.StringIO()):
        parts = K8Processor(header, header.sect, None)
        parts.buildParts(header.getRawML())
    return pages, parts


def target_matches(raw, offset, fragment, number):
    if not 0 <= offset < len(raw):
        return False
    if not fragment:
        opening = raw.rfind(b"<body", 0, offset)
        body = START_TAG.match(raw, opening) if opening >= 0 else None
        return body is not None and body.end() == offset
    if fragment.startswith("epubcfi("):
        fragment = f"bookconv-page-{number}"
    tag = START_TAG.match(raw, offset)
    if not tag:
        return False
    return any(
        html.unescape((double or single).decode()) == fragment
        for double, single in ANCHOR.findall(tag[0])
    )


def audit(source, azw3):
    expected = source_pages(source)
    pages, parts = native_pages(azw3)
    labels_match = [label for label, _ in expected] == [label for label, _ in pages]
    matched = 0
    for number, ((label, (_, fragment)), (native, position)) in enumerate(zip(expected, pages), 1):
        if label != native:
            continue
        _, chapter, start, _ = parts.getFileInfo(position)
        if chapter is not None:
            matched += target_matches(parts.getPart(chapter), position - start, fragment, number)
    return len(expected), len(pages), labels_match, matched


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("azw3", type=Path, nargs="+")
    parser.add_argument("--kindleunpack", type=Path, required=True)
    args = parser.parse_args()
    sys.path.insert(0, str(args.kindleunpack))
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("source", "source_sha256", "azw3", "source_pages", "native_pages",
                     "ordered_labels_match", "matching_native_offsets"))
    digest = hashlib.sha256(args.source.read_bytes()).hexdigest()
    for azw3 in args.azw3:
        writer.writerow((args.source.name, digest, str(azw3), *audit(args.source, azw3)))


if __name__ == "__main__":
    main()
