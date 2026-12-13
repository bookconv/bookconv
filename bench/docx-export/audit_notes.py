#!/usr/bin/env python3
"""Compare typed EPUB note references with native Word references and note text."""

import argparse
from collections import Counter
import csv
from pathlib import Path
import posixpath
import sys
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from audit_drop_cap import WORD

OPS = "{http://www.idpf.org/2007/ops}"


def normalized(text):
    return " ".join(text.split())


def location(base, href):
    url = urlsplit(href)
    if url.scheme or url.netloc or not url.fragment:
        return None
    path = posixpath.normpath(posixpath.join(posixpath.dirname(base), unquote(url.path))) if url.path else base
    return path, unquote(url.fragment)


def kind(node):
    semantics = node.get(OPS + "type", "").split() + node.get("role", "").split()
    if any(value in {"rearnote", "endnote", "doc-endnote"} for value in semantics):
        return "endnote"
    if any(value in {"note", "footnote", "doc-footnote"} for value in semantics):
        return "footnote"
    return None


def epub_text(node):
    chunks = [node.text or ""]
    for child in node:
        tag = child.tag.rsplit("}", 1)[-1]
        chunks.append(" " if tag == "br" else epub_text(child))
        if tag in {"p", "div", "li", "blockquote", "td", "th"}:
            chunks.append(" ")
        chunks.append(child.tail or "")
    return "".join(chunks)


def word_text(paragraph):
    values = {WORD + "br": " ", WORD + "tab": " ", WORD + "cr": " ", WORD + "noBreakHyphen": "‑"}
    return "".join((node.text or "") if node.tag == WORD + "t" else values.get(node.tag, "")
                   for node in paragraph.iter())


def epub_notes(path):
    with ZipFile(path) as book:
        def xml(member):
            return ET.fromstring(book.read(member))

        package = xml("META-INF/container.xml").find(".//{*}rootfile").get("full-path")
        opf = xml(package)
        items = {item.get("id"): item for item in opf.find("{*}manifest")}
        notes, references = {}, []
        for ref in opf.find("{*}spine"):
            item = items.get(ref.get("idref"))
            if item is None or item.get("media-type") not in {"application/xhtml+xml", "text/html"}:
                continue
            member = posixpath.normpath(posixpath.join(posixpath.dirname(package), unquote(item.get("href"))))
            body = xml(member).find("{*}body")
            if body is None:
                continue
            for node in body.iter():
                note_type = kind(node)
                if node.get("id") and note_type:
                    notes[member, node.get("id")] = note_type, normalized(epub_text(node))
                if node.tag.rsplit("}", 1)[-1] == "a" and (
                    "noteref" in node.get(OPS + "type", "").split() or "doc-noteref" in node.get("role", "").split()
                ):
                    if node.get("href"):
                        target = location(member, node.get("href"))
                        references.append((target, normalized("".join(node.itertext()))))
        return [(notes[target][0], label, notes[target][1]) for target, label in references if target in notes]


def word_notes(path):
    with ZipFile(path) as book:
        main = ET.fromstring(book.read("word/document.xml"))
        parts = {}
        for note_type in ("footnote", "endnote"):
            name = f"word/{note_type}s.xml"
            if name in book.NameToInfo:
                root = ET.fromstring(book.read(name))
                for note in root.findall(WORD + note_type):
                    text = normalized(" ".join(word_text(paragraph) for paragraph in note.iter(WORD + "p")))
                    parts[note_type, note.get(WORD + "id")] = text

        numbers = Counter()
        result = []
        for run in main.iter(WORD + "r"):
            elements = list(run)
            for index, ref in enumerate(elements):
                kind_name = ref.tag.removeprefix(WORD).removesuffix("Reference")
                if ref.tag not in {WORD + "footnoteReference", WORD + "endnoteReference"}:
                    continue
                label = ""
                if ref.get(WORD + "customMarkFollows") in {"1", "true", "on"}:
                    if index + 1 < len(elements) and elements[index + 1].tag == WORD + "t":
                        label = normalized(elements[index + 1].text or "")
                else:
                    numbers[kind_name] += 1
                    label = str(numbers[kind_name])
                result.append((kind_name, label, parts.get((kind_name, ref.get(WORD + "id")))))
        return result


def compare(source, rebuilt):
    # Word displays a local mark at the start of the note. Treat that mark
    # as presentation when the rest matches a source body in full.
    bodies = {text for _, _, text in source}
    converted = []
    for note_type, label, text in rebuilt:
        if text not in bodies and text and label and text.startswith(label + " ") and text[len(label) + 1:] in bodies:
            text = text[len(label) + 1:]
        converted.append((note_type, label, text))

    def overlap(key):
        expected = Counter(key(*item) for item in source)
        actual = Counter(key(*item) for item in converted)
        return sum((expected & actual).values())

    return (
        sum(note_type == "footnote" for note_type, _, _ in source),
        sum(note_type == "endnote" for note_type, _, _ in source),
        sum(note_type == "footnote" for note_type, _, _ in rebuilt),
        sum(note_type == "endnote" for note_type, _, _ in rebuilt),
        sum(text is not None for _, _, text in rebuilt),
        overlap(lambda kind, label, text: text),
        overlap(lambda kind, label, text: (kind, text)),
        sum((Counter(source) & Counter(converted)).values()),
        source == converted,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("rebuilt", type=Path)
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("file", "source_footnote_refs", "source_endnote_refs", "word_footnote_refs",
                     "word_endnote_refs", "resolved_word_refs", "matching_note_bodies",
                     "matching_body_and_kind", "matching_body_kind_and_mark", "ordered_matches"))
    for docx in sorted(args.rebuilt.glob("*.docx")):
        epub = args.source / docx.with_suffix(".epub").name
        writer.writerow((epub.name, *compare(epub_notes(epub), word_notes(docx))))


if __name__ == "__main__":
    main()
