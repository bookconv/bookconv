#!/usr/bin/env python3
"""Audit native Word page starts against EPUB headings with print CSS."""
import argparse
from collections import Counter
import csv
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from playwright.sync_api import sync_playwright

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "docx" / "pagination"))
from audit import spine

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
PAGE = ("page", "always", "left", "right", "recto", "verso")
EXPECTED = {
    "ChapterStart", "ImportanceWins", "FollowingBlock", "PrintBreak", "InlineCssBefore",
    "ListStart", "TableStart", "RowStart",
}


def text(node):
    chunks = [
        (n.text or "") if n.tag == W + "t" else " "
        for n in node.iter()
        if n.tag in {W + "t", W + "tab"} or n.tag == W + "br" and n.get(W + "type") != "page"
    ]
    return " ".join("".join(chunks).split())


def read_word(path):
    with ZipFile(path) as archive:
        doc = ET.fromstring(archive.read("word/document.xml"))
        sheet = ET.fromstring(archive.read("word/styles.xml"))
    return doc, sheet


def word_starts(doc, styles):
    by_id = {style.get(W + "styleId"): style for style in styles.findall(W + "style")}
    default = next((key for key, style in by_id.items()
                    if style.get(W + "type") == "paragraph" and style.get(W + "default") in {"1", "true"}), None)
    for paragraph in doc.iter(W + "p"):
        prop = paragraph.find(W + "pPr/" + W + "pageBreakBefore")
        style = paragraph.find(W + "pPr/" + W + "pStyle")
        key = style.get(W + "val") if style is not None else default
        seen = set()
        while prop is None and key in by_id and key not in seen:
            seen.add(key)
            prop = by_id[key].find(W + "pPr/" + W + "pageBreakBefore")
            base = by_id[key].find(W + "basedOn")
            key = base.get(W + "val") if base is not None else None
        if prop is None:
            prop = styles.find(W + "docDefaults/" + W + "pPrDefault/" + W + "pPr/" + W + "pageBreakBefore")
        if prop is not None and prop.get(W + "val") not in {"0", "false", "off"} and (label := text(paragraph)):
            yield label


def authored_checks(root, starts):
    page_checks = sum(starts[label] > 0 for label in EXPECTED)
    no_break_checks = sum(starts[label] == 0 for label in ("ResetStays", "ScreenStays"))
    body = root.find(W + "body")
    start = None
    sections = set()
    # In Word the start type is stored at the end of the section it applies to.
    for node in body:
        if start is None and text(node):
            start = text(node)
        prop = node if node.tag == W + "sectPr" else node.find(W + "pPr/" + W + "sectPr")
        if prop is not None:
            kind = prop.find(W + "type")
            if kind is not None:
                sections.add((start, kind.get(W + "val")))
            start = None
    inline = any(
        text(link) == "InlineBeforeInlineAfter"
        and [n.tag for n in link.iter() if n.tag in {W + "t", W + "br"}] == [W + "t", W + "br", W + "t"]
        and any(n.get(W + "type") == "page" for n in link.iter(W + "br"))
        for link in root.iter(W + "hyperlink")
    )
    return page_checks, no_break_checks, int(inline), len(sections & {
        ("RectoStart", "oddPage"), ("VersoStart", "evenPage"),
    })


def forced_headings(page, path):
    labels = Counter()
    with TemporaryDirectory() as directory, ZipFile(path) as archive:
        archive.extractall(directory)
        for member in spine(archive):
            page.goto((Path(directory) / member).as_uri(), wait_until="load")
            entries = page.locator("h2,h3").evaluate_all(
                r"""(headings) => headings
                    .filter(el => el.getClientRects().length > 0)
                    .map(el => [el.innerText.replace(/\s+/g, " ").trim(), getComputedStyle(el).breakBefore])"""
            )
            labels.update(label for label, rule in entries if label and rule in PAGE)
    return labels


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("proof", type=Path)
    parser.add_argument("gutenberg", type=Path)
    parser.add_argument("complex_corpus", type=Path)
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("input", "converter", "source_forced_starts", "matching_native_starts",
                     "authored_no_break_checks", "authored_link_break", "authored_parity_sections"))
    for converter in ("pagemink", "calibre", "baseline"):
        root, styles = read_word(args.proof / converter / "css-authored.docx")
        checks = authored_checks(root, Counter(word_starts(root, styles)))
        assert converter != "pagemink" or checks == (8, 2, 1, 2), checks
        writer.writerow(("css-authored", converter, 8, *checks))

    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel="chrome", headless=True)
        page = browser.new_page()
        page.emulate_media(media="print")
        for name, source in (("pg98", args.gutenberg), ("pg1007", args.gutenberg),
                             ("childrens-literature", args.complex_corpus)):
            expected = forced_headings(page, source / f"{name}.epub")
            for converter in ("pagemink", "calibre", "baseline"):
                root, styles = read_word(args.proof / converter / f"{name}.docx")
                actual = Counter(word_starts(root, styles))
                writer.writerow((name, converter, expected.total(), (expected & actual).total(), "", "", ""))
        browser.close()


if __name__ == "__main__":
    main()
