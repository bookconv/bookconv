#!/usr/bin/env python3
"""Compare inline SVG pixels, vector text, and fragment links in HTML and EPUB."""
import argparse
import csv
from functools import partial
from hashlib import sha256
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from io import BytesIO
from pathlib import Path
import shutil
import sys
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from PIL import Image
from playwright.sync_api import sync_playwright


class Handler(SimpleHTTPRequestHandler):
    def guess_type(self, path):
        if "/source/" not in path and path.endswith((".html", ".xhtml")):
            return "application/xhtml+xml"
        return super().guess_type(path)

    def log_message(self, *_args):
        pass


def reading_order(archive_path, destination):
    with ZipFile(archive_path) as archive:
        archive.extractall(destination)
        container = ET.fromstring(archive.read("META-INF/container.xml"))
        opf = Path(container.find(".//{*}rootfile").attrib["full-path"])
        package = ET.fromstring(archive.read(opf.as_posix()))
        items = {item.get("id"): item for item in package.findall("{*}manifest/{*}item")}
        for entry in package.findall("{*}spine/{*}itemref"):
            item = items[entry.get("idref")]
            chapter = opf.parent / unquote(urlsplit(item.attrib["href"]).path)
            if b"View the harbour diagram" in archive.read(chapter.as_posix()):
                return chapter, "svg" in item.get("properties", "").split()
        raise ValueError(f"Chapter missing in {archive_path}")


def inspect(browser, origin, url):
    page = browser.new_page(viewport={"width": 800, "height": 650})
    page.route("**/*", lambda route: route.continue_() if route.request.url.startswith(origin) else route.abort())
    page.goto(url, wait_until="networkidle")
    figures = {}
    for figure in page.locator("figure > svg").all():
        identifier = figure.get_attribute("id")
        label = tuple(node.text_content() for node in figure.locator("text").all())
        assert identifier
        bitmap = Image.open(BytesIO(figure.screenshot())).convert("RGBA")
        figures[identifier] = (bitmap.size, sha256(bitmap.tobytes()).hexdigest(), label)
    link = page.get_by_text("View the harbour diagram", exact=True)
    href = link.get_attribute("href")
    target = href and urlsplit(href).fragment
    linked = target in figures
    page.close()
    return figures, linked


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("outputs", type=Path, nargs="+")
    args = parser.parse_args()
    with TemporaryDirectory() as directory, sync_playwright() as playwright:
        root = Path(directory)
        shutil.copytree(args.source, root / "source")
        entries = {path.stem: reading_order(path, root / path.stem) for path in args.outputs}
        with ThreadingHTTPServer(("127.0.0.1", 0), partial(Handler, directory=directory)) as server:
            Thread(target=server.serve_forever, daemon=True).start()
            origin = f"http://127.0.0.1:{server.server_port}/"
            browser = playwright.chromium.launch(channel="chrome")
            originals, source_link = inspect(browser, origin, origin + "source/index.html")
            assert len(originals) == 2 and source_link
            writer = csv.writer(sys.stdout, lineterminator="\n")
            writer.writerow(("tool", "figure", "inline_svg", "manifest_svg", "dimensions_match",
                             "source_pixel_sha256", "output_pixel_sha256", "pixels_match", "text_match",
                             "harbour_link_resolves"))
            for name, (chapter, marked_svg) in entries.items():
                figures, linked = inspect(browser, origin, origin + f"{name}/{chapter.as_posix()}")
                for identifier, (size, digest, text) in originals.items():
                    actual_size, actual_digest, actual_text = figures.get(identifier, (None, "", None))
                    writer.writerow((name, identifier, int(identifier in figures), int(marked_svg),
                                     int(size == actual_size), digest, actual_digest, int(digest == actual_digest),
                                     int(text == actual_text), int(linked)))
            browser.close()
            server.shutdown()


if __name__ == "__main__":
    main()
