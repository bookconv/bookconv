#!/usr/bin/env python3
"""Compare DOCX text, raster bytes, and link destinations with pinned EPUBs."""

import argparse
from collections import Counter
from contextlib import ExitStack
import csv
import shutil
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from xml.etree import ElementTree as ET
from zipfile import ZipFile

BENCH = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BENCH))
from fidelity import epub_content, image_hashes, phrases, words
from run import executable, matches, read_manifest

WORD = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
REL = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"


def inspect(path):
    with ZipFile(path) as package:
        document = ET.fromstring(package.read("word/document.xml"))
        rels = ET.fromstring(package.read("word/_rels/document.xml.rels"))
        paragraphs = []
        for paragraph in document.findall(f".//{WORD}p"):
            chunks = []
            for node in paragraph.iter():
                if node.tag == WORD + "t":
                    chunks.append(node.text or "")
                elif node.tag in {WORD + "br", WORD + "tab", WORD + "cr"}:
                    chunks.append(" ")
                elif node.tag == WORD + "noBreakHyphen":
                    chunks.append("-")
            paragraphs.append("".join(chunks))
        images = image_hashes(package.read(name) for name in package.namelist()
                              if name.startswith("word/media/") and not name.endswith("/"))
        anchors = {node.get(WORD + "name") for node in document.iter(WORD + "bookmarkStart")}
        external = {node.get("Id") for node in rels if node.get("TargetMode") == "External"}
        links = [node.get(WORD + "anchor") in anchors or node.get(REL + "id") in external
                 for node in document.iter(WORD + "hyperlink")]
        return words(" ".join(paragraphs)), images, links


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pagemink", default="target/release/pagemink")
    parser.add_argument("--calibre", default=shutil.which("ebook-convert") or "/Applications/calibre.app/Contents/MacOS/ebook-convert")
    parser.add_argument("--books-dir", type=Path, required=True)
    parser.add_argument("--limit", type=int)
    parser.add_argument("--openxml-validator", type=Path, help="optional path to Validate.dll from the Open XML SDK audit")
    parser.add_argument("--pagemink-only", action="store_true")
    args = parser.parse_args()
    tools = {"pagemink": [executable(args.pagemink), "convert"]}
    if not args.pagemink_only:
        tools["calibre"] = [executable(args.calibre)]
    writer = csv.DictWriter(sys.stdout, (
        "id", "tool", "status", "input_words", "output_words", "exact_words", "retained_words",
        "input_phrases", "retained_phrases", "input_images", "output_images", "retained_images",
        "links", "resolved_links", "schema_errors", "error",
    ), lineterminator="\n")
    writer.writeheader()
    failed = False
    with ExitStack() as stack:
        directory = stack.enter_context(TemporaryDirectory(prefix="pagemink-docx-audit-"))
        output = Path(directory) / "output.docx"
        validator = None
        if args.openxml_validator:
            validator = stack.enter_context(subprocess.Popen(
                ["dotnet", str(args.openxml_validator.resolve())],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
            ))
            stack.callback(validator.stdin.close)
        for book in read_manifest()[:args.limit]:
            source = (args.books_dir / book["filename"]).resolve()
            if not matches(source, book):
                parser.error(f"missing or changed EPUB: {source}")
            text, images = epub_content(source)
            source_words = Counter(text)
            source_phrases = phrases(text)
            for tool, command in tools.items():
                row = dict(id=book["id"], tool=tool, input_words=len(text), input_images=len(images),
                           input_phrases=max(0, len(text) - 4))
                try:
                    process = subprocess.run([*command, str(source), str(output)], capture_output=True, timeout=120)
                    if process.returncode != 0:
                        raise ValueError((process.stderr or process.stdout).decode(errors="replace").strip()[-500:])
                    if validator is not None and tool == "pagemink":
                        validator.stdin.write(f"{output}\n")
                        validator.stdin.flush()
                        count = validator.stdout.readline().strip()
                        if not count:
                            raise ValueError("Open XML SDK validator stopped before returning a result")
                        row["schema_errors"] = int(count)
                        failed |= int(count) != 0
                    converted, artwork, links = inspect(output)
                    row.update(status="ok", output_words=len(converted), exact_words=int(converted == text),
                               retained_words=sum((source_words & Counter(converted)).values()),
                               retained_phrases=sum((source_phrases & phrases(converted)).values()),
                               output_images=len(artwork), retained_images=len(artwork & images),
                               links=len(links), resolved_links=sum(links))
                except (OSError, ValueError, subprocess.SubprocessError, ET.ParseError) as error:
                    row.update(status="failed", error=str(error))
                    failed = True
                finally:
                    output.unlink(missing_ok=True)
                writer.writerow(row)
                sys.stdout.flush()
    return failed


if __name__ == "__main__":
    raise SystemExit(main())
