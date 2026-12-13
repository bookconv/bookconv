#!/usr/bin/env python3
"""Compare Chromium list markers in EPUB with corresponding Word numbering."""

import argparse
from collections import Counter
import csv
from pathlib import Path
import posixpath
import sys
from urllib.parse import quote, unquote, urlparse
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from playwright.sync_api import sync_playwright

WORD = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
FORMATS = {
    "decimal": "decimal",
    "lowerLetter": "lower-alpha",
    "upperLetter": "upper-alpha",
    "lowerRoman": "lower-roman",
    "upperRoman": "upper-roman",
    "none": "none",
}
BULLETS = {"•": "disc", "◦": "circle", "▪": "square"}
SOURCE_ITEMS = """() => {
    const visible = el => {
        for (let current = el; current; current = current.parentElement) {
            if (getComputedStyle(current).display === 'none') return false;
        }
        return true;
    };
    const opening = el => {
        let text = '';
        for (const child of el.childNodes) {
            if (child.nodeType === Node.ELEMENT_NODE) {
                const display = getComputedStyle(child).display;
                if (display === 'none') continue;
                if (['ul', 'ol'].includes(child.localName)) return text;
                if (['block', 'list-item', 'table', 'flex', 'grid', 'flow-root'].includes(display)) {
                    return text.trim() || child.innerText || child.textContent;
                }
            }
            text += child.textContent;
        }
        return text;
    };
    return [...document.querySelectorAll('li')].filter(el => {
        return ['ol', 'ul'].includes(el.parentElement.localName) && visible(el);
    }).map(el => {
        const list = el.parentElement;
        const items = [...list.children].filter(child => child.localName === 'li' && visible(child));
        const step = list.reversed ? -1 : 1;
        let value = list.hasAttribute('start') ? list.start : list.reversed ? items.length : 1;
        for (const item of items) {
            if (item.hasAttribute('value')) value = item.value;
            if (item === el) break;
            value += step;
        }
        const type = getComputedStyle(el).listStyleType.replace(/-latin$/, '-alpha');
        const text = el.cloneNode(true);
        text.querySelectorAll('ul, ol, script, style').forEach(node => node.remove());
        return {type, value, text: text.textContent, opening: opening(el)};
    });
}"""


def normalized(text):
    return " ".join(text.split())


def epub_items(browser, epub):
    with ZipFile(epub) as archive:
        package = ET.fromstring(archive.read("META-INF/container.xml")).find(".//{*}rootfile")
        opf = package.get("full-path")
        root = ET.fromstring(archive.read(opf))
        manifest = {item.get("id"): item for item in root.find("{*}manifest")}
        members = {
            posixpath.normpath(posixpath.join(posixpath.dirname(opf), unquote(item.get("href")))): item.get("media-type")
            for item in manifest.values()
        }

        def serve(route):
            url = urlparse(route.request.url)
            member = unquote(url.path).lstrip("/")
            if url.netloc != "epub.invalid" or member not in members:
                return route.abort()
            route.fulfill(
                body=archive.read(member),
                content_type=members[member],
                headers={"Content-Security-Policy": "script-src 'none'"},
            )

        page = browser.new_page()
        page.route("**/*", serve)
        items = []
        try:
            for reference in root.find("{*}spine"):
                item = manifest.get(reference.get("idref"))
                if item is None or item.get("media-type") not in {"application/xhtml+xml", "text/html"}:
                    continue
                path = posixpath.normpath(posixpath.join(posixpath.dirname(opf), unquote(item.get("href"))))
                page.goto("http://epub.invalid/" + quote(path), wait_until="load")
                items.extend(page.evaluate(SOURCE_ITEMS))
        finally:
            page.close()
        # The comparison selects the marker categories with source examples.
        return [item for item in items
                if item["type"] in {"lower-alpha", "upper-alpha", "lower-roman", "upper-roman", "none"}
                and normalized(item["text"])]


def value(node, name, default=None):
    child = node.find(WORD + name)
    return default if child is None else child.get(WORD + "val", default)


