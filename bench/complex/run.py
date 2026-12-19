#!/usr/bin/env python3
"""Run pagemink over the complex-layout corpus and record every result.

usage: python3 bench/complex/run.py --out DIR [--pagemink target/release/pagemink]
           [--epubcheck target/epubcheck/epubcheck-5.4.0/epubcheck.jar]
           [--corpus corpus/complex] [--workers 6]

Stages, each recorded per file:
  source     EPUBCheck on the untouched source EPUB (the baseline for blame)
  markdown   EPUB -> Markdown, with a word-retention and feature audit
  roundtrip  that Markdown -> EPUB, then EPUBCheck
  kindle     Kindle file -> EPUB, EPUBCheck, character retention against the
             source EPUB, and Kindle -> Markdown

Every EPUBCheck message is written to messages.csv with `in_source`: yes when
EPUBCheck raises the same message for the source EPUB (a defect the book
already had), no when it appears only after conversion. For the Calibre-made
Kindle files "no" means pagemink or Calibre introduced it; the two cannot be
told apart from the output alone.

Nothing is filtered: a conversion that fails, times out or cannot be audited
is a row with that status.
"""
import argparse
import csv
import hashlib
import json
import posixpath
import re
import subprocess
import sys
import time
import zipfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote
from xml.etree import ElementTree as ET

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(HERE))
import audit_md  # noqa: E402

SEVERITIES = ("FATAL", "ERROR", "WARNING")


def signature(message):
    """What makes two EPUBCheck messages 'the same defect' across two files."""
    text = re.sub(r'"[^"]*\.(?:x?html?|svg|css|png|jpe?g|gif|opf|ncx)"', '"…"', message["message"])
    return message["ID"], re.sub(r"\s+", " ", text)


def epubcheck(jar, epub, report):
    try:
        subprocess.run(["java", "-jar", jar, str(epub), "--json", str(report), "-q"],
                       capture_output=True, text=True, timeout=900)
        return read_report(report), ""
    except Exception as error:  # noqa: BLE001
        return None, str(error)[:200]


def read_report(report):
    data = json.loads(report.read_text(encoding="utf-8"))
    found = Counter()
    for message in data["messages"]:
        if message["severity"] in SEVERITIES:
            found[(message["severity"], *signature(message))] += max(1, len(message.get("locations") or []))
    return found


class Characters(HTMLParser):
    """Letters and digits of the visible text, as a multiset."""

    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.chars = Counter()
        self.skip = 0

    def handle_starttag(self, tag, attrs):
        if tag.lower() in ("script", "style", "head", "title"):
            self.skip += 1

    def handle_startendtag(self, tag, attrs):
        pass

    def handle_endtag(self, tag):
        if tag.lower() in ("script", "style", "head", "title") and self.skip:
            self.skip -= 1

    def handle_data(self, data):
        if not self.skip:
            self.chars.update(c for c in data.lower() if c.isalnum())


def spine_characters(path):
    archive = zipfile.ZipFile(path)
    container = ET.fromstring(archive.read("META-INF/container.xml"))
    opf_path = next(e.get("full-path") for e in container.iter() if e.tag.endswith("rootfile"))
    opf = ET.fromstring(archive.read(opf_path))
    items = {}
    for e in opf.iter():
        if e.tag.endswith("}item"):
            href = posixpath.normpath(posixpath.join(posixpath.dirname(opf_path), unquote(e.get("href"))))
            items[e.get("id")] = (href, e.get("media-type", ""))
    parser = Characters()
    for e in opf.iter():
        if e.tag.endswith("}itemref") and e.get("idref") in items:
            href, media_type = items[e.get("idref")]
            if "html" in media_type:
                try:
                    parser.feed(archive.read(href).decode("utf-8", "replace"))
                except KeyError:
                    pass
                parser.skip = 0
    return parser.chars


def convert(pagemink, source, target):
    started = time.perf_counter()
    try:
        run = subprocess.run([pagemink, "convert", str(source), str(target)],
                             capture_output=True, text=True, timeout=600)
    except subprocess.TimeoutExpired:
        return "timeout", "", 600.0
    seconds = round(time.perf_counter() - started, 3)
    if run.returncode or not target.exists() or not target.stat().st_size:
        detail = (run.stderr.strip().splitlines() or ["no output"])[-1][:200]
        return "convert_error", detail, seconds
    return "ok", "", seconds


