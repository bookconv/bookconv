# HTMLZ conversion checks

EPUBCheck 5.4.0 validated one EPUB per input from each converter. The comparison uses initial HTML reading order and checks visible text and referenced raster assets. [Inputs](inputs.csv) · [Per-file audit](audit.csv) · [Audit script](audit.py)

| Measure | PageMink | Calibre 9.20.0 |
| --- | ---: | ---: |
| EPUBs with zero errors and warnings | 9/9 | 4/9 |
| EPUBCheck errors | 0 | 195 |
| EPUBCheck warnings | 0 | 3 |
| Source text tokens retained | 690,728/690,728 | 690,728/690,728 |
| Consecutive five-token phrases retained | 690,688/690,692 | 690,692/690,692 |
| Referenced raster illustrations and covers matching by SHA-256 | 112/112 | 112/112 |

Both tools exactly matched normalized text sequences on the eight Gutenberg titles. On the authored survey, PageMink used the alt text of an unavailable illustration as visible fallback text. Inserting those two words broke four phrases at the chapter boundary. Calibre repeated the ten tokens from the survey's index page.

Most validator errors in Calibre's output came from legacy markup in Gutenberg 33275 and 16314. EPUBCheck also flagged invalid fragments, a missing local stylesheet image and retained remote resources on the authored survey. The Rust fixture checks explicitly cover the rewritten fragments, nested navigation, localized CSS URLs, and identical image bytes. [PageMink survey validator log](pagemink-river-survey.log) · [Calibre survey validator log](calibre-river-survey.log) · [Rust fixture checks](../../tests/htmlbook.rs)
