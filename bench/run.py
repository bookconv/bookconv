#!/usr/bin/env python3
"""Compare bookconv and Calibre on the pinned EPUB, Kindle, Markdown, DOCX, FictionBook, HTML, CBZ, or plain text inputs."""

import argparse
import csv
import json
import math
import os
import platform
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path

BENCH = Path(__file__).resolve().parent
ROOT = BENCH.parent
sys.path.insert(0, str(ROOT))
from corpus.fetch import MANIFEST, matches, read_manifest, sha256

DOCX_MANIFEST = BENCH / "docx" / "inputs.csv"
FB2_MANIFEST = BENCH / "fb2" / "inputs.csv"
HTML_MANIFEST = BENCH / "html" / "inputs.csv"
CBZ_MANIFEST = BENCH / "cbz" / "inputs.csv"
TXT_MANIFEST = BENCH / "plain" / "txt-inputs.csv"
TXT_EXPORT_MANIFEST = BENCH / "plain" / "epub-inputs.csv"
KINDLE_MANIFEST = BENCH / "kindle-baseline" / "inputs.csv"
KINDLE_EDITIONS = {"legacy": "MOBI", "kf8": "AZW3"}
COMPLEX_KINDLE_EDITIONS = {**KINDLE_EDITIONS, "combo": "MOBI + KF8"}
COMPLEX_MANIFEST = BENCH / "complex" / "manifest.csv"
FIELDS = (
    "repeat", "position", "id", "filename", "language", "input_bytes", "tool",
    "status", "exit_code", "wall_seconds", "peak_rss_bytes", "output_bytes", "log",
)


def read_kindle_manifest():
    with KINDLE_MANIFEST.open(encoding="utf-8", newline="") as stream:
        books = list(csv.DictReader(stream))
    seen = set()
    for book in books:
        book_id, edition = book["id"], book["edition"]
        suffix = {"legacy": "", "kf8": "-kf8"}.get(edition)
        key = (book_id, edition)
        if (not re.fullmatch(r"[1-9][0-9]*", book_id) or suffix is None
                or book["filename"] != f"pg{book_id}-images{suffix}.mobi"
                or book["status"] != "ok" or key in seen):
            raise ValueError(f"Invalid or duplicate Kindle manifest entry: {book['filename']}")
        seen.add(key)
    if not books:
        raise ValueError("The Kindle corpus manifest is empty")
    return books


def read_complex_kindle_manifest(derived_manifest):
    books = []

    def add(folder, entry, edition):
        filename = entry["file"]
        path = Path(filename)
        if path.name != filename or path.suffix not in (".mobi", ".azw3"):
            raise ValueError(f"Invalid complex Kindle filename: {filename}")
        books.append({
            **entry, "id": path.stem, "edition": edition,
            "filename": f"{folder}/{filename}",
        })

    edition_names = {"azw3": "kf8", "mobi6": "legacy", "combo": "combo"}
    with derived_manifest.open(encoding="utf-8", newline="") as stream:
        for entry in csv.DictReader(stream):
            if entry["status"] == "ok":
                add("calibre", entry, edition_names[entry["variant"]])
    if not books:
        raise ValueError("No generated Kindle inputs. Run bench/complex/make_kindle.py.")
    publisher_editions = {"eloquent-javascript.mobi": "legacy", "progit.mobi": "combo"}
    with COMPLEX_MANIFEST.open(encoding="utf-8", newline="") as stream:
        for entry in csv.DictReader(stream):
            if entry["kind"] == "kindle":
                add("kindle", entry, publisher_editions[entry["file"]])
    if len({book["id"] for book in books}) != len(books):
        raise ValueError("Duplicate complex Kindle inputs")
    return books


def read_named_manifest(manifest, suffixes):
    with manifest.open(encoding="utf-8", newline="") as stream:
        books = list(csv.DictReader(stream))
    seen = set()
    for book in books:
        name = book["id"]
        if (not re.fullmatch(r"[a-z][a-z0-9-]*", name)
                or book["filename"] not in {name + suffix for suffix in suffixes}
                or name in seen):
            raise ValueError(f"Invalid or duplicate manifest entry: {book['filename']}")
        seen.add(name)
    if not books:
        raise ValueError(f"The manifest is empty: {manifest}")
    return books