def counts(found, baseline):
    """(errors, of which also in the source, warnings, codes) for one report."""
    errors = inherited = warnings = 0
    codes = Counter()
    for (severity, code, text), n in found.items():
        if severity == "WARNING":
            warnings += n
        else:
            errors += n
            if baseline is not None:
                inherited += min(n, baseline[(severity, code, text)])
        codes[code] += n
    return errors, inherited, warnings, " ".join(f"{code}x{n}" for code, n in sorted(codes.items()))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", required=True)
    parser.add_argument("--pagemink", default=str(ROOT / "target" / "release" / "pagemink"))
    parser.add_argument("--epubcheck", default=str(ROOT / "target" / "epubcheck" / "epubcheck-5.4.0" / "epubcheck.jar"))
    parser.add_argument("--corpus", default=str(ROOT / "corpus" / "complex"))
    parser.add_argument("--workers", type=int, default=6)
    parser.add_argument("--commit", help="commit the pagemink binary was built from (default: this checkout's HEAD)")
    args = parser.parse_args()
    corpus, out, pagemink, jar = Path(args.corpus), Path(args.out), args.pagemink, args.epubcheck
    for needed in (Path(pagemink), Path(jar), corpus / "epub"):
        if not needed.exists():
            sys.exit(f"missing: {needed}")
    work = out / "work"
    for name in ("source", "md", "roundtrip", "kindle", "kindle-md", "reports"):
        (work / name).mkdir(parents=True, exist_ok=True)
    messages = []  # stage, file, severity, code, count, in_source, message

    def note(stage, name, found, baseline):
        for (severity, code, text), n in sorted(found.items()):
            if baseline is None:
                messages.append([stage, name, severity, code, n, "", text])
            else:
                inherited = min(n, baseline[(severity, code, text)])
                if inherited:
                    messages.append([stage, name, severity, code, inherited, "yes", text])
                if n > inherited:
                    messages.append([stage, name, severity, code, n - inherited, "no", text])

    def epub_row(source):
        name = source.stem
        row = {"file": source.name}
        found, problem = epubcheck(jar, source, work / "reports" / f"source-{name}.json")
        baseline = None
        if found is None:
            row["source_check"] = "checker_error: " + problem
        else:
            baseline = found
            errors, _, warnings, codes = counts(found, None)
            row.update(source_check="ok", source_errors=errors, source_warnings=warnings, source_codes=codes)
            note("source", source.name, found, None)
        markdown = work / "md" / f"{name}.md"
        status, detail, seconds = convert(pagemink, source, markdown)
        row.update(markdown=status, markdown_detail=detail, markdown_seconds=seconds)
        if status == "ok":
            try:
                audit = audit_md.audit(str(source), str(markdown))
                row.update({key: audit.get(key, 0) for key in AUDIT_COLUMNS})
            except Exception as error:  # noqa: BLE001
                row["markdown_detail"] = "audit_error: " + str(error)[:160]
            rebuilt = work / "roundtrip" / f"{name}.epub"
            status, detail, seconds = convert(pagemink, markdown, rebuilt)
            row.update(roundtrip=status, roundtrip_detail=detail, roundtrip_seconds=seconds)
            if status == "ok":
                found, problem = epubcheck(jar, rebuilt, work / "reports" / f"roundtrip-{name}.json")
                if found is None:
                    row["roundtrip"] = "checker_error"
                    row["roundtrip_detail"] = problem
                else:
                    errors, inherited, warnings, codes = counts(found, baseline)
                    row.update(roundtrip_errors=errors, roundtrip_errors_in_source=inherited,
                               roundtrip_warnings=warnings, roundtrip_codes=codes)
                    note("roundtrip", source.name, found, baseline)
        return row, baseline

    def kindle_row(job):
        path, origin, source = job
        row = {"file": path.name, "origin": origin, "source": source.name if source else ""}
        info = subprocess.run([pagemink, "info", str(path)], capture_output=True, text=True, timeout=120)
        fields = dict(line.split(":", 1) for line in info.stdout.splitlines() if ":" in line)
        row["format"] = fields.get("Format", "").strip()
        target = work / "kindle" / f"{path.name}.epub"
        status, detail, seconds = convert(pagemink, path, target)
        row.update(convert=status, detail=detail, seconds=seconds)
        if status == "ok":
            baseline = baselines.get(source.name) if source else None
            found, problem = epubcheck(jar, target, work / "reports" / f"kindle-{path.name}.json")
            if found is None:
                row.update(convert="checker_error", detail=problem)
            else:
                errors, inherited, warnings, codes = counts(found, baseline)
                row.update(errors=errors, errors_in_source=inherited if source else "", warnings=warnings, codes=codes)
                note("kindle", path.name, found, baseline)
            if source:
                try:
                    want, got = spine_characters(source), spine_characters(target)
                    total = sum(want.values())
                    kept = sum(min(n, got.get(c, 0)) for c, n in want.items())
                    row["text_retention"] = round(kept / total, 4) if total else ""
                except Exception as error:  # noqa: BLE001
                    row["detail"] = "audit_error: " + str(error)[:160]
        status, detail, _ = convert(pagemink, path, work / "kindle-md" / f"{path.name}.md")
        row["markdown"] = status if status == "ok" else f"{status}: {detail}"
        return row

    sources = sorted((corpus / "epub").glob("*.epub"))
    with ThreadPoolExecutor(args.workers) as pool:
        epub_results = list(pool.map(epub_row, sources))
    baselines = {row["file"]: baseline for row, baseline in epub_results}
    by_stem = {p.stem: p for p in sources}
    jobs = [(p, "publisher", by_stem.get(p.stem)) for p in sorted((corpus / "kindle").glob("*"))]
    jobs += [(p, "calibre", by_stem.get(p.name.split(".")[0])) for p in sorted((corpus / "calibre").glob("*"))]
    with ThreadPoolExecutor(args.workers) as pool:
        kindle_results = list(pool.map(kindle_row, jobs))

    epub_columns = ["file", "source_check", "source_errors", "source_warnings", "source_codes",
                    "markdown", "markdown_detail", "markdown_seconds", *AUDIT_COLUMNS,
                    "roundtrip", "roundtrip_detail", "roundtrip_seconds", "roundtrip_errors",
                    "roundtrip_errors_in_source", "roundtrip_warnings", "roundtrip_codes"]
    kindle_columns = ["file", "origin", "source", "format", "convert", "detail", "seconds", "errors",
                      "errors_in_source", "warnings", "codes", "text_retention", "markdown"]
    for name, columns, rows in (("epub.csv", epub_columns, [row for row, _ in epub_results]),
                                ("kindle.csv", kindle_columns, kindle_results)):
        with open(out / name, "w", newline="", encoding="utf-8") as fh:
            writer = csv.DictWriter(fh, fieldnames=columns, restval="")
            writer.writeheader()
            writer.writerows(rows)
    with open(out / "messages.csv", "w", newline="", encoding="utf-8") as fh:
        writer = csv.writer(fh)
        writer.writerow(["stage", "file", "severity", "code", "count", "in_source", "message"])
        writer.writerows(sorted(messages))

    def verdict(row, errors, inherited, status):
        if row.get(status) != "ok":
            return row.get(status) or "not_run"
        new = int(row.get(errors) or 0) - int(row.get(inherited) or 0)
        if new:
            return "errors_not_in_source"
        return "only_source_errors" if int(row.get(errors) or 0) else "clean"

    epubs = [row for row, _ in epub_results]
    summary = {
        "epubs": len(epubs),
        "source_epubs_with_errors": sum(int(row.get("source_errors") or 0) > 0 for row in epubs),
        "markdown": dict(Counter(row["markdown"] for row in epubs)),
        "roundtrip": dict(Counter(verdict(row, "roundtrip_errors", "roundtrip_errors_in_source", "roundtrip")
                                  if row["markdown"] == "ok" else "markdown_failed" for row in epubs)),
        "kindle": {},
        "kindle_to_markdown": dict(Counter("ok" if row["markdown"] == "ok" else "failed" for row in kindle_results)),
    }
    for row in kindle_results:
        group = summary["kindle"].setdefault(f"{row['origin']} / {row['format'] or 'unknown'}", Counter())
        group[verdict(row, "errors", "errors_in_source", "convert")] += 1
    summary["kindle"] = {key: dict(value) for key, value in sorted(summary["kindle"].items())}
    (out / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")

    def output(command):
        try:
            return subprocess.run(command, capture_output=True, text=True, cwd=ROOT).stdout.strip().splitlines()[0]
        except Exception:  # noqa: BLE001
            return "unavailable"

    coverage = {}
    with (HERE / "manifest.csv").open(newline="", encoding="utf-8") as manifest:
        for item in csv.DictReader(manifest):
            relative = Path(item["kind"]) / item["file"]
            path = corpus / relative
            if not path.is_file():
                coverage[relative.as_posix()] = "missing"
            elif hashlib.sha256(path.read_bytes()).hexdigest() != item["sha256"]:
                coverage[relative.as_posix()] = "checksum_changed"
            else:
                coverage[relative.as_posix()] = "verified"
    run = {
        "downloaded_input_coverage": coverage,
        "pagemink_sha256": hashlib.sha256(Path(pagemink).read_bytes()).hexdigest(),
        "commit": args.commit or output(["git", "rev-parse", "HEAD"]),
        "uncommitted_source_changes": bool(subprocess.run(
            ["git", "status", "--porcelain", "--untracked-files=no", "--", "src", "Cargo.toml", "Cargo.lock"],
            capture_output=True, text=True, cwd=ROOT).stdout.strip()),
        "epubcheck": Path(jar).parent.name,
        "calibre": output(["ebook-convert", "--version"]),
        "manifest_sha256": hashlib.sha256((HERE / "manifest.csv").read_bytes()).hexdigest(),
        "workers": args.workers,
    }
    (out / "run.json").write_text(json.dumps(run, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(summary, indent=2))


AUDIT_COLUMNS = ["src_words", "retention", "char_retention", "table", "md_table_seps", "pre", "md_fences", "img", "md_images",
                 "math", "ruby", "sup", "sub", "noteref", "nonhtml_spine", "md_raw_tags", "md_css_leak"]

if __name__ == "__main__":
    main()
