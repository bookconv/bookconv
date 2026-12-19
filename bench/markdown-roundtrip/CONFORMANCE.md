# Markdown roundtrip conformance repair

PageMink built from `def2d59` converted the same 300 Markdown manuscripts and companion assets used by the [roundtrip link audit](../FIDELITY.md#markdown-roundtrip-links-and-footnotes). EPUBCheck 5.4.0 found **zero errors or warnings across all 300 EPUBs**, down from 183 XHTML errors affecting 44 books in the earlier build. The repair retained all 26,185 fragment links and every target resolved. [Per-book validation](epubcheck-repaired.csv) · [Build and corpus fingerprints](conformance-repair.json)

The audit compared XHTML body text in spine order against the pre-repair EPUBs. Text matched after normalizing whitespace. Every book retained the same number of spine documents and the same SHA-256 set of packaged images.

The writer replaces legacy table attributes with CSS and moves table descriptions into accessible labels. It normalizes nested anchors and keeps the first occurrence of duplicate chapter IDs so references still point to the original destination.

## Release candidate audit

The release candidate converted the same 300 pinned Markdown manuscripts and passed EPUBCheck 5.4.0 with zero errors or warnings. All 26,185 fragment links resolved. The audit verified the SHA-256 of every file in the 2,838-file input manifest and recorded the converter source and binary fingerprints. [Per-book results](release-results.csv) · [Summary and fingerprints](release-summary.json)
