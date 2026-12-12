#!/usr/bin/env python3
"""Build the benchmark set from pinned Gutenberg EPUBs and the authored FB2 fixture."""

import argparse
import csv
import re
import shutil
import subprocess
import sys
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
from corpus.fetch import matches, read_manifest, sha256

GUTENBERG = ("31479", "11301", "9046", "33275", "1012", "27927", "30859", "16314")
FIXTURE = ROOT / "tests" / "fixtures" / "fb2-field-notes.fb2"


def normalize_export(path, title_id):
    source = path.read_bytes()

    def normalize(block):
        info = block[0]
        info = re.sub(rb"<date>[^<]*</date>", b"<date>01.01.2026</date>", info, count=1)
        return re.sub(rb"<id>[^<]*</id>", f"<id>urn:gutenberg:{title_id}</id>".encode(), info, count=1)

    source = re.sub(rb"<document-info>.*?</document-info>", normalize, source, count=1, flags=re.S)
    binary = re.compile(rb'<binary id="([^"]+)"[^>]*>[^<]*</binary>')
    # Calibre emits these top-level blocks in a different order on separate runs.
    ordered = iter(sorted(binary.finditer(source), key=lambda match: match[1]))
    source = binary.sub(lambda _: next(ordered)[0], source)
    path.write_bytes(source)


def prepare(output, epub_dir, calibre):
    source = {book["id"]: book for book in read_manifest()}
    for title_id in GUTENBERG:
        entry = source[title_id]
        if not matches(epub_dir / entry["filename"], entry):
            raise ValueError(f"Missing or changed EPUB: {entry['filename']}")

    output.mkdir(parents=True, exist_ok=False)
    fixture = output / FIXTURE.name
    shutil.copyfile(FIXTURE, fixture)
    archive = output / "fb2-field-notes-legacy.fb2.zip"
    encoded = FIXTURE.read_text(encoding="utf-8").replace('encoding="utf-8"', 'encoding="windows-1251"')
    with ZipFile(archive, "w") as package:
        member = ZipInfo("field-notes.fb2")
        package.writestr(member, encoded.encode("windows-1251"), compress_type=ZIP_DEFLATED, compresslevel=9)
    prepared = [("fb2-field-notes", fixture, "ru"), ("fb2-field-notes-legacy", archive, "ru")]

    for title_id in GUTENBERG:
        entry = source[title_id]
        name = f"pg{title_id}"
        path = output / f"{name}.fb2"
        subprocess.run([calibre, str(epub_dir / entry["filename"]), str(path)], check=True, stdout=sys.stderr)
        normalize_export(path, title_id)
        prepared.append((name, path, entry["language"]))

    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("id", "filename", "language", "bytes", "sha256"))
    for name, path, language in prepared:
        writer.writerow((name, path.name, language, path.stat().st_size, sha256(path)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--epubs", type=Path, default=ROOT / "corpus" / "books")
    parser.add_argument("--calibre", default="ebook-convert")
    args = parser.parse_args()
    prepare(args.output.resolve(), args.epubs.resolve(), args.calibre)


if __name__ == "__main__":
    main()
