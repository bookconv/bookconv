#!/usr/bin/env python3
"""Convert a pinned Gutenberg Kindle corpus and run official EPUBCheck on the outputs."""

import argparse
import csv
import json
import platform
import subprocess
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from pathlib import Path

from run import BENCH, MANIFEST, ROOT, check_binary, executable, file_identity, matches, measure, read_manifest, sha256, version

FIELDS = (
    "id", "edition", "filename", "kind", "compression", "status", "exit_code",
    "wall_seconds", "peak_rss_bytes", "output_bytes", "validation", "fatal_codes",
    "error_codes", "warning_codes",
)


def convert(row, path, binary, directory):
    log = directory / "logs" / f"{path.stem}.log"
    output = directory / "epubs" / f"{path.stem}.epub"
    row.update(validation="not_run")
    info = subprocess.run([binary, "info", str(path)], capture_output=True, text=True, timeout=60)
    if info.returncode:
        log.write_text(info.stderr, encoding="utf-8")
        row.update(status="inspect_error", exit_code=info.returncode)
        return
    fields = dict(line.split(":", 1) for line in info.stdout.splitlines() if ":" in line)
    row.update(kind=fields.get("Format", "").strip(), compression=fields.get("Compression", "").strip())
    if fields.get("DRM", "").strip() != "no":
        log.write_text(info.stdout, encoding="utf-8")
        row.update(status="drm_or_unknown")
        return
    code, seconds, rss, timed_out = measure([binary, "convert", str(path), str(output)], log, 120)
    size = output.stat().st_size if output.is_file() else 0
    status = "timeout" if timed_out else "exit_error" if code else "empty_output" if not size else "ok"
    row.update(status=status, exit_code=code, wall_seconds=seconds, peak_rss_bytes=rss, output_bytes=size)
    if status == "ok":
        log.unlink()
    else:
        output.unlink(missing_ok=True)


def validation(row, directory):
    if row["status"] != "ok":
        return
    report = directory / "epubcheck" / f"{Path(row['filename']).stem}.epub.json"
    if not report.is_file():
        row.update(validation="checker_error")
        return
    try:
        data = json.loads(report.read_text(encoding="utf-8"))
        counts = data["checker"]
        codes = {}
        for entry in data["messages"]:
            codes.setdefault(entry["severity"], set()).add(entry["ID"])
        row.update(
            validation="invalid" if counts["nFatal"] or counts["nError"] else
            "warnings" if counts["nWarning"] else "valid",
            fatal_codes=" ".join(sorted(codes.get("FATAL", ()))),
            error_codes=" ".join(sorted(codes.get("ERROR", ()))),
            warning_codes=" ".join(sorted(codes.get("WARNING", ()))),
        )
    except (ValueError, KeyError, TypeError):
        row.update(validation="checker_error")


