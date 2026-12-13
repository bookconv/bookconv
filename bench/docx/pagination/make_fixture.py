#!/usr/bin/env python3
"""Assemble the authored pagination fixture with Bookconv's test package."""
import argparse
from pathlib import Path
from zipfile import ZipFile

here = Path(__file__).resolve().parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("output", type=Path)
args = parser.parse_args()
with (ZipFile(here.parents[2] / "tests/fixtures/field-journal.docx") as source,
      ZipFile(args.output, "w") as target):
    overrides = {f"word/{name}": (here / name).read_bytes()
                 for name in ("document.xml", "styles.xml")}
    for member in source.infolist():
        data = overrides.get(member.filename)
        target.writestr(member, source.read(member) if data is None else data)
