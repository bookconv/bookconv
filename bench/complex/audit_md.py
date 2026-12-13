#!/usr/bin/env python3
"""Compare an EPUB's spine content with bookconv's Markdown output.

usage: audit_md.py book.epub book.md
Prints one JSON line: counts of source features (tables, pre blocks, images,
MathML, ruby, notes), what the Markdown contains (table separator rows, code
fences, images, raw HTML tags, leaked CSS rules), and two retention figures
computed after removing link targets, image paths and HTML tags from the
Markdown: `retention`, the share of source words found (as a multiset), and
`char_retention`, the same for single letters and digits, which is the one
to read for Japanese and other text written without spaces. Both ignore
order, so they detect lost text, not misplaced text.
"""
import json
import posixpath
import re
import sys
import zipfile
from html.parser import HTMLParser
from urllib.parse import unquote
from xml.etree import ElementTree as ET

SKIP = {"script", "style", "head", "title"}
# Elements that do not separate words.
INLINE = {"a", "abbr", "b", "bdi", "bdo", "big", "cite", "code", "data", "del", "dfn", "em", "font", "i", "ins",
          "kbd", "mark", "q", "rb", "rp", "rt", "ruby", "s", "samp", "small", "span", "strong", "sub", "sup",
          "time", "tt", "u", "var", "wbr"}


class Text(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.words = []
        self.skip = 0
        self.counts = {}
        self.in_body = False

    def bump(self, key, n=1):
        self.counts[key] = self.counts.get(key, 0) + n

    def handle_starttag(self, tag, attrs):
        tag = tag.lower()
        a = dict(attrs)
        if tag in SKIP:
            self.skip += 1
        if tag not in INLINE:
            self.words.append(" ")
        if tag == "table":
            self.bump("table")
        elif tag == "tr":
            self.bump("tr")
        elif tag in ("img", "image"):
            self.bump("img")
        elif tag in ("math", "m:math"):
            self.bump("math")
        elif tag == "svg":
            self.bump("svg")
        elif tag in ("pre",):
            self.bump("pre")
        elif tag in ("ruby",):
            self.bump("ruby")
        elif tag in ("audio", "video"):
            self.bump("media")
        elif tag in ("ol", "ul"):
            self.bump("list")
        elif tag == "dl":
            self.bump("dl")
        elif tag in ("sup", "sub"):
            self.bump(tag)
        if tag in ("td", "th") and (a.get("rowspan") or a.get("colspan")):
            self.bump("span_cell")
        etype = (a.get("epub:type") or "") + " " + (a.get("role") or "")
        if "noteref" in etype:
            self.bump("noteref")
        if re.search(r"\b(footnote|endnote|rearnote|doc-footnote|doc-endnote)\b", etype):
            self.bump("note")
        if tag == "img" and a.get("alt"):
            self.words.append(" " + a["alt"] + " ")

    def handle_startendtag(self, tag, attrs):
        self.handle_starttag(tag, attrs)
        if tag.lower() in SKIP:
            self.skip -= 1

    def handle_endtag(self, tag):
        if tag.lower() in SKIP and self.skip:
            self.skip -= 1
        if tag.lower() not in INLINE:
            self.words.append(" ")

    def handle_data(self, data):
        # Text is kept as written: adjacent inline elements with no space
        # between them form one word, as they do for a reader.
        if not self.skip:
            self.words.append(data)

    def text(self):
        return "".join(self.words)


def norm(words):
    out = []
    for w in words:
        w = re.sub(r"[\W_]+", "", w.lower())
        if w:
            out.append(w)
    return out


def markdown_text(body):
    """The Markdown with link targets, image paths, HTML tags and escapes removed.

    Code is literal: fenced blocks and inline code spans are kept as they are.
    """
    def prose(text):
        text = re.sub(r"(?<!\\)<[A-Za-z/!][^<>]*>", " ", text)
        text = re.sub(r"!?\[((?:[^\[\]]|\[[^\[\]]*\])*)\]\((?:[^()\s]|\([^()]*\))*(?:\s+\"[^\"]*\")?\)", r" \1 ", text)
        text = re.sub(r"\\([\\`*_{}\[\]()#+\-.!<>|~])", r"\1", text)
        return text.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">")

    def line_text(line):
        parts = re.split(r"((?<!`)(`+)(?!`).+?(?<!`)\2(?!`))", line)
        # re.split with two groups yields: prose, code span, its backticks, prose, ...
        return "".join(part if i % 3 == 1 else prose(part) if i % 3 == 0 else "" for i, part in enumerate(parts))

    out, fence = [], None
    for line in body.split("\n"):
        marker = line.lstrip()
        run = len(marker) - len(marker.lstrip(marker[:1])) if marker[:1] in ("`", "~") else 0
        if fence is None and run >= 3:
            fence = (marker[0], run)
        elif fence is not None:
            if run >= fence[1] and marker[0] == fence[0] and not marker[run:].strip():
                fence = None
            else:
                out.append(line)
        else:
            out.append(line_text(line))
    return "\n".join(out)


