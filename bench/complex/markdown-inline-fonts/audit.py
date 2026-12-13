#!/usr/bin/env python3
"""Compare platform font selections in Markdown round trips."""
import argparse
import csv
from importlib.util import module_from_spec, spec_from_file_location
import sys
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from playwright.sync_api import sync_playwright

HERE = Path(__file__).resolve().parent
# The two audits use the same Chromium DevTools and EPUB readers.
spec = spec_from_file_location("body_fonts_audit", HERE.parent / "markdown-fonts/audit.py")
body_fonts = module_from_spec(spec)
spec.loader.exec_module(body_fonts)

MARKERS = {
    "accessible_epub_3": {"heading": ("Accessibility and Usability", "h2"), "code": ("section", "code")},
    "eloquent-javascript": {"heading": ("Values, Types, and Operators", "h1"), "code": ("square", "code")},
    "progit": {"heading": ("Graphical Interfaces", "h2"), "code": ("gitk", "code")},
    "authored": {
        "body": "BodyFace",
        "span": "OverrideFace",
        "reset": "ResetFace",
        "code": "InlineFace",
        "pre": "Preserved Indentation",
        "heading": "HeadingFace",
        "redefined": "SameFamilyOtherFace",
    },
}
EXPECTED = {
    "body": ["OldStandardTT-Regular"],
    "span": ["OldStandardTT-Bold"],
    "reset": [],
    "code": ["OldStandardTT-Bold"],
    "pre": ["OldStandardTT-Bold"],
    "heading": ["OldStandardTT-Bold"],
    "redefined": ["OldStandardTT-Italic"],
}


def fixture(seed, output):
    assets = {}
    with ZipFile(seed) as archive:
        for name in ("Regular", "Bold", "Italic"):
            member = next(item for item in archive.namelist() if item.endswith(f"OldStandard-{name}.otf"))
            assets[name] = archive.read(member)
    fonts = "".join(f'<item id="{name}" href="{name}.otf" media-type="font/otf"/>' for name in assets)
    pages = "".join(f'<item id="{name}" href="{name}.xhtml" media-type="application/xhtml+xml"/>'
                    for name in ("one", "two"))
    with ZipFile(output, "w") as archive:
        archive.writestr("mimetype", "application/epub+zip")
        archive.writestr("META-INF/container.xml", """<container version="1.0"
xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
<rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>""")
        archive.writestr("book.opf", f"""<package xmlns="http://www.idpf.org/2007/opf" version="3.0"
unique-identifier="id" xml:lang="en"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
<dc:identifier id="id">urn:bookconv-font-overrides</dc:identifier><dc:title>Font overrides</dc:title>
<dc:language>en</dc:language><meta property="dcterms:modified">2025-01-01T00:00:00Z</meta>
</metadata><manifest>{fonts}{pages}<item id="nav" href="nav.xhtml" properties="nav"
media-type="application/xhtml+xml"/></manifest><spine><itemref idref="one"/><itemref idref="two"/>
</spine></package>""")
        archive.writestr("nav.xhtml", """<html xmlns="http://www.w3.org/1999/xhtml"
xmlns:epub="http://www.idpf.org/2007/ops" lang="en"><head><title>Contents</title></head><body>
<nav epub:type="toc"><h1>Contents</h1><ol><li><a href="one.xhtml">One</a></li>
<li><a href="two.xhtml">Two</a></li></ol></nav></body></html>""")
        archive.writestr("one.xhtml", """<html xmlns="http://www.w3.org/1999/xhtml" lang="en">
<head><title>One</title><style>
@font-face{font-family:Shared;src:url(Regular.otf)}
@font-face{font-family:Distinct;src:url(Bold.otf)}
body{font-family:Shared,serif} .override, pre, h2{font-family:Distinct,serif}
</style></head><body><h1>One</h1>
<p>BodyFace</p><p>A <span class="override">OverrideFace <span style="font-family:initial">
ResetFace</span></span> and <code style="font-family:Distinct">InlineFace</code>.</p>
<pre><code style="font-family:inherit">  Preserved  Indentation</code></pre>
<h2>HeadingFace</h2>
</body></html>""")
        archive.writestr("two.xhtml", """<html xmlns="http://www.w3.org/1999/xhtml" lang="en">
<head><title>Two</title><style>
@font-face{font-family:Shared;src:url(Italic.otf)}
body{font-family:Shared,serif}</style></head>
<body><h1>Two</h1><p>SameFamilyOtherFace</p></body></html>""")
        for name, data in assets.items():
            archive.writestr(f"{name}.otf", data)


def check_indentation(path):
    with ZipFile(path) as archive:
        spine, _ = body_fonts.publication(archive)
        pre = [node for doc in spine
               for node in ET.fromstring(archive.read(doc.as_posix())).findall(".//{*}pre")]
    assert len(pre) == 1 and "".join(pre[0].itertext()) == "  Preserved  Indentation", path


def report(proof, corpus, names):
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("input", "sample", "expected_face", "bookconv", "calibre", "previous", "second_pass"))
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel="chrome")
        context = browser.new_context()
        page = context.new_page()
        cdp = context.new_cdp_session(page)
        cdp.send("DOM.enable")
        cdp.send("CSS.enable")
        failures = []
        for name in names:
            markers = MARKERS[name]
            source = (proof if name == "authored" else corpus) / f"{name}.epub"
            expected = body_fonts.render_faces(page, cdp, source, markers)
            if name == "authored":
                assert expected == EXPECTED, expected
                for route in ("candidate", "repeat"):
                    check_indentation(proof / route / source.name)
            else:
                assert expected.keys() == markers.keys() and all(expected.values()), (name, expected)
            paths = [proof / route / source.name for route in ("candidate", "calibre", "baseline", "repeat")]
            found = [body_fonts.render_faces(page, cdp, path, markers) if path.exists() else None
                     for path in paths]
            for key, value in expected.items():
                matches = [result.get(key) == value if result is not None else None for result in found]
                writer.writerow((name, key, ", ".join(value) or "reader default",
                                 *(None if ok is None else int(ok) for ok in matches)))
                if not matches[0] or not matches[-1]:
                    failures.append((name, key, value, [r.get(key) if r else None for r in found]))
        assert not failures, failures


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    create = commands.add_parser("fixture")
    create.add_argument("seed", type=Path)
    create.add_argument("output", type=Path)
    audit = commands.add_parser("report")
    audit.add_argument("proof", type=Path)
    audit.add_argument("corpus", type=Path)
    audit.add_argument("names", nargs="*", choices=list(MARKERS))
    args = parser.parse_args()
    if args.command == "fixture":
        fixture(args.seed, args.output)
    else:
        report(args.proof, args.corpus, args.names or list(MARKERS))
