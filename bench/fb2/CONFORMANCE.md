# FictionBook conversion checks

The audit ran Bookconv and Calibre 9.20.0 once per input. EPUBCheck 5.4.0 checked the resulting EPUBs. [Per-file audit](audit.csv) · [Audit script](audit.py)

| Measure | Bookconv | Calibre |
| --- | ---: | ---: |
| EPUBs with zero errors and warnings | 10/10 | 0/10 |
| Total EPUBCheck errors | 0 | 14 |
| Total EPUBCheck warnings | 0 | 10 |
| Normalized source text tokens retained | 690,733/690,733 | 690,733/690,733 |
| Consecutive five-token phrases retained | 690,693/690,693 | 690,685/690,693 |
| Per-input unique embedded images preserved byte for byte | 115/115 | 115/115 |

Each Calibre EPUB declared a PNG cover image as JPEG. Both versions of the authored fixture also produced undefined note fragments in Calibre’s output. [Bookconv field journal](bookconv-fb2-field-notes.log) · [Calibre field journal](calibre-fb2-field-notes.log) · [Bookconv illustrated Gutenberg title](bookconv-pg31479.log) · [Calibre illustrated Gutenberg title](calibre-pg31479.log)

The text comparison reads spine content in order and uses Unicode NFC, case folding and word tokenization. It compares source token and five-token phrase occurrence counts and also checks exact normalized token order. Bookconv matched the full token sequence on all ten inputs. The image comparison hashes distinct embedded source images and the resources present in each EPUB's manifest. The authored fixture tests also verify navigation depth, contributor fields, cover and illustration bytes, and notes with backlinks to multiple chapters. [FB2 tests](../../tests/fb2.rs)
