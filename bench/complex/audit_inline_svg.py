#!/usr/bin/env python3
"""Compare inline SVG signatures and rendered pixels after Markdown round trips."""

import argparse
import base64
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
import posixpath
import subprocess
import sys
from tempfile import TemporaryDirectory
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from xml.sax.saxutils import quoteattr
from zipfile import ZipFile

from PIL import Image, ImageChops

SVG = "{http://www.w3.org/2000/svg}"
XHTML = "{http://www.w3.org/1999/xhtml}"
GRAPHICS = {SVG + name for name in (
    "text", "path", "line", "rect", "circle", "ellipse", "polygon", "polyline", "use", "foreignObject",
)}


def relative(package, ref):
    return posixpath.normpath(posixpath.join(posixpath.dirname(package), unquote(ref)))


def xhtml_spine(archive):
    container = ET.fromstring(archive.read("META-INF/container.xml"))
    package = container.find(".//{*}rootfile").attrib["full-path"]
    opf = ET.fromstring(archive.read(package))
    items = {item.attrib["id"]: item for item in opf.findall("./{*}manifest/{*}item")}
    for ref in opf.findall("./{*}spine/{*}itemref"):
        item = items[ref.attrib["idref"]]
        if item.attrib["media-type"] == "application/xhtml+xml":
            file = relative(package, item.attrib["href"])
            yield file, ET.fromstring(archive.read(file))


def labels(svg):
    return [text for node in svg.iter(SVG + "text") if (text := " ".join("".join(node.itertext()).split()))]


def raster_hashes(svg, archive, file):
    hashes = Counter()
    for image in svg.iter(SVG + "image"):
        href = image.get("href") or image.get("{http://www.w3.org/1999/xlink}href", "")
        if href.startswith("data:") and ";base64," in href:
            data = base64.b64decode(href.split(",", 1)[1], validate=True)
        elif href and not href.startswith(("#", "//")) and ":" not in href:
            data = archive.read(relative(file, href))
        else:
            continue
        hashes[sha256(data).hexdigest()] += 1
    return hashes


def inline_art(archive):
    for file, page in xhtml_spine(archive):
        svgs = page.findall(f".//{SVG}svg")
        nested = {child for svg in svgs for child in svg.findall(f".//{SVG}svg")}
        for index, svg in enumerate(svgs):
            if svg not in nested and any(node.tag in GRAPHICS for node in svg.iter()):
                yield file, index, svg


def vector_images(archive):
    names = set(archive.namelist())
    for file, page in xhtml_spine(archive):
        for image in page.iter(XHTML + "img"):
            target = relative(file, image.get("src", ""))
            if target.lower().endswith(".svg") and target in names:
                yield target, ET.fromstring(archive.read(target))


def summary(archive):
    artwork = [svg for _, _, svg in inline_art(archive)] + [svg for _, svg in vector_images(archive)]
    return {"vector_figures": len(artwork), "svg_text_elements": sum(len(labels(svg)) for svg in artwork)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("calibre", type=Path)
    args = parser.parse_args()
    with TemporaryDirectory() as temp, ZipFile(args.source) as source, ZipFile(args.candidate) as candidate:
        scratch = Path(temp)
        original_dir = scratch / "source"
        source.extractall(original_dir)
        originals = list(inline_art(source))
        outputs = list(vector_images(candidate))
        if not originals or len(originals) != len(outputs):
            parser.error("source inline figures and rebuilt SVG images must pair in spine order")
        rows, runs = [], []
        for index, ((source_file, source_index, source_svg), (rebuilt_file, rebuilt_svg)) in enumerate(zip(originals, outputs)):
            data = candidate.read(rebuilt_file)
            target = scratch / f"rebuilt-{index}.svg"
            target.write_bytes(data)
            viewer = scratch / f"viewer-{index}.html"
            viewer.write_text('<!DOCTYPE html><meta charset="utf-8"><body style="margin:0">'
                              f'<img width="492" height="775" src={quoteattr(target.name)}>',
                              encoding="utf-8")
            runs.append({
                "source": str(original_dir / source_file),
                "index": source_index,
                "viewer": str(viewer),
                "source_png": str(scratch / f"source-{index}.png"),
                "rebuilt_png": str(scratch / f"rebuilt-{index}.png"),
            })
            source_labels, rebuilt_labels = labels(source_svg), labels(rebuilt_svg)
            original_rasters = raster_hashes(source_svg, source, source_file)
            rebuilt_rasters = raster_hashes(rebuilt_svg, candidate, rebuilt_file)
            rows.append({
                "source": source_file,
                "rebuilt": rebuilt_file,
                "rebuilt_sha256": sha256(data).hexdigest(),
                "source_labels": len(source_labels),
                "matched_labels": (Counter(source_labels) & Counter(rebuilt_labels)).total(),
                "source_rasters": original_rasters.total(),
                "matching_rasters": (original_rasters & rebuilt_rasters).total(),
            })
        requests = scratch / "renders.json"
        requests.write_text(json.dumps(runs), encoding="utf-8")
        browser = json.loads(subprocess.check_output(
            ["node", str(Path(__file__).with_name("render_inline_svg.mjs")), str(requests)], text=True
        ))
        for row, render in zip(rows, runs):
            with Image.open(render["source_png"]) as first, Image.open(render["rebuilt_png"]) as second:
                rebuilt_rgb = second.convert("RGB")
                row["rebuilt_pixel_sha256"] = sha256(rebuilt_rgb.tobytes()).hexdigest()
                difference = ImageChops.difference(first.convert("RGB"), rebuilt_rgb)
                errors = [max(pixel) for pixel in difference.getdata()]
                row["differing_pixels"] = sum(error != 0 for error in errors)
                row["pixels_with_channel_error_over_8"] = sum(error > 8 for error in errors)
                row["mean_max_channel_error"] = round(sum(errors) / len(errors), 4)
                row["pixels"] = first.width * first.height
        with ZipFile(args.baseline) as baseline, ZipFile(args.calibre) as calibre:
            report = {
                **browser, "source_sha256": sha256(args.source.read_bytes()).hexdigest(),
                "baseline": summary(baseline), "calibre": summary(calibre), "candidate": summary(candidate),
                "pairs": rows,
            }
        json.dump(report, sys.stdout, indent=2)
        print()


if __name__ == "__main__":
    main()
