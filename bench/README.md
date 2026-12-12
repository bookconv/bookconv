# EPUB conversion benchmark

See [Kindle corpus and EPUBCheck](KINDLE.md) for the paired Gutenberg Kindle editions and output conformance results.

Run from the repository root with Python 3.10 or later on macOS or Linux. Build bookconv in release mode and install [Calibre](https://calibre-ebook.com/download) for its `ebook-convert` CLI.

```sh
cargo build --release --locked
python3 corpus/fetch.py
python3 bench/run.py
```

See the [corpus README](../corpus/README.md) for the exact GitHub release snapshot and provenance. Use `--bookconv` and `--calibre` to point at specific binaries. On macOS the runner also checks the default Calibre application path when the CLI is absent from PATH.

```sh
python3 bench/run.py --limit 5
python3 bench/run.py --repeats 3 --timeout 120 --out-dir bench/runs/baseline
```

Both converters get the same checksum-verified EPUB. The runner starts a fresh process for each conversion and runs one conversion at a time. It alternates which tool starts each pair and reverses that order on the next repeat. Bookconv writes Markdown. Calibre uses its [TXT output with Markdown formatting](https://manual.calibre-ebook.com/generated/en/ebook-convert.html#txt-output-options) through `--txt-output-formatting markdown`. Output size is recorded. Conversion success means a zero exit code and a nonempty output. Comparing the content or quality of those outputs is outside this benchmark.

Wall time includes process startup and output writing. The OS reports peak RSS for each command via `wait4`, normalized to bytes (macOS reports bytes and Linux reports KiB). This metric is the process peak and should not be read as the simultaneous sum of a converter's process tree. The run uses the existing filesystem cache and records each attempt, including failures.

Each run writes to a new directory under `bench/runs/` by default.

| File | Contents |
| --- | --- |
| `results.csv` | One row per tool, book, and repeat with status, exit code, wall time, peak RSS, and output size |
| `summary.json` | Per-tool counts, summed wall time, successful-run medians, and max peak RSS |
| `run.json` | Platform, tool versions, binary and corpus fingerprints, and run settings |
| `failures/` | Captured stdout and stderr for failures, referenced by the corresponding CSV row |

Exit status 0 means all conversions succeeded. Status 1 means one or more conversions failed. Status 2 means preflight failed or a converter executable changed during the run. A timeout terminates the command's process group, records a failure, and continues. The CSV is flushed after each attempt.

## Baseline

One pass over all 300 EPUBs on an Apple M4 with macOS 27.0, using the original bookconv 0.1.0 release build and Calibre 9.20.0. Total wall time is the sum of the individual conversions for each tool.

| Tool | Successful | Failures | Total wall time | Median wall time | Median peak RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| bookconv | 300 | 0 | 8.01 s | 20.6 ms | 6.9 MiB |
| Calibre | 300 | 0 | 322.01 s | 920.4 ms | 103.4 MiB |

[Per-book results](baseline/results.csv) · [Run metadata](baseline/run.json) · [Summary](baseline/summary.json)
