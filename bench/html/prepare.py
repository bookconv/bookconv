#!/usr/bin/env python3
"""Prepare pinned HTMLZ benchmarks from public-domain EPUBs and the authored survey."""

import argparse
import csv
import re
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path
from zipfile import ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from corpus.fetch import matches, read_manifest, sha256

TITLES = ("31479", "11301", "9046", "33275", "1012", "27927", "30859", "16314")
FIXTURE = ROOT / "tests" / "fixtures" / "html-survey"
IDENTIFIER = re.compile(rb'(<dc:identifier [^>]*id="(calibre_id|uuid_id)"[^>]*>)[^<]*(</dc:identifier>)')


def canonical_identifier(opf, title):
    def replace(match):
        identifier = uuid.uuid5(uuid.NAMESPACE_URL, f"https://www.gutenberg.org/ebooks/{title}#{match[2].decode()}")
        return match[1] + str(identifier).encode() + match[3]
    return IDENTIFIER.sub(replace, opf)


CLASS_ATTRIBUTE = re.compile(rb'(<[A-Za-z][^<>]*?\sclass=")([^"]*)(")')
DEFAULT_PAGE = b"@page {\n  margin-bottom: 5pt;\n  margin-top: 5pt;\n}\n\n"


def canonical_member(name, body, title):
    if name == "metadata.opf":
        return canonical_identifier(body, title)
    if name == "index.html":
        return CLASS_ATTRIBUTE.sub(lambda match: match[1] + b" ".join(sorted(match[2].split())) + match[3], body)
    if name == "style.css" and DEFAULT_PAGE in body:
        return DEFAULT_PAGE + body.replace(DEFAULT_PAGE, b"")
    return body


def store_archive(path, entries):
    with ZipFile(path, "w") as package:
        for name, body in entries:
            package.writestr(ZipInfo(name), body)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--epubs", type=Path, default=ROOT / "corpus" / "books")
    parser.add_argument("--calibre", default="ebook-convert")
    args = parser.parse_args()
    source = {book["id"]: book for book in read_manifest()}
    for book in (source[title] for title in TITLES):
        if not matches(args.epubs / book["filename"], book):
            raise ValueError(f"Missing or changed EPUB: {book['filename']}")
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=False)
    authored = output / "river-survey.htmlz"
    store_archive(authored, ((path.relative_to(FIXTURE).as_posix(), path.read_bytes())
                            for path in sorted(FIXTURE.rglob("*")) if path.is_file()))
    prepared = [(authored, "en")]
    with tempfile.TemporaryDirectory() as temp:
        for title in TITLES:
            book = source[title]
            intermediate = Path(temp) / f"pg{title}.htmlz"
            subprocess.run([args.calibre, str(args.epubs.resolve() / book["filename"]), str(intermediate)],
                           check=True, stdout=sys.stderr)
            with ZipFile(intermediate) as archive:
                entries = []
                for entry in sorted(archive.infolist(), key=lambda entry: entry.filename):
                    if entry.is_dir():
                        continue
                    body = canonical_member(entry.filename, archive.read(entry), title)
                    entries.append((entry.filename, body))
            path = output / intermediate.name
            store_archive(path, entries)
            prepared.append((path, book["language"]))

    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("id", "filename", "language", "bytes", "sha256"))
    for path, language in prepared:
        writer.writerow((path.stem, path.name, language, path.stat().st_size, sha256(path)))


if __name__ == "__main__":
    main()
