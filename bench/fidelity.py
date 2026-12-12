#!/usr/bin/env python3
"""Measure content retention on the pinned EPUB, MOBI, and AZW3 corpus."""

import argparse
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
import csv
import hashlib
from importlib.metadata import version as package_version
import json
from pathlib import Path
import platform
import posixpath
import statistics
import subprocess
import tempfile
import unicodedata
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from lxml import html
from markdown_it import MarkdownIt
import regex

from run import KINDLE_EDITIONS, KINDLE_MANIFEST, MANIFEST, ROOT, executable, matches, read_kindle_manifest, read_manifest, sha256, version

TOKEN = regex.compile(r"[\p{L}\p{M}\p{N}]+")
MEASURES = ("words", "phrases", "images")


def archive_path(parent, href):
    return posixpath.normpath(posixpath.join(posixpath.dirname(parent), unquote(urlsplit(href).path)))


def visible_text(document):
    body = document.find("body")
    if body is None:
        return ""
    blocks = {
        "address", "article", "aside", "blockquote", "br", "caption", "dd", "div", "dl", "dt",
        "figcaption", "figure", "footer", "h1", "h2", "h3", "h4", "h5", "h6", "header",
        "hr", "li", "main", "ol", "p", "pre", "section", "table", "td", "th", "tr", "ul",
    }
    parts = []

    def visit(node):
        if not isinstance(node.tag, str):
            return
        tag = node.tag.rsplit(":", 1)[-1].lower()
        if tag in {"script", "style", "svg", "template", "noscript"}:
            return
        if tag in blocks:
            parts.append(" ")
        parts.append(node.text or "")
        for child in node:
            visit(child)
            parts.append(child.tail or "")
        if tag in blocks:
            parts.append(" ")

    visit(body)
    return "".join(parts)


def load_html(data):
    return html.document_fromstring(data, parser=html.HTMLParser(encoding="utf-8"))


def words(text):
    text = unicodedata.normalize("NFKC", text).casefold()
    text = text.replace("\u00ad", "").replace("\u200b", "")
    # Keep combining marks attached to letters in scripts that use them heavily.
    return TOKEN.findall(text)


def image_hashes(images):
    return {hashlib.sha256(data).hexdigest() for data in images}


def epub_content(path):
    with ZipFile(path) as book:
        container = ET.fromstring(book.read("META-INF/container.xml"))
        package_path = container.find(".//{*}rootfile").attrib["full-path"]
        package = ET.fromstring(book.read(package_path))
        manifest = {item.attrib["id"]: item.attrib for item in package.findall("./{*}manifest/{*}item")}
        spine = package.find("./{*}spine")
        text = []
        for entry in spine.findall("./{*}itemref"):
            item = manifest[entry.attrib["idref"]]
            if item["media-type"] in {"application/xhtml+xml", "text/html"}:
                text.append(visible_text(load_html(book.read(archive_path(package_path, item["href"])))))
        images = image_hashes(
            book.read(archive_path(package_path, item["href"]))
            for item in manifest.values() if item["media-type"].startswith("image/")
        )
        return words(" ".join(text)), images


def markdown_content(path, bookconv):
    source = path.read_text(encoding="utf-8-sig")
    if bookconv:
        source = regex.sub(r"\A---\r?\n.*?\r?\n---\r?\n", "", source, count=1, flags=regex.S)
    rendered = MarkdownIt("gfm-like", {"linkify": False}).render(source)
    document = load_html(("<html><body>" + rendered + "</body></html>").encode())
    images = set()
    for image in document.xpath("//img[@src]"):
        url = urlsplit(image.attrib["src"])
        if not (url.scheme or url.netloc) and url.path:
            asset = path.parent / unquote(url.path)
            if asset.is_file():
                images.update(image_hashes([asset.read_bytes()]))
    return words(visible_text(document)), images


def run(command):
    result = subprocess.run(command, capture_output=True, timeout=120)
    if result.returncode:
        output = result.stderr or result.stdout
        raise ValueError(output.decode(errors="replace").strip().splitlines()[-1:] or result.returncode)


def phrases(tokens):
    return Counter(zip(tokens, tokens[1:], tokens[2:], tokens[3:], tokens[4:]))


