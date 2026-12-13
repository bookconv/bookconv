#!/usr/bin/env python3
"""Compare authored reference SVGs with the Word vector parts in Chrome."""
import argparse
import csv
from io import BytesIO
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

from PIL import Image, ImageChops
from playwright.sync_api import sync_playwright

from audit import word_images


def screenshot(page, svg):
    page.goto(svg.resolve().as_uri(), wait_until="load")
    result = page.locator("svg").screenshot()
    with Image.open(BytesIO(result)) as picture:
        return picture.convert("RGB")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixtures", type=Path)
    parser.add_argument("docx", type=Path, nargs="+")
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("converter", "illustration", "width", "height", "pixels_equal"))
    with TemporaryDirectory() as directory, sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel="chrome", args=["--force-color-profile=srgb"])
        page = browser.new_page(viewport={"width": 320, "height": 200})
        page.route("**/*", lambda route: route.continue_() if route.request.url.startswith("file:") else route.abort())
        fixtures = ("route.svg", "beacon.svg")
        original = [screenshot(page, args.fixtures / name) for name in fixtures]
        for path in args.docx:
            vectors, _, _ = word_images(path)
            assert len(vectors) == len(fixtures), path
            for name, source, vector in zip(fixtures, original, vectors):
                generated = Path(directory, name)
                generated.write_bytes(vector)
                converted = screenshot(page, generated)
                equal = (source.size == converted.size
                         and ImageChops.difference(source, converted).getbbox() is None)
                writer.writerow((path.parent.name, name, *source.size, int(equal)))
        browser.close()


if __name__ == "__main__":
    main()
