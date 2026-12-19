#!/usr/bin/env python3
"""Convert the known-answer EPUB and compare the Markdown with known-answer.md.

usage: python3 bench/complex/fixtures/check.py [path/to/pagemink]

The EPUB is built by make_fixture.py: every construct in it is written by
hand, so the right Markdown is known. known-answer.md is what pagemink
produces today; the renderings in it that are still wrong are listed in
bench/complex/README.md. Any difference fails, so a change in either
direction has to be looked at and the file updated on purpose.
"""
import difflib
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
pagemink = sys.argv[1] if len(sys.argv) > 1 else str(HERE.parents[2] / "target" / "release" / "pagemink")
with tempfile.TemporaryDirectory() as work:
    epub, markdown = Path(work) / "known-answer.epub", Path(work) / "known-answer.md"
    subprocess.run([sys.executable, str(HERE / "make_fixture.py"), str(epub)], check=True)
    subprocess.run([pagemink, "convert", str(epub), str(markdown)], check=True, capture_output=True)
    want = (HERE / "known-answer.md").read_text(encoding="utf-8").splitlines()
    got = markdown.read_text(encoding="utf-8").splitlines()
diff = list(difflib.unified_diff(want, got, "known-answer.md", "pagemink output", lineterm=""))
print("\n".join(diff) if diff else "known-answer fixture: output matches")
sys.exit(1 if diff else 0)
