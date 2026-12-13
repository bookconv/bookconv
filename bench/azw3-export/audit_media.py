#!/usr/bin/env python3
"""Compare media bytes and resolved playback references in EPUB packages."""

import argparse
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
import posixpath
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile

MEDIA = ("audio/", "video/", "text/vtt", "application/ttml+xml")
PLAYBACK = {"audio", "video", "source", "track"}
HTML = "{http://www.w3.org/1999/xhtml}"


def resolve(base, href):
    url = urlsplit(href)
    if not url.scheme and not url.netloc and url.path:
        return posixpath.normpath(posixpath.join(posixpath.dirname(base), unquote(url.path)))
    return None


def read(epub):
    with ZipFile(epub) as archive:
        container = ET.fromstring(archive.read("META-INF/container.xml"))
        path = container.find(".//{*}rootfile").get("full-path")
        package = ET.fromstring(archive.read(path))
        manifest = {item.get("id"): item for item in package.findall("{*}manifest/{*}item")}
        members = set(archive.namelist())
        assets = {}
        for item in manifest.values():
            mime = item.get("media-type")
            member = resolve(path, item.get("href"))
            if mime.startswith(MEDIA) and member in members:
                assets[member] = (mime, sha256(archive.read(member)).hexdigest())

        references = Counter()
        for ref in package.findall("{*}spine/{*}itemref"):
            item = manifest[ref.get("idref")]
            if item.get("media-type") != "application/xhtml+xml":
                continue
            chapter = resolve(path, item.get("href"))
            xml = ET.fromstring(archive.read(chapter))
            for node in xml.iter():
                src = node.get("src")
                name = node.tag.removeprefix(HTML)
                if src and name in PLAYBACK:
                    target = assets.get(resolve(chapter, src))
                    if target:
                        references[(name, node.get("kind"), node.get("srclang"), *target)] += 1
        return assets, references


def compare(original, rebuilt):
    sources, source_refs = read(original)
    outputs, output_refs = read(rebuilt)
    matches = Counter(sources.values()) & Counter(outputs.values())
    return {
        "source_media": len(sources),
        "matching_media": matches.total(),
        "source_references": source_refs.total(),
        "matching_references": (source_refs & output_refs).total(),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("rebuilt", type=Path)
    args = parser.parse_args()
    print(json.dumps(compare(args.source, args.rebuilt), sort_keys=True))
