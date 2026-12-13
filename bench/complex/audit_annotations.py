#!/usr/bin/env python3
"""Compare source MathML and ruby trees with rebuilt EPUBs."""

import argparse
from collections import Counter
import csv
from pathlib import Path
import posixpath
import sys
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

MATH = "{http://www.w3.org/1998/Math/MathML}math"
XHTML = "{http://www.w3.org/1999/xhtml}"
XML_LANG = "{http://www.w3.org/XML/1998/namespace}lang"


def signature(node, *, root=True):
    # Paths and internal link targets can be renamed when the package is rebuilt.
    attributes = {key: value for key, value in node.attrib.items()
                  if key not in ("id", "src", "href")}
    if XML_LANG in attributes:
        language = attributes.pop(XML_LANG)
        attributes.setdefault("lang", language)
    return (
        node.tag,
        tuple(sorted(attributes.items())),
        (node.text or "").strip(),
        tuple(signature(child, root=False) for child in node),
        "" if root else (node.tail or "").strip(),
    )


def spine_documents(path):
    with ZipFile(path) as archive:
        container = ET.fromstring(archive.read("META-INF/container.xml"))
        package = container.find(".//{*}rootfile").attrib["full-path"]
        opf = ET.fromstring(archive.read(package))
        items = {item.attrib["id"]: item for item in opf.findall("./{*}manifest/{*}item")}
        for ref in opf.findall("./{*}spine/{*}itemref"):
            item = items[ref.attrib["idref"]]
            if item.attrib["media-type"] != "application/xhtml+xml":
                continue
            file = posixpath.normpath(posixpath.join(
                posixpath.dirname(package), unquote(item.attrib["href"])
            ))
            document = ET.fromstring(archive.read(file))
            body = document.find(XHTML + "body")
            if body is not None:
                yield item, body


def inspect(path):
    math = Counter()
    ruby = Counter()
    math_documents = 0
    declared = 0
    for item, body in spine_documents(path):
        equations = list(body.iter(MATH))
        if equations:
            math_documents += 1
            declared += "mathml" in item.get("properties", "").split()
        math.update(signature(node) for node in equations)
        ruby.update(signature(node) for node in body.iter(XHTML + "ruby"))
    return math, ruby, math_documents, declared


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="directory of source EPUBs")
    parser.add_argument("converted", type=Path, help="directory of outputs with the same filenames")
    args = parser.parse_args()
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow(("file", "status", "source_math", "output_math", "matched_math",
                  "source_ruby", "output_ruby", "matched_ruby",
                  "mathml_spine_documents", "declared_mathml_spine_documents"))
    for source in sorted(args.source.glob("*.epub")):
        math, ruby, _, _ = inspect(source)
        if not math and not ruby:
            continue
        output = args.converted / source.name
        if not output.is_file():
            out.writerow((source.name, "missing", math.total(), "", "", ruby.total(), "", "", "", ""))
            continue
        output_math, output_ruby, docs, declared = inspect(output)
        out.writerow((source.name, "ok", math.total(), output_math.total(), (math & output_math).total(),
                      ruby.total(), output_ruby.total(), (ruby & output_ruby).total(), docs, declared))


if __name__ == "__main__":
    main()
