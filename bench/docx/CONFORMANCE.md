# DOCX conversion checks

EPUBCheck 5.4.0 validated representative outputs produced with the executables and options in [the timing run](run.json).

| Input | PageMink errors / warnings | Calibre errors / warnings |
| --- | ---: | ---: |
| Authored field journal | 0 / 0 | 1 / 0 |
| Calibre DOCX demo | 0 / 0 | 0 / 0 |

Calibre’s field-journal EPUB had an empty ordered list in its navigation document. [PageMink field journal](final-field-pagemink-check.log) · [Calibre field journal](final-field-calibre-check.log) · [PageMink demo](final-demo-pagemink-check.log) · [Calibre demo](final-demo-calibre-check.log)

The EPUBs from PageMink preserved the original bytes for the field journal’s one embedded drawing image and the demo’s three distinct embedded drawing images. The demo also contains a decorative picture bullet outside this byte comparison. The authored fixture exercises inherited heading styles, nested numbered and bulleted lists, horizontal and vertical table merges, internal and external links, a repeated footnote with backlinks, tracked insertion text, metadata, and image alt text. [Rust regression test](../../tests/docx.rs)
