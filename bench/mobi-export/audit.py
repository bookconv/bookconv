#!/usr/bin/env python3
"""Compare the pinned EPUBs with independently unpacked Kindle files."""

import argparse
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
import csv
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile

BENCH = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(BENCH))
from fidelity import archive_path, epub_content, image_hashes, load_html, phrases, visible_text, words
from run import matches, read_manifest


def string(element):
    return " ".join("".join(element.itertext()).split())


def ncx_entries(document):
    root = document.find(".//{*}navMap")
    if root is None:
        return []
    stack = [(node, 0) for node in reversed(root.findall("./{*}navPoint"))]
    entries = []
    while stack:
        node, depth = stack.pop()
        label = node.find("./{*}navLabel")
        dest = node.find("./{*}content")
        if label is not None and dest is not None and string(label):
            entries.append((string(label), depth, dest.attrib["src"]))
        stack.extend((child, depth + 1) for child in reversed(node.findall("./{*}navPoint")))
    return entries


def source_toc(path):
    with ZipFile(path) as book:
        container = ET.fromstring(book.read("META-INF/container.xml"))
        opf_path = container.find(".//{*}rootfile").attrib["full-path"]
        opf = ET.fromstring(book.read(opf_path))
        manifest = opf.findall("./{*}manifest/{*}item")
        for item in manifest:
            if "nav" not in item.get("properties", "").split():
                continue
            try:
                document = ET.fromstring(book.read(archive_path(opf_path, item.attrib["href"])))
            except (KeyError, ET.ParseError):
                continue
            for nav in document.findall(".//{*}nav"):
                if ("toc" not in nav.get("{http://www.idpf.org/2007/ops}type", "").split()
                        and nav.get("role") != "doc-toc"):
                    continue
                parents = {child: node for node in nav.iter() for child in node}
                entries = []
                for link in nav.findall(".//{*}a[@href]"):
                    depth = -1
                    node = link
                    while node != nav:
                        depth += node.tag.rsplit("}", 1)[-1] == "li"
                        node = parents[node]
                    if string(link):
                        entries.append((string(link), max(depth, 0), link.attrib["href"]))
                if entries:
                    return entries
        toc_id = opf.find("./{*}spine").get("toc")
        for item in manifest:
            if item.get("id") == toc_id or item.get("media-type") == "application/x-dtbncx+xml":
                try:
                    return ncx_entries(ET.fromstring(book.read(archive_path(opf_path, item.attrib["href"]))))
                except (KeyError, ET.ParseError):
                    continue
    return []


def unpack(mobitool, path, destination):
    process = subprocess.run([mobitool, "-es", "-o", str(destination), str(path)],
                             capture_output=True, timeout=120, check=True)
    root = destination / f"{path.stem}_markup" / "OEBPS"
    html_files = sorted(root.glob("*.html"))
    if not html_files:
        raise ValueError(process.stdout.decode(errors="replace"))
    markup = [load_html(re.sub(rb"<mbp:pagebreak\b[^>]*>", b"<br/>", file.read_bytes(),
                             flags=re.IGNORECASE)) for file in html_files]
    text = words(" ".join(visible_text(doc) for doc in markup))
    images = image_hashes(file.read_bytes() for file in root.iterdir()
                          if file.suffix.lower() in {".jpg", ".jpeg", ".png", ".gif"})
    anchors = {
        file.name: set(doc.xpath("//*[@id]/@id | //a[@name]/@name"))
        for file, doc in zip(html_files, markup)
    }

    def resolves(base, href):
        route = urlsplit(href)
        target = archive_path(base, href) if route.path else base
        return target in anchors and (not route.fragment or unquote(route.fragment) in anchors[target])

    links = [
        resolves(file.name, href)
        for file, doc in zip(html_files, markup)
        for href in doc.xpath("//a[@href]/@href")
        if href and not urlsplit(href).scheme and not urlsplit(href).netloc
    ]
    native_nav = next(root.glob("*.ncx"), None)
    toc = ncx_entries(ET.parse(native_nav).getroot()) if native_nav else []
    toc_valid = sum(resolves(html_files[0].name, href) for _, _, href in toc)
    return text, images, links, toc, toc_valid


def audit(job):
    book, source, outputs, mobitool, extension = job
    text, images = epub_content(source)
    toc = source_toc(source)
    source_words = Counter(text)
    source_phrases = phrases(text)
    expected = [(label, depth) for label, depth, _ in toc]
    rows = []
    for tool in ("pagemink", "calibre"):
        path = outputs / tool / "1" / f"{book['id']}.{extension}"
        row = {
            "id": book["id"], "tool": tool, "input_words": len(text),
            "input_phrases": max(0, len(text) - 4), "input_images": len(images),
            "input_toc": len(toc),
        }
        try:
            with TemporaryDirectory(prefix="mobi-audit-") as work:
                converted, artwork, links, nav, valid = unpack(mobitool, path, Path(work))
        except (OSError, ValueError, subprocess.SubprocessError, ET.ParseError) as error:
            row.update(status="unpack_error", error=str(error))
        else:
            got = [(label, depth) for label, depth, _ in nav]
            row.update(
                status="ok", output_words=len(converted), exact_words=int(converted == text),
                retained_words=sum((source_words & Counter(converted)).values()),
                retained_phrases=sum((source_phrases & phrases(converted)).values()),
                retained_images=len(artwork & images), output_images=len(artwork),
                links=len(links), resolved_links=sum(links),
                output_toc=len(nav), resolved_toc=valid, exact_toc=int(got == expected),
            )
        rows.append(row)
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--books-dir", type=Path, required=True)
    parser.add_argument("--outputs", type=Path, required=True, help="outputs/ directory from the timing run")
    parser.add_argument("--mobitool", required=True)
    parser.add_argument("--extension", choices=("mobi", "azw3"), default="mobi")
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--limit", type=int)
    args = parser.parse_args()

    books = read_manifest()[:args.limit]
    jobs = []
    for book in books:
        source = (args.books_dir / book["filename"]).resolve()
        if not matches(source, book):
            parser.error(f"missing or changed EPUB: {source}")
        jobs.append((book, source, args.outputs.resolve(), args.mobitool, args.extension))
    fields = (
        "id", "tool", "status", "input_words", "output_words", "exact_words", "retained_words",
        "input_phrases", "retained_phrases", "input_images", "output_images", "retained_images",
        "links", "resolved_links", "input_toc", "output_toc", "resolved_toc", "exact_toc", "error",
    )
    writer = csv.DictWriter(sys.stdout, fields, lineterminator="\n")
    writer.writeheader()
    with ProcessPoolExecutor(max_workers=args.jobs) as pool:
        for rows in pool.map(audit, jobs):
            writer.writerows(rows)


if __name__ == "__main__":
    main()