def executable(name):
    path = shutil.which(name)
    if path is None:
        raise ValueError(f"Executable unavailable: {name}")
    return str(Path(path).absolute())


def file_identity(path):
    info = Path(path).stat()
    return (info.st_dev, info.st_ino, info.st_size, info.st_mtime_ns, info.st_ctime_ns)


def check_binary(tool, path, identity, parser):
    try:
        if file_identity(path) != identity:
            raise ValueError(f"{tool} changed during the run: {path}")
    except (OSError, ValueError) as error:
        parser.exit(2, f"{error}\n")


def version(path):
    result = subprocess.run([path, "--version"], capture_output=True, text=True, check=True, timeout=30)
    return (result.stdout or result.stderr).strip()


def measure(command, log_path, timeout):
    # wait4 returns usage for exactly this invocation, including its native RSS high-water mark.
    timed_out = False

    def kill_group():
        try:
            os.killpg(pid, signal.SIGKILL)
        except ProcessLookupError:
            return False
        return True

    def expire(_signum, _frame):
        nonlocal timed_out
        timed_out = kill_group()

    with log_path.open("wb") as log:
        actions = [
            (os.POSIX_SPAWN_OPEN, 0, os.devnull, os.O_RDONLY, 0),
            (os.POSIX_SPAWN_DUP2, log.fileno(), 1),
            (os.POSIX_SPAWN_DUP2, log.fileno(), 2),
        ]
        started = time.perf_counter()
        pid = os.posix_spawn(command[0], command, os.environ, file_actions=actions, setpgroup=0)
        previous = signal.signal(signal.SIGALRM, expire)
        try:
            signal.setitimer(signal.ITIMER_REAL, timeout)
            _, status, usage = os.wait4(pid, 0)
            elapsed = time.perf_counter() - started
        except KeyboardInterrupt:
            kill_group()
            os.waitpid(pid, 0)
            raise
        finally:
            signal.setitimer(signal.ITIMER_REAL, 0)
            signal.signal(signal.SIGALRM, previous)

    rss = usage.ru_maxrss * (1024 if sys.platform == "linux" else 1)
    return os.waitstatus_to_exitcode(status), elapsed, rss, timed_out


