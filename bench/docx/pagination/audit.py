#!/usr/bin/env python3
"""Print EPUB spine documents in Chrome and measure text positions across page boundaries."""
import argparse
import csv
from io import BytesIO
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from unicodedata import normalize
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from playwright.sync_api import sync_playwright
from pypdf import PdfReader

CASES = {
    "authored": [
        ("cached layout hint", "Opening", "CachedNeighbor", 0),
        ("direct paragraph property", "CachedNeighbor", "DirectStart", 1),
        ("manual break inside a link", "ManualBefore", "ManualAfter", 1),
        ("inherited paragraph style", "ManualAfter", "StyledStart", 1),
        ("explicit false overrides style", "StyledStart", "DisabledStart", 0),
        ("ordinary line break", "DisabledStart", "LineAfter", 0),
        ("numbered item", "ListLead", "ListStart", 1),
        ("continuous section", "ContinuousTail", "ContinuousHead", 0),
        ("section beginning with a table", "SectionTail", "SectionTable", 1),
        ("subsequent table row", "SectionTable", "RowStart", 1),
        ("odd-page section", "OddTail", "OddStart", 1),
        ("even-page section", "OddStart", "EvenStart", 1),
    ],
    "fdo74566": [("standalone manual break", "First Page Second Line", "Second Page First line", 1)],
    "tdf140182_extraPagebreak": [("adjacent manual and section breaks", "non-floating table", "Page 2", 1)],
    "tdf89377_tableWithBreakBeforeParaStyle": [
        ("breaks on first rows of consecutive tables", "Paragraph style with PageBreak", "Paragraph with normal style", 1)
    ],
}


def spine(archive):
    container = ET.fromstring(archive.read("META-INF/container.xml"))
    package = Path(container.find(".//{*}rootfile").attrib["full-path"])
    root = ET.fromstring(archive.read(package.as_posix()))
    items = {item.attrib["id"]: unquote(item.attrib["href"]) for item in root.find("{*}manifest")}
    return [package.parent / items[ref.attrib["idref"]] for ref in root.find("{*}spine")
            if ref.get("linear") != "no"]


def print_pages(browser_page, path):
    texts = []
    with TemporaryDirectory() as directory, ZipFile(path) as archive:
        archive.extractall(directory)
        for member in spine(archive):
            browser_page.goto((Path(directory) / member).as_uri(), wait_until="load")
            pdf = PdfReader(BytesIO(browser_page.pdf(format="Letter")))
            texts.extend(" ".join(normalize("NFKC", page.extract_text()).split()) for page in pdf.pages)
    return texts


def page_for(texts, marker):
    pages = [number for number, text in enumerate(texts, 1) if marker in text]
    return pages[0] if len(pages) == 1 else None


def check_bookconv_markup(path):
    with ZipFile(path) as archive:
        body = ET.fromstring(archive.read(spine(archive)[0].as_posix())).find("{*}body")
        css = archive.read("OEBPS/docx.css").decode()
    classes = {n.attrib["class"]: n for n in body.iter() if "class" in n.attrib}
    assert classes["bookconv-page-odd"].text == "OddStart"
    assert classes["bookconv-page-even"].text == "EvenStart"
    assert "break-before:recto" in css and "break-before:verso" in css
    assert any(n.get("class") == "bookconv-page-before" for n in body.iterfind(".//{*}tr"))
    linked = next(n for n in body.iterfind(".//{*}a")
                  if n.find(".//{*}span[@class='bookconv-page-inline']") is not None)
    assert "".join(linked.itertext()) == "ManualBeforeManualAfter"
    assert "".join(text for n in linked.findall("{*}strong") for text in n.itertext()) == "ManualBeforeManualAfter"


def check_parity(path):
    from weasyprint import HTML, __version__

    with TemporaryDirectory() as directory, ZipFile(path) as archive:
        member, = spine(archive)
        archive.extractall(directory)
        pdf = PdfReader(BytesIO(HTML(filename=str(Path(directory) / member)).write_pdf()))
    texts = [" ".join(page.extract_text().split()) for page in pdf.pages]
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("renderer_version", "marker", "expected_parity", "page", "matches"))
    for marker, parity in (("OddStart", 1), ("EvenStart", 0)):
        number = page_for(texts, marker)
        matches = number is not None and number % 2 == parity
        writer.writerow((__version__, marker, "odd" if parity else "even", number, str(matches).lower()))
        assert matches, (marker, number)
    assert texts[page_for(texts, "OddStart") - 2] == "", "missing blank page before odd section"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("proof", type=Path, help="Directory with baseline, calibre and bookconv outputs")
    parser.add_argument("--parity", action="store_true", help="Check requested page sides in WeasyPrint")
    args = parser.parse_args()
    if args.parity:
        check_parity(args.proof / "bookconv" / "authored.epub")
        return
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("input", "converter", "check", "expected_page_delta", "first_page", "second_page", "matches"))
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel="chrome", headless=True)
        page = browser.new_page()
        for name, checks in CASES.items():
            for converter in ("bookconv", "calibre", "baseline"):
                path = args.proof / converter / f"{name}.epub"
                if name == "authored" and converter == "bookconv":
                    check_bookconv_markup(path)
                texts = print_pages(page, path)
                for check, before, after, expected in checks:
                    first, second = page_for(texts, before), page_for(texts, after)
                    matches = first is not None and second is not None and second - first == expected
                    writer.writerow((name, converter, check, expected, first, second, str(matches).lower()))
        browser.close()


if __name__ == "__main__":
    main()
