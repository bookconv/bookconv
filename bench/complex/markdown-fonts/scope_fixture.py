#!/usr/bin/env python3
"""Build chapter-scope coverage with Old Standard Regular from a pinned EPUB."""
import argparse
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

from audit import render_faces
from playwright.sync_api import sync_playwright

CASES = {
    "root": ("RootInherited", "inherit", ""),
    "reset": ("DefaultReset", "initial", ""),
    "priority": ("ImportantWins", "serif", "body{font-family:Fixture,serif!important}"),
}
XHTML = "http://www.w3.org/1999/xhtml"


def fixture(font_source, output):
    with ZipFile(font_source) as original:
        name = next(name for name in original.namelist() if name.endswith("OldStandard-Regular.otf"))
        font = original.read(name)
    manifest = "".join(f'<item id="{key}" href="{key}.xhtml" media-type="application/xhtml+xml"/>'
                       for key in CASES)
    spine = "".join(f'<itemref idref="{key}"/>' for key in CASES)
    toc = "".join(f'<li><a href="{key}.xhtml">{marker}</a></li>'
                  for key, (marker, _, _) in CASES.items())
    with ZipFile(output, "w") as archive:
        archive.writestr("mimetype", "application/epub+zip")
        archive.writestr("META-INF/container.xml", """<container version="1.0"
xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
<rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>""")
        archive.writestr("book.opf", f"""<package xmlns="http://www.idpf.org/2007/opf" version="3.0"
unique-identifier="id" xml:lang="en"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
<dc:identifier id="id">urn:pagemink-font-scope</dc:identifier><dc:title>Font scope</dc:title>
<dc:language>en</dc:language><meta property="dcterms:modified">2025-01-01T00:00:00Z</meta>
</metadata><manifest>{manifest}<item id="nav" href="nav.xhtml" properties="nav"
media-type="application/xhtml+xml"/><item id="font" href="font.otf" media-type="font/otf"/>
</manifest><spine>{spine}</spine></package>""")
        archive.writestr("nav.xhtml", f"""<html xmlns="{XHTML}" xmlns:epub="http://www.idpf.org/2007/ops"
lang="en"><head><title>Contents</title></head><body>
<nav epub:type="toc"><h1>Contents</h1><ol>{toc}</ol></nav></body></html>""")
        archive.writestr("font.otf", font, ZIP_DEFLATED)
        for key, (marker, body_style, override) in CASES.items():
            face = "@font-face{font-family:Fixture;src:url(font.otf)}"
            archive.writestr(f"{key}.xhtml", f"""<html xmlns="{XHTML}" lang="en"
style="font-family:Fixture,serif"><head><title>{marker}</title><style>{face}{override}</style>
</head><body style="font-family:{body_style}"><h1>{marker}</h1></body></html>""")


def compare(source, rebuilt):
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel="chrome")
        context = browser.new_context()
        page = context.new_page()
        cdp = context.new_cdp_session(page)
        cdp.send("DOM.enable")
        cdp.send("CSS.enable")
        markers = {key: value[0] for key, value in CASES.items()}
        expected = {"root": ["OldStandardTT-Regular"], "reset": [],
                    "priority": ["OldStandardTT-Regular"]}
        for path in (source, rebuilt):
            actual = render_faces(page, cdp, path, markers)
            assert actual == expected, (path, actual)
        for key, face in expected.items():
            print(key, face or "reader default")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("create", "compare"))
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    if args.command == "create":
        fixture(args.source, args.output)
    else:
        compare(args.source, args.output)
