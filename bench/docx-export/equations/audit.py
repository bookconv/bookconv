#!/usr/bin/env python3
"""Compare source MathML with native Word equations in reading order."""
import argparse
from collections import Counter
import csv
from pathlib import Path, PurePosixPath
import sys
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

MATHML = "{http://www.w3.org/1998/Math/MathML}"
OFFICE = "{http://schemas.openxmlformats.org/officeDocument/2006/math}"
SOURCE_SHAPES = {
    "mfrac": ("fraction",), "msqrt": ("radical",), "mroot": ("radical",),
    "msub": ("sub",), "msup": ("sup",), "msubsup": ("sub", "sup"),
    "munder": ("under",), "mover": ("over",), "munderover": ("under", "over"),
    "mtable": ("matrix",), "mtr": ("row",), "mfenced": ("delimiter",),
    "mprescripts": ("prescript",),
}
WORD_SHAPES = {
    "f": ("fraction",), "rad": ("radical",), "sSub": ("sub",),
    "sSup": ("sup",), "sSubSup": ("sub", "sup"), "limLow": ("under",),
    "limUpp": ("over",), "acc": ("over",), "m": ("matrix",), "mr": ("row",),
    "d": ("delimiter",), "sPre": ("prescript",),
}


def source_node(node, shapes):
    tag = node.tag.removeprefix(MATHML)
    if tag in ("annotation", "annotation-xml"):
        return ""
    shapes.update(SOURCE_SHAPES.get(tag, ()))
    if tag in ("mi", "mo", "mn", "mtext", "ms"):
        return node.text or ""
    contents = [source_node(child, shapes) for child in node]
    if tag == "mfenced":
        separators = "".join(node.get("separators", ",").split())
        result = []
        for index, content in enumerate(contents):
            if index and separators:
                result.append(separators[min(index - 1, len(separators) - 1)])
            result.append(content)
        return node.get("open", "(") + "".join(result) + node.get("close", ")")
    return "".join(contents)


def math_property(node, parent, name, default=""):
    prop = node.find(f"{OFFICE}{parent}/{OFFICE}{name}")
    return default if prop is None else prop.get(OFFICE + "val", default)


def word_node(node, shapes):
    tag = node.tag.removeprefix(OFFICE)
    if not node.tag.startswith(OFFICE) or tag.endswith("Pr"):
        return ""
    shapes.update(WORD_SHAPES.get(tag, ()))
    if tag == "t":
        return node.text or ""
    if tag == "d":
        separator = math_property(node, "dPr", "sepChr")
        opening = math_property(node, "dPr", "begChr", "(")
        closing = math_property(node, "dPr", "endChr", ")")
        expressions = node.findall(OFFICE + "e")
        return opening + separator.join(word_node(child, shapes) for child in expressions) + closing
    if tag in ("rad", "sPre"):
        keys = ("e", "deg") if tag == "rad" else ("e", "sub", "sup")
        return "".join(word_node(child, shapes) for key in keys for child in node.findall(OFFICE + key))
    text = "".join(word_node(child, shapes) for child in node)
    if tag == "acc":
        text += math_property(node, "accPr", "chr")
    if tag == "nary":
        if math_property(node, "naryPr", "subHide") != "1":
            shapes["under"] += 1
        if math_property(node, "naryPr", "supHide") != "1":
            shapes["over"] += 1
        text = math_property(node, "naryPr", "chr") + text
    return text


def normalize(text):
    return "".join(text.split())


def source_equations(path):
    with ZipFile(path) as archive:
        container = ET.fromstring(archive.read("META-INF/container.xml"))
        opf = PurePosixPath(container.find(".//{*}rootfile").attrib["full-path"])
        package = ET.fromstring(archive.read(str(opf)))
        manifest = {item.get("id"): item for item in package.findall("{*}manifest/{*}item")}
        for ref in package.findall("{*}spine/{*}itemref"):
            item = manifest[ref.get("idref")]
            if item.get("media-type") != "application/xhtml+xml":
                continue
            chapter = ET.fromstring(archive.read(str(opf.parent / unquote(item.attrib["href"]))))
            for equation in chapter.iter(MATHML + "math"):
                shapes = Counter()
                yield normalize(source_node(equation, shapes)), shapes, equation.get("display") == "block"


def word_equations(path):
    with ZipFile(path) as archive:
        root = ET.fromstring(archive.read("word/document.xml"))
    displayed = {eq for line in root.iter(OFFICE + "oMathPara") for eq in line.findall(OFFICE + "oMath")}
    for equation in root.iter(OFFICE + "oMath"):
        shapes = Counter()
        yield normalize(word_node(equation, shapes)), shapes, equation in displayed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("docx", type=Path, nargs="+")
    args = parser.parse_args()
    originals = list(source_equations(args.source))
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("input", "converter", "source_equations", "native_equations", "tokens_match",
                     "structure_counts_match", "display_matches", "all_checks_match"))
    for path in args.docx:
        converted = list(word_equations(path))
        counts = [0, 0, 0, 0]
        for original, copy in zip(originals, converted):
            checks = [actual == expected for expected, actual in zip(original, copy)]
            for index, passed in enumerate([*checks, all(checks)]):
                counts[index] += passed
        writer.writerow((args.source.name, path.stem, len(originals), len(converted), *counts))


if __name__ == "__main__":
    main()