def write_rows(path, rows):
    with path.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.DictWriter(stream, FIELDS, lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


def validate_outputs(rows, directory, java, jar, workers):
    # Keep complete reports on resume and discard partial reports from older runs.
    for report in (directory / "epubcheck").glob("*.json"):
        try:
            data = json.loads(report.read_text(encoding="utf-8"))
            if not {"messages", "checker"} <= data.keys():
                raise ValueError("incomplete checker report")
        except (ValueError, AttributeError):
            report.rename(report.with_suffix(".incomplete"))
    command = [
        java, "-Xmx1g", "-cp", str(jar), str(BENCH / "EpubCheckBatch.java"),
        str(directory / "epubs"), str(directory / "epubcheck"),
    ]
    with ThreadPoolExecutor(max_workers=workers) as pool:
        statuses = list(pool.map(
            lambda i: subprocess.run([*command, str(i), str(workers)]).returncode,
            range(workers),
        ))
    for row in rows:
        validation(row, directory)
    write_rows(directory / "results.csv", rows)
    summary = {}
    for edition in ("legacy", "kf8"):
        subset = [row for row in rows if row["edition"] == edition]
        summary[edition] = {
            "kind": dict(Counter(row.get("kind", "") for row in subset)),
            "compression": dict(Counter(row.get("compression", "") for row in subset)),
            "conversion": dict(Counter(row["status"] for row in subset)),
            "epubcheck": dict(Counter(row["validation"] for row in subset)),
            "error_code_by_files": dict(Counter(code for row in subset
                                               for code in row.get("error_codes", "").split()).most_common()),
            "fatal_code_by_files": dict(Counter(code for row in subset
                                               for code in row.get("fatal_codes", "").split()).most_common()),
        }
    (directory / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(summary, indent=2))
    return int(any(statuses) or any(
        row["status"] != "ok" or row["validation"] not in ("valid", "warnings") for row in rows
    ))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("out_dir", type=Path, help="new run directory")
    parser.add_argument("--kindle-dir", type=Path, default=ROOT / "corpus/kindle")
    parser.add_argument("--pagemink", default=str(ROOT / "target/release/pagemink"))
    parser.add_argument("--java", default="java")
    parser.add_argument("--epubcheck", type=Path, required=True)
    parser.add_argument("--workers", type=int, default=4, help="independent EPUBCheck JVMs")
    parser.add_argument("--resume-validation", action="store_true", help="reuse generated EPUBs and completed reports")
    args = parser.parse_args()
    if args.workers < 1:
        parser.error("workers must be positive")
    java = executable(args.java)
    jar = args.epubcheck.resolve(strict=True)
    directory = args.out_dir.resolve()
    if args.resume_validation:
        metadata = json.loads((directory / "run.json").read_text(encoding="utf-8"))
        if metadata["epubcheck_sha256"] != sha256(jar) or metadata["kindle_manifest_sha256"] != sha256(args.manifest):
            parser.error("resume requires the same Kindle manifest and EPUBCheck jar")
        with (directory / "results.csv").open(newline="", encoding="utf-8") as stream:
            rows = list(csv.DictReader(stream))
        return validate_outputs(rows, directory, java, jar, args.workers)
    binary = executable(args.pagemink)
    converter_identity = file_identity(binary)
    books_dir = args.kindle_dir.resolve()
    with args.manifest.open(newline="", encoding="utf-8") as stream:
        entries = list(csv.DictReader(stream))
    expected = {(book["id"], edition) for book in read_manifest() for edition in ("legacy", "kf8")}
    actual = {(item["id"], item["edition"]) for item in entries}
    if len(entries) != len(expected) or actual != expected:
        parser.error("input manifest must cover both Kindle editions for every pinned title")
    directory.mkdir(parents=True)
    for name in ("epubs", "logs", "epubcheck"):
        (directory / name).mkdir()
    metadata = {
        "started_at_utc": datetime.now(timezone.utc).isoformat(),
        "platform": platform.platform(),
        "pagemink": version(binary),
        "pagemink_sha256": sha256(Path(binary)),
        "epubcheck": subprocess.check_output([java, "-jar", str(jar), "--version"], text=True).strip(),
        "epubcheck_sha256": sha256(jar),
        "title_manifest_sha256": sha256(MANIFEST),
        "kindle_manifest_sha256": sha256(args.manifest),
    }
    (directory / "run.json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
    print(f"Converting {len(entries)} Kindle inputs", flush=True)
    rows = []
    for i, entry in enumerate(entries, 1):
        row = {field: entry[field] for field in ("id", "edition", "filename")}
        row.update(status="unavailable", validation="not_run")
        path = books_dir / entry["filename"]
        if entry["status"] == "ok":
            check_binary("pagemink", binary, converter_identity, parser)
            try:
                if matches(path, entry):
                    convert(row, path, binary, directory)
                else:
                    row.update(status="input_mismatch")
            except (OSError, subprocess.TimeoutExpired) as error:
                row.update(status="execution_error")
                (directory / "logs" / f"{path.stem}.log").write_text(str(error), encoding="utf-8")
        rows.append(row)
        if i % 25 == 0 or i == len(entries):
            print(f"Conversion: {i}/{len(entries)}", flush=True)
    check_binary("pagemink", binary, converter_identity, parser)
    write_rows(directory / "results.csv", rows)
    return validate_outputs(rows, directory, java, jar, args.workers)


if __name__ == "__main__":
    raise SystemExit(main())
