#!/usr/bin/env python3
"""Score EPUBCheck reports and source character retention for a timed Kindle run."""

import argparse
import csv
from functools import lru_cache
from pathlib import Path
import sys

from run import ROOT, counts, read_report, spine_characters


@lru_cache(maxsize=None)
def source_reference(path, reports):
    if not path.is_file():
        return None, None
    report = reports / f"source-{path.stem}.json"
    return spine_characters(path), read_report(report) if report.is_file() else None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--timing", required=True, type=Path)
    parser.add_argument("--corpus", default=ROOT / "corpus/complex", type=Path)
    parser.add_argument("--source-reports", required=True, type=Path)
    parser.add_argument("--output-reports", required=True, type=Path)
    args = parser.parse_args()
    fields = [
        "filename", "input_format", "tool", "repeat", "status", "source",
        "epubcheck", "errors", "errors_in_source", "warnings", "codes",
        "source_characters", "retained_characters",
    ]
    writer = csv.DictWriter(sys.stdout, fieldnames=fields, lineterminator="\n")
    writer.writeheader()
    with (args.timing / "results.csv").open(encoding="utf-8", newline="") as stream:
        for item in csv.DictReader(stream):
            output_name = Path(item["filename"]).stem + ".epub"
            source_name = Path(item["filename"]).name.split(".")[0] + ".epub"
            source = args.corpus / "epub" / source_name
            repeat, tool = item["repeat"], item["tool"]
            result = {field: item[field] for field in fields[:5]}
            result["source"] = source_name if source.is_file() else ""
            if item["status"] == "ok":
                originals, reference = source_reference(source, args.source_reports)
                report = args.output_reports / tool / repeat / (output_name + ".json")
                result["epubcheck"] = "missing_report"
                if report.is_file():
                    errors, inherited, warnings, codes = counts(read_report(report), reference)
                    result.update(epubcheck="ok", errors=errors, warnings=warnings, codes=codes,
                                  errors_in_source=inherited if reference is not None else "")
                if originals:
                    output = args.timing / "outputs" / tool / repeat / output_name
                    result["source_characters"] = originals.total()
                    result["retained_characters"] = (originals & spine_characters(output)).total()
            writer.writerow(result)


if __name__ == "__main__":
    main()
