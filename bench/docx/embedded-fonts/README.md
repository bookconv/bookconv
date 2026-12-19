# DOCX embedded fonts

A Word fixture uses seven eligible TrueType and OpenType faces across three families. It exercises font choices set directly on runs and inherited from document defaults, paragraph styles, and character styles. The passages cover bold and italic faces, mixed ASCII and high-ANSI text, East Asian characters, and complex-script overrides. FontTools generates original test outlines. Chromium 158 identifies the faces it actually used by their PostScript names.

| Measure | PageMink | Calibre 9.20.0 | PageMink at `406a4a9` |
|---|---:|---:|---:|
| Eligible face files preserved byte for byte | 7/7 | 5/7 | 0/7 |
| Passages rendered with all intended embedded faces | 12/12 | 6/12 | 0/12 |
| Control faces with restricted, bitmap-only, or preview-and-print flags copied as outlines | 0/3 | 3/3 | 0/3 |

Open XML SDK 3.3.0 accepted the source DOCX. EPUBCheck 5.4.0 reported zero errors or warnings in both converters' EPUBs. A damaged copy has one missing font relationship target and one font entry with the wrong key. PageMink still preserved its text and the valid faces, and the rebuilt EPUB passed EPUBCheck with zero errors or warnings. Calibre stopped at the missing font part. [Per-face and per-passage results](results.csv) · [Validation and conversion results](validation.csv)

The import keeps standalone TrueType and CFF OpenType font files marked for installable or editable embedding. It follows explicit font choices in the four Word run slots. Font collections, theme resolution, and language-specific variations of Word’s East Asian font selection remain outside the verified scope. [Word font parts](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/ea097c57-5794-4624-b08e-017b47051b1d) · [Word run font selection](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/aef3c9a6-5d6c-434b-90b7-85e761fd8e62) · [OpenType embedding flags](https://learn.microsoft.com/en-us/typography/opentype/spec/os2#fstype)

The 47 complex EPUB sources were exported to DOCX with the prior build, then each DOCX was imported by both builds. Both builds converted **46/47** DOCX files. All 46 EPUB packages matched member by member after normalizing the publication modification timestamp. The DOCX made from the *Mahābhārata* exceeded the 32 MiB limit on the main Word XML part in both builds. [Corpus results](corpus.csv) · [Pinned sources](../../complex/manifest.csv)

## Reproduce locally

Set `pagemink` and `prior` to absolute paths to the current and prior binaries. Run from the repository root with Calibre, Chrome, FontTools, and Playwright installed. Set `validator` to the [Open XML SDK validator](../../docx-export/openxml/) build and `epubcheck_jar` to EPUBCheck 5.4.0.

```sh
run_dir=target/proof-docx-fonts
audit=bench/docx/embedded-fonts/audit.py
python3 -B "$audit" fixture "$run_dir"
"$pagemink" convert "$run_dir/embedded.docx" "$run_dir/pagemink.epub"
"$pagemink" convert "$run_dir/damaged.docx" "$run_dir/damaged.epub"
"$prior" convert "$run_dir/embedded.docx" "$run_dir/prior.epub"
ebook-convert "$run_dir/embedded.docx" "$run_dir/calibre.epub" --epub-version 3 --flow-size 0
python3 -B "$audit" report "$run_dir" > "$run_dir/results.csv"
dotnet "$validator" --office2010 "$run_dir/embedded.docx"
for name in pagemink damaged calibre; do
  java -jar "$epubcheck_jar" "$run_dir/$name.epub"
done
python3 -B "$audit" regression corpus/complex/epub "$pagemink" "$prior" > "$run_dir/corpus.csv"
```
