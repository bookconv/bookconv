# bookconv web UI

A local browser interface for Bookconv. The server uses Node built-ins and listens on `127.0.0.1`.

## Run from a release

Install Node.js 24 or later. Open a terminal in the extracted Bookconv release folder and start the local server.

```sh
node web/server.mjs
```

Open the address printed in the terminal, usually `http://127.0.0.1:4173/`. Keep the terminal open while converting. Use the CLI to package local images referenced by a Markdown manuscript.

The current source build converts FictionBook 2 books (`.fb2` and `.fb2.zip`) to EPUB. Each ZIP must contain one FB2 book. It also converts a standalone HTML file or an HTMLZ bundle to EPUB. Package linked chapters and images in HTMLZ for browser uploads. The source build also converts Comic Book ZIP (.cbz) to fixed-layout EPUB. The current source build also offers TXT import and download of EPUBs as plain UTF-8 text, HTMLZ, DRM-free legacy MOBI, standalone AZW3, editable DOCX, or Kobo KEPUB (.kepub.epub). Upload KEPUB to use the same six export formats as EPUB. Extract an HTMLZ archive and open `index.html` to browse the chapters. Select **TXT** for an EPUB and clear **Include image descriptions** to export body text and captions without image alternative text.

See the [development guide](../DEVELOPMENT.md#browser-development) for source builds and web tests.

## Settings (environment variables)

| Variable | Default | Meaning |
| --- | --- | --- |
| `PORT` | `4173` | Port to listen on (`0` picks a free one) |
| `BOOKCONV_BIN` | Binary beside the `web` directory, then `target/release` in a source checkout | Path to the converter binary |
| `BOOKCONV_MAX_BYTES` | `314572800` (300 MB) | Upload size limit |
| `BOOKCONV_TIMEOUT_MS` | `60000` | Time limit for one conversion |

## API

- `GET /api/health` returns `{"ok": true, "version": "0.2.0"}`.
- `POST /api/info?name=<file name>` with the raw file as the body returns the book's metadata and the formats it can be converted to.
- `POST /api/convert?name=<file name>&to=epub|md|txt|htmlz[&title=&author=&lang=]` with the raw file as the body returns the converted file. Markdown output that has images comes back as a ZIP holding `<name>.md` and `<name>_images/`. For TXT output, add `&omitImageDescriptions=1` to omit image alternative text.

Errors are JSON: `{"error": "message"}`.

Each upload is handled in its own temporary folder, which is deleted when the request ends.
