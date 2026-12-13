#!/usr/bin/env python3
"""Check KindleGen fixture page lists against their binary PAGE records."""

import argparse
import csv
from hashlib import sha256
import json
from pathlib import Path
import struct
import sys
from xml.etree import ElementTree
from zipfile import ZipFile

from audit_kindle_page_navigation import OPS, normalized, read_package, resolve, tokens

FIXTURES = ("sample-multimedia", "sample-unicode-huffdic", "sample-unicode-uncompressed")


def records(data):
    count, = struct.unpack_from(">H", data, 76)
    offsets = [struct.unpack_from(">I", data, 78 + index * 8)[0] for index in range(count)]
    return offsets + [len(data)]


def legacy_edition(data, offsets, boundary):
    count = len(offsets) - 1
    padding = data[78 + 8 * count:offsets[0]]
    first = 78 + 8 * boundary + len(padding)
    headers = b"".join(
        struct.pack(">I", first + offsets[i] - offsets[0]) + data[82 + 8 * i:86 + 8 * i]
        for i in range(boundary)
    )
    return data[:76] + struct.pack(">H", boundary) + headers + padding + data[offsets[0]:offsets[boundary]]


def prepare(samples, inputs):
    inputs.mkdir(parents=True, exist_ok=True)
    for name in FIXTURES:
        original = (samples / f"{name}.mobi").read_bytes()
        offsets = records(original)
        boundary = next(i for i, offset in enumerate(offsets[:-1]) if original[offset:offset + 8] == b"BOUNDARY")
        (inputs / f"{name}-combo.mobi").write_bytes(original)
        (inputs / f"{name}-legacy.mobi").write_bytes(legacy_edition(original, offsets, boundary))


def expected_page(data):
    offsets = records(data)
    for start, end in reversed(list(zip(offsets, offsets[1:]))):
        if data[start:start + 4] != b"PAGE":
            continue
        revision_length, = struct.unpack_from(">I", data, start + 16)
        payload = start + 20 + revision_length
        length, count, width = struct.unpack_from(">HHH", data, payload + 2)
        metadata = json.loads(data[payload + 8:payload + 8 + length])
        assert metadata["pageMap"] == "(1,a,1)" and count == 1 and width == 16
        at = payload + 8 + length
        assert at + 2 <= end
        return "1", struct.unpack_from(">H", data, at)[0]
    raise ValueError("No PAGE record found")


def audit(path, expected):
    with ZipFile(path) as book:
        opf, manifest, spine = read_package(book)
        nav = next(item for item in manifest.values() if "nav" in tokens(item, "properties"))
        member, _ = resolve(opf, nav.get("href"))
        doc = ElementTree.fromstring(book.read(member))
        links = [a for section in doc.iter() if "page-list" in tokens(section, OPS + "type")
                 for a in section.findall(".//{*}a")]
        chapters = {resolve(opf, item.get("href"))[0] for item in spine}
        matching, at_first_heading = 0, 0
        for link in links:
            if normalized("".join(link.itertext())) != expected:
                continue
            chapter, fragment = resolve(member, link.get("href", ""))
            if chapter not in chapters or not fragment:
                continue
            body = ElementTree.fromstring(book.read(chapter)).find("{*}body")
            nodes = list(body.iter())
            marker = next((node for node in nodes if node.get("id") == fragment), None)
            if marker is None:
                continue
            matching += 1
            heading = next((node for node in nodes if node.tag.endswith("}h1")), None)
            if heading is None:
                continue
            body_children = list(body)
            immediately_before = any(
                previous is marker and following is heading
                for previous, following in zip(body_children, body_children[1:])
            )
            if marker in heading or immediately_before:
                at_first_heading += 1
        return len(links), matching, at_first_heading


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", type=Path)
    parser.add_argument("outputs", type=Path, nargs="*")
    parser.add_argument("--prepare-from", type=Path)
    args = parser.parse_args()
    if args.prepare_from:
        prepare(args.prepare_from, args.inputs)
    if not args.outputs:
        return
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("input", "sha256", "page_label", "raw_offset", "converter", "emitted_links",
                     "matching_resolving_links", "links_at_first_heading"))
    for source in sorted(args.inputs.iterdir()):
        data = source.read_bytes()
        expected, offset = expected_page(data)
        for output in args.outputs:
            epub = output / f"{source.stem}.epub"
            writer.writerow((source.name, sha256(data).hexdigest(), expected, offset, output.name,
                             *audit(epub, expected)))


if __name__ == "__main__":
    main()
