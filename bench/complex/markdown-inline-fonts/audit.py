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
SHORTHAND = {
    "body": ("ShorthandBody", "OldStandardTT-Bold"),
    "reset": ("ShorthandReset", "OldStandardTT-Regular"),
    "slant": ("ShorthandSlant", "OldStandardTT-Italic"),
    "relative-size": ("ShorthandPercent", "OldStandardTT-Italic"),
    "important": ("ShorthandImportant", "OldStandardTT-Italic"),
    "longhand": ("ShorthandLonghand", "OldStandardTT-Regular"),
    "invalid": ("ShorthandInvalid", "OldStandardTT-Bold"),
    "inherit": ("ShorthandInherit", "OldStandardTT-Bold"),
    "initial": ("ShorthandInitial", None),
    "stretch": ("ShorthandStretch", "OldStandardTT-Italic"),
    "stretch-reset": ("ShorthandWidthReset", "OldStandardTT-Regular"),
    "oblique": ("ShorthandOblique", "OldStandardTT-Italic"),
    "important-longhand": ("ShorthandEarlierImportant", "OldStandardTT-Regular"),
}
MARKERS["shorthand"] = {name: marker for name, (marker, _) in SHORTHAND.items()}
MEDIA = {
    "body": ("MediaBody", "Regular", "Italic"),
    "nested": ("MediaNested", "Bold", "Italic"),
    "import": ("MediaImport", "Regular", "Bold"),
    "style": ("MediaStyle", "Bold", "Italic"),
    "link": ("MediaLink", "Bold", "Italic"),
    "list": ("MediaList", "Bold", "Italic"),
    "screen-code": ("MediaScreenCode", "Regular", None),
    "print-code": ("MediaPrintCode", None, "Italic"),
    "width": ("MediaWidth", "Regular", "Italic"),
    "weight": ("MediaWeight", "Bold", "Regular"),
    "print-only": ("MediaPrintOnly", None, "Bold"),
}
MARKERS["media"] = {key: marker for key, (marker, _, _) in MEDIA.items()}
EXPECTED = {
    "body": ["OldStandardTT-Regular"],
    "span": ["OldStandardTT-Bold"],
    "reset": [],
    "code": ["OldStandardTT-Bold"],
    "pre": ["OldStandardTT-Bold"],
    "heading": ["OldStandardTT-Bold"],
    "redefined": ["OldStandardTT-Italic"],
}


SHORTHAND_FIRST = """<html xmlns="http://www.w3.org/1999/xhtml" lang="en">
<head><title>One</title><style>
@font-face{font-family:"Proof Family";src:url(Regular.otf)}
@font-face{font-family:"Proof Family";src:url(Bold.otf);font-weight:700}
@font-face{font-family:"Proof Family";src:url(Italic.otf);font-style:italic}
@font-face{font-family:Width;src:url(Regular.otf);font-stretch:normal}
@font-face{font-family:Width;src:url(Italic.otf);font-stretch:condensed}
@font-face{font-family:Slant;src:url(Regular.otf)}
@font-face{font-family:Slant;src:url(Italic.otf);font-style:oblique 12deg}
body{font:700 1rem/1.4 "Proof Family",serif}
h2{font:18pt "Proof Family",serif}
.important{font:italic large "Proof Family",serif!important;font-style:normal}
</style></head><body><h1>One</h1>
<p>ShorthandBody</p><h2>ShorthandReset</h2>
<p style="font:400 italic 1em/normal Proof Family,serif">ShorthandSlant</p>
<p style="font:italic 90%/120% 'Proof Family',serif">ShorthandPercent</p>
<p class="important" style="font-family:monospace">ShorthandImportant</p>
<p style="font:bold 1rem 'Proof Family';font-weight:400">ShorthandLonghand</p>
<p style="font-weight:700;font:italic 1rem">ShorthandInvalid</p>
<p><code style="font:inherit">ShorthandInherit</code></p>
<p style="font:initial">ShorthandInitial</p>
<p style="font:condensed 18px Width">ShorthandStretch</p>
<p style="font-stretch:condensed;font:18px Width">ShorthandWidthReset</p>
<p style="font:oblique 12deg 18px Slant">ShorthandOblique</p>
<p style="font-weight:400!important;font:bold 18px 'Proof Family'">ShorthandEarlierImportant</p>
</body></html>"""