def convert(tool, binary, book, input_path, scratch, run_dir, repeat, position, timeout, *,
            plain_export=False, omit_image_descriptions=False, htmlz_export=False, mobi_export=False, azw3_export=False, docx_export=False, kepub_export=False, keep_outputs=False,
            calibre_epub_version=None):
    edition = book.get("edition")
    markdown_output = {"bookconv": "output.md", "calibre": "output.txt"}
    markdown_input = input_path.suffix == ".md"
    book_input = input_path.name.endswith((".docx", ".fb2", ".fb2.zip", ".htmlz", ".cbz", ".txt"))
    if edition or markdown_input or book_input:
        output = scratch / "output.epub"
    elif htmlz_export:
        output = scratch / "output.htmlz"
    elif mobi_export:
        output = scratch / "output.mobi"
    elif azw3_export:
        output = scratch / "output.azw3"
    elif docx_export:
        output = scratch / "output.docx"
    elif kepub_export:
        output = scratch / ("input.kepub.epub" if tool == "calibre-kobo" else "output.kepub")
    else:
        output = scratch / ("output.txt" if plain_export else markdown_output[tool])
    if tool == "bookconv":
        command = [binary, "convert", str(input_path), str(output)]
        if omit_image_descriptions:
            command.append("--omit-image-descriptions")
    elif tool == "calibre-kobo":
        temporary_input = scratch / "input.epub"
        temporary_input.symlink_to(input_path)
        command = [binary, "--kepubify", str(temporary_input)]
    else:
        command = [binary, str(input_path), str(output)]
        if calibre_epub_version is not None:
            command.extend(["--epub-version", calibre_epub_version])
        if markdown_input:
            command.extend(["--formatting-type", "markdown", "--paragraph-type", "off",
                            "--markdown-extensions", "footnotes,tables,toc,fenced_code,attr_list",
                            "--epub-version", "3"])
        elif input_path.suffix == ".txt":
            command.extend(["--input-encoding", "utf-8", "--formatting-type", "plain",
                            "--paragraph-type", "block", "--preserve-spaces",
                            "--epub-version", "3", "--no-default-epub-cover"])
        elif htmlz_export:
            command.extend(["--htmlz-css-type", "class", "--htmlz-class-style", "external"])
        elif mobi_export:
            command.extend(["--mobi-file-type", "old", "--no-inline-toc"])
        elif azw3_export:
            command.append("--no-inline-toc")
        elif plain_export:
            command.extend(["--txt-output-formatting", "plain", "--newline", "unix",
                            "--txt-output-encoding", "utf-8", "--max-line-length", "0"])
        elif input_path.suffix == ".cbz":
            command.extend(["--no-process", "--epub-version", "3", "--no-default-epub-cover"])
        elif book_input:
            command.extend(["--epub-version", "3", "--no-default-epub-cover"])
        elif not (edition or docx_export or kepub_export):
            command.extend(["--txt-output-formatting", "markdown"])
    entry = Path(book["filename"]).stem if edition else book["id"]
    log_path = run_dir / "failures" / f"{repeat}-{entry}-{tool}.log"
    try:
        code, elapsed, rss, timed_out = measure(command, log_path, timeout)
        size = output.stat().st_size if output.is_file() else 0
        if timed_out:
            status = "timeout"
        elif code != 0:
            status = "exit_error"
        elif not size:
            status = "empty_output"
        else:
            status = "ok"
    except OSError as error:
        log_path.write_text(f"{error}\n", encoding="utf-8")
        code, elapsed, rss, size = None, None, None, None
        status = "execution_error"
    if status == "ok":
        if keep_outputs:
            saved = run_dir / "outputs" / tool / str(repeat)
            saved.mkdir(parents=True, exist_ok=True)
            suffix = ".kepub.epub" if kepub_export else output.suffix
            os.replace(output, saved / f"{entry}{suffix}")
        log_path.unlink()
    row = dict(
        repeat=repeat, position=position, id=book["id"], filename=book["filename"],
        input_bytes=int(book["bytes"]), tool=tool,
        status=status, exit_code=code, wall_seconds=elapsed, peak_rss_bytes=rss,
        output_bytes=size, log=str(log_path.relative_to(run_dir)) if status != "ok" else "",
    )
    if edition:
        row["input_format"] = COMPLEX_KINDLE_EDITIONS[edition]
    else:
        row["language"] = book["language"]
    return row


def summarize(rows, tools):
    summary = {}
    for tool in tools:
        attempts = [row for row in rows if row["tool"] == tool]
        passed = [row for row in attempts if row["status"] == "ok"]
        timings = [row["wall_seconds"] for row in attempts if row["wall_seconds"] is not None]
        memory = [row["peak_rss_bytes"] for row in attempts if row["peak_rss_bytes"] is not None]
        summary[tool] = {
            "attempts": len(attempts),
            "successes": len(passed),
            "failures": len(attempts) - len(passed),
            "total_wall_seconds": sum(timings),
            "median_success_wall_seconds": statistics.median(row["wall_seconds"] for row in passed) if passed else None,
            "median_success_peak_rss_bytes": statistics.median(row["peak_rss_bytes"] for row in passed) if passed else None,
            "max_peak_rss_bytes": max(memory, default=None),
        }
    return summary


def summarize_kindle(rows, tools, editions=KINDLE_EDITIONS):
    summary = {}
    for input_format in editions.values():
        attempts = [row for row in rows if row["input_format"] == input_format]
        paired = {}
        for row in attempts:
            if row["status"] == "ok":
                paired.setdefault((row["repeat"], row["id"]), {})[row["tool"]] = row["wall_seconds"]
        matched = [pair for pair in paired.values() if pair.keys() == tools.keys()]
        times = {tool: sum(pair[tool] for pair in matched) for tool in tools}
        summary[input_format] = {
            "tools": summarize(attempts, tools),
            "matched_successes": len(matched),
            "matched_wall_seconds": times,
            "calibre_to_bookconv_wall_time_ratio": times["calibre"] / times["bookconv"] if matched else None,
        }
    return summary


