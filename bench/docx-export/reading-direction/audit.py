#!/usr/bin/env python3
"""Compare explicit reading direction on matching EPUB and Word text blocks."""
import argparse
from collections import Counter
import csv
from pathlib import Path
import posixpath
import sys
from unicodedata import bidirectional
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from audit_notes import WORD, epub_text, normalized, word_text

BLOCKS = {"p", "h1", "h2", "h3", "h4", "h5", "h6", "li", "td", "th", "caption"}
TRUE = {"1", "true", "on"}
FALSE = {"0", "false", "off"}
SCOPES = Counter([("rtl", "שלום עולם"), ("rtl", "123 القاهرة"),
                  ("rtl", "وجهة"), ("ltr", "Ignore")])


def chapters(path):
    with ZipFile(path) as book:
        container = ET.fromstring(book.read("META-INF/container.xml"))
        package = container.find(".//{*}rootfile").attrib["full-path"]
        opf = ET.fromstring(book.read(package))
        items = {item.get("id"): item for item in opf.find("{*}manifest")}
        for ref in opf.find("{*}spine"):
            item = items[ref.get("idref")]
            if item.get("media-type") == "application/xhtml+xml":
                member = posixpath.normpath(posixpath.join(
                    posixpath.dirname(package), unquote(item.attrib["href"])
                ))
                yield ET.fromstring(book.read(member))


def name(element):
    return element.tag.rsplit("}", 1)[-1]


def html_direction(element):
    direction = element.get("dir", "").strip().lower()
    if direction in {"ltr", "rtl", "auto"}:
        return direction
    return "auto" if name(element) == "bdi" else None


def auto_text(element):
    yield element.text or ""
    for child in element:
        if html_direction(child) is None and name(child) not in {"script", "style", "textarea"}:
            yield from auto_text(child)
        yield child.tail or ""


def epub_blocks(element, rtl=False):
    tag = name(element)
    if tag in {"head", "script", "style", "template"} or "hidden" in element.attrib:
        return
    own = html_direction(element)
    if own == "auto":
        strong = (bidi for text in auto_text(element) for ch in text
                  if (bidi := bidirectional(ch)) in {"L", "R", "AL"})
        rtl = next(strong, "L") != "L"
    elif own:
        rtl = own == "rtl"
    if tag in BLOCKS and not any(name(child) in BLOCKS for child in element.iter() if child is not element):
        text = normalized(epub_text(element))
        if text:
            yield text, rtl
    for child in element:
        yield from epub_blocks(child, rtl)


def word_document(path):
    with ZipFile(path) as docx:
        return ET.fromstring(docx.read("word/document.xml")), ET.fromstring(docx.read("word/styles.xml"))


def word_rtl(root, styles):
    ns = {"w": WORD[1:-1]}

    def value(element, path):
        node = element.find(path, ns)
        return node.get(WORD + "val", "1") if node is not None else None

    by_id = {style.get(WORD + "styleId"): style for style in styles.findall("w:style", ns)}
    default = next((key for key, style in by_id.items()
                    if style.get(WORD + "type") == "paragraph" and style.get(WORD + "default") in TRUE), None)
    for paragraph in root.iter(WORD + "p"):
        bidi = value(paragraph, "w:pPr/w:bidi")
        key = value(paragraph, "w:pPr/w:pStyle") or default
        seen = set()
        while bidi is None and key in by_id and key not in seen:
            seen.add(key)
            bidi = value(by_id[key], "w:pPr/w:bidi")
            key = value(by_id[key], "w:basedOn")
        if bidi is None:
            bidi = value(styles, "w:docDefaults/w:pPrDefault/w:pPr/w:bidi")
        if bidi is not None and bidi not in FALSE:
            if text := normalized(word_text(paragraph)):
                yield text


def html_rtl(path):
    return Counter(text for root in chapters(path) for text, rtl in epub_blocks(root) if rtl)


