#!/usr/bin/env python3
"""Compare the reading-order text, assets, and internal destinations of Kindle EPUBs."""

import argparse
import csv
import hashlib
import posixpath
import re
from pathlib import Path
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile


def path_from(source, relative):
    return posixpath.normpath(posixpath.join(posixpath.dirname(source), unquote(relative)))


def inspect(path):
    with ZipFile(path) as book:
        container = ET.fromstring(book.read("META-INF/container.xml"))
        package_path = container.find(".//{*}rootfile").attrib["full-path"]
        package = ET.fromstring(book.read(package_path))
        manifest = {node.attrib["id"]: node.attrib for node in package.findall("./{*}manifest/{*}item")}
        spine = [path_from(package_path, manifest[item.attrib["idref"]]["href"])
                 for item in package.findall("./{*}spine/{*}itemref")]
        contents = next(path_from(package_path, item["href"]) for item in manifest.values()
                        if "nav" in item.get("properties", "").split())
        assets = {}
        documents = {}
        body_text = hashlib.sha256()
        for item in manifest.values():
            name = path_from(package_path, item["href"])
            data = book.read(name)
            if item["media-type"] == "application/xhtml+xml":
                documents[name] = ET.fromstring(data)
            elif item["media-type"] != "application/x-dtbncx+xml":
                assets[name] = hashlib.sha256(data).digest()
        for name in spine:
            text = "".join(documents[name].find("{*}body").itertext())
            body_text.update(" ".join(text.split()).encode())
            body_text.update(b"\0")

        ids = {}
        links = {}
        destinations = []
        duplicate_ids = 0
        for name, document in documents.items():
            anchors = [node.attrib["id"] for node in document.iter() if "id" in node.attrib]
            ids[name] = set(anchors)
            duplicate_ids += len(anchors) - len(ids[name])
            for index, link in enumerate(document.iterfind(".//{*}a[@href]")):
                uri = urlsplit(link.attrib["href"])
                if uri.scheme or uri.netloc:
                    continue
                target = path_from(name, uri.path) if uri.path else name
                fragment = unquote(uri.fragment)
                destinations.append((target, fragment))
                # Use the reserved source-offset ID and link order to align the same reference.
                if re.fullmatch(r"filepos[0-9]+", fragment):
                    links[name, index, fragment] = target
        missing = sum(target not in ids or bool(frag and frag not in ids[target])
                      for target, frag in destinations)
        return body_text.digest(), assets, links, contents, missing, duplicate_ids


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("previous", type=Path)
    parser.add_argument("current", type=Path)
    parser.add_argument("report", type=Path)
    args = parser.parse_args()
    with args.manifest.open(newline="", encoding="utf-8") as stream:
        entries = list(csv.DictReader(stream))
    with args.report.open("w", newline="", encoding="utf-8") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("id", "edition", "same_body_text", "same_assets", "filepos_body_links_retargeted",
                         "filepos_nav_links_retargeted", "unresolved_before", "unresolved_after",
                         "duplicate_ids_before", "duplicate_ids_after"))
        for entry in entries:
            name = Path(entry["filename"]).with_suffix(".epub")
            old_text, old_assets, old_links, old_nav, old_missing, old_duplicates = inspect(args.previous / name)
            new_text, new_assets, new_links, new_nav, new_missing, new_duplicates = inspect(args.current / name)
            moved = [key for key in old_links.keys() & new_links.keys() if old_links[key] != new_links[key]]
            moved_nav = sum(source == old_nav == new_nav for source, _, _ in moved)
            writer.writerow((entry["id"], entry["edition"], old_text == new_text, old_assets == new_assets,
                             len(moved) - moved_nav, moved_nav, old_missing, new_missing,
                             old_duplicates, new_duplicates))


if __name__ == "__main__":
    main()
