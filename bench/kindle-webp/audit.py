#!/usr/bin/env python3
"""Build WebP EPUB fixtures and compare rebuilt Kindle artwork and links."""

import argparse
import csv
from concurrent.futures import ThreadPoolExecutor
from functools import lru_cache
from hashlib import sha256
from io import BytesIO
from pathlib import Path
import posixpath
import re
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from PIL import Image, ImageCms, ImageDraw, ImageOps, ImageSequence

XLINK = "{http://www.w3.org/1999/xlink}href"
ART = {
    "cover": "cover",
    "still": "still",
    "rotated": "rotated",
    "motion": "motion",
    "motion-alpha": "motion-alpha",
    "lossy": "lossy",
    "background": "still",
    "svg": "rotated",
}
ALTS = {f"Proof {name}": name for name in ("still", "rotated", "motion", "motion-alpha", "lossy")}
ALTS["Linked vector image"] = "svg"
FORMATS = ("azw3", "mobi")


def pattern(width, height, mode):
    img = Image.new(mode, (width, height))
    for y in range(height):
        for x in range(width):
            pixel = ((x * 7) % 256, (y * 11) % 256, (x * 3 + y * 5) % 256)
            img.putpixel((x, y), pixel if mode == "RGB" else (*pixel, (x * 9 + y * 13) % 256))
    return img