MEDIA_FIRST = """<html xmlns="http://www.w3.org/1999/xhtml" lang="en">
<head><title>One</title><link rel="stylesheet" href="styles/main.css"/>
<link rel="stylesheet" href="styles/screen.css" media="only screen"/>
<style media="not print">.tag-media{font-family:Accent}</style>
</head><body><h1>One</h1>
<p>MediaBody</p><p class="nested">MediaNested</p>
<p class="imported">MediaImport</p><p class="tag-media">MediaStyle</p>
<p class="linked">MediaLink</p><p class="list">MediaList</p>
<p><code class="screen-code">MediaScreenCode</code></p>
<p><code class="print-code">MediaPrintCode</code></p>
<p class="width">MediaWidth</p><p class="weight">MediaWeight</p>
</body></html>"""

MEDIA_SECOND = """<html xmlns="http://www.w3.org/1999/xhtml" lang="en">
<head><title>Two</title><link rel="stylesheet" href="styles/print.css" media="print"/>
</head><body><h1>Two</h1><p class="print-only">MediaPrintOnly</p></body></html>"""

MEDIA_SHEETS = {
    "main": """
@import "print.css" print;
@font-face{font-family:Accent;src:url(../Bold.otf)}
@font-face{font-family:Weight;src:url(../Regular.otf)}
@font-face{font-family:Weight;src:url(../Bold.otf);font-weight:bold}
@media not print {
  @font-face{font-family:Shared;src:url(../Regular.otf)}
  @media only screen {.nested{font-family:Accent}}
  code.screen-code{font-family:inherit}
  .weight{font-weight:bold}
}
@media print {
  @font-face{font-family:Shared;src:url(../Italic.otf)}
  code.print-code{font-family:inherit}
}
@media speech, only screen {.list{font-family:Accent}}
@media screen and (min-width: 10000px) {.width{font-family:Accent}}
body{font-family:Shared,serif}
.weight{font-family:Weight}
""",
    "screen": ".linked{font-family:Accent}",
    "print": """
@font-face{font-family:Page;src:url(../Bold.otf)}
.imported,.print-only{font-family:Page}
""",
}


def fixture(seed, output, mode="authored"):
    assets = {}
    with ZipFile(seed) as archive:
        for name in ("Regular", "Bold", "Italic"):
            member = next(item for item in archive.namelist() if item.endswith(f"OldStandard-{name}.otf"))
            assets[name] = archive.read(member)
    fonts = "".join(f'<item id="{name}" href="{name}.otf" media-type="font/otf"/>' for name in assets)
    pages = "".join(f'<item id="{name}" href="{name}.xhtml" media-type="application/xhtml+xml"/>'
                    for name in ("one", "two"))
    sheets = "".join(f'<item id="{name}" href="styles/{name}.css" media-type="text/css"/>'
                     for name in MEDIA_SHEETS) if mode == "media" else ""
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
</metadata><manifest>{fonts}{pages}{sheets}<item id="nav" href="nav.xhtml" properties="nav"
media-type="application/xhtml+xml"/></manifest><spine><itemref idref="one"/><itemref idref="two"/>
</spine></package>""")
        archive.writestr("nav.xhtml", """<html xmlns="http://www.w3.org/1999/xhtml"
xmlns:epub="http://www.idpf.org/2007/ops" lang="en"><head><title>Contents</title></head><body>
<nav epub:type="toc"><h1>Contents</h1><ol><li><a href="one.xhtml">One</a></li>
<li><a href="two.xhtml">Two</a></li></ol></nav></body></html>""")
        authored_first = """<html xmlns="http://www.w3.org/1999/xhtml" lang="en">
