# Word page breaks in EPUB

PageMink preserves manual Word page breaks, paragraph and list starts on new pages, inherited paragraph settings, and page-start settings on table rows. It carries next-, odd-, and even-page section starts into the EPUB’s pagination rules. It keeps continuous sections in the same flow and ignores Word’s cached automatic page breaks. The Word settings become CSS break rules in the resulting EPUB. [Word paragraph breaks](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.pagebreakbefore) · [Word section breaks](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.sectiontype) · [CSS fragmentation](https://www.w3.org/TR/css-break/)

| Input | PageMink | Calibre 9.20.0 | Previous PageMink |
| --- | ---: | ---: | ---: |
| Authored pagination fixture | 12/12 | 10/12 | 4/12 |
| Three LibreOffice Writer fixtures | 3/3 | 3/3 | 0/3 |
| Total | **15/15** | **13/15** | **4/15** |

The audit printed each linear EPUB spine document with Chrome 158.0.8127.108. It extracted text from the resulting PDFs and checked whether each pair of markers was on the same page or consecutive pages. Calibre moved a continuous section to a new page and left a table at the start of a new-page section on the preceding page. Both tools matched the three upstream specimens, including the case where an adjacent manual break and section break share a single boundary. [Chrome print results](results.csv) · [LibreOffice regression fixtures](https://github.com/LibreOffice/core/tree/f17cd967a6e9b6af848d8e75e63f0446a9b99d61/sw/qa/extras/ooxmlexport/data) · [Adjacent breaks regression](https://mail-archive.com/libreoffice%40lists.freedesktop.org/msg282206.html)

The Chrome audit measures page separation. A second render of PageMink’s authored EPUB with WeasyPrint 70.0 verified that the odd-page section started on page 9 with a blank page 8, and the even-page section started on page 10. Reader support for CSS pagination determines how these rules appear in reading apps. [Page parity results](parity.csv)

Open XML SDK 3.3.0 reported zero errors for the authored DOCX package. All four PageMink EPUBs passed EPUBCheck 5.4.0 with zero errors or warnings. [EPUBCheck results](validation.csv)

## Reproduce locally

Set `PRIOR_PAGEMINK` to a build of `bc6c894`, `OPENXML_VALIDATOR` to the locally built [Open XML SDK validator DLL](../../docx-export/README.md#reproduce), and `EPUBCHECK_JAR` to the validator JAR. Install Chrome and Python with Playwright and pypdf. The optional parity run uses WeasyPrint and its system libraries.

```sh
cargo build --locked --release
proof=target/word-pagination-proof
report=bench/docx/pagination
mkdir -p "$proof"/{source,pagemink,calibre,baseline}
base=https://raw.githubusercontent.com/LibreOffice/core/f17cd967a6e9b6af848d8e75e63f0446a9b99d61/sw/qa/extras/ooxmlexport/data
while read -r hash name; do
  curl -fLsS "$base/$name" -o "$proof/source/$name"
done < "$report/sources.sha256"
(cd "$proof/source" && shasum -a 256 -c "../../../$report/sources.sha256")
python3 "$report/make_fixture.py" "$proof/source/authored.docx"
dotnet "$OPENXML_VALIDATOR" "$proof/source/authored.docx"
for file in "$proof"/source/*.docx; do
  name=$(basename "$file" .docx)
  target/release/pagemink convert "$file" "$proof/pagemink/$name.epub"
  ebook-convert "$file" "$proof/calibre/$name.epub" --epub-version 3
  "$PRIOR_PAGEMINK" convert "$file" "$proof/baseline/$name.epub"
  java -jar "$EPUBCHECK_JAR" "$proof/pagemink/$name.epub"
done
python3 -B "$report/audit.py" "$proof"
python3 -B "$report/audit.py" "$proof" --parity
```
