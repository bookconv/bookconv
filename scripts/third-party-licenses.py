#!/usr/bin/env python3
"""Write the licence notices of every library compiled into bookconv.

The release binary links its Rust dependencies statically, and their
licences (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode, MPL-2.0) require the
copyright and licence text to travel with it. This collects those texts
from the crate sources Cargo has already downloaded, so it needs no
network and no extra tools. Identical texts are written once and list
every crate they cover.

Usage: third-party-licenses.py OUTPUT [--target TRIPLE]
"""

import argparse
import hashlib
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
NAMES = ("license", "licence", "copying", "notice", "unlicense", "copyright")
# Licences this project accepts for code linked into the binary. Anything
# else stops the build so that it is looked at by a person first.
ACCEPTED = {
    "MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-3-Clause", "BSD-2-Clause", "ISC",
    "Zlib", "Unicode-3.0", "Unicode-DFS-2016", "MPL-2.0", "0BSD", "Unlicense", "CC0-1.0",
}


def cargo(*args):
    return subprocess.check_output(["cargo", *args], cwd=ROOT, text=True)


def choices(expression):
    """The licence names in an SPDX expression, split on OR and AND."""
    flat = expression.replace("(", " ").replace(")", " ").replace("/", " OR ")
    parts = []
    for alternative in flat.split(" OR "):
        parts.extend(piece.strip() for piece in alternative.split(" AND "))
    return [part for part in parts if part]


def acceptable(expression):
    """True when every AND-ed part offers at least one accepted licence."""
    flat = expression.replace("/", " OR ")
    for required in flat.replace("(", " ").replace(")", " ").split(" AND "):
        if not any(option.strip() in ACCEPTED for option in required.split(" OR ")):
            return False
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("output", type=pathlib.Path)
    parser.add_argument("--target", help="only the libraries built for this target (default: all targets)")
    args = parser.parse_args()

    target = ["--target", args.target] if args.target else ["--target", "all"]
    linked = set(
        cargo("tree", "--locked", "-e", "normal", "--prefix", "none", "--format", "{p}", *target).split("\n")
    )
    linked = {" ".join(line.split()[:2]) for line in linked if line.strip()}
    metadata = json.loads(cargo("metadata", "--locked", "--format-version", "1"))
    packages = []
    for package in metadata["packages"]:
        key = f"{package['name']} v{package['version']}"
        if key in linked and package["name"] != "bookconv":
            packages.append(package)
    packages.sort(key=lambda p: (p["name"].lower(), p["version"]))
    if not packages:
        sys.exit("no dependencies found; is Cargo.lock present?")

    problems = []
    texts = {}  # digest -> (text, file name, [crate labels])
    lines = [
        "Third-party licences for bookconv",
        "=" * 34,
        "",
        "bookconv itself is under the MIT License (see LICENSE). The program",
        "includes the open-source libraries listed below. Each is used unmodified,",
        "under the licence shown, and its source is at the address given. The",
        "full licence texts follow the list.",
        "",
    ]
    for package in packages:
        label = f"{package['name']} {package['version']}"
        expression = package.get("license") or ""
        if not expression:
            problems.append(f"{label}: no licence declared")
        elif not acceptable(expression):
            problems.append(f"{label}: licence {expression!r} is not on the accepted list")
        source = package.get("repository") or f"https://crates.io/crates/{package['name']}"
        lines.append(f"{label}")
        lines.append(f"    licence: {expression}")
        lines.append(f"    source:  {source}")
        folder = pathlib.Path(package["manifest_path"]).parent
        found = sorted(p for p in folder.iterdir() if p.is_file() and p.name.lower().startswith(NAMES))
        if not found:
            # A crate from a shared repository can keep its licence one level up.
            found = sorted(p for p in folder.parent.iterdir() if p.is_file() and p.name.lower().startswith(NAMES)) if (
                folder.parent / "Cargo.toml").is_file() else []
        if not found:
            lines.append("    text:    not shipped with the crate; the standard text of the licence above applies")
        for path in found:
            text = path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            if not text:
                continue
            digest = hashlib.sha256(text.encode()).hexdigest()
            texts.setdefault(digest, (text, path.name, []))[2].append(label)
        lines.append("")

    if problems:
        sys.exit("licence check failed:\n  " + "\n  ".join(problems))

    lines += ["", "Licence texts", "=" * 13, ""]
    for text, name, labels in sorted(texts.values(), key=lambda entry: (entry[1].lower(), entry[2][0].lower())):
        lines.append("-" * 72)
        lines.append(f"{name}, as shipped with: {', '.join(labels)}")
        lines.append("-" * 72)
        lines.append("")
        lines.append(text)
        lines.append("")
    args.output.write_text("\n".join(lines).rstrip() + "\n", encoding="utf-8")
    print(f"{args.output}: {len(packages)} libraries, {len(texts)} distinct licence texts")


if __name__ == "__main__":
    main()
