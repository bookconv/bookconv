#!/usr/bin/env python3
"""Compare EPUB page navigation with the page list in the original EPUB."""

import argparse
from collections import Counter
import csv
from pathlib import Path
import posixpath
import sys
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree
from zipfile import ZipFile

OPS = "{http://www.idpf.org/2007/ops}"


def tokens(element, attribute):
    return element.get(attribute, "").split()


def resolve(member, href):
    parsed = urlsplit(href)
    if parsed.scheme or parsed.netloc:
        return None, ""
    path = unquote(parsed.path)
    destination = posixpath.normpath(posixpath.join(posixpath.dirname(member), path)) if path else member
    return destination, unquote(parsed.fragment)


def read_package(book):
    container = ElementTree.fromstring(book.read("META-INF/container.xml"))
    path = container.find(".//{*}rootfile").get("full-path")
    opf = ElementTree.fromstring(book.read(path))
    manifest = {item.get("id"): item for item in opf.find("{*}manifest")}
    spine = [manifest[item.get("idref")] for item in opf.find("{*}spine")]
    return path, manifest, spine


def normalized(text):
    return " ".join(text.split())


def source_pages(path):
    with ZipFile(path) as book:
        opf, _, spine = read_package(book)
        pages = []
        for item in spine:
            if item.get("media-type") != "application/xhtml+xml":
                continue
            member, _ = resolve(opf, item.get("href"))
            body = ElementTree.fromstring(book.read(member)).find("{*}body")
            for node in body.iter():
                if "pagebreak" in tokens(node, OPS + "type") or "doc-pagebreak" in tokens(node, "role"):
                    label = (normalized(node.get("aria-label", "")) or normalized(node.get("title", ""))
                             or normalized("".join(node.itertext())))
                    if label and node.get("id"):
                        pages.append((label, node.get("id")))
        return pages


def output_pages(path):
    with ZipFile(path) as book:
        opf, manifest, spine = read_package(book)
        nav = next((item for item in manifest.values() if "nav" in tokens(item, "properties")), None)
        if nav is None:
            return [], 0
        member, _ = resolve(opf, nav.get("href"))
        doc = ElementTree.fromstring(book.read(member))
        targets = {resolve(opf, item.get("href"))[0] for item in spine}
        ids = {}
        pages, resolving = [], 0
        for section in doc.iter():
            if "page-list" not in tokens(section, OPS + "type"):
                continue
            for anchor in section.findall(".//{*}a"):
                label = normalized("".join(anchor.itertext()))
                target, fragment = resolve(member, anchor.get("href", ""))
                if target in targets and target in book.NameToInfo:
                    if not fragment:
                        resolving += 1
                        pages.append((label, fragment))
                        continue
                    if target not in ids:
                        body = ElementTree.fromstring(book.read(target)).find("{*}body")
                        ids[target] = {node.get("id") for node in body.iter()}
                    if fragment in ids[target]:
                        resolving += 1
                        pages.append((label, fragment))
                        continue
                pages.append((label, None))
        return pages, resolving


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source_epub", type=Path)
    parser.add_argument("output_epubs", nargs="+", type=Path)
    args = parser.parse_args()
    expected, resolved = output_pages(args.source_epub)
    if not expected:
        expected = source_pages(args.source_epub)
    elif resolved != len(expected):
        parser.error("source EPUB page list has unresolved destinations")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("file", "source_pages", "emitted_links", "resolving_links", "matching_labels_and_ids", "exact_order"))
    for path in args.output_epubs:
        rebuilt, resolved = output_pages(path)
        matches = (Counter(expected) & Counter(rebuilt)).total()
        writer.writerow((path.name, len(expected), len(rebuilt), resolved, matches, expected == rebuilt))


if __name__ == "__main__":
    main()