def epub_scopes(path):
    nodes = [node for root in chapters(path) for node in root.iter()]
    embeds = Counter((n.get("dir"), normalized(epub_text(n))) for n in nodes
                     if name(n) in {"span", "bdi", "a"} and n.get("dir"))
    overrides = Counter((n.get("dir"), normalized(epub_text(n))) for n in nodes
                        if name(n) == "bdo")
    return embeds, overrides


def check_fixture(root, rebuilt):
    ns = {"w": WORD[1:-1]}
    paragraphs = {normalized(word_text(node)): node for node in root.iter(WORD + "p")}
    for text in ("עברית", "Ignore 123 العربية", "ראשון", "الجدول", "يمين", "خلية"):
        assert paragraphs[text].find("w:pPr/w:bidi", ns) is not None, text
    for text in ("... 456 English", "Second", "Left", "Row override"):
        assert paragraphs[text].find("w:pPr/w:bidi", ns) is None, text
    for text in ("ראשון", "Second"):
        assert paragraphs[text].find("w:pPr/w:numPr", ns) is not None, text
    assert root.find(".//w:tblPr/w:bidiVisual", ns) is not None

    scopes = Counter((node.get(WORD + "val"), normalized(word_text(node)))
                     for node in root.iter(WORD + "dir"))
    assert scopes == SCOPES, scopes
    override = root.find(".//w:bdo", ns)
    assert override.get(WORD + "val") == "rtl" and word_text(override) == "ABC"
    assert root.find(".//w:dir/w:hyperlink", ns) is not None

    nodes = list(next(chapters(rebuilt)).iter())
    def text(node):
        return normalized(epub_text(node))

    embeds, overrides = epub_scopes(rebuilt)
    assert embeds == SCOPES, embeds
    assert overrides == Counter([("rtl", "ABC")]), overrides
    assert any(name(n) == "table" and n.get("dir") == "rtl" for n in nodes)
    assert any(name(n) == "li" and n.get("dir") == "rtl" and text(n) == "ראשון" for n in nodes)
    assert any(name(n) == "p" and n.get("dir") == "ltr" and text(n) == "Row override" for n in nodes)
    assert any(name(n) == "a" and n.get("href") == "https://example.org/" and text(n) == "وجهة" for n in nodes)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("proof", type=Path, help="Directory with converted files")
    parser.add_argument("corpus", type=Path, help="Directory with the two published EPUBs")
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("book", "converter", "source_rtl_blocks", "exact_text_blocks_in_word",
                     "exact_rtl_blocks_in_word", "native_inline_scopes", "native_overrides",
                     "native_rtl_tables", "exact_rtl_blocks_after_same_docx_import",
                     "matching_inline_scopes_after_same_docx_import",
                     "matching_overrides_after_same_docx_import"))
    for book in ("authored", "israelsailing", "regime-anticancer-arabic"):
        source = (args.proof if book == "authored" else args.corpus) / f"{book}.epub"
        expected = html_rtl(source)
        for converter in ("pagemink", "calibre", "baseline"):
            root, styles = word_document(args.proof / converter / f"{book}.docx")
            all_text = Counter(normalized(word_text(node)) for node in root.iter(WORD + "p"))
            word_match = (expected & Counter(word_rtl(root, styles))).total()
            rebuilt = args.proof / "roundtrip" / f"{book}.epub"
            if converter == "pagemink" and book == "authored":
                check_fixture(root, rebuilt)
            imported = {
                "pagemink": rebuilt,
                "calibre": args.proof / "calibre-import" / f"{book}.epub",
                "baseline": args.proof / "baseline-import" / f"{book}.epub",
            }[converter]
            roundtrip = (expected & html_rtl(imported)).total()
            embeds, overrides = "", ""
            if book == "authored":
                actual_embeds, actual_overrides = epub_scopes(imported)
                embeds = (SCOPES & actual_embeds).total()
                overrides = actual_overrides[("rtl", "ABC")]
            writer.writerow((book, converter, expected.total(), (expected & all_text).total(),
                             word_match, len(list(root.iter(WORD + "dir"))),
                             len(list(root.iter(WORD + "bdo"))),
                             len(list(root.iter(WORD + "bidiVisual"))), roundtrip, embeds, overrides))


if __name__ == "__main__":
    main()
