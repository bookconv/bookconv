#!/usr/bin/env python3
"""Audit ordered page labels, link resolution, and semantic markers in EPUBs."""

import argparse
import csv
from collections import Counter
from pathlib import Path
import posixpath
import sys
from urllib.parse import unquote, urlsplit
import xml.etree.ElementTree as ET
from zipfile import ZipFile

OPS = '{http://www.idpf.org/2007/ops}'
XML = '{http://www.w3.org/XML/1998/namespace}'


def tag(node):
    return node.tag.rsplit('}', 1)[-1]


def text(node):
    return ' '.join(''.join(node.itertext()).split())


def resolve(base, href):
    url = urlsplit(href)
    if url.netloc or url.scheme:
        return None
    path = base
    if url.path:
        path = posixpath.normpath(posixpath.join(posixpath.dirname(base), unquote(url.path)))
    return path, unquote(url.fragment)


def audit(path):
    with ZipFile(path) as book:
        def xml(member):
            return ET.fromstring(book.read(member))

        package = next(n.get('full-path') for n in xml('META-INF/container.xml').iter() if tag(n) == 'rootfile')
        opf = xml(package)
        manifest = {n.get('id'): n for n in opf.find('{*}manifest')}
        spine = opf.find('{*}spine')
        documents = {}
        markers = Counter()
        for ref in spine.findall('{*}itemref'):
            item = manifest[ref.get('idref')]
            doc_path, _ = resolve(package, item.get('href'))
            media = item.get('media-type', '')
            if media not in ('application/xhtml+xml', 'image/svg+xml', 'text/html'):
                if doc_path in book.NameToInfo:
                    documents[doc_path] = set()
                continue
            root = xml(doc_path)
            documents[doc_path] = {
                value for node in root.iter()
                for value in (node.get('id'), node.get(XML + 'id'), node.get('name') if tag(node) == 'a' else None)
                if value
            }
            for node in root.iter():
                if 'pagebreak' in node.get(OPS + 'type', '').split() or 'doc-pagebreak' in node.get('role', '').split():
                    label = node.get('aria-label') or node.get('title') or text(node)
                    markers[label] += 1

        pages = []
        nav = next((n for n in manifest.values() if 'nav' in n.get('properties', '').split()), None)
        if nav is not None:
            base, _ = resolve(package, nav.get('href'))
            for section in xml(base).iter():
                if tag(section) == 'nav' and 'page-list' in section.get(OPS + 'type', '').split():
                    pages.extend((text(link), resolve(base, link.get('href'))) for link in section.findall('.//{*}a[@href]'))
        if not pages and spine.get('toc') in manifest:
            base, _ = resolve(package, manifest[spine.get('toc')].get('href'))
            for node in xml(base).findall('{*}pageList/{*}pageTarget'):
                label = node.find('{*}navLabel/{*}text')
                content = node.find('{*}content[@src]')
                if label is not None and content is not None:
                    pages.append((text(label), resolve(base, content.get('src'))))
        return [
            (label, target is not None and target[0] in documents
             and (not target[1] or target[1] in documents[target[0]]))
            for label, target in pages
        ], markers


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator='\n')
    writer.writerow(('file', 'status', 'source_pages', 'source_resolved', 'output_pages', 'output_resolved',
                     'ordered_labels_equal', 'ordered_labels_with_resolved_targets',
                     'source_markers', 'output_markers', 'matching_marker_labels'))
    for path in sorted(args.source.glob('*.epub')):
        source, markers = audit(path)
        if not source and not markers:
            continue
        output_path = args.output / path.name
        if not output_path.is_file():
            writer.writerow((path.name, 'missing', len(source), sum(resolved for _, resolved in source),
                             '', '', '', '', sum(markers.values()), '', ''))
            continue
        output, copy_markers = audit(output_path)
        labels = [label for label, _ in source]
        copy_labels = [label for label, _ in output]
        matching = sum(
            original == copied and resolved
            for original, (copied, resolved) in zip(labels, output)
        )
        writer.writerow((path.name, 'converted', len(source), sum(resolved for _, resolved in source),
                         len(output), sum(resolved for _, resolved in output), labels == copy_labels, matching,
                         sum(markers.values()), sum(copy_markers.values()), sum((markers & copy_markers).values())))


if __name__ == '__main__':
    main()
