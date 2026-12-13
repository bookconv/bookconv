# bookconv web UI

A local browser interface for Bookconv. The server uses Node built-ins and listens on `127.0.0.1`.

## Run from a release

Install Node.js 24 or later. Open a terminal in the extracted Bookconv release folder and start the local server.

```sh
node web/server.mjs
```

Open the address printed in the terminal, usually `http://127.0.0.1:4173/`. Keep the terminal open while converting. Use the CLI to package local images referenced by a Markdown manuscript.

The interface converts the same formats as the command line. A ZIP of FictionBook (`.fb2.zip`) must contain one book. Upload a book made of several HTML files and images as an HTMLZ bundle. EPUB and Kobo KEPUB can be saved as Markdown, plain text, HTMLZ, legacy MOBI, AZW3, or DOCX, and EPUB also as KEPUB. For plain text, clear **Include image descriptions** to leave out image alternative text.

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
- `POST /api/convert?name=<file name>&to=epub|md|txt|htmlz|mobi|azw3|docx|kepub[&title=&author=&lang=]` with the raw file as the body returns the converted file. Markdown output that has images comes back as a ZIP holding `<name>.md` and `<name>_images/`. For TXT output, add `&omitImageDescriptions=1` to omit image alternative text.

Errors are JSON: `{"error": "message"}`.

Each upload is handled in its own temporary folder, which is deleted when the request ends.