def letters(text):
    counts = {}
    for c in text.lower():
        if c.isalnum():
            counts[c] = counts.get(c, 0) + 1
    return counts


def audit(epub, md):
    z = zipfile.ZipFile(epub)
    container = ET.fromstring(z.read("META-INF/container.xml"))
    opf_path = next(e.get("full-path") for e in container.iter() if e.tag.endswith("rootfile"))
    opf = ET.fromstring(z.read(opf_path))
    items = {}
    for e in opf.iter():
        if e.tag.endswith("}item"):
            items[e.get("id")] = (posixpath.normpath(posixpath.join(posixpath.dirname(opf_path), unquote(e.get("href")))), e.get("media-type", ""))
    spine = [items[e.get("idref")] for e in opf.iter() if e.tag.endswith("}itemref") and e.get("idref") in items]
    p = Text()
    nonhtml = 0
    for path, mt in spine:
        if "html" not in mt:
            nonhtml += 1
            continue
        try:
            p.feed(z.read(path).decode("utf-8", "replace"))
        except KeyError:
            p.bump("missing")
        p.skip = 0
    src = norm(p.text().split())
    text = open(md, encoding="utf-8").read()
    body = text.split("---\n", 2)[-1] if text.startswith("---\n") else text
    plain = markdown_text(body)
    out = norm(plain.split())
    # Letters and digits as a multiset: works for scripts written without spaces.
    want = letters(p.text())
    got = letters(plain)
    char_total = sum(want.values())
    char_kept = sum(min(n, got.get(c, 0)) for c, n in want.items())
    outset = {}
    for w in out:
        outset[w] = outset.get(w, 0) + 1
    kept = 0
    for w in src:
        if outset.get(w, 0) > 0:
            outset[w] -= 1
            kept += 1
    res = dict(p.counts)
    res.update(
        book=posixpath.basename(epub),
        spine=len(spine), nonhtml_spine=nonhtml,
        src_words=len(src), out_words=len(out),
        retention=round(kept / len(src), 4) if src else None,
        char_retention=round(char_kept / char_total, 4) if char_total else None,
        md_table_seps=len(re.findall(r"^\s*\|?\s*:?-{3,}:?\s*\|", body, re.M)),
        md_images=len(re.findall(r"!\[", body)),
        md_raw_tags=len(re.findall(r"</?(?:table|tr|td|th|div|span|math|svg|sup|sub|ruby|rt|aside|section|p|a|img|iframe|script|style)\b[^>]*>", body)),
        md_fences=len(re.findall(r"^```", body, re.M)) // 2,
        md_footnote_defs=len(re.findall(r"^\[\^[^\]]+\]:", body, re.M)),
        md_css_leak=len(re.findall(r"\{[^{}\n]*(?:font-|margin|color:|display:)[^{}\n]*\}", body)),
    )
    return res


if __name__ == "__main__":
    print(json.dumps(audit(sys.argv[1], sys.argv[2]), ensure_ascii=False))
