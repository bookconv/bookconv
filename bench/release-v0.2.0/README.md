# v0.2.0 benchmark

Calibre 9.20.0 and Bookconv converted the same 300 Gutenberg books on each of ten routes, on an Apple M4 with macOS 27.0, on 16 December 2026. The [benchmark harness](../README.md) ran one conversion at a time in a fresh process, alternated which tool went first, and timed startup and output writing.

Bookconv was built with `cargo build --release --locked` from commit `843998f`. The binary's SHA-256 is `b4170f6eeab62bbc1f2a1076d2b533bdd2cc56c28ab3da591ece162cfa828cb8`. Each `run.json` records the fingerprints of both tools and of the input list.

Time ratios use the books that both tools converted. The KEPUB row in the [overview](overview.csv) uses Calibre's direct Kobo transfer, its faster route. Calibre's ordinary KEPUB conversion is in the same results file. The TXT run leaves out picture descriptions. Other programs were open on the computer, so small differences are not meaningful.

- [epub-markdown](epub-markdown/results.csv) · [run conditions](epub-markdown/run.json)
- [mobi-export](mobi-export/results.csv) · [run conditions](mobi-export/run.json)
- [azw3-export](azw3-export/results.csv) · [run conditions](azw3-export/run.json)
- [docx-export](docx-export/results.csv) · [run conditions](docx-export/run.json)
- [txt-export](txt-export/results.csv) · [run conditions](txt-export/run.json)
- [htmlz-export](htmlz-export/results.csv) · [run conditions](htmlz-export/run.json)
- [kepub-export](kepub-export/results.csv) · [run conditions](kepub-export/run.json)
- [kindle](kindle/results.csv) · [run conditions](kindle/run.json)
- [markdown-epub](markdown-epub/results.csv) · [run conditions](markdown-epub/run.json)
