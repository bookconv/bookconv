#!/usr/bin/env python3
"""Build WOFF2 variants of pinned EPUBs and audit their Kindle round trips."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import csv
from hashlib import sha1, sha256
from io import BytesIO
from pathlib import Path
import re
from struct import unpack_from
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.parse import quote
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZipInfo
import zlib

from fontTools.pens.recordingPen import RecordingPen
from fontTools.ttLib import TTFont, TTLibError

from audit_roundtrip_resources import font_obfuscation, IDPF

SEEDS = ("wasteland-otf", "accessible_epub_3")
OPF = "{http://www.idpf.org/2007/opf}"
DC = "{http://purl.org/dc/elements/1.1/}"


def mask_font(data, key):
    if not key:
        return data
    prefix = bytes(byte ^ key[i % len(key)] for i, byte in enumerate(data[:1040]))
    return prefix + data[1040:]


def convert_font(data):
    output = BytesIO()
    with TTFont(BytesIO(data), recalcTimestamp=False) as font:
        font.flavor = "woff2"
        font.save(output)
    return output.getvalue()


def asset_entry(path):
    entry = ZipInfo(path)
    entry.create_system = 3
    return entry


def fixture(source, output, obfuscated, converted):
    with ZipFile(source) as original, ZipFile(output, "w") as rebuilt:
        container = ET.fromstring(original.read("META-INF/container.xml"))
        package = container.find(".//{*}rootfile").get("full-path")
        metadata = ET.fromstring(original.read(package))
        identifier = next(node.text for node in metadata.findall(f"{OPF}metadata/{DC}identifier")
                          if node.get("id") == metadata.get("unique-identifier"))
        key = sha1(re.sub(r"[ \t\r\n]", "", identifier).encode()).digest() if obfuscated else b""
        assert "META-INF/encryption.xml" not in original.namelist()
        paths = {name: str(Path(name).with_suffix(".woff2")) for name in original.namelist()
                 if name.endswith((".otf", ".ttf"))}
        replacements = {Path(name).name: Path(new).name for name, new in paths.items()}
        for entry in original.infolist():
            path, data = entry.filename, original.read(entry)
            if path in paths:
                cache_key = (source, path)
                if cache_key not in converted:
                    converted[cache_key] = convert_font(data)
                rebuilt.writestr(asset_entry(paths[path]), mask_font(converted[cache_key], key))
                continue
            if path.endswith((".opf", ".css", ".xhtml")):
                text = data.decode("utf-8")
                for old, new in replacements.items():
                    text = text.replace(old, new)
                if path.endswith(".opf"):
                    text = text.replace('media-type="application/vnd.ms-opentype"', 'media-type="font/woff2"')
                else:
                    text = re.sub(r"""format\(['"](?:opentype|truetype)['"]\)""", 'format("woff2")', text)
                data = text.encode("utf-8")
            rebuilt.writestr(entry, data)
        if obfuscated:
            encryption = ET.Element("{urn:oasis:names:tc:opendocument:xmlns:container}encryption")
            enc = "{http://www.w3.org/2001/04/xmlenc#}"
            for path in paths.values():
                record = ET.SubElement(encryption, f"{enc}EncryptedData")
                ET.SubElement(record, f"{enc}EncryptionMethod", Algorithm=IDPF)
                cipher = ET.SubElement(record, f"{enc}CipherData")
                ET.SubElement(cipher, f"{enc}CipherReference", URI=quote(path))
            rebuilt.writestr(asset_entry("META-INF/encryption.xml"), ET.tostring(encryption, encoding="utf-8"))


def signature(data):
    """Compare validated tables and decoded glyphs across sfnt serializers."""
    with TTFont(BytesIO(data), checkChecksums=2) as font:
        result = sha256()
        for tag in sorted(font.reader.keys()):
            raw = font.reader[tag]
            if tag == "head":
                # Repacking can change checkSumAdjustment and the loca width.
                raw = raw[:8] + bytes(4) + raw[12:50] + bytes(2) + raw[52:]
            if tag not in {"glyf", "loca"}:
                result.update(tag.encode("ascii") + sha256(raw).digest())
        if "glyf" in font:
            glyphs = font.getGlyphSet()
            for name in font.getGlyphOrder():
                pen = RecordingPen()
                glyphs[name].draw(pen)
                program = getattr(font["glyf"][name], "program", None)
                instructions = bytes(program.getBytecode()) if program is not None else b""
                result.update(repr((name, pen.value, instructions)).encode())
        return result.hexdigest()


def epub_fonts(path, extensions):
    found = Counter()
    with ZipFile(path) as book:
        methods, key = font_obfuscation(book)
        for member in book.namelist():
            if member.endswith(extensions):
                data = book.read(member)
                if member in methods:
                    assert methods[member] == IDPF and key
                    data = mask_font(data, key)
                try:
                    found[signature(data)] += 1
                except (TTLibError, AssertionError):
                    if extensions == (".woff2",):
                        raise
    return found


def azw3_fonts(path):
    """Read standalone KF8 FONT records directly from the Palm record list."""
    data = path.read_bytes()
    count, = unpack_from(">H", data, 76)
    offsets = [unpack_from(">I", data, 78 + 8 * index)[0] for index in range(count)]
    offsets.append(len(data))
    found = Counter()
    for start, end in zip(offsets, offsets[1:]):
        record = data[start:end]
        if not record.startswith(b"FONT"):
            continue
        size, flags, payload, key_size, key_start = unpack_from(">5I", record, 4)
        raw = record[payload:]
        if flags & 2:
            key = record[key_start:key_start + key_size]
            raw = bytes(byte ^ key[i % key_size] for i, byte in enumerate(raw[:52 * key_size])) + raw[52 * key_size:]
        if flags & 1:
            raw = zlib.decompress(raw)
        assert len(raw) == size and raw[:4] in (b"OTTO", b"\x00\x01\x00\x00", b"true")
        found[signature(raw)] += 1
    return found


def names():
    for seed in SEEDS:
        for obfuscated in (False, True):
            yield seed, f"{seed}-woff2{'-obf' if obfuscated else ''}", obfuscated


def report(directory):
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("input", "sha256", "expected", "pagemink_azw3", "pagemink_epub",
                     "calibre_azw3", "calibre_epub", "previous_azw3", "previous_epub"))
    for seed, name, _ in names():
        source = directory / f"{name}.epub"
        expected = epub_fonts(source, (".woff2",))
        assert expected.total() == (3 if seed == "wasteland-otf" else 6)
        row = [name, sha256(source.read_bytes()).hexdigest(), expected.total()]
        for tool in ("pagemink", "calibre", "baseline"):
            raw = azw3_fonts(directory / tool / f"{name}.azw3")
            rebuilt = epub_fonts(directory / tool / f"{name}.epub", (".otf", ".ttf"))
            row.extend([(raw & expected).total(), (rebuilt & expected).total()])
            if tool == "pagemink":
                assert raw == rebuilt == expected, (name, expected, raw, rebuilt)
        writer.writerow(row)


