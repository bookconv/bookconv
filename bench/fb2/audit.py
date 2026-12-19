#!/usr/bin/env python3
"""Compare FB2 content against EPUB output and run EPUBCheck for each converter."""

import argparse
import base64
import csv
import hashlib
import posixpath
import re
import subprocess
import unicodedata
import xml.etree.ElementTree as ET
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.parse import unquote
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = Path(__file__).with_name("inputs.csv")
BLOCKS = {
    "body", "section", "title", "annotation", "epigraph", "cite", "poem", "stanza", "v",
    "text-author", "subtitle", "p", "empty-line", "br", "table", "tr", "th", "td", "blockquote",
    "aside", "div", "header", "h1", "h2", "h3", "h4", "h5", "h6",
}
MESSAGES = re.compile(r"Messages: (\d+) fatals? / (\d+) errors? / (\d+) warnings?")


def text(node):
    block = node.tag.rsplit("}", 1)[-1] in BLOCKS
    if block:
        yield " "
    yield node.text or ""
    for child in node:
        if not child.get("aria-label", "").startswith("Back to reference "):
            yield from text(child)
        yield child.tail or ""
    if block:
        yield " "


def tokens(parts):
    return re.findall(r"\w+", unicodedata.normalize("NFC", " ".join(parts)).casefold())


def digest(data):
    return hashlib.sha256(data).hexdigest()


def fb2_content(path):
    if path.suffix == ".zip":
        with ZipFile(path) as package:
            [member] = (name for name in package.namelist() if name.lower().endswith(".fb2"))
            raw = package.read(member)
    else:
        raw = path.read_bytes()
    root = ET.fromstring(raw)
    images = {
        digest(base64.b64decode("".join(binary.itertext())))
        for binary in root.findall("{*}binary")
        if binary.get("content-type", "").startswith("image/")
    }
    return tokens("".join(text(body)) for body in root.findall("{*}body")), images


def epub_content(path):
    with ZipFile(path) as package:
        container = ET.fromstring(package.read("META-INF/container.xml"))
        opf_path = container.find(".//{*}rootfile").attrib["full-path"]
        opf = ET.fromstring(package.read(opf_path))
        def item_path(item):
            return posixpath.join(posixpath.dirname(opf_path), unquote(item.attrib["href"]))

        manifest = {item.attrib["id"]: item for item in opf.findall("./{*}manifest/{*}item")}
        images = {digest(package.read(item_path(item))) for item in manifest.values()
                  if item.get("media-type", "").startswith("image/")}
        bodies = []
        for entry in opf.findall("./{*}spine/{*}itemref"):
            item = manifest[entry.attrib["idref"]]
            if "nav" in item.get("properties", "").split():
                continue
            document = ET.fromstring(package.read(item_path(item)))
            body = document.find("{*}body")
            if body is not None:
                bodies.append("".join(text(body)))
        return tokens(bodies), images


def grams(words, count):
    return Counter(zip(*(words[offset:] for offset in range(count))))


def audit(book, name, epubcheck, converter, command, output):
    before, images = fb2_content(book)
    epub = output / f"{name}.epub"
    with (output / f"{name}.convert.log").open("wb") as log:
        status = subprocess.run(converter(command, book, epub), stdout=log, stderr=subprocess.STDOUT).returncode
    if status:
        raise RuntimeError(f"Conversion failed for {book.name}. See {log.name}.")
    check = subprocess.run(["java", "-jar", str(epubcheck), str(epub)], stdout=subprocess.PIPE,
                           stderr=subprocess.STDOUT, text=True)
    (output / f"{name}.check.log").write_text(check.stdout, encoding="utf-8")
    counts = MESSAGES.search(check.stdout)
    if counts is None:
        raise RuntimeError(f"EPUBCheck returned no result for {epub}.")
    after, emitted = epub_content(epub)
    source_words = Counter(before)
    source_phrases = grams(before, 5)
    return [
        *counts.groups(),
        len(before), sum((source_words & Counter(after)).values()),
        max(len(before) - 4, 0), sum((source_phrases & grams(after, 5)).values()),
        len(images), len(images & emitted), before == after,
    ]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pagemink", default=str(ROOT / "target" / "release" / "pagemink"))
    parser.add_argument("--calibre", default="ebook-convert")
    parser.add_argument("--epubcheck", type=Path, required=True)
    parser.add_argument("--books-dir", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    args = parser.parse_args()
    with MANIFEST.open(encoding="utf-8", newline="") as stream:
        books = list(csv.DictReader(stream))
    args.out_dir.mkdir(parents=True)
    converters = {
        "pagemink": (args.pagemink, lambda exe, source, out: [exe, "convert", str(source), str(out)]),
        "calibre": (args.calibre, lambda exe, source, out: [
            exe, str(source), str(out), "--epub-version", "3", "--no-default-epub-cover",
        ]),
    }
    for tool in converters:
        (args.out_dir / tool).mkdir()
    for book in books:
        source = args.books_dir / book["filename"]
        if digest(source.read_bytes()) != book["sha256"]:
            raise ValueError(f"Changed input: {source}")

    def audit_input(task):
        tool, book = task
        command, converter = converters[tool]
        source = args.books_dir / book["filename"]
        row = audit(source, book["id"], args.epubcheck, converter, command, args.out_dir / tool)
        return (book["id"], tool, *row)

    with (args.out_dir / "audit.csv").open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("input", "converter", "fatals", "errors", "warnings", "source_tokens",
                         "matched_tokens", "source_five_token_phrases", "matched_five_token_phrases",
                         "source_unique_images", "identical_images", "identical_token_sequence"))
        tasks = [(tool, book) for tool in converters for book in books]
        with ThreadPoolExecutor(max_workers=3) as pool:
            for row in pool.map(audit_input, tasks):
                writer.writerow(row)
                stream.flush()



if __name__ == "__main__":
    main()
