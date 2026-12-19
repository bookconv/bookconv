# Changelog

## 0.2.0

### Renamed

- The project is now **PageMink** (formerly bookconv). The command is `pagemink`, and the markers written into Markdown and EPUB output use the new name, so Markdown exported by 0.1.0 should be re-exported before converting it back.

### New formats

- **Output:** AZW3, legacy MOBI, DOCX, Kobo KEPUB, HTMLZ, and TXT from EPUB.
- **Input:** DOCX, FictionBook 2, HTML and HTMLZ, CBZ, and TXT to EPUB.

### Better conversions

- Markdown round trips keep print pages, MathML, ruby, definition lists, verse, tables, right-to-left and vertical text, and embedded fonts.
- Kindle books keep print-page navigation, fonts, audio, video, and captions. Links, contents, and damaged markup are handled more reliably.
- Pictures exported to Markdown are kept when their names differ only by case, and their links work when the book's file name has spaces, brackets, `%`, or `#`.

- Footnotes and endnotes in EPUB become Markdown footnotes and come back as EPUB notes that readers can show in place.
- Markdown headings make a nested table of contents.
- Bold and italics set by a stylesheet are kept in Markdown and DOCX.
- The language of a chapter, paragraph, or phrase is kept in Markdown, DOCX, and HTMLZ, so Japanese, Arabic, Urdu, and other text keeps its fonts and reading direction.
- HTML and HTMLZ books keep their equations.

### Checks and reports

- `pagemink check` finds missing or damaged pictures, missing files, broken links, and invalid pages in EPUB files.
- `pagemink convert --report` lists what the conversion kept and lost. Both commands can print JSON.

### Safer batches

- `batch --out` now repeats the source folder structure. Version 0.1.0 put every result in one folder.
- Books with the same name no longer overwrite each other. Two formats of one book are both converted.
- A damaged book is reported and the rest of the batch continues.
- A failed conversion leaves an existing output file unchanged.

### Web app

- A new web app in `web/` converts books inside the browser. Books are not uploaded and no account is needed. It can also check a book and show what a conversion kept.
- Optional sign-in by email code syncs the saved library between devices, for a site set up with its own Supabase project. The server limits abuse of sign-ups, emails, and storage. People can delete their account and its files.
- It replaces the browser interface bundled with version 0.1.0. The command-line program needs no Node.js.
