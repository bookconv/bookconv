# EPUB to AZW3

PageMink writes standalone KF8 with PalmDOC compression. The writer carries across reading-order XHTML, native nested navigation, internal links, linked CSS, SVG, JPEG, PNG, GIF, and TrueType and OpenType fonts. It supports WOFF 1 and WOFF2 wrappers and EPUB's IDPF font obfuscation. It also carries MP3 and MP4 audio, MP4 and WebM video, and UTF-8 WebVTT and TTML captions for EPUB round trips. [KF8 format reference](https://wiki.mobileread.com/wiki/KF8)

## Performance

| Converter | Completed | Total wall time | Median peak RSS | Total output size |
| --- | ---: | ---: | ---: | ---: |
| PageMink | 300/300 | 3.035 s | 5.9 MiB | 238,499,685 bytes |
| Calibre | 300/300 | 159.029 s | 151.7 MiB | 246,598,628 bytes |

PageMink was **52.4× faster** across the 300 checksum-pinned Gutenberg EPUBs, with **3.3% smaller** total output. The release build of the writer from commit `a3e11aa` and Calibre 9.20.0 ran on the same Apple M4 with macOS 27.0. Each conversion ran in a fresh process. The harness alternated tool order and included startup and output writing. Other development and verification processes ran during portions of the measurement. Calibre used `--no-inline-toc`. [Per-book measurements](results.csv) · [Summary](summary.json) · [Run metadata and hashes](run.json) · [Corpus provenance](../../corpus/README.md) · [Calibre options](https://manual.calibre-ebook.com/generated/en/ebook-convert.html#azw3-output-options)

## Fidelity

| Measure | PageMink | Calibre |
| --- | ---: | ---: |
| Exact normalized reading-order word sequence | 300/300 books | 300/300 books |
| Source words retained | 21,293,104/21,293,104 | 21,293,104/21,293,104 |
| Source five-word sequences retained | 21,291,904/21,291,904 | 21,291,904/21,291,904 |
| Source images retained byte for byte | 2,535/2,535 | 2,534/2,535 |
| Exact native contents labels, order, and depths | 300/300 books | 295/300 books |
| Native contents links resolved | 11,978/11,978 emitted | 11,978/11,978 emitted |
| Body links resolved | 26,185/26,185 emitted | 26,184/26,184 emitted |

Libmobi 0.12 independently unpacked all 600 files. The image count includes unreferenced manifest raster images. The one missing from Calibre’s files was a title border from Gutenberg title 24366. Link counts cover emitted destinations. [Per-book fidelity results](fidelity.csv) · [Libmobi source revision](https://github.com/bfabiszewski/libmobi/tree/906274205c11944b628da1c553b255acb1af7c55)

An authored fixture exercises text, styled XHTML, nested navigation, an accented link destination, CSS imports, SVG, raster images, and an embedded TrueType font. PageMink and Calibre read its AZW3, and libmobi recovered identical font bytes. PageMink’s reimport passed EPUBCheck 5.4.0 without errors or warnings. Libmobi leaves a nested CSS-to-CSS import in Kindle form when the imported stylesheet has no direct XHTML reference. Physical Kindle devices and pixel-level layout are outside the audit.

### WOFF and obfuscated fonts

Across four published editions of *The Waste Land*, all three conversion runs completed every input. These counts show how many fonts preserved every source font table, ignoring the checksum adjustment that changes when a font is wrapped or unpacked. [Pinned editions](../complex/manifest.csv) · [Per-edition results](fonts.csv)

| EPUB font format | PageMink | Calibre 9.20.0 | Previous PageMink |
| --- | ---: | ---: | ---: |
| OpenType | 3/3 | 3/3 | 3/3 |
| OpenType, IDPF obfuscated | 3/3 | 3/3 | 0/3 |
| WOFF 1 | 3/3 | 0/3 | 0/3 |
| WOFF 1, IDPF obfuscated | 3/3 | 0/3 | 0/3 |
| Total | 12/12 | 6/12 | 3/12 |

Libmobi extracted the fonts, and FontTools 4.61.1 validated their table checksums. The six OpenType faces were also byte-identical to the corresponding unobfuscated font files. EPUBCheck 5.4.0 found zero errors or warnings across all four PageMink reimports. Chromium 158 loaded all 12 CSS font faces in the rebuilt chapters and matched the glyph pixels and advance width of a sample line for each face against the plain reference edition.

In the wider corpus, 342 of the 345 successful AZW3 exports were byte-identical to the build at `776c3a2`. Only the three editions with newly supported fonts changed. The two raster-spine editions that failed in that run now convert on both Kindle export routes. [Raster-spine comparison](../mobi-export/#images-listed-directly-in-the-epub-spine) · [IDPF obfuscation algorithm](https://www.w3.org/TR/epub-33/#x4-4-4-obfuscation-algorithm) · [WOFF 1 format](https://www.w3.org/TR/WOFF/)

Export each pinned edition with PageMink and with `ebook-convert input.epub output.azw3 --no-inline-toc`. Pass the unobfuscated EPUB of the matching font format to the audit, including when the measured AZW3 was built from an obfuscated edition. The audit uses FontTools and the libmobi revision listed above.

```sh
python3 -B bench/azw3-export/audit_fonts.py PLAIN_REFERENCE.epub OUTPUT.azw3 \
  --mobitool /path/to/mobitool
```

### WOFF2 fonts

PageMink decodes WOFF2 into native OpenType or TrueType font records in AZW3 and updates the corresponding CSS font source hints. The comparison uses WOFF2 derivatives of the pinned EPUB editions of *The Waste Land* and *Accessible EPUB 3*, with one plain and one IDPF-obfuscated derivative per title. The test covers CFF outlines and transformed TrueType glyphs. WOFF2 font collections remain outside this route. [WOFF2 specification](https://www.w3.org/TR/WOFF2/) · [Decoder](https://crates.io/crates/wuff/0.2.10)

| WOFF2 input | Expected font faces | Matching PageMink AZW3 and reimport | Matching Calibre AZW3 and reimport |
| --- | ---: | ---: | ---: |
| *The Waste Land*, plain and obfuscated | 6 | 6 | 0 |
| *Accessible EPUB 3*, plain and obfuscated | 12 | 12 | 0 |
| Total | 18 | 18 | 0 |

The audit reads the AZW3 font records directly and independently checks the rebuilt EPUBs with FontTools. It compares table contents and decoded outlines while allowing sfnt packing differences. The previous PageMink build also matched **0/18**. Chrome 158.0.8127.108 used the expected source faces at **10/10** sampled headings, inline code, and prose runs. EPUBCheck 5.4.0 reported zero errors and warnings on all four PageMink reimports. All **47** complex corpus AZW3 exports were byte-identical to the prior build. [Font results](woff2-fonts.csv) · [Browser results](woff2-browser.csv) · [Corpus regression](woff2-corpus.csv)

Restore the two input EPUBs pinned in the [complex corpus manifest](../complex/manifest.csv). Install FontTools 4.61.1 with Brotli 1.2.0, Python Playwright, Google Chrome, and EPUBCheck 5.4.0. Build the prior binary from `0a15d4e` and set `PRIOR_PAGEMINK` and `EPUBCHECK_JAR` to the corresponding paths.

```sh
cargo build --locked --release
proof=target/proof-azw3-woff2
bin=target/release/pagemink
audit=bench/azw3-export/audit_woff2.py
mkdir -p "$proof"/{pagemink,baseline,calibre}

python3 -B "$audit" fixtures "$proof"
for source in "$proof"/*-woff2*.epub; do
  name=$(basename "$source" .epub)
  "$bin" convert "$source" "$proof/pagemink/$name.azw3"
  "$bin" convert "$proof/pagemink/$name.azw3" "$proof/pagemink/$name.epub"
  "$PRIOR_PAGEMINK" convert "$source" "$proof/baseline/$name.azw3"
  "$PRIOR_PAGEMINK" convert "$proof/baseline/$name.azw3" "$proof/baseline/$name.epub"
  ebook-convert "$source" "$proof/calibre/$name.azw3" --no-inline-toc
  ebook-convert "$proof/calibre/$name.azw3" "$proof/calibre/$name.epub" --epub-version 3 --flow-size 0
  java -jar "$EPUBCHECK_JAR" "$proof/pagemink/$name.epub"
done

python3 -B "$audit" report "$proof"
python3 -B "$audit" browser "$proof"
python3 -B "$audit" regression "$proof" --pagemink "$bin" --prior-pagemink "$PRIOR_PAGEMINK"
```

## Print-page navigation

The AZW3 writer reads EPUB 3 page lists and EPUB 2 NCX page targets. It stores print labels and positions in a KindleGen-style binary PAGE record with 16-bit or 32-bit offsets into assembled chapter markup. The writer also resolves supported EPUB CFIs to exact text boundaries. Custom labels that contain reserved punctuation use XML character references. Chapter markers supply the labels when the EPUB has no declared page list. [PAGE record format](https://wiki.mobileread.com/wiki/APNX#An_example)

| Source EPUBs | Source print pages | Matching PageMink PAGE entries | Calibre 9.20.0 PAGE entries |
| --- | ---: | ---: | ---: |
| 69 Gutenberg books with page lists | 15,422 | 15,422 | 0 |
| Four complex EPUB samples | 269 | 269 | 0 |
| Total | 15,691 | 15,691 | 0 |

Both converters completed all 73 AZW3 exports. KindleUnpack decoded the binary records, rebuilt the chapters, and located the expected source anchor at every recorded offset. PageMink restored the complete ordered page lists on all 73 EPUB round trips, and EPUBCheck 5.4.0 reported zero errors and warnings on all 73 rebuilt EPUBs. The Georgia sample also retained all seven exact character boundaries. Outputs for the other 231 Gutenberg inputs were byte-identical to the previous AZW3 writer. Across 710 existing Kindle inputs, all rebuilt EPUB entries matched the previous reader after normalizing the package modification timestamp. The comparison covers embedded PAGE records and EPUB round trips. It uses file-level verification, with Kindle device display outside the audit. [Per-file results](page-maps/pages.csv) · [Character boundaries](page-maps/cfi.csv) · [EPUBCheck](page-maps/epubcheck.csv) · [Kindle input regression](page-maps/kindle-regression.csv) · [Versions and hashes](page-maps/run.json)

Use the hash-pinned inputs in the results and export each EPUB with PageMink and Calibre's default AZW3 settings. Run the audit against the resulting files. [Pinned KindleUnpack revision](https://github.com/kevinhendricks/KindleUnpack/tree/bf0ca6ece4e73494625e7950be3e259b6260774c)

```sh
python3 -B bench/complex/audit_azw3_pages.py INPUT.epub PAGEMINK.azw3 CALIBRE.azw3 \
  --kindleunpack /path/to/KindleUnpack
```

## EPUBCheck conformance

PageMink reimported all 300 PageMink AZW3 outputs as EPUB. EPUBCheck 5.4.0 reported **zero errors and zero warnings across all 300** using the reimport code from `fc663ac`. The first reimport converted every file but only 72 passed. Most validation findings came from EPUB 2 presentation carried into EPUB 3, such as legacy table attributes and document headers. The reimport now translates those attributes to CSS, carries table summaries into accessible names, and normalizes document headers. The same validator passed 296 of the original Gutenberg EPUBs. [Per-book counts](epubcheck.csv)

The same build converted all 600 pinned Gutenberg Kindle files to EPUB without EPUBCheck errors or warnings. Compared with the reader in the timing build, all 600 EPUBs retained identical normalized reading-order body text and byte-identical packaged assets. Every internal body and navigation link resolved. [Kindle regression audit](kindle-regression.csv) · [Pinned Kindle inputs](../kindle-baseline/inputs.csv)

### Relative web links and invalid font sources

The Japanese scroll sample uses an HTML base URL for 32 relative web-link occurrences. PageMink resolves those links while retaining in-book chapter and resource targets. The sailing sample contains four valid TrueType files and a fifth file with an invalid font header. PageMink removes the unusable source from the CSS font list and keeps the other fallback candidates in order. [HTML base element](https://html.spec.whatwg.org/multipage/semantics.html#the-base-element) · [CSS font source lists](https://www.w3.org/TR/css-fonts-4/#src-desc)

| Measure after EPUB → AZW3 → EPUB | PageMink | Previous PageMink (`def904a`) | Calibre 9.20.0 |
| --- | ---: | ---: | ---: |
| Web links with the correct destination | 32/32 | 0/32 | 0/32 |
| Valid sailing fonts with matching raw font bytes | 4/4 | 4/4 | 4/4 |
| EPUBs with zero errors and warnings | 2/2 | 0/2 | 1/2 |

Libmobi independently recovered the 32 links and four valid fonts from the new AZW3 files. The EPUB audit uses FontTools to verify font-table checksums and reverses standard IDPF font obfuscation before comparing font hashes. The previous PageMink EPUBCheck 5.4.0 reports contained 22 missing-resource diagnostics for the scroll and one for the sailing font. Calibre’s scroll EPUB had three errors, and its sailing EPUB generated informational diagnostics. [Per-file results and pinned source hashes](roundtrip-resources.csv)

All 347 checksum-pinned EPUB inputs exported in the regression run. Outside these two repaired samples, all 345 AZW3 outputs matched the previous build byte for byte. [Per-file regression results](resource-regression.csv)

Use the pinned source EPUBs, `--no-inline-toc` on Calibre’s AZW3 export, and `--epub-version 3 --flow-size 0` on its EPUB reimport. The audit requires FontTools.

```sh
pagemink convert INPUT.epub OUTPUT.azw3
pagemink convert OUTPUT.azw3 REBUILT.epub
python3 -B bench/azw3-export/audit_roundtrip_resources.py INPUT.epub REBUILT.epub
java -jar /path/to/epubcheck.jar REBUILT.epub
```

### Complex AZW3 round trips

The full comparison used 47 checksum-pinned complex source EPUBs, Calibre 9.20.0, and EPUBCheck 5.4.0. Both converters used their usual AZW3 paths, with Calibre’s inline table of contents disabled. Calibre reimported with EPUB 3 selected and size-based splitting disabled. The original comparison used PageMink `d7b014a`. The updated PageMink result includes the SVG stylesheet repair below. [Source corpus and licenses](../complex/manifest.csv) · [Original per-file exits and diagnostics](complex-roundtrips.csv)

| EPUB → AZW3 → EPUB | PageMink | Calibre |
| --- | ---: | ---: |
| Round trips completed | 47/47 | 43/47 |
| Rebuilt EPUBs with zero errors | 47/47 | 8/43 |
| Rebuilt EPUBs with zero errors and warnings | 44/47 | 7/43 |

Calibre failed with an empty-spine error on two raster-spine and two SVG-spine books. PageMink converted all four. EPUBCheck issued warnings about deprecated EPUB elements in two other titles and about a remote font in a third. All ten right-to-left source EPUBs in the [page progression audit](../complex/README.md#kindle-page-progression) pass on the PageMink AZW3 route.

#### SVG spine stylesheets

The SVG-spine edition of *Sous le Vent* associates its 13 pages with a shared stylesheet using XML processing instructions. PageMink rebases those references when copying standalone SVGs and links the stylesheet from the XHTML chapter that carries each reading-order SVG. This preserves the CSS and its font references. [XML stylesheet associations](https://www.w3.org/TR/xml-stylesheet/) · [SVG stylesheet model](https://www.w3.org/TR/SVG2/styling.html)

At a 736 × 1162 viewport in Chrome 158, **13/13** rebuilt spine pages matched the original pixels, up from **1/13**. Chrome loaded the same font families on every page. Libmobi independently found a resolving stylesheet link in all 13 AZW3 chapters. The rebuilt EPUB’s 13 standalone SVG resources also link to the bundled stylesheet. All three unique font targets resolve. The rebuilt EPUB passed EPUBCheck without errors or warnings. Calibre did not produce an AZW3 file for this edition. [Page-by-page rendering audit](svg-spine-render.csv)

All 346 other AZW3 exports in the 347-input regression run were byte identical. On the 46 other complex inputs, every rebuilt EPUB entry matched the previous verified EPUB after normalizing the package modification timestamp. [Per-source export and package comparisons](svg-spine-regression.csv)

Run the browser comparison on the pinned source EPUB and the two rebuilt editions using Python with Pillow and Playwright, and a local installation of Chrome.

```sh
python3 -B bench/azw3-export/audit_svg_spine.py SOURCE.epub PREVIOUS.epub REBUILT.epub svg-render.csv
```

### Audio, video, and captions

PageMink stores audio and video payloads in Kindle `AUDI` and `VIDE` records and carries UTF-8 captions in separate KF8 text flows. The EPUB reader restores the media types and reconnects each local HTML playback or caption reference. [Libmobi multimedia decoder](https://github.com/bfabiszewski/libmobi/blob/906274205c11944b628da1c553b255acb1af7c55/src/util.c)

| Five published EPUBs through AZW3 | PageMink | Previous PageMink | Calibre 9.20.0 |
| --- | ---: | ---: | ---: |
| Byte-identical audio, video, and caption files | 13/13 | 0/13 | 0/13 |
| Resolved HTML playback and caption references in *A Shared Culture* | 15/15 | 0/15 | 0/15 |

The seven assets in *A Shared Culture* comprise one MP3 soundtrack, two video encodings, and four caption files. Libmobi independently extracted all seven from the AZW3 with matching hashes. In Chrome 158, playback time advanced for MP4, WebM, and MP3, and Chrome loaded 56 English and 55 French WebVTT cues for either video encoding. The audit checks TTML file bytes and references. It covers file preservation and browser playback after reimport. Kindle device playback and SMIL synchronization are outside its scope. [Per-file comparison and EPUBCheck results](media-roundtrips.csv) · [Chrome playback measurements](media-playback.json)

The four narrated EPUBs contribute six audio files from their media overlays. The synchronization audit below covers those editions. Across all five rebuilt EPUBs, EPUBCheck 5.4.0 reported zero errors, with the original `epub:trigger` deprecation in *A Shared Culture*. All 342 other AZW3 exports in the 347-input run matched the previous release byte for byte. The Calibre comparison uses the settings from the complex round-trip benchmark above. [Export regression results](media-regression.csv)

```sh
pagemink convert SOURCE.epub OUTPUT.azw3
pagemink convert OUTPUT.azw3 REBUILT.epub
python3 -B bench/azw3-export/audit_media.py SOURCE.epub REBUILT.epub
```

### Synchronized narration

PageMink stores the SMIL cue files and their package associations in a versioned KF8 flow that it reads on reimport. The rebuilt EPUB reconnects the original cue order, clip times, text fragments, and local MP3 or MP4 tracks. Native Kindle playback is outside this audit. [EPUB 3.3 media overlay specification](https://www.w3.org/TR/epub-33/#sec-media-overlays)

| Four narrated EPUBs through AZW3 | PageMink | Calibre 9.20.0 |
| --- | ---: | ---: |
| Completed round trips | 4/4 | 4/4 |
| Chapters with matching cue sequences and SMIL structure | 7/7 | 0/7 |
| Cues with matching text, audio bytes, and timing | 1,137/1,137 | 0/1,137 |
| Byte-identical narration files | 6/6 | 0/6 |
| Matching package media metadata entries | 16/16 | 0/16 |
| EPUBCheck 5.4.0 passes without errors or warnings | 4/4 | 0/4 |

The corpus includes three editions of *Kusamakura* and the narrated *Moby-Dick* sample. Totals count cues and files separately for each edition. The audit resolves renamed links and metadata IDs before comparison. It checks text, audio hashes, clip time values, and nested SMIL structure. Libmobi 0.12 independently unpacked all **179** reading-order chapters in the PageMink AZW3 files. This fidelity run used a local debug build. Compared with PageMink at `3c66d23`, **343/347** AZW3 exports were byte-identical. Only the four narrated editions changed. All **710** existing Kindle inputs rebuilt to identical EPUB package members after normalizing the modification timestamp. [Per-file comparison and EPUBCheck results](narration-roundtrips.csv) · [Export regression](narration-export-regression.csv) · [Import regression](narration-import-regression.csv) · [Pinned sources](../complex/manifest.csv)

Place the four source books and the two sets of rebuilt EPUBs in separate directories with matching basenames. Use `pagemink convert INPUT OUTPUT` for both legs. For Calibre, pass `--no-inline-toc` on export and `--epub-version 3 --flow-size 0` on reimport.

```sh
python3 -B bench/kepub-export/audit_media_overlays.py --suffix .epub --semantic SOURCE_DIR PAGEMINK_DIR CALIBRE_DIR
```

## Reproduce

Restore the pinned EPUBs and build `mobitool` from the revision above. [Fidelity audit dependencies](../FIDELITY.md#reproduce)

```sh
cargo build --release --locked
python3 -B corpus/fetch.py
python3 -B bench/run.py --azw3-export --keep-outputs --out-dir bench/runs/epub-azw3
python3 -B bench/mobi-export/audit.py --extension azw3 --books-dir corpus/books \
  --outputs bench/runs/epub-azw3/outputs --mobitool /path/to/mobitool \
  > bench/runs/epub-azw3/fidelity.csv
```

Reimport the timed PageMink outputs with the current release build. Use Java 17 or later and EPUBCheck 5.4.0 to reproduce the conformance run.

```sh
pagemink_bin=target/release/pagemink
run_dir=bench/runs/epub-azw3
mkdir -p "$run_dir/reimport" "$run_dir/epubcheck"
"$pagemink_bin" batch "$run_dir/outputs/pagemink/1" --to epub --out "$run_dir/reimport"
java -cp /path/to/epubcheck.jar bench/EpubCheckBatch.java   "$run_dir/reimport" "$run_dir/epubcheck" 0 1
```