def score(route, book, source, bookconv, bookconv_epub, calibre, mobitool, previous_calibre=None):
    with tempfile.TemporaryDirectory(prefix="bookconv-fidelity-") as directory:
        scratch = Path(directory)
        reference = source
        kindle = route != "EPUB"
        if kindle:
            run([mobitool, "-e", "-o", str(scratch), str(source)])
            reference = scratch / source.with_suffix(".epub").name
        source_text, source_images = epub_content(reference)
        source_phrase_count = max(len(source_text) - 4, 0)
        results = []
        for tool, binary in (("bookconv", bookconv if kindle else bookconv_epub), ("calibre", calibre)):
            if tool == "calibre" and previous_calibre is not None:
                reference = (len(source_text), source_phrase_count, len(source_images))
                if tuple(previous_calibre[f"source_{key}"] for key in MEASURES) != reference:
                    raise ValueError("Calibre reference counts differ from the current reference")
                results.append(previous_calibre)
                continue
            output = scratch / (tool + (".epub" if kindle else ".md" if tool == "bookconv" else ".txt"))
            command = [binary, str(source), str(output)]
            if tool == "bookconv":
                command.insert(1, "convert")
            elif not kindle:
                command.extend(["--txt-output-formatting", "markdown"])
            row = dict(route=route, id=book["id"], filename=book["filename"], tool=tool,
                       source_words=len(source_text), source_phrases=source_phrase_count,
                       source_images=len(source_images))
            try:
                run(command)
                text, images = epub_content(output) if kindle else markdown_content(output, tool == "bookconv")
                shared_words, shared_phrases = len(source_text), source_phrase_count
                if text != source_text:
                    shared_words = sum((Counter(source_text) & Counter(text)).values())
                    shared_phrases = sum((phrases(source_text) & phrases(text)).values())
                row.update(status="ok", output_words=len(text),
                           shared_words=shared_words, shared_phrases=shared_phrases,
                           output_images=len(images), shared_images=len(source_images & images))
            except (OSError, ValueError, subprocess.SubprocessError, ET.ParseError) as error:
                row.update(status="failed", error=str(error))
            results.append(row)
        return results


def summarize(rows):
    summary = {}
    # Calculate both tools' fidelity on the pairs with readable output from both.
    for route in ("EPUB", "MOBI", "AZW3"):
        cohort = [row for row in rows if row["route"] == route]
        failures = {row["id"] for row in cohort if row["status"] != "ok"}
        summary[route] = tools = {}
        for tool in ("bookconv", "calibre"):
            attempts = [row for row in cohort if row["tool"] == tool]
            matched = [row for row in attempts if row["id"] not in failures]
            tools[tool] = metrics = dict(attempts=len(attempts), matched=len(matched),
                                         failures=sum(row["status"] != "ok" for row in attempts))
            for measure in MEASURES:
                eligible = [row for row in matched if row[f"source_{measure}"]]
                recalls = [row[f"shared_{measure}"] / row[f"source_{measure}"] for row in eligible]
                metrics[measure] = dict(
                    eligible=len(eligible),
                    median_recall=statistics.median(recalls) if recalls else None,
                    micro_recall=(sum(row[f"shared_{measure}"] for row in eligible)
                                  / sum(row[f"source_{measure}"] for row in eligible)) if eligible else None,
                    full_retention=sum(recall == 1 for recall in recalls),
                    below_99_percent=sum(recall < 0.99 for recall in recalls),
                    worst_recall=min(recalls, default=None),
                )
    return summary


