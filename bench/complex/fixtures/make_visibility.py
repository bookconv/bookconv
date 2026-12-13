#!/usr/bin/env python3
"""Build an EPUB with labelled tokens for static CSS and HTML visibility."""

import argparse
from pathlib import Path
from zipfile import ZIP_STORED, ZipFile

XHTML = "http://www.w3.org/1999/xhtml"
BASE = """
.hide { display: none }
div.zone > p.child { display: none }
div.zone p.descendant { display: none }
h2 + p.adjacent { display: none }
[data-state~="closed"] { display: none }
#specific { display: block }
p.show { display: block }
.important { display: none !important }
aside.note { display: none }
aside.note:target { display: block }
@media screen { .screen { display: none } }
@media print { .print { display: none } }
"""

PAGE = """<link rel="stylesheet" href="base.css"/>
<link rel="alternate stylesheet" title="Other edition" href="alternate.css"/>
<style>.first-only { display: none } .order {display: none} .order {display: block}</style>"""

BODY = """<h1>Static visibility</h1>
<p>Marker01</p>
<p style="display:none">Marker02</p>
<p hidden="hidden">Marker03</p>
<div class="hide"><p style="display:block">Marker04</p></div>
<p class="hide" id="specific">Marker05</p>
<p class="hide" style="display:block">Marker06</p>
<p class="important" style="display:block">Marker07</p>
<p class="important" style="display:block!important">Marker08</p>
<div class="zone"><p class="child">Marker09</p><div><p class="descendant">Marker10</p></div></div>
<h2>Adjacent selectors</h2><p class="adjacent">Marker11</p>
<p data-state="locked closed">Marker12</p>
<p class="show" hidden="hidden">Marker13</p>
<p class="alternate">Marker14</p>
<p class="screen">Marker15</p>
<p class="print">Marker16</p>
<p class="first-only">Marker17</p>
<p class="order">Marker18</p>
<p aria-hidden="true">Marker19</p>
<table><caption>Visibility in a table</caption>
<tbody><tr><th>Row</th><th>State</th></tr>
<tr class="hide"><td>Marker20</td><td>Hidden</td></tr>
<tr><td>Marker21</td><td>Visible</td></tr></tbody></table>
<p class="orphan">Marker22</p>
<p><a href="#reader-note">Reveal the note</a>.</p>
<aside class="note" id="reader-note"><p>NoteOnDemand</p></aside>"""


def chapter(name, head, body):
    return f"""<?xml version="1.0"?>
<html xmlns="{XHTML}" lang="en" xml:lang="en">
<head><title>{name}</title>{head}</head>
<body>{body}</body></html>"""


def build(destination):
    docs = {
        "first.xhtml": chapter("Static visibility", PAGE, BODY),
        "second.xhtml": chapter("Next chapter", "", "<h1>Next chapter</h1><p class='first-only'>Marker23</p>"),
        "nav.xhtml": chapter("Contents", "", """<nav xmlns:epub="http://www.idpf.org/2007/ops"
epub:type="toc"><h1>Contents</h1><ol><li><a href="first.xhtml">Static visibility</a></li>
<li><a href="second.xhtml">Next chapter</a></li></ol></nav>"""),
    }
    styles = {
        "base.css": BASE,
        "alternate.css": ".alternate { display:none }",
        "unused.css": ".orphan { display:none }",
    }
    package = """<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="bookid">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
<dc:identifier id="bookid">urn:uuid:c1b379dc-d55f-4ed4-8646-94ca65a26dfe</dc:identifier>
<dc:language>en</dc:language><dc:title>Visibility fixture</dc:title>
<meta property="dcterms:modified">2026-01-01T00:00:00Z</meta>
</metadata><manifest>
<item id="nav" media-type="application/xhtml+xml" href="nav.xhtml" properties="nav"/>
<item id="first" media-type="application/xhtml+xml" href="first.xhtml"/>
<item id="second" media-type="application/xhtml+xml" href="second.xhtml"/>
<item id="base" media-type="text/css" href="base.css"/>
<item id="alternate" media-type="text/css" href="alternate.css"/>
<item id="unused" media-type="text/css" href="unused.css"/>
</manifest><spine><itemref idref="first"/><itemref idref="second"/></spine></package>"""
    with ZipFile(destination, "w", compression=ZIP_STORED) as archive:
        archive.writestr("mimetype", "application/epub+zip")
        archive.writestr("META-INF/container.xml", """<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
<rootfiles><rootfile full-path="EPUB/package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>""")
        archive.writestr("EPUB/package.opf", package)
        for name, source in (docs | styles).items():
            archive.writestr(f"EPUB/{name}", source)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    build(parser.parse_args().output)
