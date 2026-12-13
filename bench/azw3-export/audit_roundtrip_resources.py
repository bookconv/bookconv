#!/usr/bin/env python3
"""Compare external link destinations and valid embedded fonts in EPUBs."""

import argparse
from collections import Counter
from hashlib import sha1, sha256
from io import BytesIO
import json
from pathlib import Path
import posixpath
from struct import error as StructError
from urllib.parse import unquote, urljoin, urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from fontTools.ttLib import TTLibError
from fontTools.ttLib.sfnt import SFNTReader

HTML = "{http://www.w3.org/1999/xhtml}"
XMLENC = "{http://www.w3.org/2001/04/xmlenc#}"
IDPF = "http://www.idpf.org/2008/embedding"


def links(book, resolve_base=False):
    members = set(book.namelist())
    targets = Counter()
    for member in sorted(members):
        if not member.lower().endswith((".html", ".xhtml")):
            continue
        doc = ET.fromstring(book.read(member))
        base = None
        if resolve_base:
            base = next(
                (element.get("href").strip() for element in doc.findall(f"{HTML}head/{HTML}base")
                 if element.get("href") is not None),
                "",
            )
            if urlsplit(base).scheme not in ("http", "https"):
                continue
        for anchor in doc.iter(f"{HTML}a"):
            href = anchor.get("href", "").strip()
            url = urlsplit(href)
            if base:
                if not href or href.startswith("#") or url.scheme:
                    continue
                local = (
                    posixpath.normpath(posixpath.join(posixpath.dirname(member), unquote(url.path)))
                    if url.path else member
                )
                if local not in members or url.netloc:
                    targets[urljoin(base, href)] += 1
            elif url.scheme in ("http", "https"):
                targets[href] += 1
    return targets


def font_obfuscation(book):
    try:
        encryption = ET.fromstring(book.read("META-INF/encryption.xml"))
    except KeyError:
        return {}, b""
    methods = {}
    for record in encryption.findall(f"{XMLENC}EncryptedData"):
        method = record.find(f"{XMLENC}EncryptionMethod")
        reference = record.find(f"{XMLENC}CipherData/{XMLENC}CipherReference")
        if method is not None and reference is not None and reference.get("URI"):
            methods[unquote(reference.get("URI"))] = method.get("Algorithm")
    container = ET.fromstring(book.read("META-INF/container.xml"))
    package = ET.fromstring(book.read(container.find(".//{*}rootfile").get("full-path")))
    identifier_id = package.get("unique-identifier")
    identifier = next(
        (element for element in package.iter("{http://purl.org/dc/elements/1.1/}identifier")
         if identifier_id and element.get("id") == identifier_id),
        None,
    )
    if identifier is None:
        return methods, b""
    value = "".join(identifier.itertext()).translate(str.maketrans("", "", " \t\r\n"))
    return methods, sha1(value.encode("utf-8")).digest() if value else b""


def fonts(book):
    methods, key = font_obfuscation(book)
    valid = Counter()
    for member in book.namelist():
        if not member.lower().endswith((".ttf", ".otf")):
            continue
        contents = book.read(member)
        if member in methods:
            if methods[member] != IDPF or not key:
                continue
            restored = bytes(byte ^ key[i % len(key)] for i, byte in enumerate(contents[:1040]))
            contents = restored + contents[1040:]
        try:
            font = SFNTReader(BytesIO(contents), checkChecksums=2)
            for table in font.keys():
                font[table]
        except (TTLibError, AssertionError, StructError):
            continue
        valid[sha256(contents).hexdigest()] += 1
    return valid


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("rebuilt", type=Path)
    args = parser.parse_args()
    with ZipFile(args.source) as source, ZipFile(args.rebuilt) as rebuilt:
        source_links = links(source, resolve_base=True)
        source_fonts = fonts(source)
        print(json.dumps({
            "source_external_links_resolved_against_base": source_links.total(),
            "matching_external_links": (source_links & links(rebuilt)).total(),
            "source_valid_sfnt_fonts": source_fonts.total(),
            "byte_identical_fonts": (source_fonts & fonts(rebuilt)).total(),
        }, sort_keys=True))
