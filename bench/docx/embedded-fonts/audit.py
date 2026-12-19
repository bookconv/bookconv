#!/usr/bin/env python3
"""Generate a DOCX with original font outlines and measure actual EPUB font selection."""
import argparse
import csv
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from io import BytesIO
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.t2CharStringPen import T2CharStringPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from playwright.sync_api import sync_playwright

W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
P = "http://schemas.openxmlformats.org/package/2006/relationships"
CT = "http://schemas.openxmlformats.org/package/2006/content-types"
KEY = "01234567-89AB-CDEF-8001-23456789ABCD"
ZERO = "00000000-0000-0000-0000-000000000000"
FACE_SPECS = {
    "Body-Regular": ("Native Body", "Regular", True, 0),
    "Body-Bold": ("Native Body", "Bold", True, 0),
    "Body-Italic": ("Native Body", "Italic", True, 0),
    "Body-BoldItalic": ("Native Body", "Bold Italic", True, 0),
    "Accent-Regular": ("Native Accent", "Regular", False, 8),
    "East-Regular": ("Native East", "Regular", True, 0),
    "East-Bold": ("Native East", "Bold", True, 0),
    "Restricted-Regular": ("Native Restricted", "Regular", True, 2),
    "Bitmap-Regular": ("Native Bitmap", "Regular", True, 512),
    "Preview-Regular": ("Native Preview", "Regular", True, 4),
}
MARKERS = {
    "Default face": "Body-Regular",
    "Bold face": "Body-Bold",
    "Italic face": "Body-Italic",
    "Bold italic face": "Body-BoldItalic",
    "Inherited paragraph": "Accent-Regular",
    "Inherited character": "Accent-Regular",
    "Direct run": "Accent-Regular",
    "Mixed é": "Accent-Regular, Body-Regular",
    "Word 漢": "Body-Regular, East-Regular",
    "Word・": "Body-Regular, East-Regular",
    "خط": "East-Bold",
    "Complex script override": "East-Regular",
    "Theme override": "",
    "Restricted embedding": "",
    "Bitmap only": "",
    "Preview only": "",
    "Missing font part": "",
    "Invalid font key": "",
}


def font(postscript, family, style, ttf, fs_type):
    builder = FontBuilder(1000, isTTF=ttf)
    chars = "".join(MARKERS)
    mapping = {ord(c): f"u{ord(c):04X}" for c in chars}
    glyphs = [".notdef", *sorted(mapping.values())]
    builder.setupGlyphOrder(glyphs)
    builder.setupCharacterMap(mapping)
    monospace = family != "Native Accent"
    advances = {glyph: (640 if monospace else 470, 20) for glyph in glyphs}
    builder.setupHorizontalMetrics(advances)
    builder.setupHorizontalHeader(ascent=800, descent=-200)
    builder.setupNameTable({"familyName": family, "styleName": style, "psName": postscript,
                            "fullName": f"{family} {style}", "uniqueFontIdentifier": postscript})
    bold, italic = "Bold" in style, "Italic" in style
    builder.setupOS2(sTypoAscender=800, sTypoDescender=-200, usWinAscent=800, usWinDescent=200,
                     usWeightClass=700 if bold else 400, fsType=fs_type,
                     fsSelection=(32 if bold else 0) | int(italic) | (0 if bold or italic else 64))
    builder.setupHead(macStyle=int(bold) | (int(italic) << 1))
    builder.setupPost(italicAngle=-12 if italic else 0)
    outlines = {}
    for glyph in glyphs:
        pen = TTGlyphPen(None) if ttf else T2CharStringPen(advances[glyph][0], None)
        if glyph != mapping[32]:
            pen.moveTo((20, 0))
            pen.lineTo((380 if bold else 300, 0))
            pen.lineTo((280 if italic else 190, 660))
            pen.closePath()
        outlines[glyph] = pen.glyph() if ttf else pen.getCharString()
    if ttf:
        builder.setupGlyf(outlines)
    else:
        builder.setupCFF(postscript, {"FullName": f"{family} {style}", "FamilyName": family,
                                      "Weight": style}, outlines, {})
    builder.font.recalcTimestamp = False
    output = BytesIO()
    builder.save(output)
    return output.getvalue()


def fonts():
    return {name: font(name, *spec) for name, spec in FACE_SPECS.items()}


def relationships(*links):
    return f'<Relationships xmlns="{P}">' + "".join(
        f'<Relationship Id="{name}" Type="{R}/{kind}" Target="{target}"/>'
        for name, kind, target in links
    ) + "</Relationships>"


def run(phrase, properties=""):
    return f'<w:r><w:rPr>{properties}</w:rPr><w:t>{phrase}</w:t></w:r>'


def paragraph(phrase, properties="", style=""):
    return "<w:p>" + (f'<w:pPr><w:pStyle w:val="{style}"/></w:pPr>' if style else "") + run(phrase, properties) + "</w:p>"