def images():
    rotated = Image.Exif()
    rotated[274] = 6
    srgb = bytearray(ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes())
    srgb[24:36] = bytes.fromhex("07d000010001000000000000")
    frames = []
    translucent = []
    for index, fill in enumerate(("red", "lime", "blue")):
        frame = Image.new("RGBA", (48, 34))
        ImageDraw.Draw(frame).rectangle((index * 10, 2, index * 10 + 18, 27), fill=fill)
        frames.append(frame)
        tinted = frame.copy()
        tinted.putalpha(frame.getchannel("A").point(lambda alpha: alpha * 3 // 4))
        translucent.append(tinted)
    inputs = {
        "cover": (pattern(64, 96, "RGB"), {}),
        "still": (pattern(52, 36, "RGBA"), {"icc_profile": bytes(srgb)}),
        "rotated": (pattern(59, 33, "RGB"), {"exif": rotated}),
        "motion": (frames[0], {"save_all": True, "append_images": frames[1:],
                              "duration": [180, 370, 550], "loop": 3}),
        "motion-alpha": (translucent[0], {"save_all": True, "append_images": translucent[1:],
                                         "duration": [210, 460, 710], "loop": 0}),
        "lossy": (pattern(57, 41, "RGB"), {}),
    }
    for name, (img, options) in inputs.items():
        output = BytesIO()
        img.save(output, "WEBP", lossless=name != "lossy", exact=True, **options)
        yield name, output.getvalue()


def fixture(output, images, direct=False):
    assets = "".join(f'<item id="{name}" href="images/{name}.webp" media-type="image/webp"'
                     + (' properties="cover-image"' if name == "cover" else '')
                     + (' fallback="fallback"' if name == "still" and direct else '') + '/>'
                     for name in images)
    if direct:
        assets += '<item id="fallback" href="fallback.xhtml" media-type="application/xhtml+xml"/>'
    direct_page = '<itemref idref="still"/>' if direct else ''
    with ZipFile(output, "w") as book:
        book.writestr("mimetype", "application/epub+zip")
        book.writestr("META-INF/container.xml", """<container version="1.0"
xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles>
<rootfile full-path="book.opf" media-type="application/oebps-package+xml"/>
</rootfiles></container>""")
        book.writestr("book.opf", f"""<package xmlns="http://www.idpf.org/2007/opf"
version="3.0" unique-identifier="uid" xml:lang="en"><metadata
xmlns:dc="http://purl.org/dc/elements/1.1/">
<dc:identifier id="uid">urn:bookconv:webp-artwork</dc:identifier>
<dc:title>WebP artwork</dc:title><dc:language>en</dc:language>
<meta property="dcterms:modified">2025-01-01T00:00:00Z</meta>
</metadata><manifest>{assets}
<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
<item id="chapter" href="chapter.xhtml" media-type="application/xhtml+xml" properties="svg"/>
<item id="css" href="styles/layout.css" media-type="text/css"/>
</manifest><spine>{direct_page}<itemref idref="chapter"/></spine></package>""")
        book.writestr("nav.xhtml", """<html xmlns="http://www.w3.org/1999/xhtml"
xmlns:epub="http://www.idpf.org/2007/ops" xml:lang="en"><head><title>Contents</title></head>
<body><nav epub:type="toc"><h1>Contents</h1><ol>
<li><a href="chapter.xhtml">Artwork examples</a></li></ol></nav></body></html>""")
        book.writestr("chapter.xhtml", """<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="en">
<head><title>Artwork examples</title><link rel="stylesheet" href="styles/layout.css"/></head>
<body><h1>Artwork examples</h1>
<p>Placement still<img alt="Proof still" src="images/still.webp"/></p>
<p>Placement rotated<img alt="Proof rotated" src="images/rotated.webp"/></p>
<p>Placement motion<img alt="Proof motion" src="images/motion.webp"/></p>
<p>Placement motion-alpha<img alt="Proof motion-alpha" src="images/motion-alpha.webp"/></p>
<p>Placement lossy<img alt="Proof lossy" src="images/lossy.webp"/></p>
<p class="webp-background">Image background</p>
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
viewBox="0 0 33 59" width="33" height="59">
<title>Linked vector image</title>
<image xlink:href="images/rotated.webp" width="33" height="59"/>
</svg></body></html>""")
        if direct:
            book.writestr("fallback.xhtml", """<html xmlns="http://www.w3.org/1999/xhtml"
xml:lang="en"><head><title>Fallback image page</title></head><body>
<p>Placement spine<img src="images/still.webp" alt="Page 1"/></p></body></html>""")
        book.writestr("styles/layout.css", """.webp-background{
background-image:url('../images/still.webp');min-height:36px}""")
        for name, contents in images.items():
            book.writestr(f"images/{name}.webp", contents)


@lru_cache(maxsize=32)
def rendition(contents):
    frames = []
    delays = []
    with Image.open(BytesIO(contents)) as image:
        profile = image.info.get("icc_profile")
        loop = image.info.get("loop", 0)
        fmt = image.format
        for frame in ImageSequence.Iterator(image):
            frame.load()
            delays.append(frame.info.get("duration", 0))
            pixels = ImageOps.exif_transpose(frame).convert("RGBA")
            frames.append((pixels.size, pixels.tobytes()))
    return fmt, profile, loop, tuple(delays), tuple(frames)


def target(source, href):
    if not href:
        return None
    parts = urlsplit(href)
    if parts.scheme or parts.netloc or not parts.path:
        return None
    return posixpath.normpath(posixpath.join(posixpath.dirname(source), unquote(parts.path)))


def links(book):
    members = set(book.namelist())
    container = ET.fromstring(book.read("META-INF/container.xml"))
    package = container.find(".//{*}rootfile").get("full-path")
    opf = ET.fromstring(book.read(package))
    manifest = {item.get("id"): item for item in opf.find("{*}manifest")}
    cover = next((item for item in manifest.values()
                  if "cover-image" in item.get("properties", "").split()), None)
    if cover is None:
        reference = opf.find(".//{*}meta[@name='cover']")
        if reference is not None:
            cover = manifest.get(reference.get("content"))
    found = {}
    if cover is not None:
        found["cover"] = target(package, cover.get("href"))
    for itemref in opf.findall("./{*}spine/{*}itemref"):
        item = manifest[itemref.get("idref")]
        path = target(package, item.get("href"))
        if path not in members:
            continue
        if item.get("media-type", "").startswith("image/"):
            found["spine"] = path
            continue
        doc = ET.fromstring(book.read(path))
        for element in doc.findall(".//{*}img"):
            alt = element.get("alt")
            if alt in ALTS:
                found[ALTS[alt]] = target(path, element.get("src"))
            elif alt == "Page 1":
                found["spine"] = target(path, element.get("src"))
        for paragraph in doc.findall(".//{*}p"):
            caption = "".join(paragraph.itertext()).strip()
            image = paragraph.find(".//{*}img")
            if image is not None and caption.startswith("Placement "):
                found[caption.removeprefix("Placement ")] = target(path, image.get("src"))
        if "Artwork examples" in "".join(doc.itertext()):
            for element in doc.findall(".//{*}image"):
                found["svg"] = target(path, element.get(XLINK) or element.get("href"))
    for name in members:
        if name.endswith(".css"):
            css = book.read(name).decode("utf-8")
            match = re.search(r"""\.webp-background\s*\{[^}]*url\(['"]?([^'")]+)""", css)
            if match:
                found["background"] = target(name, match[1])
    return {name: path for name, path in found.items() if path in members}


def compare(source, output):
    _, src_icc, loop, delays, frames = source
    kind, dst_icc, dst_loop, dst_delays, dst_frames = output
    equal = frames == dst_frames
    worst = ""
    if len(frames) == len(dst_frames) == 1 and frames[0][0] == dst_frames[0][0]:
        worst = max(abs(a - b) for a, b in zip(frames[0][1], dst_frames[0][1]))
    metadata = (len(frames) == 1 or (loop == dst_loop and delays == dst_delays))
    profile = src_icc is None or src_icc == dst_icc
    return kind, len(dst_frames), int(equal), worst, int(metadata), int(profile)


def report(directory):
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("input", "format", "tool", "placement", "linked", "resource_format",
                     "frames", "pixel_exact", "max_channel_delta", "animation_timing", "icc"))
    for name in ("artwork", "spine"):
        measures = {**ART, "spine": "still"} if name == "spine" else ART
        with ZipFile(directory / f"{name}.epub") as source:
            original = {key: rendition(source.read(f"images/{member}.webp"))
                        for key, member in measures.items()}
        for fmt in FORMATS:
            for tool in ("bookconv", "calibre", "baseline"):
                path = directory / tool / fmt / f"{name}.epub"
                with ZipFile(path) as output:
                    present = links(output)
                    for key, expected in original.items():
                        contents = output.read(present[key]) if key in present else None
                        result = compare(expected, rendition(contents)) if contents else ("", "", "", "", "", "")
                        writer.writerow((name, fmt, tool, key, int(contents is not None), *result))
                        supported = fmt == "azw3" or key != "background"
                        if tool == "bookconv" and supported:
                            assert contents and result[0] == "PNG", (name, fmt, key, result)
                            assert result[2] if key != "lossy" else result[3] <= 2, (name, fmt, key, result)
                            assert result[4:] == (1, 1), (name, fmt, key, result)


def regression(current, prior, corpus):
    def check(pair):
        source, fmt = pair
        with TemporaryDirectory() as tmp:
            values = []
            for label, bin in (("prior", prior), ("bookconv", current)):
                output = Path(tmp) / f"{label}.{fmt}"
                subprocess.run([bin, "convert", source, output], check=True, capture_output=True)
                values.append(sha256(output.read_bytes()).hexdigest())
            return source.name, fmt, *values, int(values[0] == values[1])

    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("input", "format", "prior_sha256", "bookconv_sha256", "identical"))
    with ThreadPoolExecutor(3) as pool:
        writer.writerows(pool.map(check, [(path, fmt) for path in sorted(corpus.glob("*.epub")) for fmt in FORMATS]))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for command in ("fixtures", "report"):
        sub = commands.add_parser(command)
        sub.add_argument("directory", type=Path)
    sub = commands.add_parser("regression")
    sub.add_argument("bookconv", type=Path)
    sub.add_argument("prior", type=Path)
    sub.add_argument("corpus", type=Path)
    args = parser.parse_args()
    if args.command == "fixtures":
        args.directory.mkdir(parents=True, exist_ok=True)
        assets = dict(images())
        fixture(args.directory / "artwork.epub", assets)
        fixture(args.directory / "spine.epub", assets, direct=True)
    elif args.command == "report":
        report(args.directory)
    else:
        regression(args.bookconv, args.prior, args.corpus)
