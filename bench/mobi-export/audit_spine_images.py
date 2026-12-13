#!/usr/bin/env python3
"""Compare a raster-only EPUB spine with the image pages in a Kindle reimport."""

import argparse
from hashlib import sha256
from html.parser import HTMLParser
import json
from pathlib import Path
import posixpath
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile

RASTER = {"image/jpeg", "image/png", "image/gif"}
OPS = "{http://www.idpf.org/2007/ops}"


def resolve(base, value):
    uri = urlsplit(value)
    if uri.scheme or uri.netloc:
        raise ValueError(f"Not a local EPUB reference: {value}")
    path = unquote(uri.path)
    member = posixpath.normpath(posixpath.join(posixpath.dirname(base), path)) if path else base
    return member, unquote(uri.fragment)


class Images(HTMLParser):
    def __init__(self):
        super().__init__()
        self.sources = []

    def handle_starttag(self, tag, attrs):
        if tag == "img":
            self.sources.append(dict(attrs)["src"])


def chapter_images(book, item, name, check_links):
    if item.get("media-type") in RASTER:
        return [name], set()
    raw = book.read(name)
    if not check_links:
        # Libmobi's legacy unpacker leaves Kindle's HTML page-break tags intact.
        parser = Images()
        parser.feed(raw.decode())
        return [resolve(name, src)[0] for src in parser.sources], set()
    chapter = ET.fromstring(raw)
    images = [resolve(name, img.get("src"))[0] for img in chapter.iterfind(".//{*}img")]
    anchors = {node.get("id") for node in chapter.iter() if node.get("id")}
    return images, anchors


def navigation(book, package, manifest, spine):
    nav = next((item for item in manifest.values()
                if "nav" in item.get("properties", "").split()), None)
    if nav is not None:
        name, _ = resolve(package, nav.get("href"))
        root = ET.fromstring(book.read(name))
        groups = {
            kind: [(" ".join("".join(node.itertext()).split()), node.get("href"))
                   for node in section.iterfind(".//{*}a")]
            for section in root.iterfind(".//{*}nav")
            for kind in section.get(OPS + "type", "").split()
        }
        if groups.get("toc"):
            return name, groups.get("toc", []), groups.get("page-list", [])
    ncx = manifest.get(spine.get("toc"))
    if ncx is not None:
        name, _ = resolve(package, ncx.get("href"))
        root = ET.fromstring(book.read(name))
        entries = [
            (" ".join("".join(point.find("{*}navLabel").itertext()).split()),
             point.find("{*}content").get("src"))
            for point in root.iterfind(".//{*}navPoint")
        ]
        return name, entries, []
    return package, [], []


def snapshot(path, check_links):
    with ZipFile(path) as book:
        container = ET.fromstring(book.read("META-INF/container.xml"))
        package = container.find(".//{*}rootfile").get("full-path")
        opf = ET.fromstring(book.read(package))
        manifest = {item.get("id"): item for item in opf.find("{*}manifest")}
        spine = opf.find("{*}spine")
        images = []
        destinations = {}
        for ref in spine:
            item = manifest[ref.get("idref")]
            name, _ = resolve(package, item.get("href"))
            targets, anchors = chapter_images(book, item, name, check_links)
            destinations.setdefault(name, (len(images), anchors))
            images.extend(sha256(book.read(target)).hexdigest() for target in targets)
            if check_links and len(targets) != 1:
                raise ValueError(f"Expected one image on page {name}")

        def link_targets(links):
            resolved = []
            for label, value in links:
                member, fragment = resolve(nav, value)
                index, anchors = destinations[member]
                if fragment and fragment not in anchors:
                    raise ValueError(f"Missing destination {value} in {path.name}")
                resolved.append((label, index))
            return resolved

        if check_links:
            nav, toc, pages = navigation(book, package, manifest, spine)
            return images, link_targets(toc), link_targets(pages)
        return images, [], []


def audit(source, rebuilt, independent=None):
    expected, toc, pages = snapshot(source, True)
    actual, restored_toc, restored_pages = snapshot(rebuilt, True)
    if (expected, toc, pages) != (actual, restored_toc, restored_pages):
        raise ValueError(f"Page order, image bytes or navigation changed in {rebuilt}")
    if independent is not None and expected != snapshot(independent, False)[0]:
        raise ValueError(f"Page order or image bytes changed in {independent}")
    return {
        "ordered_image_pages": len(actual),
        "matching_toc_links": len(restored_toc),
        "matching_print_page_links": len(restored_pages),
        "libmobi_ordered_image_pages": len(actual) if independent else None,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("rebuilt", type=Path)
    parser.add_argument("--libmobi-epub", type=Path)
    args = parser.parse_args()
    print(json.dumps(audit(args.source, args.rebuilt, args.libmobi_epub), sort_keys=True))
