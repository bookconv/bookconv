#!/usr/bin/env python3
"""Audit native equations in EPUBs made from the Worked equations DOCX."""
import argparse
import csv
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from playwright.sync_api import sync_playwright

MATH = "{http://www.w3.org/1998/Math/MathML}"
EXPECTED = (
    ("inline", "x12+12.5", ("msubsup",)),
    ("fraction with cube root", "a+bc3", ("mfrac", "mroot")),
    ("square root", "a−b", ("msqrt",)),
    ("matrix", "[1234]", ("mtable", "mtr", "mtd")),
    ("summation", "∑i=1nai", ("munderover", "msub")),
    ("definite integral", "∫01xdx", ("msubsup",)),
    ("function and accent", "cos\u2061θ̂", ("mover",)),
    ("prescripts and binomial", "C612=(126)", ("mmultiscripts", "mfrac")),
    ("equation array", "x+y=2x−y=0", ("mtable", "mtr")),
)


def inspect(path, root, browser):
    with ZipFile(path) as epub:
        epub.extractall(root)
        container = ET.fromstring(epub.read("META-INF/container.xml"))
        opf = Path(container.find(".//{*}rootfile").attrib["full-path"])
        package = ET.fromstring(epub.read(opf.as_posix()))
        manifest = {item.get("id"): item for item in package.findall("{*}manifest/{*}item")}
        refs = package.findall("{*}spine/{*}itemref")
        chapters = []
        marked = True
        for ref in refs:
            item = manifest[ref.attrib["idref"]]
            href = opf.parent / unquote(item.attrib["href"])
            chapter = ET.fromstring(epub.read(href.as_posix()))
            equations = chapter.findall(f".//{MATH}math")
            if equations:
                marked &= "mathml" in item.get("properties", "").split()
                chapters.append((href, equations))

    page = browser.new_page(viewport={"width": 900, "height": 700})
    page.route("**/*", lambda route: route.continue_() if route.request.url.startswith("file:") else route.abort())
    for href, source in chapters:
        page.goto((root / href).as_uri(), wait_until="load")
        rendered = page.locator("math").evaluate_all("""equations => equations.map(eq => {
            const rect = eq.getBoundingClientRect();
            return [rect.width, rect.height, getComputedStyle(eq).display];
        })""")
        assert len(source) == len(rendered)
        for node, (width, height, display) in zip(source, rendered):
            yield (node, width > 0 and height > 0, display, marked)
    page.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("epubs", type=Path, nargs="+")
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("converter", "equation", "native_mathml", "mathml_manifest",
                     "structure_matches", "text_matches", "visible_in_chrome", "display_matches"))
    with TemporaryDirectory() as directory, sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel="chrome")
        for path in args.epubs:
            equations = list(inspect(path, Path(directory) / path.stem, browser))
            if len(equations) > len(EXPECTED):
                raise ValueError(f"{path}: unexpected duplicate equations")
            for index, (label, source_text, tags) in enumerate(EXPECTED):
                if index >= len(equations):
                    writer.writerow((path.stem, label, 0, 0, 0, 0, 0, 0))
                    continue
                node, visible, display, marked = equations[index]
                structure = all(node.find(f".//{MATH}{tag}") is not None for tag in tags)
                text = "".join(node.itertext())
                text = "".join(text.split())
                display_matches = ("block" in display) == (index > 0)
                writer.writerow((path.stem, label, 1, int(marked), int(structure),
                                 int(text == source_text), int(visible), int(display_matches)))
        browser.close()


if __name__ == "__main__":
    main()
