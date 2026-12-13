# Bookconv v0.2.0 performance audit

The timed executable came from the macOS arm64 v0.2.0 candidate archive built from commit `951892bbe6d2dc822d76c940db636d04fb59e68b` with `cargo build --release --locked`. Its SHA-256 was `9c5345ae74a8d45d950e0df77570fd02d39ae9a3f43f629d37b0a9976fd3780d`. Each run independently records the binary and input manifest fingerprints.

The test used the [existing sequential benchmark harness](../README.md) and pinned Gutenberg inputs. Each route covered 300 inputs. The Kindle import run covered 600 inputs split evenly between legacy MOBI and AZW3. Timings include startup and output writes, and the harness alternates tools on paired inputs. The KEPUB comparison in the overview uses Calibre's direct Kobo transfer. The raw KEPUB results also include Calibre's full conversion.

[Combined results](overview.csv) · [Historical benchmark record](../../BENCHMARKS.md)

- [azw3-export](azw3-export/results.csv) · [Provenance](azw3-export/run.json)
- [docx-export](docx-export/results.csv) · [Provenance](docx-export/run.json)
- [epub-markdown](epub-markdown/results.csv) · [Provenance](epub-markdown/run.json)
- [htmlz-export](htmlz-export/results.csv) · [Provenance](htmlz-export/run.json)
- [kepub-export](kepub-export/results.csv) · [Provenance](kepub-export/run.json)
- [kindle](kindle/results.csv) · [Provenance](kindle/run.json)
- [markdown-epub](markdown-epub/results.csv) · [Provenance](markdown-epub/run.json)
- [mobi-export](mobi-export/results.csv) · [Provenance](mobi-export/run.json)
- [txt-export](txt-export/results.csv) · [Provenance](txt-export/run.json)
