# PageMink benchmarks and fidelity audits

This page holds the full benchmark, content-fidelity, and verification record for PageMink. The [README](README.md#benchmarks) summarizes it. Every figure links to its method, raw results, and reproduction steps.

## v0.2.0 benchmark against Calibre

PageMink converted all **3,000** inputs across ten routes. [Method, build, and raw results](bench/release-v0.2.0/)

| Conversion | Successful, pagemink / Calibre | Matched total time, pagemink / Calibre | Calibre time ÷ pagemink time | Median peak RSS, pagemink / Calibre |
| --- | ---: | ---: | ---: | ---: |
| EPUB → legacy MOBI | 300/300 · 300/300 | 3.92 s · 230.24 s | 58.7× | 7.9 MiB · 169.6 MiB |
| EPUB → AZW3 | 300/300 · 300/300 | 2.84 s · 166.56 s | 58.6× | 6.4 MiB · 151.7 MiB |
| EPUB → TXT | 300/300 · 300/300 | 3.09 s · 129.88 s | 42.1× | 6.9 MiB · 104.2 MiB |
| Markdown → EPUB | 300/300 · 300/300 | 5.83 s · 239.57 s | 41.1× | 7.2 MiB · 175.3 MiB |
| EPUB → DOCX | 300/300 · 300/300 | 6.35 s · 250.47 s | 39.4× | 8.4 MiB · 131.1 MiB |
| EPUB → HTMLZ | 300/300 · 300/300 | 4.96 s · 154.65 s | 31.2× | 4.9 MiB · 160.5 MiB |
| AZW3 → EPUB | 300/300 · 300/300 | 6.66 s · 180.71 s | 27.1× | 10.5 MiB · 131.7 MiB |
| EPUB → Markdown | 300/300 · 300/300 | 5.33 s · 140.18 s | 26.3× | 9.8 MiB · 103.0 MiB |
| EPUB → Kobo KEPUB | 300/300 · 300/300 | 5.02 s · 122.95 s | 24.5× | 5.8 MiB · 97.8 MiB |
| MOBI → EPUB | 300/300 · 299/300 | 8.30 s · 190.85 s | 23.0× | 11.6 MiB · 148.1 MiB |

## Earlier benchmarks (0.1.0 builds)

These runs used older builds, and other work slowed the computer during some of them. The v0.2.0 table above replaces them.

Earlier PageMink builds completed all **1,200** conversion attempts across four benchmark routes. They used less total wall time and lower median peak memory than Calibre on every recorded route.

| Conversion | Successful, pagemink / Calibre | Matched total time, pagemink / Calibre | Calibre time ÷ pagemink time | Median peak RSS, pagemink / Calibre |
| --- | ---: | ---: | ---: | ---: |
| EPUB → Markdown | 300/300 · 300/300 | 8.01 s · 322.01 s | 40.2× | 6.9 MiB · 103.4 MiB |
| MOBI → EPUB | 300/300 · 299/300 | 14.24 s · 725.43 s | 51.0× | 9.8 MiB · 149.5 MiB |
| AZW3 → EPUB | 300/300 · 300/300 | 12.32 s · 691.02 s | 56.1× | 8.9 MiB · 132.4 MiB |
| Markdown → EPUB | 300/300 · 300/300 | 12.06 s · 1,219.44 s | 101.1× | 6.3 MiB · 175.3 MiB |

The harness ran release builds of pagemink 0.1.0 and Calibre 9.20.0 on an Apple M4 with macOS 27.0. It ran one conversion at a time in a fresh process, alternated tool order, and included startup and output writing in wall time. Background load varied during the Kindle and Markdown runs. The Markdown ratio reflects that loaded run. Success means a zero exit code and nonempty output. The timings compare these conversion routes on this corpus. [Method and reproduction](bench/README.md)

Calibre's default EPUB conversion hit a reproducible splitting error on Gutenberg title 22167 in legacy MOBI. pagemink converted that input successfully. The MOBI time ratio uses the 299 inputs both tools converted. [Calibre failure log](bench/kindle-performance/failures/1-pg22167-images-calibre.log)

The timed paths use pagemink's own readers and exporters. EPUB chapters are read in spine order and rendered to Markdown with local image exports. The Kindle reader decodes MOBI or KF8 records into a publication, which the EPUB writer packages directly. Calibre runs only as the comparison tool. [EPUB reader](src/epub.rs) · [Kindle reader](src/mobi/mod.rs) · [EPUB writer](src/epubwrite.rs)

[EPUB per-book results](bench/baseline/results.csv) · [Kindle per-book results](bench/kindle-performance/results.csv) · [Kindle summary](bench/kindle-performance/summary.json) · [Markdown per-book results](bench/markdown-performance/results.csv) · [Markdown run conditions](bench/markdown-performance/run.json)

A separate DOCX-to-EPUB benchmark ran five conversions per tool on each of two documents. Both finished 10/10. PageMink used **0.108 s** total wall time and **4.7 MiB** median peak RSS. Calibre used **22.762 s** and **133.4 MiB**. The 210.7× wall-time ratio describes those two files on a host with variable background load. [DOCX run and reproduction](bench/README.md#docx-to-epub) · [Raw DOCX measurements](bench/docx/results.csv)

Across two Hebrew and Arabic EPUBs, PageMink preserved the right-to-left setting on **266/266** matching Word text blocks. Calibre 9.20.0 preserved **0/266** on export. Both tools restored the paragraph setting when importing the same PageMink DOCX files. On an authored fixture, PageMink also restored **4/4** inline direction scopes and **1/1** override, compared with **0/4** and **0/1** for Calibre. [Word reading direction audit](bench/docx-export/reading-direction/)

In a four-document Word-to-EPUB print audit, PageMink matched **15/15** page-boundary checks in Chrome, compared with **13/15** for Calibre 9.20.0. PageMink kept a continuous section on the same page and started a new-page section with its table on the next page. All four PageMink outputs passed EPUBCheck. [Word pagination audit](bench/docx/pagination/)

On three published EPUBs, PageMink preserved **108/108** CSS-forced heading starts as native Word page breaks. Calibre 9.20.0 preserved **89/108**. On four separate EPUB → Word → EPUB round trips using a shared Word importer, PageMink’s exports passed **15/15** print checks and Calibre’s passed **8/15**. [EPUB-to-Word pagination audit](bench/docx-export/pagination/)

On a DOCX fixture with nine Word equations, PageMink preserved **9/9** as native MathML with matching expression structure and tokens. All nine rendered in Chrome and the EPUB passed EPUBCheck with zero errors or warnings. Calibre 9.20.0 preserved **0/9**. [Word equation fidelity audit](bench/docx/equations/)

On ten FB2 inputs, PageMink and Calibre each completed **30/30** conversions. PageMink took **0.949 s** total and used **7.2 MiB** median peak RSS. Calibre took **95.250 s** and used **171.4 MiB**. The **100.3×** wall-time ratio covers eight Gutenberg books derived from the pinned EPUB corpus and two encodings of the authored fixture. All ten PageMink EPUBs passed EPUBCheck with zero errors and warnings. [FictionBook benchmark](bench/README.md#fictionbook-to-epub) · [Fidelity and EPUBCheck results](bench/fb2/CONFORMANCE.md)

On nine HTMLZ inputs, both tools completed **27/27** conversions. PageMink took **1.093 s** total and used **10.8 MiB** median peak RSS. Calibre took **86.615 s** and used **131.2 MiB**. The **79.2×** ratio covers eight Gutenberg books and one authored book with linked chapters. All nine PageMink outputs passed EPUBCheck with zero errors and warnings. [HTMLZ benchmark](bench/README.md#htmlz-to-epub) · [Fidelity and EPUBCheck results](bench/html/CONFORMANCE.md)

On an authored local stylesheet fixture converted from HTML and HTMLZ, PageMink matched **42/42** browser style checks across print and two screen widths. Calibre 9.20.0 matched **14/42**. PageMink preserved nested imports, conditional rules, cascade layers, and the background image from the imported stylesheet. [CSS import fidelity audit](bench/html/imports/)

On an authored inline SVG fixture converted from HTML and HTMLZ, PageMink matched **4/4** rendered drawings pixel for pixel in Chrome. Calibre 9.20.0 retained all four SVGs and their text, and matched **0/4** rendered drawings. Both PageMink outputs passed EPUBCheck with zero errors or warnings. [Inline SVG fidelity audit](bench/html/vector/#inline-svg-drawings)

On nine CBZ inputs, both tools completed **27/27** conversions. PageMink took **0.355 s** total and used **4.3 MiB** median peak RSS. Calibre took **17.927 s** and used **105.1 MiB** with image processing disabled. PageMink was **50.5× faster** on this run. Both preserved all **861** page images byte for byte in order. PageMink produced fixed-layout EPUBs, and EPUBCheck reported zero errors and warnings across all nine outputs. [CBZ benchmark and reproduction](bench/README.md#cbz-to-epub) · [Per-file fidelity](bench/cbz/artwork.csv) · [EPUBCheck results for both tools](bench/cbz/epubcheck.csv)

Both tools completed **36/36** conversions on each plain-text route across 12 Project Gutenberg titles. PageMink took **1.107 s** for TXT → EPUB and **0.647 s** for EPUB → TXT, including process startup. Calibre took **104.660 s** and **55.950 s** on the same inputs, giving **94.5×** and **86.5×** wall-time ratios. PageMink preserved every nonblank source line on import, and all 12 EPUBs passed EPUBCheck. [Plain-text benchmark and fidelity results](bench/README.md#plain-text-and-epub)

In the full 300-book EPUB-to-TXT audit, PageMink preserved all **21,293,104 normalized source words** after fixing illustrated drop caps. In that earlier run, Calibre retained more five-word sequences than PageMink’s default export, which includes image descriptions. [Full EPUB-to-TXT fidelity audit](bench/README.md#epub-to-txt-drop-caps)

With image descriptions omitted, PageMink matched the complete normalized body-text sequence in **300/300 EPUBs**. Calibre matched **295/300** with its plain-text export settings. Both tools completed all 300 attempts. PageMink took **3.078 s** and used **6.4 MiB** median peak RSS. Calibre took **131.362 s** and used **104.6 MiB**, a **42.7×** wall-time ratio. [Body-text audit](bench/README.md#epub-to-txt-body-text)

On **300 EPUB → HTMLZ** conversions, both tools finished every input. PageMink took **5.458 s** versus **167.438 s** for Calibre and used **4.5 MiB** versus **160.5 MiB** median peak memory. PageMink was **30.7× faster** on this corpus and kept all 7,138 local manifest files byte for byte. [HTMLZ export benchmark and fidelity audit](bench/README.md#epub-to-htmlz)

On **300 EPUB → legacy MOBI** conversions, both tools finished every input. PageMink took **3.830 s** versus Calibre’s **217.829 s** and used **7.3 MiB** versus **169.6 MiB** median peak memory. It was **56.9× faster** and matched the source word sequence and native contents hierarchy in **300/300** books. Calibre matched **289/300** word sequences and **83/300** native contents hierarchies. [MOBI export benchmark and fidelity audit](bench/mobi-export/)

On **300 EPUB → AZW3** conversions, both tools finished every input. PageMink took **3.035 s** versus Calibre’s **159.029 s**, or **52.4× faster**, and used **5.9 MiB** versus **151.7 MiB** median peak memory. Both preserved the exact normalized word sequence in all 300 books. PageMink preserved the native contents hierarchy in **300/300** books and **2,535/2,535** source images byte for byte. Calibre matched **295/300** hierarchies and **2,534/2,535** images. All 300 PageMink AZW3 files reimported as EPUB and passed EPUBCheck 5.4.0 without errors or warnings. [AZW3 benchmark and fidelity audit](bench/azw3-export/)

On four font-bearing editions of *The Waste Land*, PageMink preserved **12/12** embedded font faces through EPUB → AZW3, including WOFF 1, WOFF2, and IDPF-obfuscated fonts. Calibre 9.20.0 preserved **6/12**. All four PageMink AZW3 editions reimported as EPUB and passed EPUBCheck with zero errors or warnings. [AZW3 font fidelity audit](bench/azw3-export/#woff-and-obfuscated-fonts)

On four WOFF2 derivatives of two published EPUBs, PageMink preserved **18/18** font faces in AZW3 and in the rebuilt EPUBs. Calibre 9.20.0 preserved **0/18**. Chromium matched all **10** sampled source font selections in PageMink's reimports. [WOFF2 comparison](bench/azw3-export/#woff2-fonts)

On two EPUBs with images listed directly in the spine, PageMink completed **4/4** MOBI and AZW3 exports. Calibre 9.20.0 completed **0/4**. Both PageMink routes preserved all **22/22** images byte for byte in spine order, along with all **22/22** print-page links. All four EPUB reimports passed EPUBCheck without errors or warnings. [Raster-spine audit](bench/mobi-export/#images-listed-directly-in-the-epub-spine)

On two EPUBs with WebP artwork, PageMink matched the source pixels and all animation frames in **17/17 AZW3** and **15/17 legacy MOBI** placements after converting back to EPUB. Calibre 9.20.0 matched **8/17** and **0/17**, respectively. The two legacy MOBI gaps were CSS backgrounds. All four PageMink reimports passed EPUBCheck without errors or warnings. [Kindle WebP artwork audit](bench/kindle-webp/)

On ten right-to-left EPUBs, PageMink preserved page-turn direction in **10/10 legacy MOBI** and **10/10 AZW3** files, including all 20 EPUB round trips. Calibre 9.20.0 preserved the native setting in **0/9** legacy MOBI and **9/9** AZW3 exports, and one input failed on both Calibre routes. [Kindle page progression audit](bench/complex/README.md#kindle-page-progression)

Through EPUB → AZW3 → EPUB, PageMink preserved **32/32** web links that depend on the source document’s base URL. Calibre 9.20.0 preserved **0/32** of those destinations. Both tools preserved all four valid fonts in a second sample. EPUBCheck 5.4.0 passed both PageMink outputs and one of the two Calibre outputs. [AZW3 links and fonts audit](bench/azw3-export/#relative-web-links-and-invalid-font-sources)

Across **47 complex EPUB → AZW3 → EPUB** attempts, PageMink completed **47/47** and Calibre completed **43/47**. EPUBCheck found zero errors in **47/47** PageMink outputs and **8/43** Calibre outputs. All **13/13** SVG-spine pages in *Sous le Vent* matched the source EPUB pixel for pixel in Chrome. Calibre returned an empty-spine error for that book. [Complex AZW3 round-trip benchmark](bench/azw3-export/#complex-azw3-round-trips)

On five multimedia EPUBs, PageMink preserved **13/13** audio, video, and caption files byte for byte through AZW3. Calibre 9.20.0 preserved **0/13**. In *A Shared Culture*, PageMink restored **15/15** playback and caption references, and Chrome played both video formats and the soundtrack from the rebuilt EPUB. [AZW3 multimedia benchmark](bench/azw3-export/#audio-video-and-captions)

On four narrated EPUBs round-tripped through AZW3, PageMink preserved **1,137/1,137** synchronized text and audio cues across **7/7** chapters. Calibre 9.20.0 preserved **0/1,137** cues. All four PageMink reimports passed EPUBCheck 5.4.0 without errors or warnings. [AZW3 narration benchmark](bench/azw3-export/#synchronized-narration)

In the timing run of **300 EPUB → DOCX** conversions, both tools finished every input. PageMink took **6.772 s** versus Calibre’s **304.853 s**, or **45.0× faster**, and used **6.8 MiB** versus **131.5 MiB** median peak memory. The current PageMink export preserves **2,534/2,535** source images byte for byte, compared with **2,533/2,535** for Calibre. PageMink matched the normalized source word sequence in all 300 documents, and Microsoft’s Open XML SDK reported zero errors. PageMink also preserved all **22/22** pages in two JPEG-spine EPUBs that Calibre could not convert. [DOCX export benchmark and fidelity audit](bench/docx-export/)

On an authored DOCX with embedded fonts, PageMink preserved all **7/7** eligible faces byte for byte. Calibre 9.20.0 preserved **5/7**. Chromium selected the intended embedded faces in **12/12** PageMink passages and **6/12** Calibre passages. [DOCX embedded-font audit](bench/docx/embedded-fonts/)

PageMink and Calibre both preserved **1,342/1,342** uppercase and small-caps word occurrences as editable Word formatting across three EPUBs. On authored cases with inherited and reset formatting, PageMink matched **13/13** across EPUB → DOCX and DOCX → EPUB. Calibre 9.20.0 matched **11/13**. [Capitalization comparison](bench/docx-export/capitalization/)

On **300 EPUB → Kobo KEPUB** conversions, all three tools finished every input. PageMink took **6.102 s** and **5.5 MiB** median peak memory, compared with Calibre’s direct Kobo transfer at **163.341 s** and **97.6 MiB**. PageMink was **26.8× faster** on the direct comparison and **46.9× faster** than Calibre’s full conversion. PageMink’s EPUBCheck results matched the source books with **zero new errors**. [KEPUB benchmark and fidelity audit](bench/kepub-export/)

On **10 fixed-layout EPUBs**, PageMink converted every book, preserved all **96** fixed pages byte for byte, and matched all 96 source renders in Chromium. Calibre’s direct Kobo route converted **9/10** and matched **79 of 83** paired pages. PageMink was **49.0× faster** across 27 paired attempts and introduced zero EPUBCheck errors. [Fixed-layout benchmark, Calibre failures, and reproducible results](bench/kepub-export/#fixed-layout-comparison)

On **four narrated EPUBs**, PageMink and Calibre’s direct Kobo route preserved all **1,137** chapter-linked narration cues, including audio bytes and clip offsets. Calibre’s full conversion removed the narration. PageMink was **16.3× faster** than the direct route across 12 paired attempts, and all four PageMink outputs passed EPUBCheck with zero errors. [Narration comparison, validation, and timings](bench/kepub-export/#synchronized-narration-comparison)

On **110 complex Kindle inputs → EPUB**, PageMink completed all conversions. Calibre completed **106/110** with its default EPUB 2 settings. Across the successful pairs, Calibre took **42.4× as long on AZW3**, **42.5× on legacy MOBI**, and **33.8× on MOBI + KF8**. Median peak memory was **10.6–11.1 MiB** for PageMink and **131.9–138.0 MiB** for Calibre. [Complex Kindle benchmark and per-file results](bench/complex/README.md#current-kindle-comparison-against-calibre)

With Calibre explicitly configured to write **EPUB 3** on the same complex Kindle corpus, its total time was **19.5× to 26.3×** PageMink’s across the successful pairs. EPUBCheck found zero errors in **106/110** PageMink outputs and **32/106** Calibre outputs. Calibre converted all four failed JLREQ editions in a separate retry with size-based splitting disabled. [EPUB 3 comparison](bench/complex/README.md#calibre-epub-3-comparison)

## Content fidelity

Across six KF8 editions, PageMink restored **524/524 page navigation links** with the original labels, order, and resolving targets. Calibre 9.20.0 completed the same EPUB 3 conversions and emitted no page list. [Kindle page navigation benchmark](bench/complex/README.md#kindle-page-navigation)

Across three KindleGen fixtures and their standalone MOBI and AZW3 editions, PageMink recovered **9/9 links** from binary page maps. Calibre 9.20.0 converted all nine inputs and emitted **0/9**. EPUBCheck 5.4.0 reported zero errors and warnings on all nine PageMink outputs. [Kindle binary page map benchmark](bench/complex/README.md#kindle-binary-page-maps)

On **73 EPUB → AZW3** conversions with source page lists, PageMink wrote **15,691/15,691** print-page labels and destinations into binary PAGE records. Calibre 9.20.0 converted all 73 inputs and wrote **0** PAGE records. All 73 PageMink files retained the ordered, resolving page links through an EPUB round trip. Legacy MOBI export preserved the same **15,691/15,691** page entries across those books. Calibre emitted zero embedded PAGE records on that route as well. [AZW3 print-page benchmark](bench/azw3-export/#print-page-navigation) · [Legacy MOBI print-page benchmark](bench/mobi-export/#print-page-navigation)

On the EPUBs both tools converted in the list-marker audit, PageMink matched **7,901/7,901** Roman, alphabetic, and intentionally unmarked list items against the source. Calibre 9.20.0 matched **6,600/7,901**. PageMink also converted the EPUB 3 specification, where Calibre exited with an error. [DOCX list numbering benchmark](bench/docx-export/#list-numbering)

On nine EPUBs with typed notes, PageMink preserved **300/300** native Word note references with matching text, type, and marker. Calibre 9.20.0 matched **32/300**. All nine PageMink documents passed Microsoft Open XML SDK validation with zero errors. [DOCX notes comparison](bench/docx-export/#native-footnotes-and-endnotes)

PageMink exported **10,281/10,281** equations in *A First Course in Linear Algebra* as editable Word equations with matching mathematical characters, structure counts, and placement. Calibre 9.20.0 preserved **0/10,281** as native equations. On a seven-equation fixture, PageMink matched **7/7** and Calibre preserved **0/7**. Both PageMink DOCX files passed Microsoft Open XML SDK validation. [Word equation export audit](bench/docx-export/equations/)

PageMink preserved **9,605/9,605** ruby base-and-reading pairs across five EPUBs, both as editable Word phonetic guides and after conversion back to EPUB. Calibre 9.20.0 produced **0/9,605** native guides on export and restored **0/9,605** when importing PageMink’s DOCX files. All five PageMink DOCX files and rebuilt EPUBs passed validation. [Word pronunciation guide audit](bench/docx-export/ruby/)

PageMink preserved all **12/12** inline illustrations in *Sous le Vent* as native Word SVG drawings. Calibre 9.20.0 output **0/12** native SVG drawings. PageMink also converted all **19/19** pages across two SVG-spine books that Calibre reported as having an empty spine. [Word SVG export audit](bench/docx-export/vector/)

PageMink matched the source verse indentation in **4/4 published EPUB samples** through EPUB → Markdown → EPUB. The previous PageMink build and Calibre 9.20.0 each matched **0/4** sampled offsets. An authored fixture verified that four leading spaces after a verse line break survived the round trip. [Verse layout audit](bench/complex/README.md#verse-indentation-through-markdown)

PageMink preserved **12/12 inline SVG illustrations** and **17/17 SVG text elements** through EPUB → Markdown → EPUB in the fixed-layout sample. Calibre 9.20.0 retained no SVG figures on the same route. Omitting unused font faces cut the rebuilt PageMink EPUB by **60.4%** with identical rendered pixels across all 12 illustrations. [Inline SVG fidelity audit](bench/complex/README.md#inline-svg-artwork-through-markdown) · [Font embedding benchmark](bench/complex/README.md#inline-svg-font-embedding)

Across four editions of *The Waste Land*, PageMink preserved **12/12 embedded body fonts** through EPUB → Markdown → EPUB. Calibre 9.20.0 preserved **0/12**. Chromium matched the source’s regular, bold, and italic fonts at all 12 checked text samples. [Markdown body font comparison](bench/complex/markdown-fonts/)

PageMink matched the source typeface at **6/6 heading and code samples** across three published EPUBs after EPUB → Markdown → EPUB. Calibre 9.20.0 matched **0/6**. PageMink also passed **7/7** authored cases, including two chapters that define the same font family differently. All eight PageMink outputs across the first and second passes validated cleanly with EPUBCheck 5.4.0. [Per-element font audit](bench/complex/markdown-inline-fonts/)

On an authored EPUB with CSS font shorthand, PageMink matched **13/13** source font selections through Markdown, including weight and stretch resets. Calibre 9.20.0 matched **1/13** on the same route. [Font shorthand comparison](bench/complex/markdown-inline-fonts/#font-shorthand)

On an authored EPUB with different screen and print fonts, PageMink matched **22/22** font selections across both media types through Markdown. Calibre 9.20.0 matched **3/22**. [Screen and print font audit](bench/complex/markdown-inline-fonts/#screen-and-print-typefaces)

PageMink and Calibre both passed all **23 static visibility cases** in a browser-checked EPUB → Markdown fixture. PageMink also preserved the linked on-demand note. The Calibre export omitted its text and target. [Visibility audit](bench/complex/README.md#hidden-text-and-linked-notes-through-markdown)

PageMink preserved **97/97 definition lists** through EPUB → Markdown → EPUB. Calibre 9.20.0 preserved **0/97** on the same 12 books with its definition-list import extension enabled. [Definition-list fidelity audit](bench/complex/README.md#definition-lists-through-markdown)

PageMink preserved **10,281/10,281 MathML equations** and **9,605/9,605 ruby annotations** through EPUB → Markdown → EPUB. Calibre 9.20.0 preserved zero matching structures of either kind on the same six books. All 347 PageMink outputs in the wider run passed EPUBCheck without errors or warnings. [MathML and ruby audit](bench/complex/README.md#mathml-and-ruby-through-markdown)

PageMink preserved the grid of **144/144 tables with merged cells** across 347 EPUB → Markdown → EPUB round trips. All 347 outputs passed EPUBCheck with zero errors and warnings. On the 47-book complex corpus, Calibre completed 43 Markdown round trips and retained **0/33** grids with merged cells. [Table fidelity audit](bench/complex/README.md#tables-through-markdown)

PageMink restores both branches of the legacy KF8 content switch in the two Hefty Water editions. Both outputs match the source chapter’s normalized text order and are free of EPUBCheck errors. [KF8 switch fidelity](bench/complex/README.md#kf8-switches-and-the-hefty-water-sample)

All **110 complex Kindle → EPUB conversions** passed EPUBCheck with zero errors after repairing four KF8 editions. Calibre 9.20.0 reported errors in each of those four editions with EPUB 3 and size-based splitting disabled. All **600** pinned Gutenberg Kindle outputs also passed with zero errors or warnings. [Kindle conformance audit](bench/complex/README.md#kf8-source-conformance-repairs)

After repairing legacy MOBI markup, **73/73 EPUB → MOBI → EPUB round trips** passed EPUBCheck with zero errors or warnings, up from 50/73. Calibre 9.20.0 produced 21/73 clean EPUBs from the same MOBI files. PageMink preserved the labels, order, and resolving targets of all **15,691** print-page links. [Legacy MOBI reimport audit](bench/mobi-export/#legacy-mobi-reimport-conformance)

Across **47 complex EPUB → Markdown → EPUB** round trips, PageMink preserved all **128 illustrated table grids** and **247 in-table image references**. Calibre’s Markdown round trip preserved none across the 43 paired inputs, which contain all 128 grids. All 47 rebuilt PageMink EPUBs passed EPUBCheck with zero errors or warnings. [Illustrated table fidelity audit](bench/complex/README.md#illustrated-tables-through-markdown)

PageMink preserved **10/10** right-to-left EPUB spine settings through Markdown. Calibre preserved **0/9** on its successful conversions. Chromium confirmed the original text direction for **255/255** paired Hebrew and Arabic blocks from PageMink and **0/255** from Calibre. [Reading-direction benchmark](bench/complex/README.md#reading-direction-through-markdown)

On **five Japanese EPUBs** rebuilt through Markdown, PageMink preserved the source’s vertical writing mode in **1,971/1,971** paired Chromium text blocks and kept **61/61** upright inline groups. Calibre matched **0** on both measures. All five PageMink outputs passed EPUBCheck with zero errors or warnings. [Vertical-writing benchmark](bench/complex/README.md#vertical-japanese-through-markdown)

Through EPUB → Markdown → EPUB, PageMink retained **454/454 ordered print-page links with resolving targets** and **396/396 semantic page-break markers** across the nine complex books both converters completed. Calibre 9.20.0 retained **0** on both measures. PageMink also retained **15,422/15,422** ordered page links across 69 Gutenberg books. On the Georgia CFI sample, PageMink preserved all **7/7** exact character offsets. Calibre preserved **0/7**. [Print-page navigation benchmark](bench/complex/README.md#print-page-navigation-through-markdown) · [Character-offset benchmark](bench/complex/README.md#character-offset-page-links-through-markdown)

The complex-layout audit produced clean EPUBCheck results on **47/47** EPUB → Markdown → EPUB round trips. Chromium matched every pixel in three SVG page comparisons, including a page with embedded regular and italic fonts. [Complex-layout audit](bench/complex/README.md#current-integration)

For the authored SVG fixture, PageMink kept both vector illustrations byte for byte through HTML and HTMLZ import. Both converters matched the original rendered pixels in Chromium and WebKit. PageMink passed EPUBCheck on both inputs. [SVG fidelity and conformance](bench/html/vector/)

The release audit converted all 900 pinned inputs and retained **100% of normalized text tokens and five-token phrases in every output**. EPUBCheck 5.4.0 reported **zero errors or warnings across all 600 Kindle-to-EPUB outputs**. [Content fidelity results](bench/FIDELITY.md#release-candidate-audit) · [Per-file conformance results](bench/KINDLE.md#release-candidate-conformance-audit)

The release preserved **2,534 of 2,535** EPUB source images byte for byte and every reference image in the legacy MOBI corpus. The AZW3 byte-for-byte image rate was **90.43%** across all 300 inputs. SVG cover wrappers account for the difference. [Image retention and method](bench/FIDELITY.md#release-candidate-audit)

A separate release audit converted 300 Markdown manuscripts to EPUB. EPUBCheck reported zero errors or warnings, and all 26,185 chapter fragment links resolved. [Markdown roundtrip results](bench/markdown-roundtrip/CONFORMANCE.md#release-candidate-audit)

The [audit of the timed builds](bench/FIDELITY.md#performance-build-baseline) found 99.98% EPUB text token retention and 100% text token retention on matched Kindle conversions. The measurements cover normalized text and image bytes. Page layout and visual similarity are outside their scope.

After integrating the Kindle reader changes, all 600 corpus outputs again passed EPUBCheck 5.4.0 without warnings. The audit found **1,820 legacy MOBI body links** and **30 contents links** now pointing to the next page. Across both editions, all reading-order body text matched after whitespace normalization, all packaged assets matched byte for byte, and every internal content or contents link resolved. [Kindle integration audit](bench/KINDLE.md#kindle-reader-integration)

## What has been verified

| Work | Evidence |
| --- | --- |
| Reproducible corpus | 300 Project Gutenberg titles across eight languages. The benchmark pins 300 EPUBs, 300 legacy MOBIs, and 300 standalone AZW3s by byte count and SHA-256. [Corpus and restore instructions](corpus/README.md) · [Kindle input checksums](bench/kindle-baseline/inputs.csv) |
| EPUB conformance | Official EPUBCheck 5.4.0 found zero errors and zero warnings in all 600 Kindle-to-EPUB outputs from the release candidate. [Conformance results](bench/KINDLE.md#release-candidate-conformance-audit) |
| Nested tables of contents | EPUB navigation and NCX match the hierarchy in the original EPUB carried by a KindleGen fixture. NCX links resolve to existing chapters and anchors. [Fixture verification](tests/KINDLE.md) |
| HUFF/CDIC | The XHTML bodies from a real compressed MOBI fixture match those from its uncompressed counterpart byte for byte. [Fixture verification](tests/KINDLE.md) |
| MOBI/KF8 combo files | The combo fixture's XHTML matches the standalone KF8 rendition. Both split renditions preserve the original navigation hierarchy. [Fixture verification](tests/KINDLE.md) |
| Embedded fonts | A font extracted from a DRM-free AZW3 matches libmobi's decoded bytes. The EPUB manifest identifies the font and the stylesheet references the packaged file. [Fixture verification](tests/KINDLE.md) |
| Embedded bitmap artwork | The real libmobi fixture retains all decoded pixels as PNG and passes EPUBCheck. The Calibre 9.20.0 output on the same fixture requires a fallback for its BMP. [Artwork and conformance audit](bench/KINDLE.md#embedded-bitmap-artwork) |

The Gutenberg Kindle corpus uses PalmDOC. The separate libmobi fixtures exercise HUFF/CDIC, combo packaging, nested navigation, and embedded fonts.

