#!/usr/bin/env python3
"""Measure plain-text fidelity in both directions on the pinned titles."""

import argparse
from collections import Counter
import csv
import json
from pathlib import Path
import sys
from xml.etree import ElementTree as ET
from zipfile import ZipFile

BENCH = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BENCH))
from fidelity import archive_path, epub_content, phrases, words


def text_with_breaks(node):
    chunks = [node.text or ""]
    for child in node:
        if child.tag.rsplit("}", 1)[-1] == "br":
            chunks.append("\n")
        else:
            chunks.append(text_with_breaks(child))
        chunks.append(child.tail or "")
    return "".join(chunks)


def epub_lines(path):
    with ZipFile(path) as book:
        container = ET.fromstring(book.read("META-INF/container.xml"))
        opf_path = container.find(".//{*}rootfile").attrib["full-path"]
        package = ET.fromstring(book.read(opf_path))
        manifest = {item.attrib["id"]: item.attrib["href"] for item in package.findall("./{*}manifest/{*}item")}
        lines = []
        for item in package.findall("./{*}spine/{*}itemref"):
            chapter = ET.fromstring(book.read(archive_path(opf_path, manifest[item.attrib["idref"]])))
            for node in chapter.find("{*}body").iter():
                if node.tag.rsplit("}", 1)[-1] in {"p", "h1", "h2", "h3"}:
                    lines.extend(line for line in text_with_breaks(node).splitlines() if line.strip())
        return lines


def write_epubcheck_report(items, outputs, report):
    with report.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("id", "tool", "version", "fatals", "errors", "warnings", "message_ids"))
        for tool in ("bookconv", "calibre"):
            for item in sorted(items, key=lambda item: item["id"]):
                name = item["id"]
                path = outputs / tool / "epubcheck" / f"{name}.epub.json"
                result = json.loads(path.read_text(encoding="utf-8"))
                check = result["checker"]
                ids = Counter(message["ID"] for message in result["messages"])
                writer.writerow((name, tool, check["checkerVersion"], check["nFatal"], check["nError"],
                                 check["nWarning"], " ".join(f"{key}={ids[key]}" for key in sorted(ids))))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("texts", type=Path)
    parser.add_argument("epubs", type=Path)
    parser.add_argument("outputs", type=Path, help="folder with bookconv/calibre import and export subfolders")
    parser.add_argument("report", type=Path)
    parser.add_argument("--epubcheck-report", type=Path, help="summarize EPUBCheck JSON reports for both tools")
    args = parser.parse_args()
    with Path(__file__).with_name("txt-inputs.csv").open(newline="", encoding="utf-8") as stream:
        items = list(csv.DictReader(stream))
    with args.report.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("id", "tool", "route", "reference_tokens", "output_tokens", "matched_tokens",
                         "reference_five_token_phrases", "matched_five_token_phrases", "exact_nonblank_lines"))
        for item in items:
            name = item["id"]
            text = (args.texts / item["filename"]).read_text(encoding="utf-8-sig")
            lines = [line for line in text.splitlines() if line.strip()]
            from_epub, _ = epub_content(args.epubs / f"{name}.epub")
            for tool in ("bookconv", "calibre"):
                epub = args.outputs / tool / "import" / f"{name}.epub"
                exported = args.outputs / tool / "export" / f"{name}.txt"
                decoded, _ = epub_content(epub)
                exact = epub_lines(epub) == lines
                for route, source, result, line_match in [
                    ("txt-to-epub", words(text), decoded, exact),
                    ("epub-to-txt", from_epub, words(exported.read_text(encoding="utf-8")), ""),
                ]:
                    expected_phrases = phrases(source)
                    writer.writerow((name, tool, route, len(source), len(result),
                                     sum((Counter(source) & Counter(result)).values()),
                                     sum(expected_phrases.values()),
                                     sum((expected_phrases & phrases(result)).values()), line_match))

    if args.epubcheck_report:
        write_epubcheck_report(items, args.outputs, args.epubcheck_report)


if __name__ == "__main__":
    main()