def load_calibre(directory, metadata):
    previous = json.loads((directory / "run.json").read_text())
    if (previous["manifest_sha256"] != metadata["manifest_sha256"]
            or any(previous["binary_sha256"][tool] != metadata["binary_sha256"][tool]
                   for tool in ("calibre", "mobitool"))):
        raise ValueError("previous run must use the same corpus, Calibre and mobitool")
    if previous.get("parser_versions", metadata["parser_versions"]) != metadata["parser_versions"]:
        raise ValueError("previous run used different parser versions")
    results = {}
    with (directory / "results.csv").open(newline="", encoding="utf-8") as stream:
        for row in csv.DictReader(stream):
            if row["tool"] != "calibre":
                continue
            key = (row["route"], row["id"], row["filename"])
            if key in results or row["status"] not in ("ok", "failed"):
                raise ValueError(f"invalid or duplicate Calibre result: {key}")
            for field in row:
                if field.startswith(("source_", "output_", "shared_")):
                    row[field] = int(row[field]) if row[field] else None
            results[key] = row
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bookconv", default=str(ROOT / "target/release/bookconv"))
    parser.add_argument("--bookconv-epub", help="use a different Bookconv executable for EPUB input")
    parser.add_argument("--calibre", default="ebook-convert")
    parser.add_argument("--mobitool", default="mobitool")
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument("--reuse-calibre", type=Path, help="reuse Calibre scores from this run directory")
    parser.add_argument("--limit", type=int, help="use only this many inputs per route")
    parser.add_argument("out", type=Path, help="new directory for results")
    args = parser.parse_args()
    if args.workers < 1 or (args.limit is not None and args.limit < 1):
        parser.error("workers and limit must be positive")
    tools = {name: executable(getattr(args, name)) for name in ("bookconv", "calibre", "mobitool")}
    tools["bookconv_epub"] = executable(args.bookconv_epub) if args.bookconv_epub else tools["bookconv"]
    metadata = {
        "platform": platform.platform(),
        "versions": {name: version(path) if name != "mobitool" else
                     subprocess.check_output([path, "-v"], text=True).strip() for name, path in tools.items()},
        "binary_sha256": {name: sha256(Path(path)) for name, path in tools.items()},
        "manifest_sha256": {path.name: sha256(path) for path in (MANIFEST, KINDLE_MANIFEST)},
        "parser_versions": {name: package_version(name) for name in ("lxml", "markdown-it-py", "regex")},
        "limit_per_route": args.limit,
    }
    inputs = [("EPUB", book) for book in read_manifest()[:args.limit]]
    kindle = read_kindle_manifest()
    for edition, route in KINDLE_EDITIONS.items():
        inputs.extend((route, book) for book in [book for book in kindle if book["edition"] == edition][:args.limit])

    jobs = []
    previous = load_calibre(args.reuse_calibre, metadata) if args.reuse_calibre else {}
    if args.reuse_calibre:
        metadata["calibre_results_sha256"] = sha256(args.reuse_calibre / "results.csv")
    for route, book in inputs:
        source = ROOT / "corpus" / ("books" if route == "EPUB" else "kindle") / book["filename"]
        if not matches(source, book):
            parser.error(f"missing or changed corpus input: {source}")
        key = (route, book["id"], book["filename"])
        if args.reuse_calibre and key not in previous:
            parser.error(f"missing previous Calibre result: {key}")
        jobs.append((route, book, source, previous.get(key)))
    args.out.mkdir(parents=True)
    (args.out / "run.json").write_text(json.dumps(metadata, indent=2) + "\n")
    fields = ("route", "id", "filename", "tool", "status", "source_words", "output_words",
              "shared_words", "source_phrases", "shared_phrases", "source_images", "output_images",
              "shared_images", "error")
    rows = []
    with (args.out / "results.csv").open("w", newline="", encoding="utf-8") as stream:
        writer = csv.DictWriter(stream, fieldnames=fields, lineterminator="\n")
        writer.writeheader()
        with ProcessPoolExecutor(max_workers=args.workers) as pool:
            futures = [pool.submit(score, route, book, source, previous_calibre=calibre_row, **tools)
                       for route, book, source, calibre_row in jobs]
            for index, (job, future) in enumerate(zip(jobs, futures), 1):
                try:
                    result = future.result()
                except Exception as error:
                    raise RuntimeError(f"could not score {job[2]}") from error
                writer.writerows(result)
                stream.flush()
                rows.extend(result)
                if index % 25 == 0 or index == len(jobs):
                    print(f"Scored {index}/{len(jobs)} inputs", flush=True)
    (args.out / "summary.json").write_text(json.dumps(summarize(rows), indent=2) + "\n")


if __name__ == "__main__":
    main()
