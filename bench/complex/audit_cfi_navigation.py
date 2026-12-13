#!/usr/bin/env python3
"""Compare source CFI print-page positions with EPUB anchors after conversion."""

import argparse
import csv
from collections import defaultdict, deque
from pathlib import Path
import re
import sys
import xml.etree.ElementTree as ET
from zipfile import ZipFile

from audit_page_navigation import OPS, resolve, tag, text

STEP = re.compile(r'/(\d+)(?:\[((?:\^.|[^\]^])*)\])?')
POINT = re.compile(r'/(\d+)(?::(\d+)(?:\[(?:\^.|[^\]^])*\])?)?')


def epub_pages(book):
    def xml(member):
        return ET.fromstring(book.read(member))

    package = next(n.get('full-path') for n in xml('META-INF/container.xml').iter() if tag(n) == 'rootfile')
    opf = xml(package)
    manifest = {n.get('id'): n for n in opf.find('{*}manifest')}
    nav = next(n for n in manifest.values() if 'nav' in n.get('properties', '').split())
    path, _ = resolve(package, nav.get('href'))
    lists = (n for n in xml(path).iter() if tag(n) == 'nav' and 'page-list' in n.get(OPS + 'type', '').split())
    pages = [(text(link), resolve(path, link.get('href'))) for page_list in lists
             for link in page_list.findall('.//{*}a[@href]')]
    return package, opf, manifest, pages


def follow(node, path):
    while path and (step := STEP.match(path)):
        index = int(step[1])
        if index % 2 or not 2 <= index <= 2 * len(node):
            break
        node = node[index // 2 - 1]
        if step[2] is not None:
            assert re.sub(r'\^(.)', r'\1', step[2]) == node.get('id')
        path = path[step.end():]
    return node, path


def marker_context(before, after):
    # Keep a single space wherever either side had a whitespace run.
    return tuple(re.sub(r'\s+', ' ', value) for value in (before, after))


def source_points(path):
    with ZipFile(path) as book:
        package, opf, manifest, pages = epub_pages(book)
        for label, target in pages:
            if target is None:
                continue
            member, fragment = target
            if member != package or not fragment.startswith('epubcfi('):
                continue
            package_steps, content = fragment.removeprefix('epubcfi(').removesuffix(')').split('!', 1)
            itemref, remaining = follow(opf, package_steps)
            assert not remaining and tag(itemref) == 'itemref'
            member, _ = resolve(package, manifest[itemref.get('idref')].get('href'))
            node, terminal = follow(ET.fromstring(book.read(member)), content)
            point = POINT.fullmatch(terminal)
            assert point and int(point[1]) % 2
            slot = int(point[1]) - 1
            parts = [node.text or '']
            for child in node:
                parts.extend((''.join(child.itertext()), child.tail or ''))
            chars = parts[slot].encode('utf-16-le')
            boundary = 2 * int(point[2] or 0)
            assert boundary <= len(chars)
            before = ''.join(parts[:slot]) + chars[:boundary].decode('utf-16-le')
            after = chars[boundary:].decode('utf-16-le') + ''.join(parts[slot + 1:])
            yield label, marker_context(before, after)


def converted_points(path):
    with ZipFile(path) as book:
        _, _, _, pages = epub_pages(book)
        for label, target in pages:
            if target is None:
                continue
            member, fragment = target
            root = ET.fromstring(book.read(member))
            for parent in root.iter():
                for index, child in enumerate(parent):
                    if child.get('id') != fragment:
                        continue
                    before = (parent.text or '') + ''.join(
                        ''.join(previous.itertext()) + (previous.tail or '')
                        for previous in parent[:index]
                    )
                    after = (child.tail or '') + ''.join(
                        ''.join(following.itertext()) + (following.tail or '')
                        for following in parent[index + 1:]
                    )
                    yield label, marker_context(before, after)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    parser.add_argument('rebuilt', type=Path)
    args = parser.parse_args()
    targets = defaultdict(deque)
    for label, context in converted_points(args.rebuilt):
        targets[label].append(context)
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(('page', 'anchor_found', 'exact_text_boundary'))
    for label, source in source_points(args.source):
        output = targets[label].popleft() if targets[label] else None
        writer.writerow((label, output is not None, source == output))


if __name__ == '__main__':
    main()
