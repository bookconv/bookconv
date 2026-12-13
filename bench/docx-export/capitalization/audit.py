#!/usr/bin/env python3
"""Measure editable capitalization in Word and computed capitalization in EPUB."""
import argparse
from collections import Counter
import csv
from pathlib import Path
import re
import sys
from tempfile import TemporaryDirectory
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from playwright.sync_api import sync_playwright

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
MODES = ("caps", "smallCaps")
BOOKS = ("childrens-literature", "moby-dick", "pg26639")
TOOLS = ("bookconv", "calibre", "baseline")
WORDS = re.compile(r"[^\W\d_]+", flags=re.UNICODE)
EPUB_CASES = {"Small One": "smallCaps", "Upper Two": "caps",
              "Inherited Three": "smallCaps", "Normal Four": "normal",
              "Inline Five": "smallCaps"}
WORD_CASES = {"DirectSmall": "smallCaps", "DirectUpper": "caps",
              "ParagraphSmall": "smallCaps", "ParagraphToggle": "normal",
              "DirectReset": "normal", "CharacterToggle": "normal",
              "FalseStyle": "smallCaps", "LinkedSmall": "smallCaps"}

SCAN_XHTML = """() => {
    const runs = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let text; (text = walker.nextNode()); ) {
        if (!text.nodeValue.trim()) continue;
        const parent = text.parentElement;
        const style = getComputedStyle(parent);
        if (style.visibility !== 'visible' || !parent.getClientRects().length) continue;
        const mode = style.textTransform.split(' ').includes('uppercase') ? 'caps'
            : style.fontVariantCaps === 'small-caps' ? 'smallCaps' : 'normal';
        runs.push([text.nodeValue, mode]);
    }
    return runs;
}"""


def epub_runs(page, path):
    with TemporaryDirectory() as directory, ZipFile(path) as archive:
        archive.extractall(directory)
        container = ET.fromstring(archive.read("META-INF/container.xml"))
        package = Path(container.find(".//{*}rootfile").get("full-path"))
        root = ET.fromstring(archive.read(package.as_posix()))
        items = {item.get("id"): unquote(item.get("href")) for item in root.find("{*}manifest")}
        for ref in root.find("{*}spine"):
            if ref.get("linear") != "no":
                file = Path(directory) / package.parent / items[ref.get("idref")]
                page.goto(file.as_uri(), wait_until="load")
                yield from page.evaluate(SCAN_XHTML)


def value(element, path):
    node = element.find(path)
    return node.get(W + "val") if node is not None else None


def properties(element):
    if element is None:
        return {}
    return {name: node.get(W + "val", "true") in ("true", "1", "on")
            for name in MODES if (node := element.find(W + name)) is not None}


def word_runs(path):
    with ZipFile(path) as archive:
        document = ET.fromstring(archive.read("word/document.xml"))
        styles = ET.fromstring(archive.read("word/styles.xml"))
    definitions = {style.get(W + "styleId"): style for style in styles.findall(W + "style")}
    normal = next((style.get(W + "styleId") for style in definitions.values()
                   if style.get(W + "type") == "paragraph" and
                   style.get(W + "default") in ("true", "1", "on")), None)
    defaults = properties(styles.find(f"{W}docDefaults/{W}rPrDefault/{W}rPr"))

    def apply_style(run, name):
        chain = []
        while name in definitions and name not in chain:
            chain.append(name)
            name = value(definitions[name], W + "basedOn")
        for key in reversed(chain):
            for flag, on in properties(definitions[key].find(W + "rPr")).items():
                if on:
                    run[flag] = not run.get(flag, False)

    for paragraph in document.iter(W + "p"):
        inherited = defaults.copy()
        apply_style(inherited, value(paragraph, f"{W}pPr/{W}pStyle") or normal)
        for run in paragraph.iter(W + "r"):
            formatting = inherited.copy()
            apply_style(formatting, value(run, f"{W}rPr/{W}rStyle"))
            formatting.update(properties(run.find(W + "rPr")))
            mode = next((flag for flag in MODES if formatting.get(flag)), "normal")
            text = "".join(t.text or "" for t in run.findall(W + "t"))
            if text.strip():
                yield text, mode


def counts(runs):
    return Counter((word, mode) for text, mode in runs for word in WORDS.findall(text))


def score_cases(runs, expected):
    actual = counts(runs)
    return sum(all(actual[word, mode] == 1 for word in phrase.split())
               for phrase, mode in expected.items())


def fixture(output):
    here = Path(__file__).resolve().parent
    with (ZipFile(here.parents[2] / "tests/fixtures/field-journal.docx") as source,
          ZipFile(output, "w") as target):
        overrides = {f"word/{name}": (here / name).read_bytes()
                     for name in ("document.xml", "styles.xml")}
        for member in source.infolist():
            data = overrides.get(member.filename)
            target.writestr(member, source.read(member) if data is None else data)


def report(args):
    proof = args.proof.resolve()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("route", "input", "check", "expected", *TOOLS))
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel="chrome")
        page = browser.new_page()
        authored = list(epub_runs(page, proof / "source/authored.epub"))
        assert score_cases(authored, EPUB_CASES) == len(EPUB_CASES)
        for name in BOOKS:
            parent = args.gutenberg if name.startswith("pg") else args.complex
            source = counts(epub_runs(page, parent / f"{name}.epub"))
            outputs = [counts(word_runs(proof / tool / f"{name}.docx")) for tool in TOOLS]
            for mode in MODES:
                expected = Counter({k: v for k, v in source.items() if k[1] == mode})
                writer.writerow(("epub_to_docx", name, mode, expected.total(),
                                 *((expected & output).total() for output in outputs)))
        report_cases(writer, "epub_to_docx", EPUB_CASES,
                     [list(word_runs(proof / tool / "authored.docx")) for tool in TOOLS])
        assert score_cases(word_runs(proof / "source/word-authored.docx"), WORD_CASES) == len(WORD_CASES)
        report_cases(writer, "docx_to_epub", WORD_CASES,
                     [list(epub_runs(page, proof / tool / "word-authored.epub")) for tool in TOOLS])


def report_cases(writer, route, cases, outputs):
    scores = [score_cases(output, cases) for output in outputs]
    writer.writerow((route, "authored", "cases", len(cases), *scores))
    for phrase, mode in cases.items():
        writer.writerow((route, "authored", f"{phrase} ({mode})", 1,
                         *(score_cases(output, {phrase: mode}) for output in outputs)))
    assert scores[0] == len(cases), f"Bookconv failed a case on {route}"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("fixture").add_argument("output", type=Path)
    audit = commands.add_parser("report")
    audit.add_argument("proof", type=Path)
    audit.add_argument("gutenberg", type=Path)
    audit.add_argument("complex", type=Path)
    args = parser.parse_args()
    if args.command == "fixture":
        fixture(args.output)
    else:
        report(args)
