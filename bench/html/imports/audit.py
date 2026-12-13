#!/usr/bin/env python3
"""Compare computed styles for the HTML import fixture and its EPUB exports."""
import argparse
import csv
import hashlib
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from functools import partial
from pathlib import Path
from shutil import copytree
import sys
from tempfile import TemporaryDirectory
from threading import Thread
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from playwright.sync_api import sync_playwright

LABELS = (
    "Colour from the imported sheet",
    "Colour from the top-level sheet",
    "Large-screen landscape notes",
    "Print notes",
    "Layered notes",
    "Screen-only notes",
)


def unpack(archive_path, destination):
    with ZipFile(archive_path) as archive:
        archive.extractall(destination)
        container = ET.fromstring(archive.read("META-INF/container.xml"))
        path = Path(container.find(".//{*}rootfile").attrib["full-path"])
        package = ET.fromstring(archive.read(path.as_posix()))
        manifest = {item.get("id"): item.get("href") for item in package.findall("{*}manifest/{*}item")}
        # Identify the reading-order document even when the converter adds a cover.
        for item in package.findall("{*}spine/{*}itemref"):
            chapter = path.parent / unquote(manifest[item.get("idref")])
            if LABELS[0].encode() in archive.read(chapter.as_posix()):
                return chapter
        raise ValueError(f"{archive_path}: cannot find the audited text")


class QuietHandler(SimpleHTTPRequestHandler):
    def log_message(self, *_args):
        pass


def snapshots(browser, url, origin):
    page = browser.new_page()
    page.route("**/*", lambda route: route.continue_() if route.request.url.startswith(origin) else route.abort())

    for media, width in (("screen", 480), ("screen", 800), ("print", 800)):
        page.set_viewport_size({"width": width, "height": 600})
        page.emulate_media(media=media)
        page.goto(url, wait_until="networkidle")
        for label in LABELS:
            element = page.get_by_text(label, exact=True)
            yield (media, width, label, "color"), element.evaluate("(node) => getComputedStyle(node).color")
            if label == LABELS[0]:
                background = element.evaluate("(node) => getComputedStyle(node).backgroundImage")
                digest = ""
                if background.startswith('url("'):
                    image = background[5:-2]
                    if image.startswith(origin):
                        resource = page.request.get(image)
                        if resource.ok:
                            digest = hashlib.sha256(resource.body()).hexdigest()
                yield (media, width, label, "background SHA-256"), digest
    page.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("outputs", type=Path, nargs="+")
    args = parser.parse_args()
    with TemporaryDirectory() as directory, sync_playwright() as playwright:
        root = Path(directory)
        copytree(args.source, root / "source")
        packages = {path.stem: unpack(path, root / path.stem) for path in args.outputs}
        with ThreadingHTTPServer(("127.0.0.1", 0), partial(QuietHandler, directory=directory)) as server:
            Thread(target=server.serve_forever, daemon=True).start()
            origin = f"http://127.0.0.1:{server.server_port}/"
            browser = playwright.chromium.launch(channel="chrome")
            original = dict(snapshots(browser, origin + "source/index.html", origin))
            writer = csv.writer(sys.stdout, lineterminator="\n")
            writer.writerow(("tool", "media", "viewport", "text", "property", "source", "result", "matched"))
            for name, chapter in packages.items():
                url = origin + f"{name}/{chapter.as_posix()}"
                for key, value in snapshots(browser, url, origin):
                    writer.writerow((name, *key, original[key], value, int(original[key] == value)))
            browser.close()
            server.shutdown()


if __name__ == "__main__":
    main()