def word_paragraphs(path):
    with ZipFile(path) as archive:
        main = ET.fromstring(archive.read("word/document.xml"))
        numbers, abstracts = {}, {}
        if "word/numbering.xml" in archive.namelist():
            tree = ET.fromstring(archive.read("word/numbering.xml"))
            abstracts = {
                node.get(WORD + "abstractNumId"): {lvl.get(WORD + "ilvl"): lvl for lvl in node.findall(WORD + "lvl")}
                for node in tree.findall(WORD + "abstractNum")
            }
            numbers = {node.get(WORD + "numId"): node for node in tree.findall(WORD + "num")}

    next_value = {}
    for paragraph in main.iter(WORD + "p"):
        text = normalized("".join(node.text or "" for node in paragraph.iter(WORD + "t")))
        props = paragraph.find(f"{WORD}pPr/{WORD}numPr")
        if props is None:
            yield text, "unnumbered", None
            continue
        key = value(props, "numId"), value(props, "ilvl", "0")
        num = numbers.get(key[0])
        if num is None:
            yield text, "unnumbered", None
            continue
        level = abstracts.get(value(num, "abstractNumId"), {}).get(key[1])
        override = next((node for node in num.findall(WORD + "lvlOverride") if node.get(WORD + "ilvl") == key[1]), None)
        if override is not None and override.find(WORD + "lvl") is not None:
            level = override.find(WORD + "lvl")
        if level is None:
            yield text, "unresolved", None
            continue
        start = int(value(level, "start", "1"))
        if override is not None:
            start = int(value(override, "startOverride", str(start)))
        ordinal = next_value.get(key, start)
        next_value[key] = ordinal + 1
        word_format = value(level, "numFmt")
        label = value(level, "lvlText", "")
        if word_format == "bullet":
            yield text, BULLETS.get(label, label), None
        elif "%" not in label and word_format != "none":
            yield text, "literal", label
        else:
            yield text, FORMATS.get(word_format, word_format), ordinal


def alphabetic(ordinal, uppercase):
    letters = []
    first = ord("A" if uppercase else "a")
    while ordinal > 0:
        ordinal, remainder = divmod(ordinal - 1, 26)
        letters.append(chr(first + remainder))
    return "".join(reversed(letters)) + "."


def audit(source, docx):
    paragraphs = list(word_paragraphs(docx))
    compact = ["".join(text.split()) for text, _, _ in paragraphs]
    cursor = 0
    for item in source:
        text = "".join(item["text"].split())
        expected = item["type"]
        ordinal = item["value"]
        # Match the entire item when possible. If the converter split it into
        # multiple paragraphs, select the longest matching opening paragraph.
        opening = "".join(item["opening"].split())
        index = next((i for i in range(cursor, len(compact)) if compact[i] == text), None)
        if index is None and opening and text.startswith(opening):
            index = next((i for i in range(cursor, len(compact)) if compact[i] == opening), None)
        if index is None:
            index = max((i for i in range(cursor, len(compact))
                         if len(compact[i]) >= 12 and text.startswith(compact[i])),
                        default=None, key=lambda i: len(compact[i]))
        if index is None:
            yield "missing"
            continue
        cursor = index + 1
        _, marker, number = paragraphs[index]
        if expected == "none":
            yield "match" if marker in {"none", "unnumbered"} else "wrong_marker"
        elif expected.endswith("-alpha") and marker in {expected, "literal"}:
            first = ord("A" if expected.startswith("upper") else "a")
            label = alphabetic(ordinal, expected.startswith("upper"))
            if marker == expected and number > 0:
                repeats, index = divmod(number - 1, 26)
                number = (chr(first + index) * (repeats + 1) + ".") if repeats + 2 == len(label) else None
            yield "match" if number == label else "wrong_ordinal"
        elif marker != expected:
            yield "wrong_marker"
        else:
            yield "match" if number == ordinal else "wrong_ordinal"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("docx_dir", type=Path)
    parser.add_argument("epubs", type=Path, nargs="+")
    parser.add_argument("--chromium", type=Path, help="Use an existing Chromium executable")
    args = parser.parse_args()
    output = csv.writer(sys.stdout, lineterminator="\n")
    columns = ("match", "wrong_marker", "wrong_ordinal", "missing")
    output.writerow(("file", "source_items", *columns))
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(executable_path=args.chromium)
        for epub in args.epubs:
            items = epub_items(browser, epub)
            docx = args.docx_dir / epub.with_suffix(".docx").name
            counts = Counter(audit(items, docx)) if docx.is_file() else {"missing": len(items)}
            output.writerow((epub.name, len(items), *(counts.get(key, 0) for key in columns)))
        browser.close()


if __name__ == "__main__":
    main()
