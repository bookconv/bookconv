#!/usr/bin/env python3
"""Compare HTMLZ packages to the 300 pinned EPUBs."""

import argparse
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
import csv
from hashlib import sha256
from pathlib import Path
import sys
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile

BENCH = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BENCH))
from fidelity import archive_path, load_html, phrases, visible_text, words
from run import matches, read_manifest

HTML = {".html", ".htm", ".xhtml"}
IMAGES = {".gif", ".jpeg", ".jpg", ".png", ".svg", ".webp", ".bmp", ".ico", ".tif", ".tiff", ".avif"}


def digest(data):
    return sha256(data).digest()


def source_contents(archive):
    container = ET.fromstring(archive.read("META-INF/container.xml"))
    opf_path = container.find(".//{*}rootfile").attrib["full-path"]
    opf = ET.fromstring(archive.read(opf_path))
    manifest = {}
    for item in opf.findall("./{*}manifest/{*}item"):
        attrs = item.attrib
        route = urlsplit(attrs["href"])
        if route.scheme or route.netloc:
            continue
        manifest[attrs["id"]] = (archive_path(opf_path, attrs["href"]), attrs["media-type"])
    spine = [manifest[item.attrib["idref"]][0] for item in opf.findall("./{*}spine/{*}itemref")
             if item.attrib["idref"] in manifest]
    members = {path: digest(archive.read(path)) for path, _ in manifest.values()}
    images = {members[path] for path, media in manifest.values() if media.startswith("image/")}
    tokens = text_tokens(archive, spine)
    return spine, members, images, tokens


def text_tokens(archive, spine):
    return words(" ".join(visible_text(load_html(archive.read(path))) for path in spine
                          if Path(path).suffix.lower() in HTML))


def local_links(archive, index):
    files = set(archive.namelist())
    anchors = {}
    for link in index.xpath("//nav//a[@href]"):
        href = link.attrib["href"]
        route = urlsplit(href)
        if route.scheme or route.netloc:
            continue
        target = archive_path("index.html", href)
        fragment = unquote(route.fragment)
        if target not in files:
            yield False
        elif not fragment:
            yield True
        else:
            if target not in anchors:
                if Path(target).suffix.lower() in HTML:
                    doc = load_html(archive.read(target))
                    anchors[target] = set(doc.xpath("//@id | //a/@name"))
                else:
                    doc = ET.fromstring(archive.read(target))
                    anchors[target] = {node.attrib.get("id") for node in doc.iter()}
            yield fragment in anchors[target]


def audit(job):
    book, books, outputs = job
    epub = books / book["filename"]
    if not matches(epub, book):
        raise ValueError(f"Missing or changed source EPUB: {epub}")
    with ZipFile(epub) as archive:
        spine, members, images, tokens = source_contents(archive)
    reference = Counter(tokens)
    reference_phrases = phrases(tokens)
    sequence_count = sum(reference_phrases.values())
    rows = []
    for tool in ("bookconv", "calibre"):
        path = outputs / tool / (epub.stem + ".htmlz")
        prefix = (book["id"], tool, len(members), len(spine), len(images), len(tokens), sequence_count)
        if not path.is_file():
            rows.append((*prefix, "", "", "", "", "", "", "", "missing"))
            continue
        with ZipFile(path) as archive:
            index = load_html(archive.read("index.html"))
            files = set(archive.namelist())
            image_hashes = {digest(archive.read(name)) for name in files if Path(name).suffix.lower() in IMAGES}
            if tool == "bookconv":
                ordered = [archive_path("index.html", path) for path in index.xpath("//nav[1]/ol/li/a/@href")]
                exact_order = ordered == [f"book/{path}" for path in spine]
                identical = sum(f"book/{path}" in files and digest(archive.read(f"book/{path}")) == value
                                for path, value in members.items())
                link_checks = list(local_links(archive, index))
                exported = text_tokens(archive, ordered)
                links, broken_links = len(link_checks), link_checks.count(False)
            else:
                exact_order = identical = links = broken_links = ""
                exported = words(visible_text(index))
        retained = sum((reference & Counter(exported)).values())
        retained_sequences = sum((reference_phrases & phrases(exported)).values())
        rows.append((*prefix, identical, exact_order, len(images & image_hashes),
                     retained, retained_sequences, links, broken_links, "ok"))
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("books", type=Path)
    parser.add_argument("outputs", type=Path, help="folder with bookconv and calibre subfolders")
    parser.add_argument("report", type=Path)
    parser.add_argument("--jobs", type=int, default=1)
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    work = [(book, args.books, args.outputs) for book in read_manifest()]
    with ProcessPoolExecutor(max_workers=args.jobs) as pool, args.report.open("w", newline="", encoding="utf-8") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("id", "tool", "source_files", "source_spine_entries", "source_unique_images",
                         "source_words", "source_five_word_sequences", "byte_identical_files", "exact_spine_order",
                         "byte_identical_unique_images", "matched_words", "matched_five_word_sequences",
                         "index_local_links", "index_broken_links", "status"))
        for rows in pool.map(audit, work):
            writer.writerows(rows)


if __name__ == "__main__":
    main()
