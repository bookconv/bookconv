#!/usr/bin/env python3
"""Verify Kindle conversions against pinned, DRM-free libmobi fixtures."""

import argparse
import hashlib
import io
import posixpath
import re
import struct
import subprocess
import tempfile
from html.parser import HTMLParser
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile

FIXTURES = {
    "sample-ncx": "bb33217f3369d8ca6c5a373ca8e21a151be5494f5de6623aa9e7f42fb5fed743",
    "sample-unicode-huffdic": "560dda58429878a64f73381ffddfcf1a59809e7c669a5222666257df8976a68f",
    "sample-unicode-uncompressed": "9419834c41bf2e7e9ccb78a870e679d56dc4a0a380c5afae3168a2fb5827412d",
    "sample-obfuscated-fonts": "34fc67043eeeaa6563481d6ea2fea1b5349cb73e459a1f10e3aa09186f56302e",
}
FONT_SHA256 = "6f324173c8277e190f4e7c1667cea51238cf8f437190001c4944e5ec3fd1d04f"


class Anchors(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids = set()

    def handle_starttag(self, tag, attrs):
        self.ids.update(value for key, value in attrs if key == "id" or (tag == "a" and key == "name"))


def source_epub(data):
    count = struct.unpack_from(">H", data, 76)[0]
    offsets = [struct.unpack_from(">I", data, 78 + 8 * i)[0] for i in range(count)] + [len(data)]
    record = next(data[a:b] for a, b in zip(offsets, offsets[1:]) if data[a:a + 4] == b"SRCS")
    return ZipFile(io.BytesIO(record[record.index(b"PK\x03\x04"):]))


def ncx_entries(book):
    root = ET.fromstring(book.read("OEBPS/toc.ncx"))
    return root.find("{*}navMap")


def ncx_tree(parent):
    return [(entry.findtext("{*}navLabel/{*}text"), ncx_tree(entry))
            for entry in parent.findall("{*}navPoint")]


def nav_tree(parent):
    if parent is None:
        return []
    return [(entry.findtext("{*}a"), nav_tree(entry.find("{*}ol")))
            for entry in parent.findall("{*}li")]


def check_links(book, parent):
    for node in parent.findall(".//{*}content"):
        path, _, fragment = node.attrib["src"].partition("#")
        chapter = book.read(f"OEBPS/{path}").decode("utf-8")
        if fragment:
            anchors = Anchors()
            anchors.feed(chapter)
            assert fragment in anchors.ids, (path, fragment)


def check_navigation(book, expected):
    ncx = ncx_entries(book)
    assert ncx_tree(ncx) == expected
    nav = ET.fromstring(book.read("OEBPS/nav.xhtml")).find(".//{*}nav/{*}ol")
    assert nav_tree(nav) == expected
    check_links(book, ncx)


def body_parts(book):
    names = sorted(name for name in book.namelist() if re.fullmatch(r"OEBPS/part\d+\.xhtml", name))
    assert names
    return [book.read(name).split(b"<body", 1)[1] for name in names]


def check_xhtml_documents(book):
    namespace = "{http://www.w3.org/1999/xhtml}"
    for name in book.namelist():
        if not re.fullmatch(r"OEBPS/part\d+\.xhtml", name):
            continue
        data = book.read(name)
        doctype = re.search(br"<!doctype[^>]*>", data, re.I)
        if doctype:
            assert doctype[0] == b"<!DOCTYPE html>", (name, doctype[0])
        root = ET.fromstring(data)
        assert root.tag == f"{namespace}html", (name, root.tag)
        title = root.findtext(f"{namespace}head/{namespace}title")
        assert title and title.strip(), (name, "empty chapter title")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("samples", type=Path, help="libmobi tests/samples directory")
    parser.add_argument("--bookconv", type=Path, default=Path("target/debug/bookconv"))
    parser.add_argument("--mobitool", type=Path, help="also compare libmobi split files and font extraction")
    args = parser.parse_args()
    binary = args.bookconv.resolve()
    with tempfile.TemporaryDirectory(prefix="bookconv-kindle-fixtures-") as work:
        inputs, outputs, infos = {}, {}, {}
        for name, digest in FIXTURES.items():
            sample = args.samples / f"{name}.mobi"
            inputs[name] = sample.read_bytes()
            assert hashlib.sha256(inputs[name]).hexdigest() == digest, sample
            info = subprocess.check_output([binary, "info", sample], text=True)
            fields = dict(line.split(":", 1) for line in info.splitlines())
            infos[name] = {key: value.strip() for key, value in fields.items()}
            assert infos[name]["DRM"] == "no", sample
            outputs[name] = Path(work) / f"{name}.epub"
            subprocess.run([binary, "convert", sample, outputs[name]], check=True)

        assert infos["sample-ncx"]["Format"] == "MOBI + KF8 (combo)"
        with source_epub(inputs["sample-ncx"]) as original, ZipFile(outputs["sample-ncx"]) as converted:
            expected = ncx_tree(ncx_entries(original))
            assert len(expected) == 2 and len(expected[1][1]) == 2
            check_navigation(converted, expected)
            check_xhtml_documents(converted)
            combo_parts = body_parts(converted)
            assert len(combo_parts) == 3
        print("Nested TOC and combo: hierarchy matches the embedded original EPUB and targets resolve")

        assert infos["sample-unicode-huffdic"]["Compression"] == "HUFF/CDIC"
        assert infos["sample-unicode-uncompressed"]["Compression"] == "none"
        with ZipFile(outputs["sample-unicode-huffdic"]) as huff, ZipFile(outputs["sample-unicode-uncompressed"]) as raw:
            assert body_parts(huff) == body_parts(raw)
            check_xhtml_documents(huff)
            check_xhtml_documents(raw)
            images = []
            for edition in (huff, raw):
                first = ET.fromstring(edition.read("OEBPS/part0001.xhtml"))
                image = first.find(".//{http://www.w3.org/1999/xhtml}img")
                assert image is not None and image.get("src"), "embedded combo image is missing"
                images.append(edition.read(f"OEBPS/{image.attrib['src']}"))
                charset = first.find(".//{http://www.w3.org/1999/xhtml}meta[@charset]")
                assert charset is not None and charset.attrib["charset"].lower() == "utf-8"
            assert images[0].startswith(b"\xff\xd8") and images[0] == images[1]
        print("HUFF/CDIC: both XHTML bodies match the uncompressed edition byte for byte")

        assert infos["sample-obfuscated-fonts"]["Format"] == "AZW3 (KF8)"
        assert infos["sample-obfuscated-fonts"]["Images"] == "0"
        with ZipFile(outputs["sample-obfuscated-fonts"]) as book:
            opf = ET.fromstring(book.read("OEBPS/content.opf"))
            fonts = [node.attrib["href"] for node in opf.findall(".//{*}item")
                     if node.attrib["media-type"] == "font/otf"]
            assert len(fonts) == 1
            font = book.read(f"OEBPS/{fonts[0]}")
            assert font.startswith(b"OTTO") and hashlib.sha256(font).hexdigest() == FONT_SHA256
            css = [name for name in book.namelist() if name.endswith(".css")]
            urls = {posixpath.join(posixpath.dirname(name), url)
                    for name in css
                    for url in re.findall(r"url\([\s\"']*([^\s\"')]+)", book.read(name).decode("utf-8"))}
            assert f"OEBPS/{fonts[0]}" in urls
        print("Embedded font: correct OTF bytes, manifest media type and CSS reference")

        if args.mobitool:
            mobitool = args.mobitool.resolve()
            subprocess.run([mobitool, "-t", "-o", work, args.samples / "sample-ncx.mobi"], check=True)
            for extension in ("mobi", "azw3"):
                split = Path(work) / f"sample-ncx-split.{extension}"
                output = split.with_suffix(f".{extension}.epub")
                subprocess.run([binary, "convert", split, output], check=True)
                with ZipFile(output) as book:
                    check_navigation(book, expected)
                    if extension == "azw3":
                        assert body_parts(book) == combo_parts
            sample = args.samples / "sample-obfuscated-fonts.mobi"
            subprocess.run([mobitool, "-s", "-o", work, sample], check=True)
            reference = Path(work) / "sample-obfuscated-fonts_markup/resource00000.otf"
            assert reference.read_bytes() == font
            sample = args.samples / "sample-unicode-huffdic.mobi"
            subprocess.run([mobitool, "-s", "-o", work, sample], check=True)
            reference_image = Path(work) / "sample-unicode-huffdic_markup/resource00000.jpg"
            assert reference_image.read_bytes() == images[0]
            print("libmobi comparison: both split sections preserve navigation, combo selects KF8, and font bytes match")


if __name__ == "__main__":
    main()
