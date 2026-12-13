#!/usr/bin/env python3
"""Compare embedded font bytes and the fonts Chromium actually uses on text."""
import argparse
from collections import Counter
import csv
from hashlib import sha256
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from playwright.sync_api import sync_playwright

EDITIONS = ("otf", "otf-obf", "woff", "woff-obf")
TOOLS = ("bookconv", "calibre", "baseline")
MARKERS = {
    "regular": "T.S. Eliot",
    "bold": "The Waste Land",
    "italic": "Od' und leer das Meer",
}


def publication(archive):
    container = ET.fromstring(archive.read("META-INF/container.xml"))
    package = Path(container.find(".//{*}rootfile").get("full-path"))
    opf = ET.fromstring(archive.read(package.as_posix()))
    items = {item.get("id"): item for item in opf.find("{*}manifest")}
    spine = [package.parent / unquote(items[item.get("idref")].get("href"))
             for item in opf.find("{*}spine") if item.get("linear") != "no"]
    fonts = [package.parent / unquote(item.get("href"))
             for item in items.values() if item.get("media-type").startswith("font/")
             or item.get("href").lower().endswith((".otf", ".ttf", ".woff", ".woff2"))]
    return spine, fonts


def hashes(path):
    with ZipFile(path) as archive:
        _, fonts = publication(archive)
        return Counter(sha256(archive.read(font.as_posix())).hexdigest() for font in fonts)


def render_faces(page, cdp, path, markers=MARKERS):
    result = {}
    with TemporaryDirectory() as extracted, ZipFile(path) as archive:
        spine, _ = publication(archive)
        archive.extractall(extracted)
        for document in spine:
            page.goto((Path(extracted) / document).as_uri(), wait_until="load")
            present = page.evaluate(r"""async (markers) => {
                const normalize = text => text.replace(/\s+/g, ' ').trim();
                const found = [];
                const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
                for (let node; (node = walker.nextNode());) {
                    for (const [kind, value] of Object.entries(markers)) {
                        const [marker, selector] = Array.isArray(value) ? value : [value, null];
                        if (selector && !node.parentElement.closest(selector)) continue;
                        if (normalize(node.nodeValue) === marker && !found.includes(kind)) {
                            node.parentElement.setAttribute('data-font-proof', kind);
                            found.push(kind);
                        }
                    }
                }
                await document.fonts.ready;
                return found;
            }""", markers)
            root = cdp.send("DOM.getDocument")["root"]["nodeId"]
            for kind in present:
                if result.get(kind):
                    continue
                node = cdp.send("DOM.querySelector", {
                    "nodeId": root, "selector": f'[data-font-proof="{kind}"]',
                })["nodeId"]
                fonts = cdp.send("CSS.getPlatformFontsForNode", {"nodeId": node})["fonts"]
                result[kind] = sorted(font["postScriptName"] for font in fonts
                                      if font["isCustomFont"] and font["glyphCount"])
            if len(result) == len(markers):
                break
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("proof", type=Path)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("--repeat", action="store_true", help="also audit Bookconv’s second round trip")
    args = parser.parse_args()
    out = csv.writer(sys.stdout, lineterminator="\n")
    tools = (*TOOLS, "bookconv-repeat") if args.repeat else TOOLS
    out.writerow(("input", "measure", "expected", *tools))
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel="chrome")
        context = browser.new_context()
        page = context.new_page()
        cdp = context.new_cdp_session(page)
        cdp.send("DOM.enable")
        cdp.send("CSS.enable")
        for edition in EDITIONS:
            name = f"wasteland-{edition}.epub"
            reference = args.corpus / f"wasteland-{edition.removesuffix('-obf')}.epub"
            original = hashes(reference)
            expected_faces = render_faces(page, cdp, reference)
            assert original.total() == len(MARKERS)
            assert set(expected_faces) == MARKERS.keys() and all(expected_faces.values()), expected_faces
            assert len({tuple(faces) for faces in expected_faces.values()}) == len(MARKERS), expected_faces
            outputs = [args.proof / tool / name for tool in tools]
            counts = [hashes(file) for file in outputs]
            out.writerow((name, "font bytes", original.total(),
                          *((original & output).total() for output in counts)))
            assert counts[0] == original, name
            if args.repeat:
                assert counts[-1] == original, (name, "repeat")
            faces = [render_faces(page, cdp, file) for file in outputs]
            for key, expected in expected_faces.items():
                same = [output.get(key) == expected for output in faces]
                out.writerow((name, f"{key} {', '.join(expected)}", 1, *(int(match) for match in same)))
                assert same[0], (name, key, expected, faces[0])
                if args.repeat:
                    assert same[-1], (name, key, expected, faces[-1])


if __name__ == "__main__":
    main()
