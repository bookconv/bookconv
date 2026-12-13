#!/usr/bin/env python3
"""Compare an SVG-spine EPUB with EPUBs rebuilt before and after AZW3 changes."""

import argparse
import csv
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path, PurePosixPath
import posixpath
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.parse import quote, unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from PIL import Image, ImageChops
from playwright.sync_api import sync_playwright


def extract(epub, destination):
    with ZipFile(epub) as book:
        container = ET.fromstring(book.read("META-INF/container.xml"))
        package = PurePosixPath(container.find(".//{*}rootfile").get("full-path"))
        opf = ET.fromstring(book.read(str(package)))
        items = {item.get("id"): item.get("href") for item in opf.findall("./{*}manifest/{*}item")}
        spine = [
            posixpath.normpath(package.parent / unquote(items[ref.get("idref")]))
            for ref in opf.findall("./{*}spine/{*}itemref")
        ]
        book.extractall(destination)
    return spine


class QuietHandler(SimpleHTTPRequestHandler):
    def log_message(self, *_args):
        pass


def render(page, url, screenshot):
    response = page.goto(url, wait_until="load")
    if not response or not response.ok:
        raise ValueError(f"Could not load {url}")
    metrics = page.evaluate("""async () => {
      await document.fonts.ready;
      if (!document.querySelector('svg')) throw new Error('Spine item has no SVG');
      await Promise.all(Array.from(document.querySelectorAll('svg image')).map(async node => {
        const source = node.href.baseVal;
        if (!source) return;
        const image = new Image();
        image.src = new URL(source, node.baseURI).href;
        await image.decode();
      }));
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      return Array.from(document.fonts)
        .filter(face => face.status === 'loaded').map(face => face.family).sort();
    }""")
    page.screenshot(path=screenshot, animations="disabled")
    return metrics


def different_pixels(reference, measured):
    with Image.open(reference) as left, Image.open(measured) as right:
        red, green, blue = ImageChops.difference(left.convert("RGB"), right.convert("RGB")).split()
        delta = ImageChops.lighter(ImageChops.lighter(red, green), blue)
        return left.width * left.height - delta.histogram()[0]


def audit(paths):
    with TemporaryDirectory() as directory:
        folder = Path(directory).resolve()
        spines = {tag: extract(path, folder / tag) for tag, path in paths.items()}
        if len({len(spine) for spine in spines.values()}) != 1:
            raise ValueError("The three EPUBs have different spine lengths")
        server = ThreadingHTTPServer(("127.0.0.1", 0), partial(QuietHandler, directory=folder))
        origin = f"http://127.0.0.1:{server.server_port}"
        Thread(target=server.serve_forever, daemon=True).start()
        rows = []
        try:
            with sync_playwright() as playwright:
                browser = playwright.chromium.launch(channel="chrome", headless=True)
                page = browser.new_page(viewport={"width": 736, "height": 1162}, device_scale_factor=1)
                page.route("**/*", lambda route: (
                    route.continue_() if route.request.url.startswith(origin + "/") else route.abort()
                ))
                screens = {tag: folder / f"{tag}.png" for tag in spines}
                for index in range(len(spines["source"])):
                    fonts = {
                        tag: render(page, f"{origin}/{tag}/{quote(spine[index])}", screens[tag])
                        for tag, spine in spines.items()
                    }
                    rows.append({
                        "spine_index": index + 1,
                        "source": spines["source"][index],
                        "rebuilt": spines["rebuilt"][index],
                        "previous_different_pixels": different_pixels(screens["source"], screens["previous"]),
                        "rebuilt_different_pixels": different_pixels(screens["source"], screens["rebuilt"]),
                        "source_loaded_fonts": len(fonts["source"]),
                        "previous_loaded_fonts": len(fonts["previous"]),
                        "rebuilt_loaded_fonts": len(fonts["rebuilt"]),
                        "rebuilt_loaded_font_families_match": int(fonts["source"] == fonts["rebuilt"]),
                        "chrome_version": browser.version,
                    })
                browser.close()
        finally:
            server.shutdown()
            server.server_close()
        return rows


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for tag in ("source", "previous", "rebuilt", "csv"):
        parser.add_argument(tag, type=Path)
    args = parser.parse_args()
    comparison = audit({tag: getattr(args, tag) for tag in ("source", "previous", "rebuilt")})
    if not comparison:
        parser.error("The EPUBs must have nonempty spines")
    with args.csv.open("w") as output:
        writer = csv.DictWriter(output, fieldnames=list(comparison[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(comparison)
