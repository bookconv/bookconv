# EPUB page breaks in Word

PageMink turns forced CSS page breaks into editable Word paragraph and run properties. It carries a break through a section, list, or table to the next content and uses Word section starts for top-level recto and verso breaks. The stylesheet reader checks linked, embedded, and inline declarations, including static print rules, selector specificity, `!important`, and the legacy `page-break-*` forms. CSS column and region layout remain outside the export route. [CSS fragmentation](https://www.w3.org/TR/css-break-3/) · [Word section types](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.sectiontype)

| EPUB input | Source page starts | PageMink in Word | Calibre 9.20.0 in Word | Previous PageMink in Word |
| --- | ---: | ---: | ---: | ---: |
| *A Tale of Two Cities* | 51 | 51 | 48 | 0 |
| *Divine Comedy, Cary's Translation, Paradise* | 37 | 37 | 37 | 0 |
| *Children's Literature* | 20 | 20 | 4 | 0 |
| Published books total | **108** | **108** | **89** | **0** |
| Authored CSS page starts | 8 | 8 | 3 | 0 |

For the published books, the audit reads visible spine headings whose computed print CSS forces a page start in Chrome 158.0.8127.108. It matches identical normalized text to Word paragraphs with a native page-break-before setting, including style inheritance where present. The authored test also checks two cases that stay on the same page, a manual page break inside a hyperlink, and editable odd- and even-page Word section starts. PageMink matched all five. Calibre matched one. [Native Word results](results.csv) · [Gutenberg manifest](../../../corpus/manifest.csv) · [Complex corpus manifest](../../complex/manifest.csv)

Four EPUBs from the [Word import pagination audit](../../docx/pagination/) also went through EPUB → Word → EPUB. Using the same PageMink importer to read each generated Word file, PageMink export retained **15/15** printed page-boundary checks. Calibre export retained **8/15** and previous PageMink export retained **4/15**. WeasyPrint 70.0 confirmed the requested odd- and even-page starts after the round trip. [Print results](roundtrip-results.csv) · [Page parity results](parity.csv)

Microsoft Open XML SDK 3.3.0 validated all eight PageMink DOCX exports. EPUBCheck 5.4.0 reported zero errors or warnings on all eight PageMink EPUB reimports. [Validation](validation.csv)

## Reproduce locally

Restore the [Gutenberg corpus](../../../corpus/) with `pg98.epub` and `pg1007.epub`, the [complex corpus](../../complex/) with `childrens-literature.epub`, and the four validated EPUBs written by the [Word import audit](../../docx/pagination/) in `target/word-pagination-proof/pagemink`. Set `PRIOR_PAGEMINK` to a build of `d5e089e`, `OPENXML_VALIDATOR` to the validator DLL, and `EPUBCHECK_JAR` to the validator JAR. Install Chrome with Python Playwright and pypdf. The optional parity check also uses WeasyPrint.

```sh
cargo build --locked --release
bin=target/release/pagemink
proof=target/epub-word-pagination-proof
report=bench/docx-export/pagination
mkdir -p "$proof"/{pagemink,calibre,baseline,roundtrip/{pagemink,calibre,baseline}}
"$bin" convert "$report/authored.xhtml" "$proof/css-authored.epub"
for name in css-authored pg98 pg1007 childrens-literature authored fdo74566 tdf140182_extraPagebreak tdf89377_tableWithBreakBeforeParaStyle; do
  case "$name" in
    pg*) source_epub="corpus/books/$name.epub";;
    childrens-literature) source_epub="corpus/complex/epub/$name.epub";;
    css-authored) source_epub="$proof/$name.epub";;
    *) source_epub="target/word-pagination-proof/pagemink/$name.epub";;
  esac
  "$bin" convert "$source_epub" "$proof/pagemink/$name.docx"
  ebook-convert "$source_epub" "$proof/calibre/$name.docx"
  "$PRIOR_PAGEMINK" convert "$source_epub" "$proof/baseline/$name.docx"
  for tool in pagemink calibre baseline; do
    "$bin" convert "$proof/$tool/$name.docx" "$proof/roundtrip/$tool/$name.epub"
  done
  java -jar "$EPUBCHECK_JAR" "$proof/roundtrip/pagemink/$name.epub"
done
dotnet "$OPENXML_VALIDATOR" "$proof"/pagemink/*.docx
python3 -B "$report/verify.py" "$proof" corpus/books corpus/complex/epub
python3 -B bench/docx/pagination/audit.py "$proof/roundtrip"
python3 -B bench/docx/pagination/audit.py "$proof/roundtrip" --parity
```
