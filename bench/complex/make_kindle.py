#!/usr/bin/env python3
"""Build Kindle editions of the corpus EPUBs with Calibre.

usage: python3 bench/complex/make_kindle.py [--corpus corpus/complex] [--workers 6]

Each EPUB becomes an AZW3 (KF8), an old-format MOBI and a combined MOBI + KF8
file under <corpus>/calibre/. Calibre refuses four books whose reading order
is images or SVG only ("Spine is empty"); those are listed in calibre.csv with
their failure, not dropped. Calibre's output is not byte-stable between runs
or versions, so calibre.csv records the version and the checksums of this build.
"""
import argparse
import csv
import hashlib
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
# Near-duplicates of a book that is converted (same text, different fonts or media).
SKIP = {"wasteland-otf", "wasteland-woff", "wasteland-woff-obf", "kusamakura-preview-embedded",
        "georgia-pls-ssml", "moby-dick-mo", "indexing-for-eds-and-auths-3md"}
VARIANTS = {
    "azw3": (".azw3", []),
    "mobi6": (".mobi", ["--mobi-file-type", "old"]),
    "combo": (".mobi", ["--mobi-file-type", "both"]),
}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--corpus", default=str(HERE.parent.parent / "corpus" / "complex"))
    parser.add_argument("--workers", type=int, default=6)
    args = parser.parse_args()
    corpus = Path(args.corpus)
    out = corpus / "calibre"
    out.mkdir(parents=True, exist_ok=True)
    version = subprocess.run(["ebook-convert", "--version"], capture_output=True, text=True).stdout.splitlines()[0]

    def build(job):
        source, variant = job
        extension, extra = VARIANTS[variant]
        target = out / f"{source.stem}.{variant}{extension}"
        detail = ""
        if not (target.exists() and target.stat().st_size):
            try:
                run = subprocess.run(["ebook-convert", str(source), str(target), *extra],
                                     capture_output=True, text=True, timeout=900)
                if run.returncode or not target.exists():
                    target.unlink(missing_ok=True)
                    detail = ((run.stderr or run.stdout).strip().splitlines() or ["failed"])[-1][:200]
            except subprocess.TimeoutExpired:
                target.unlink(missing_ok=True)
                detail = "timeout"
        if target.exists():
            data = target.read_bytes()
            return [target.name, source.name, variant, "ok", len(data), hashlib.sha256(data).hexdigest(), ""]
        return [target.name, source.name, variant, "calibre_failed", "", "", detail]

    sources = sorted(p for p in (corpus / "epub").glob("*.epub") if p.stem not in SKIP)
    jobs = [(source, variant) for source in sources for variant in VARIANTS]
    with ThreadPoolExecutor(args.workers) as pool:
        rows = list(pool.map(build, jobs))
    with open(corpus / "calibre.csv", "w", newline="", encoding="utf-8") as fh:
        writer = csv.writer(fh)
        writer.writerow(["file", "source", "variant", "status", "bytes", "sha256", "detail", ])
        writer.writerows(rows)
    built = sum(row[3] == "ok" for row in rows)
    print(f"{version}: {built} of {len(rows)} Kindle files built, see {corpus / 'calibre.csv'}")


if __name__ == "__main__":
    main()