def markdown_inputs(books, books_dir, run_dir, bookconv):
    inputs = run_dir / "inputs"
    inputs.mkdir()
    derived = []
    for book in books:
        source = books_dir / book["filename"]
        output = inputs / source.with_suffix(".md").name
        result = subprocess.run([bookconv, "convert", str(source), str(output)],
                                capture_output=True, text=True, timeout=120)
        if result.returncode != 0 or not output.is_file() or not output.stat().st_size:
            raise ValueError(f"Could not derive {output.name}: {result.stderr}")
        derived.append({**book, "filename": output.name, "bytes": output.stat().st_size})
    manifest = run_dir / "inputs.csv"
    with manifest.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(("path", "bytes", "sha256"))
        for path in sorted(inputs.rglob("*")):
            if path.is_file():
                writer.writerow((path.relative_to(inputs).as_posix(), path.stat().st_size, sha256(path)))
    return derived, inputs, sha256(manifest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bookconv", default=str(ROOT / "target/release/bookconv"))
    calibre = "/Applications/calibre.app/Contents/MacOS/ebook-convert"
    parser.add_argument("--calibre", default=shutil.which("ebook-convert") or calibre)
    parser.add_argument("--calibre-epub-version", choices=("2", "3"),
                        help="request a Calibre EPUB version for a Kindle import benchmark")
    parser.add_argument("--calibre-debug", default=shutil.which("calibre-debug") or str(Path(calibre).with_name("calibre-debug")))
    route = parser.add_mutually_exclusive_group()
    route.add_argument("--complex-kindle", action="store_true", help="convert the complex corpus Kindle editions to EPUB")
    route.add_argument("--kindle", action="store_true", help="convert the pinned MOBI and AZW3 inputs to EPUB")
    route.add_argument("--markdown", action="store_true", help="derive Markdown from pinned EPUBs and time its conversion to EPUB")
    route.add_argument("--kepub-export", action="store_true", help="compare EPUB to KEPUB with both Calibre routes")
    route.add_argument("--docx-export", action="store_true", help="convert pinned EPUBs to Word DOCX")
    route.add_argument("--docx", action="store_true", help="convert the pinned DOCX fixtures to EPUB")
    route.add_argument("--fb2", action="store_true", help="convert the pinned FictionBook inputs to EPUB")
    route.add_argument("--html", action="store_true", help="convert the pinned HTMLZ inputs to EPUB")
    route.add_argument("--azw3-export", action="store_true", help="convert all pinned EPUBs to standalone AZW3")
    route.add_argument("--mobi-export", action="store_true", help="convert all pinned EPUBs to legacy MOBI")
    route.add_argument("--htmlz-export", action="store_true", help="convert all pinned EPUBs to HTMLZ")
    route.add_argument("--cbz", action="store_true", help="convert the pinned CBZ inputs to EPUB")
    route.add_argument("--txt-import", action="store_true", help="convert pinned plain text to EPUB")
    route.add_argument("--txt-export", action="store_true", help="convert the 12 paired EPUBs to plain text")
    route.add_argument("--txt-export-corpus", action="store_true", help="convert all 300 pinned EPUBs to plain text")
    parser.add_argument("--omit-image-descriptions", action="store_true", help="omit Bookconv image descriptions on TXT export runs")
    parser.add_argument("--books-dir", type=Path, help="override the input directory for the selected corpus")
    parser.add_argument("--out-dir", type=Path, help="new directory for this run (default: unique dir in bench/runs)")
    parser.add_argument("--timeout", type=float, default=120, help="seconds allowed per invocation")
    parser.add_argument("--repeats", type=int, default=1)
    parser.add_argument("--keep-outputs", action="store_true", help="save successful conversion artifacts for an audit")
    parser.add_argument("--limit", type=int, help="benchmark only the first N manifest entries")
    args = parser.parse_args()
    kindle_export = args.kindle or args.complex_kindle
    if args.calibre_epub_version and not kindle_export:
        parser.error("--calibre-epub-version requires a Kindle import route")
    kindle_editions = COMPLEX_KINDLE_EDITIONS if args.complex_kindle else KINDLE_EDITIONS
    plain_export = args.txt_export or args.txt_export_corpus
    if args.omit_image_descriptions and not plain_export:
        parser.error("--omit-image-descriptions requires TXT export")
    if sys.platform not in ("darwin", "linux"):
        parser.error("this runner requires macOS or Linux")
    if not math.isfinite(args.timeout) or args.timeout <= 0 or args.repeats <= 0 or (
        args.limit is not None and args.limit <= 0
    ):
        parser.error("timeout, repeats, and limit must be positive")

    try:
        tools = {"bookconv": executable(args.bookconv), "calibre": executable(args.calibre)}
        if args.kepub_export:
            tools["calibre-kobo"] = executable(args.calibre_debug)
        identities = {tool: file_identity(binary) for tool, binary in tools.items()}
        versions = {tool: version(binary) for tool, binary in tools.items()}
        binary_hashes = {tool: sha256(Path(binary)) for tool, binary in tools.items()}
        if args.kindle:
            manifest, read_books, default_directory = KINDLE_MANIFEST, read_kindle_manifest, "kindle"
        elif args.complex_kindle:
            default_directory = "complex"
            corpus = args.books_dir or MANIFEST.parent / default_directory
            manifest = corpus / "calibre.csv"
        elif args.docx:
            manifest, default_directory = DOCX_MANIFEST, "docx"
        elif args.fb2:
            manifest, default_directory = FB2_MANIFEST, "fb2"
        elif args.txt_import:
            manifest, default_directory = TXT_MANIFEST, "plain"
        elif args.txt_export:
            manifest, default_directory = TXT_EXPORT_MANIFEST, "books"
        elif args.cbz:
            manifest, default_directory = CBZ_MANIFEST, "cbz"
        elif args.html:
            manifest, default_directory = HTML_MANIFEST, "html"
        else:
            manifest, read_books, default_directory = MANIFEST, read_manifest, "books"
        manifest_hash = sha256(manifest)
        named_inputs = {
            DOCX_MANIFEST: ((".docx",), "DOCX"),
            FB2_MANIFEST: ((".fb2", ".fb2.zip"), "FictionBook"),
            HTML_MANIFEST: ((".htmlz",), "HTMLZ"),
            CBZ_MANIFEST: ((".cbz",), "CBZ"),
            TXT_MANIFEST: ((".txt",), "TXT"),
            TXT_EXPORT_MANIFEST: ((".epub",), "EPUB"),
        }
        if manifest in named_inputs:
            suffixes, route_label = named_inputs[manifest]
            books = read_named_manifest(manifest, suffixes)
        elif args.complex_kindle:
            books = read_complex_kindle_manifest(manifest)
        else:
            books = read_books()
        books = books[:args.limit]
        books_dir = (args.books_dir or MANIFEST.parent / default_directory).resolve()
        invalid = [book["filename"] for book in books if not matches(books_dir / book["filename"], book)]
        if invalid:
            fetch = ("corpus/fetch_kindle.py <output.csv> --expect bench/kindle-baseline/inputs.csv"
                     if args.kindle else "corpus/fetch.py")
            if args.complex_kindle:
                fetch = "bench/complex/fetch.py followed by bench/complex/make_kindle.py"
            if manifest in named_inputs:
                fetch = f"the {route_label} setup commands in bench/README.md"
            raise ValueError(f"{len(invalid)} missing or changed input(s), including {invalid[0]}. Run {fetch}.")
        if args.out_dir:
            run_dir = args.out_dir.resolve()
            run_dir.mkdir(parents=True)
        else:
            runs = BENCH / "runs"
            runs.mkdir(exist_ok=True)
            run_dir = Path(tempfile.mkdtemp(prefix="run-", dir=runs))
        if args.markdown:
            books, books_dir, derived_hash = markdown_inputs(books, books_dir, run_dir, tools["bookconv"])
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        parser.exit(2, f"{error}\n")

    (run_dir / "failures").mkdir()
    metadata = {
        "started_at_utc": datetime.now(timezone.utc).isoformat(),
        "platform": platform.platform(),
        "tools": versions,
        "binary_sha256": binary_hashes,
        "manifest_sha256": manifest_hash,
        "books": len(books),
        "repeats": args.repeats,
        "timeout_seconds": args.timeout,
    }
    if args.complex_kindle:
        metadata["publisher_manifest_sha256"] = sha256(COMPLEX_MANIFEST)
    if kindle_export:
        metadata["output_format"] = "EPUB"
        if args.calibre_epub_version:
            metadata["calibre_epub_version"] = int(args.calibre_epub_version)
        metadata["input_counts"] = {
            name: sum(book["edition"] == edition for book in books)
            for edition, name in kindle_editions.items()
        }
    if args.markdown:
        metadata.update(input_format="Markdown", output_format="EPUB", derived_inputs_sha256=derived_hash)
    if plain_export:
        descriptions = "omitted" if args.omit_image_descriptions else "included"
        metadata.update(input_format="EPUB", output_format="TXT", bookconv_image_descriptions=descriptions)
    elif args.htmlz_export:
        metadata.update(input_format="EPUB", output_format="HTMLZ")
    elif args.mobi_export:
        metadata.update(input_format="EPUB", output_format="MOBI 6")
    elif args.azw3_export:
        metadata.update(input_format="EPUB", output_format="AZW3")
    elif args.kepub_export:
        metadata.update(input_format="EPUB", output_format="KEPUB")
    elif args.docx_export:
        metadata.update(input_format="EPUB", output_format="DOCX")
    elif manifest in named_inputs:
        metadata.update(input_format=route_label, output_format="EPUB")
    (run_dir / "run.json").write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
    print(f"Running {len(books)} books × {args.repeats} repeat(s) → {run_dir}", flush=True)
    rows = []
    with (run_dir / "results.csv").open("w", encoding="utf-8", newline="") as stream:
        fields = tuple("input_format" if field == "language" else field for field in FIELDS) if kindle_export else FIELDS
        writer = csv.DictWriter(stream, fieldnames=fields, lineterminator="\n")
        writer.writeheader()
        for repeat in range(1, args.repeats + 1):
            edition_positions = {}
            for position, book in enumerate(books, 1):
                edition = book.get("edition")
                edition_positions[edition] = edition_positions.get(edition, 0) + 1
                order = tuple(tools)
                if args.kepub_export:
                    offset = (position + repeat) % len(order)
                    order = order[offset:] + order[:offset]
                elif (edition_positions[edition] + repeat) % 2:
                    order = order[::-1]
                for tool in order:
                    binary = tools[tool]
                    check_binary(tool, binary, identities[tool], parser)
                    with tempfile.TemporaryDirectory(dir=run_dir) as scratch:
                        row = convert(tool, binary, book, books_dir / book["filename"],
                                      Path(scratch), run_dir, repeat, position, args.timeout, plain_export=plain_export,
                                      omit_image_descriptions=args.omit_image_descriptions,
                                      htmlz_export=args.htmlz_export, mobi_export=args.mobi_export,
                                      azw3_export=args.azw3_export,
                                      docx_export=args.docx_export, kepub_export=args.kepub_export,
                                      keep_outputs=args.keep_outputs,
                                      calibre_epub_version=args.calibre_epub_version)
                    writer.writerow(row)
                    stream.flush()
                    rows.append(row)
                if position % 25 == 0 or position == len(books):
                    print(f"Repeat {repeat}: {position}/{len(books)} books", flush=True)
    for tool, binary in tools.items():
        check_binary(tool, binary, identities[tool], parser)
    summary = summarize_kindle(rows, tools, kindle_editions) if kindle_export else summarize(rows, tools)
    (run_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(summary, indent=2))
    return int(any(row["status"] != "ok" for row in rows))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        print("Benchmark interrupted. Completed attempts are in results.csv.", file=sys.stderr)
        sys.exit(130)
