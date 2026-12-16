#!/usr/bin/env python3
"""Build and verify a native Bookconv release archive."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
PLATFORMS = ("macos-arm64", "macos-x64", "linux-arm64", "linux-x64", "windows-x64")


def smoke_test(archive, version, binary, scratch):
    unpacked = scratch / "unpacked"
    shutil.unpack_archive(archive, unpacked)
    bundle = next(unpacked.iterdir())
    executable = bundle / binary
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

    with tempfile.TemporaryDirectory(prefix=".bookconv-release-", dir=destination.parent) as directory:
        scratch = Path(directory)
        bundle = scratch / name
        bundle.mkdir()
        shutil.copy2(args.binary_dir / binary, bundle)
        shutil.copy2(ROOT / "LICENSE", bundle)
        shutil.copy2(ROOT / "README.md", bundle)
        (bundle / "docs").mkdir()
        for filename in ("DejaVu-LICENSE.txt", "KFX.md"):
            shutil.copy2(ROOT / "docs" / filename, bundle / "docs")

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
            smoke_test(candidate, version, binary, scratch)
        os.replace(candidate, destination)
    print(destination)


if __name__ == "__main__":
    main()