def rfonts(family):
    return f'<w:rFonts w:ascii="{family}" w:hAnsi="{family}"/>'


def fixture(directory, damaged=False):
    directory.mkdir(parents=True, exist_ok=True)
    body = [
        paragraph("Default face"), paragraph("Bold face", "<w:b/>"),
        paragraph("Italic face", "<w:i/>"), paragraph("Bold italic face", "<w:b/><w:i/>"),
        paragraph("Inherited paragraph", style="ParagraphChild"),
        paragraph("Inherited character", '<w:rStyle w:val="CharacterChild"/>'),
        paragraph("Direct run", rfonts("native accent")),
        paragraph("Mixed é", '<w:rFonts w:hAnsi="Native Accent"/>'),
        paragraph("Word 漢", '<w:rFonts w:eastAsia="Native East"/>'),
        paragraph("Word・", '<w:rFonts w:eastAsia="Native East" w:hint="eastAsia"/>'),
        paragraph("خط", '<w:rFonts w:cs="Native East"/><w:bCs/><w:rtl/>'),
        paragraph("Complex script override", '<w:rFonts w:cs="Native East"/><w:cs/>'),
        paragraph("Theme override", '<w:rFonts w:asciiTheme="minorHAnsi"/>'),
        paragraph("Restricted embedding", rfonts("Native Restricted")),
        paragraph("Bitmap only", rfonts("Native Bitmap")),
        paragraph("Preview only", rfonts("Native Preview")),
    ]
    if damaged:
        body += [paragraph("Missing font part", rfonts("Missing")),
                 paragraph("Invalid font key", rfonts("Invalid"))]
    styles = f'''<w:styles xmlns:w="{W}">
      <w:docDefaults><w:rPrDefault><w:rPr>{rfonts("Native Body")}</w:rPr></w:rPrDefault></w:docDefaults>
      <w:style w:type="paragraph" w:styleId="ParagraphParent"><w:rPr>{rfonts("Native Accent")}</w:rPr></w:style>
      <w:style w:type="paragraph" w:styleId="ParagraphChild"><w:basedOn w:val="ParagraphParent"/></w:style>
      <w:style w:type="character" w:styleId="CharacterParent"><w:rPr>{rfonts("Native Accent")}</w:rPr></w:style>
      <w:style w:type="character" w:styleId="CharacterChild"><w:basedOn w:val="CharacterParent"/></w:style>
    </w:styles>'''
    content_types = f'''<Types xmlns="{CT}">
      <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
      <Default Extension="odttf" ContentType="application/vnd.openxmlformats-officedocument.obfuscatedFont"/>
      <Default Extension="otf" ContentType="application/x-font-ttf"/>
      <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
      <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
      <Override PartName="/word/fontTable.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml"/>
    </Types>'''
    face_entries = {}
    font_links = []
    name = "damaged.docx" if damaged else "embedded.docx"
    with ZipFile(directory / name, "w") as archive:
        archive.writestr("[Content_Types].xml", content_types)
        archive.writestr("_rels/.rels", relationships(("main", "officeDocument", "word/document.xml")))
        archive.writestr("word/_rels/document.xml.rels", relationships(
            ("styles", "styles", "styles.xml"), ("table", "fontTable", "fontTable.xml")))
        archive.writestr("word/styles.xml", styles)
        archive.writestr("word/document.xml", f'<w:document xmlns:w="{W}"><w:body>{"".join(body)}</w:body></w:document>')
        for name, data in fonts().items():
            family, style, ttf, _ = FACE_SPECS[name]
            style = style.replace(" ", "")
            path = f"fonts/{name}.{'odttf' if ttf else 'otf'}"
            key = KEY if ttf else ZERO
            if ttf:
                mask = bytes.fromhex(key.replace("-", ""))[::-1] * 2
                data = bytes(a ^ b for a, b in zip(data, mask)) + data[32:]
            archive.writestr("word/" + path, data)
            font_links.append((name, "font", path))
            face_entries.setdefault(family, []).append(
                f'<w:embed{style} r:id="{name}" w:fontKey="{{{key}}}"/>')
        if damaged:
            face_entries["Missing"] = [f'<w:embedRegular r:id="missing" w:fontKey="{{{KEY}}}"/>']
            face_entries["Invalid"] = [f'<w:embedRegular r:id="Body-Regular" w:fontKey="{{{ZERO}}}"/>']
            font_links.append(("missing", "font", "fonts/missing.odttf"))
        xml = "".join(f'<w:font w:name="{name}">{"".join(entries)}</w:font>'
                      for name, entries in face_entries.items())
        archive.writestr("word/fontTable.xml", f'<w:fonts xmlns:w="{W}" xmlns:r="{R}">{xml}</w:fonts>')
        archive.writestr("word/_rels/fontTable.xml.rels", relationships(*font_links))


