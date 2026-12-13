#!/usr/bin/env python3
"""Build and verify a native Bookconv release archive."""

import argparse
import json
import os
from pathlib import Path
import posixpath
import re
import shutil
import subprocess
import sys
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
    for required in (binary, "LICENSE", "README.md", "THIRD-PARTY-LICENSES.txt"):
        if not (bundle / required).is_file() or (bundle / required).stat().st_size == 0:
            raise ValueError(f"archive is missing {required}")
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


def absolute_links(path, version, folder):
    """A README for the archive: links to files that are not shipped point at the tagged source."""
    base = f"https://github.com/bookconv/bookconv/blob/v{version}/"
    shipped = ("web/README.md", "LICENSE", "README.md")

    def rewrite(match):
        target = match.group(2)
        if re.match(r"[a-z][a-z0-9+.-]*:|#", target):
            return match.group(0)
        resolved = posixpath.normpath(posixpath.join(folder, target.split("#", 1)[0]))
        if resolved in shipped:
            return match.group(0)
        anchor = "#" + target.split("#", 1)[1] if "#" in target else ""
        return f"{match.group(1)}({base}{resolved}{anchor})"

    return re.sub(r"(\[[^\]]*\])\(([^)\s]+)\)", rewrite, path.read_text(encoding="utf-8"))


def copy_public(source, destination):
    """Copy the browser files that are tracked by git, so stray local files never ship."""
    try:
        listed = subprocess.check_output(
            ["git", "ls-files", "-z", "--", str(source)], cwd=ROOT, text=True, stderr=subprocess.DEVNULL
        )
        files = [ROOT / name for name in listed.split("\0") if name]
    except (OSError, subprocess.CalledProcessError):
        files = []
    if not files:  # a source archive without git metadata
        files = [file for file in sorted(source.rglob("*")) if file.is_file()]
    for file in files:
        target = destination / file.relative_to(source)
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(file, target)


def anonymous(member):
    """Keep the builder's user name and id out of the archive."""
    member.uid = member.gid = 0
    member.uname = member.gname = ""
    return member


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
        # The binary links its dependencies statically, so their notices ship with it.
        subprocess.run(
            [sys.executable, str(ROOT / "scripts" / "third-party-licenses.py"), str(bundle / "THIRD-PARTY-LICENSES.txt")],
            check=True,
        )
        (bundle / "README.md").write_text(absolute_links(ROOT / "README.md", version, ""), encoding="utf-8")
        if has_web:
            web = bundle / "web"
            web.mkdir()
            shutil.copy2(server_source, web)
            copy_public(public_source, web / "public")
            if (ROOT / "web" / "README.md").is_file():
                (web / "README.md").write_text(absolute_links(ROOT / "web" / "README.md", version, "web/"), encoding="utf-8")

        candidate = scratch / (name + suffix)
        if windows:
            with zipfile.ZipFile(candidate, "w", zipfile.ZIP_DEFLATED) as package:
                for file in sorted(bundle.rglob("*")):
                    if file.is_file():
                        package.write(file, file.relative_to(scratch))
        else:
            with tarfile.open(candidate, "w:gz") as package:
                package.add(bundle, arcname=name, filter=anonymous)
        if args.smoke_test:
            smoke_test(candidate, version, binary, scratch, has_web)
        os.replace(candidate, destination)
    print(destination)


if __name__ == "__main__":
    main()
