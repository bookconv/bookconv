#!/usr/bin/env python3
"""Compare EPUB narration links, timing, text and audio across KEPUB outputs."""
import argparse
from collections import Counter
import csv
from functools import cache
from hashlib import sha256
from pathlib import Path
import posixpath
import sys
from urllib.parse import unquote, urlsplit
from xml.etree import ElementTree as ET
from zipfile import ZipFile

SMIL_TYPE = "application/smil+xml"


def destination(base, reference):
    url = urlsplit(reference)
    if url.scheme or url.netloc or url.query:
        raise ValueError(f"{base}: expected a local EPUB resource, got {reference!r}")
    path = base
    if url.path:
        path = posixpath.normpath(posixpath.join(posixpath.dirname(base), unquote(url.path)))
    return path, unquote(url.fragment)


def audit(path):
    with ZipFile(path) as archive:
        @cache
        def xml(member):
            return ET.fromstring(archive.read(member))

        @cache
        def digest(member):
            return sha256(archive.read(member)).hexdigest()

        @cache
        def text_targets(member):
            def text(element):
                return " ".join("".join(element.itertext()).split())

            root = xml(member)
            return {"": text(root), **{n.get("id"): text(n) for n in root.iter() if "id" in n.attrib}}

        package_path = xml("META-INF/container.xml").find(".//{*}rootfile").attrib["full-path"]
        package = xml(package_path)
        manifest = {
            item.attrib["id"]: (destination(package_path, item.attrib["href"])[0], item)
            for item in package.findall("./{*}manifest/{*}item")
        }
        spine = [ref.attrib["idref"] for ref in package.findall("./{*}spine/{*}itemref")]
        smil = Counter()
        audio = set()
        all_cues = Counter()
        sequences = Counter()
        broken = 0
        linked = 0
        for item_id in spine:
            chapter_path, item = manifest[item_id]
            overlay_id = item.get("media-overlay")
            if overlay_id is None:
                continue
            linked += 1
            overlay_path, overlay = manifest[overlay_id]
            if overlay.get("media-type") != SMIL_TYPE:
                raise ValueError(f"{path}: {overlay_path} has an unexpected media type")
            smil[digest(overlay_path)] += 1
            cues = []
            for cue in xml(overlay_path).iterfind(".//{*}par"):
                spoken = cue.find("{*}text")
                narration = cue.find("{*}audio")
                try:
                    if spoken is None:
                        raise ValueError("missing text target")
                    member, target = destination(overlay_path, spoken.attrib["src"])
                    if member != chapter_path:
                        raise ValueError("text target outside the associated spine chapter")
                    text = text_targets(member)[target]
                    narration_key = None
                    if narration is not None:
                        track, _ = destination(overlay_path, narration.attrib["src"])
                        track_hash = digest(track)
                        audio.add(track_hash)
                        narration_key = (track_hash, narration.get("clipBegin"), narration.get("clipEnd"))
                    cues.append((text, narration_key))
                except (ValueError, KeyError):
                    broken += 1
            all_cues.update(cues)
            sequences[tuple(cues)] += 1
        metadata = Counter(
            (meta.get("property"), meta.get("refines"), (meta.text or "").strip())
            for meta in package.findall("./{*}metadata/{*}meta")
            if meta.get("property", "").startswith("media:")
        )
        return linked, smil, audio, all_cues, sequences, broken, metadata


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("outputs", type=Path, nargs="+")
    args = parser.parse_args()
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(("file", "source_sha256", "tool", "status", "source_linked_chapters", "output_linked_chapters",
                     "source_cues", "output_resolved_cues", "output_broken_cues", "cues_matched",
                     "in_order_chapters_matched", "original_smil_matched", "source_audio_assets",
                     "original_audio_matched", "source_media_metadata", "media_metadata_matched"))
    for source in sorted(args.source.glob("*.epub")):
        source_checks = audit(source)
        count, smil, audio, cues, order, broken, metadata = source_checks
        if broken or not count:
            raise ValueError(f"{source}: expected valid chapter-linked overlays, found {count} with {broken} broken cues")
        source_hash = sha256(source.read_bytes()).hexdigest()
        for folder in (args.source, *args.outputs):
            output = folder / f"{source.stem}.kepub.epub"
            prefix = (source.name, source_hash, folder.name)
            if folder != args.source and not output.is_file():
                writer.writerow((*prefix, "missing", count, "", cues.total(), "", "", "", "", "",
                                 len(audio), "", metadata.total(), ""))
                continue
            result = source_checks if folder == args.source else audit(output)
            (output_count, output_smil, output_audio, output_cues, output_order,
             output_broken, output_metadata) = result
            writer.writerow((*prefix, "ok", count, output_count, cues.total(), output_cues.total(), output_broken,
                             (cues & output_cues).total(), (order & output_order).total(),
                             (smil & output_smil).total(), len(audio), len(audio & output_audio),
                             metadata.total(), (metadata & output_metadata).total()))


if __name__ == "__main__":
    main()