def browser_report(directory):
    from importlib.util import module_from_spec, spec_from_file_location
    from playwright.sync_api import sync_playwright

    helper = Path(__file__).resolve().parents[1] / "complex/markdown-fonts/audit.py"
    spec = spec_from_file_location("epub_font_probe", helper)
    probe = module_from_spec(spec)
    spec.loader.exec_module(probe)
    markers = {
        "wasteland-otf": probe.MARKERS,
        "accessible_epub_3": {
            "heading": ("Accessibility and Usability", "h2"),
            "code": ("section", "code"),
        },
    }
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("input", "sample", "source_face", "pagemink_face", "calibre_face"))
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel="chrome")
        context = browser.new_context()
        page = context.new_page()
        cdp = context.new_cdp_session(page)
        cdp.send("DOM.enable")
        cdp.send("CSS.enable")
        for seed, name, _ in names():
            # The raw browser EPUB probe uses the corresponding plain WOFF2 edition.
            source = probe.render_faces(page, cdp, directory / f"{seed}-woff2.epub", markers[seed])
            pagemink, calibre = [
                probe.render_faces(page, cdp, directory / tool / f"{name}.epub", markers[seed])
                for tool in ("pagemink", "calibre")
            ]
            assert source.keys() == markers[seed].keys() and all(source.values()), (name, source)
            assert source == pagemink, (name, source, pagemink)
            for marker, faces in source.items():
                writer.writerow((name, marker, ", ".join(faces), ", ".join(pagemink[marker]),
                                 ", ".join(calibre.get(marker) or [])))


def regression(corpus, current, prior, workers):
    def compare(source):
        with TemporaryDirectory() as directory:
            directory = Path(directory)
            before, after = directory / "prior.azw3", directory / "pagemink.azw3"
            for binary, output in ((prior, before), (current, after)):
                subprocess.run([binary, "convert", source, output], check=True, capture_output=True)
            original = sha256(before.read_bytes()).hexdigest()
            rebuilt = sha256(after.read_bytes()).hexdigest()
            return source.name, original, rebuilt, int(original == rebuilt)

    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("input", "previous_sha256", "pagemink_sha256", "identical"))
    with ThreadPoolExecutor(workers) as pool:
        writer.writerows(pool.map(compare, sorted(corpus.glob("*.epub"))))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("fixtures", "report", "browser", "regression"))
    parser.add_argument("directory", type=Path)
    parser.add_argument("--corpus", type=Path, default=Path("corpus/complex/epub"))
    parser.add_argument("--pagemink", type=Path)
    parser.add_argument("--prior-pagemink", type=Path)
    parser.add_argument("--workers", type=int, default=3)
    args = parser.parse_args()
    if args.command == "fixtures":
        converted = {}
        for seed, name, obfuscated in names():
            fixture(args.corpus / f"{seed}.epub", args.directory / f"{name}.epub", obfuscated, converted)
    elif args.command == "report":
        report(args.directory)
    elif args.command == "browser":
        browser_report(args.directory)
    else:
        if not args.pagemink or not args.prior_pagemink:
            parser.error("regression requires --pagemink and --prior-pagemink")
        regression(args.corpus, args.pagemink, args.prior_pagemink, args.workers)