def rendered_faces(page, cdp, filepath):
    with TemporaryDirectory() as directory, ZipFile(filepath) as archive:
        root = Path(directory)
        archive.extractall(root)
        container = ET.fromstring(archive.read("META-INF/container.xml"))
        opf = root / container.find(".//{*}rootfile").get("full-path")
        package = ET.parse(opf)
        ids = {item.get("id"): item.get("href") for item in package.findall("./{*}manifest/{*}item")}
        result = {}
        for item in package.findall("./{*}spine/{*}itemref"):
            page.goto((opf.parent / ids[item.get("idref")]).resolve().as_uri())
            page.evaluate("document.fonts.ready")
            doc = cdp.send("DOM.getDocument")["root"]["nodeId"]
            elements = cdp.send("DOM.querySelectorAll", {"nodeId": doc, "selector": "p"})
            for index, element in enumerate(elements["nodeIds"]):
                label = page.locator("p").nth(index).text_content()
                descendants = cdp.send("DOM.querySelectorAll", {"nodeId": element, "selector": "*"})
                faces = set()
                for node_id in [element, *descendants["nodeIds"]]:
                    rendered = cdp.send("CSS.getPlatformFontsForNode", {"nodeId": node_id})["fonts"]
                    faces.update(face["postScriptName"] for face in rendered if face["isCustomFont"])
                result[label] = ", ".join(sorted(faces))
    return result


def report(directory):
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(("check", "sample", "expected", "pagemink", "calibre", "prior"))
    filenames = [directory / f"{tool}.epub" for tool in ("pagemink", "calibre", "prior")]
    outputs = []
    for filename in filenames:
        with ZipFile(filename) as archive:
            outputs.append({sha256(archive.read(name)).hexdigest() for name in archive.namelist()
                            if name.lower().endswith((".ttf", ".otf"))})
    for name, data in fonts().items():
        expected = int(FACE_SPECS[name][-1] in (0, 8))
        actual = [int(sha256(data).hexdigest() in output) for output in outputs]
        out.writerow(("font_bytes", name, expected, *actual))
        assert expected == actual[0], (name, actual)
    assert len(outputs[0]) == 7, outputs[0]
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel="chrome")
        context = browser.new_context()
        page = context.new_page()
        cdp = context.new_cdp_session(page)
        cdp.send("DOM.enable")
        cdp.send("CSS.enable")
        outputs = [rendered_faces(page, cdp, path) for path in filenames]
        damaged = rendered_faces(page, cdp, directory / "damaged.epub")
        for label, expected in MARKERS.items():
            if label in ("Missing font part", "Invalid font key"):
                out.writerow(("damaged_input", label, expected, damaged[label], "", ""))
                assert expected == damaged[label], (label, damaged[label])
                continue
            assert expected == damaged[label], (label, damaged[label])
            selected = [output.get(label, "missing paragraph") for output in outputs]
            out.writerow(("rendered_faces", label, expected, *selected))
            assert expected == selected[0], (label, expected, selected)


def epub_digest(path):
    digest = sha256()
    with ZipFile(path) as archive:
        for name in sorted(archive.namelist()):
            data = archive.read(name)
            if name.endswith(".opf"):
                data = re.sub(rb'(<meta property="dcterms:modified">)[^<]+', rb'\1DATE', data)
            digest.update(name.encode() + b"\0")
            digest.update(sha256(data).digest())
    return digest.hexdigest()


def regression(corpus, current, prior):
    def compare(source):
        with TemporaryDirectory() as tmp:
            word = Path(tmp) / source.with_suffix(".docx").name
            subprocess.run([prior, "convert", source, word], check=True, capture_output=True)
            output = Path(tmp) / "result.epub"
            converted = []
            for converter in (prior, current):
                run = subprocess.run([converter, "convert", word, output], capture_output=True, text=True)
                if run.returncode == 0:
                    converted.append((0, epub_digest(output), ""))
                else:
                    converted.append((run.returncode, "", " ".join(run.stderr.split())))
            first, second = converted
            equivalent = first == second
            return source.name, *first, *second, int(equivalent)

    files = sorted(corpus.glob("*.epub"))
    assert files, corpus
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(("input_epub", "prior_exit", "prior_epub_sha256", "prior_error",
                  "pagemink_exit", "pagemink_epub_sha256", "pagemink_error", "equivalent"))
    with ThreadPoolExecutor(max_workers=3) as executor:
        for row in executor.map(compare, files):
            out.writerow(row)
            assert row[-1], row


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for command in ("fixture", "report"):
        commands.add_parser(command).add_argument("directory", type=Path)
    corp = commands.add_parser("regression")
    corp.add_argument("corpus", type=Path)
    corp.add_argument("pagemink", type=Path)
    corp.add_argument("prior", type=Path)
    arguments = parser.parse_args()
    if arguments.command == "fixture":
        fixture(arguments.directory)
        fixture(arguments.directory, damaged=True)
    elif arguments.command == "report":
        report(arguments.directory)
    else:
        regression(arguments.corpus, arguments.pagemink, arguments.prior)