<head><title>One</title><style>
@font-face{font-family:Shared;src:url(Regular.otf)}
@font-face{font-family:Distinct;src:url(Bold.otf)}
body{font-family:Shared,serif} .override, pre, h2{font-family:Distinct,serif}
</style></head><body><h1>One</h1>
<p>BodyFace</p><p>A <span class="override">OverrideFace <span style="font-family:initial">
ResetFace</span></span> and <code style="font-family:Distinct">InlineFace</code>.</p>
<pre><code style="font-family:inherit">  Preserved  Indentation</code></pre>
<h2>HeadingFace</h2>
</body></html>"""
        authored_second = """<html xmlns="http://www.w3.org/1999/xhtml" lang="en">
<head><title>Two</title><style>
@font-face{font-family:Shared;src:url(Italic.otf)}
body{font-family:Shared,serif}</style></head>
<body><h1>Two</h1><p>SameFamilyOtherFace</p></body></html>"""
        first = {"authored": authored_first, "shorthand": SHORTHAND_FIRST, "media": MEDIA_FIRST}
        archive.writestr("one.xhtml", first[mode])
        archive.writestr("two.xhtml", MEDIA_SECOND if mode == "media" else authored_second)
        if mode == "media":
            for name, css in MEDIA_SHEETS.items():
                archive.writestr(f"styles/{name}.css", css)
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
            if name == "media":
                audit_media(page, cdp, proof, writer, failures)
                continue
            source = (proof if name in ("authored", "shorthand") else corpus) / f"{name}.epub"
            expected = body_fonts.render_faces(page, cdp, source, markers)
            if name == "authored":
                assert expected == EXPECTED, expected
                for route in ("candidate", "repeat"):
                    check_indentation(proof / route / source.name)
            elif name == "shorthand":
                assert expected == {key: [font] if font else []
                                    for key, (_, font) in SHORTHAND.items()}, expected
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


def audit_media(page, cdp, proof, writer, failures):
    markers = MARKERS["media"]
    routes = ("candidate", "calibre", "baseline", "repeat")
    original_fonts = body_fonts.hashes(proof / "media.epub")
    assert sum(original_fonts.values()) == 3
    for route in ("candidate", "repeat"):
        assert body_fonts.hashes(proof / route / "media.epub") == original_fonts, route
    for index, medium in enumerate(("screen", "print"), start=1):
        page.emulate_media(media=medium)
        expected = {key: [f"OldStandardTT-{row[index]}"] if row[index] else []
                    for key, row in MEDIA.items()}
        original = body_fonts.render_faces(page, cdp, proof / "media.epub", markers)
        assert expected == original, (medium, original)
        results = [body_fonts.render_faces(page, cdp, proof / route / "media.epub", markers)
                   for route in routes]
        for key, faces in expected.items():
            actual = [result.get(key) for result in results]
            matches = [value == faces for value in actual]
            writer.writerow((f"media-{medium}", key, ", ".join(faces) or "reader default", *map(int, matches)))
            if not matches[0] or not matches[-1]:
                failures.append((medium, key, faces, actual))
    page.emulate_media(media="screen")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    create = commands.add_parser("fixture")
    create.add_argument("seed", type=Path)
    create.add_argument("output", type=Path)
    modes = create.add_mutually_exclusive_group()
    modes.add_argument("--shorthand", action="store_const", dest="mode", const="shorthand")
    modes.add_argument("--media", action="store_const", dest="mode", const="media")
    audit = commands.add_parser("report")
    audit.add_argument("proof", type=Path)
    audit.add_argument("corpus", type=Path)
    audit.add_argument("names", nargs="*", choices=list(MARKERS))
    args = parser.parse_args()
    if args.command == "fixture":
        fixture(args.seed, args.output, args.mode or "authored")
    else:
        report(args.proof, args.corpus, args.names or [name for name in MARKERS if name not in ("shorthand", "media")])
