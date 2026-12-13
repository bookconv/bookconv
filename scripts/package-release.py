#!/usr/bin/env python3
"""Build and verify a native Bookconv release archive."""

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import time
import tomllib
from urllib.request import Request, urlopen
import zipfile

ROOT = Path(__file__).resolve().parents[1]
PLATFORMS = ("macos-arm64", "macos-x64", "linux-arm64", "linux-x64", "windows-x64")


def smoke_test(archive, version, binary, scratch, has_web):
    unpacked = scratch / "unpacked"
    shutil.unpack_archive(archive, unpacked)
    bundle = next(unpacked.iterdir())
    executable = bundle / binary
    if not (bundle / "LICENSE-wuff").is_file():
        raise ValueError("the release archive is missing the wuff license")
    actual = subprocess.check_output([executable, "--version"], text=True).strip()
    if actual != f"bookconv {version}":
        raise ValueError(f"unexpected version: {actual}")

    source = scratch / "example.md"
    ebook = scratch / "example.epub"
    source.write_text("# An example\n\nA paragraph in the release smoke test.\n", encoding="utf-8")
    subprocess.run([executable, "convert", source, ebook], check=True)
    with zipfile.ZipFile(ebook) as book:
        if book.read("mimetype") != b"application/epub+zip":
            raise ValueError("unexpected EPUB output")

    if has_web:
        smoke_web(bundle, version, scratch)


def smoke_web(bundle, version, scratch):
    node_version = subprocess.check_output(["node", "--version"], text=True).strip()
    if int(node_version[1:].split(".", 1)[0]) < 24:
        raise ValueError("the bundled browser interface requires Node.js 24 or later")

    log = scratch / "server.log"
    with log.open("w+") as stream:
        server = subprocess.Popen(
            ["node", "web/server.mjs"], cwd=bundle,
            env={**os.environ, "PORT": "0"}, stdout=stream, stderr=subprocess.STDOUT,
        )
        try:
            deadline = time.monotonic() + 20
            address = None
            while time.monotonic() < deadline and server.poll() is None:
                stream.flush()
                match = re.search(r"http://127\.0\.0\.1:\d+/", log.read_text())
                if match:
                    address = match.group()
                    break
                time.sleep(0.1)
            if address is None:
                raise ValueError(f"packaged browser server did not start: {log.read_text()}")

            with urlopen(address + "api/health", timeout=5) as response:
                health = json.load(response)
            if health != {"ok": True, "version": version}:
                raise ValueError(f"unexpected browser server health response: {health}")
            request = Request(
                address + "api/convert?name=example.md&to=epub",
                data=b"# Example\n\nA paragraph from the packaged browser.\n",
                method="POST",
            )
            with urlopen(request, timeout=10) as response:
                if response.status != 200 or not response.read(4).startswith(b"PK"):
                    raise ValueError("the packaged browser server could not convert Markdown")
        finally:
            server.terminate()
            try:
                server.wait(timeout=5)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=PLATFORMS)
    parser.add_argument("binary_dir", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--expected-tag", help="require this tag to match the Cargo package version")
    parser.add_argument("--smoke-test", action="store_true", help="run the extracted native executable")
    args = parser.parse_args()

    with (ROOT / "Cargo.toml").open("rb") as config:
        version = tomllib.load(config)["package"]["version"]
    if args.expected_tag and args.expected_tag != f"v{version}":
        parser.error(f"tag {args.expected_tag} does not match Cargo package v{version}")

    name = f"bookconv-{version}-{args.platform}"
    windows = args.platform.startswith("windows-")
    binary = "bookconv.exe" if windows else "bookconv"
    suffix = ".zip" if windows else ".tar.gz"
    args.out.mkdir(parents=True, exist_ok=True)
    destination = args.out.resolve() / (name + suffix)

    server_source = ROOT / "web" / "server.mjs"
    public_source = ROOT / "web" / "public"
    has_web = server_source.is_file()
    if has_web != (public_source / "index.html").is_file():
        parser.error("browser server and public/index.html must both be present")

    with tempfile.TemporaryDirectory(prefix=".bookconv-release-", dir=destination.parent) as directory:
        scratch = Path(directory)
        bundle = scratch / name
        bundle.mkdir()
        shutil.copy2(args.binary_dir / binary, bundle)
        shutil.copy2(ROOT / "LICENSE", bundle)
        shutil.copy2(ROOT / "vendor" / "wuff" / "LICENSE", bundle / "LICENSE-wuff")
        shutil.copy2(ROOT / "README.md", bundle)
        if has_web:
            web = bundle / "web"
            web.mkdir()
            shutil.copy2(server_source, web)
            shutil.copytree(public_source, web / "public")
            if (ROOT / "web" / "README.md").is_file():
                shutil.copy2(ROOT / "web" / "README.md", web)

        candidate = scratch / (name + suffix)
        if windows:
            with zipfile.ZipFile(candidate, "w", zipfile.ZIP_DEFLATED) as package:
                for file in sorted(bundle.rglob("*")):
                    if file.is_file():
                        package.write(file, file.relative_to(scratch))
        else:
            with tarfile.open(candidate, "w:gz") as package:
                package.add(bundle, arcname=name)
        if args.smoke_test:
            smoke_test(candidate, version, binary, scratch, has_web)
        os.replace(candidate, destination)
    print(destination)


if __name__ == "__main__":
    main()
