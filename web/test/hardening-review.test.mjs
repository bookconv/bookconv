// Regression tests for the security review: each one fails on the code as it was before the review's fixes.
// They use stand-in converters, so they need neither the real binary nor any book from the corpus.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { after, before, describe, test } from "node:test";
import { buildZip, zipEntryNames } from "../server.mjs";
import { PNG, SERVER, WEB, run, sleep, startServer, api, expectError, unzip } from "./helpers.mjs";

const LOCAL_IMAGES =
  "This Markdown file refers to image files on this computer. The web app converts the text only; " +
  "use the bookconv command line to include local images.";

/** A stand-in for the bookconv binary: a shell script that answers --version and then runs `body`. */
async function converter(dir, name, body) {
  const file = path.join(dir, name);
  await fs.writeFile(file, `#!/bin/sh\nif [ "$1" = "--version" ]; then echo "bookconv 9.9.9"; exit 0; fi\n${body}\n`, { mode: 0o755 });
  return file;
}

let scratch;
before(async () => {
  scratch = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-review-")));
});
after(async () => {
  await fs.rm(scratch, { recursive: true, force: true });
});

describe("Markdown that names a file elsewhere on this computer", () => {
  let srv;
  let log;
  const starts = async () => (await fs.readFile(log, "utf8")).split("\n").filter(Boolean).length;

  before(async () => {
    log = path.join(scratch, "runs.log");
    await fs.writeFile(log, "");
    const bin = await converter(scratch, "logging", `echo run >> '${log}'\necho "# converted" > "$3"\necho "$2 -> $3  (1 chapters, 0 images, 1ms)"`);
    srv = await startServer({ BOOKCONV_BIN: bin });
    await fs.writeFile(path.join(scratch, "notes.txt"), "TOP-SECRET-TEXT-91bd");
    await fs.writeFile(path.join(scratch, "pic.png"), PNG);
    await fs.writeFile(path.join(scratch, "a b.txt"), "x");
    await fs.symlink(path.join(scratch, "notes.txt"), path.join(scratch, "link"));
    await run("mkfifo", [path.join(scratch, "pipe")]);
    await fs.writeFile(path.join(srv.tmp, "planted.txt"), "x");
  });
  after(async () => {
    await fs.rm(path.join(srv.tmp, "planted.txt"), { force: true });
    await srv.stop();
  });

  test("is refused before the converter is started, however the path is written", async () => {
    const secret = path.join(scratch, "notes.txt");
    const entities = secret.replaceAll("/", "&#47;");
    const forms = {
      "a text file": `![x](${secret})`,
      "an image": `![x](${path.join(scratch, "pic.png")})`,
      "a device": "![x](/dev/zero)",
      "a named pipe": `![x](${path.join(scratch, "pipe")})`,
      "a symlink": `![x](${path.join(scratch, "link")})`,
      "a folder": `![x](${scratch})`,
      "angle brackets": `![x](<${path.join(scratch, "a b.txt")}>)`,
      "with a title": `![x](${secret} "title")`,
      "percent-encoded": `![x](${secret.replaceAll("/", "%2F").replace("notes", "%6eotes")})`,
      "numeric references": `![x](${entities})`,
      "hex references": `![x](${secret.replaceAll("/", "&#x2f;")})`,
      "named references": `![x](${secret.replaceAll("/", "&sol;").replace(".txt", "&period;txt")})`,
      "backslash escapes": `![x](${secret.replace("notes.txt", "notes\\.txt")})`,
      "reference style": `![x][pic]\n\n[pic]: ${secret}`,
      "collapsed reference": `![pic][]\n\n[pic]: <${secret}>`,
      "shortcut reference": `![pic]\n\n[pic]:\n  ${secret}`,
      "reference inside a quote": `> ![pic]\n>\n> [pic]:\n> ${secret}`,
      "reference after a broken inline form": `![pic](not a destination)\n\n[pic]: ${secret}`,
      "inside a link": `[![x](${secret})](https://example.org/)`,
      "nested brackets in the description": `![a [b] \`]\` c](${secret})`,
      "raw HTML": `<img src="${secret}">`,
      "raw HTML, single quotes": `<p><IMG alt=x SRC = '${secret}'/></p>`,
      "raw HTML, no quotes": `<img src=${secret}>`,
      "raw HTML with references": `<img src="${entities}">`,
      "raw HTML over several lines": `<img\n  alt="x"\n  src\n  =\n  "${secret}">`,
      "up and out of the upload folder": "![x](../../planted.txt)",
      "up and out, encoded": "![x](%2e%2e/%2e%2e/planted.txt)",
      "up and out, the long way": `![x](./../.././../${path.basename(srv.tmp)}/planted.txt)`,
      "after many harmless images": Array.from({ length: 300 }, (_, i) => `![x](fig-${i}.png)`).join("\n") + `\n![x](${secret})`,
    };
    for (const [label, markdown] of Object.entries(forms)) {
      const res = await api(srv, "convert", { name: "notes.md", to: "epub" }, `# T\n\ntext ${markdown}\n`);
      const body = await res.text();
      assert.equal(await starts(), 0, `${label}: the converter ran on a file that names a local path`);
      assert.equal(res.status, 422, `${label}: ${body}`);
      assert.deepEqual(JSON.parse(body), { error: LOCAL_IMAGES }, label);
    }
    assert.deepEqual((await fs.readdir(srv.tmp)).filter((name) => name !== "planted.txt"), []);
  });

  test("still reaches the converter when no such file exists", async () => {
    const harmless = [
      "![x](pic.png)",
      "![x](images/pic.png) ![y](./pic.png)",
      "![x](../pic.png) and ![y](../../../../../../nope.png)",
      "![x](/no/such/folder/pic.png)",
      `![x](${path.join(scratch, "missing.png")})`,
      "![x](https://example.org/a.png) ![y](//example.org/b.png)",
      `![x](file://${path.join(scratch, "pic.png")})`,
      `![x](data:image/png;base64,${PNG.toString("base64")})`,
      "[home](/) and [up](..) and [![logo](logo.png)](/)",
      "[home][h] and ![logo](logo.png)\n\n[h]: /",
      `A link, not an image: [notes](${path.join(scratch, "notes.txt")})`,
      "- [ ] a task\n- [x] done, see array[0]",
    ];
    const already = await starts();
    for (const [i, markdown] of harmless.entries()) {
      const res = await api(srv, "convert", { name: "notes.md", to: "epub" }, `# T\n\n${markdown}\n`);
      await res.arrayBuffer();
      assert.equal(await starts(), already + i + 1, markdown);
    }
  });
});

describe("how a failed run is reported", () => {
  test("a converter that crashes is not called a timeout", async () => {
    const bin = await converter(scratch, "crashing", "kill -ABRT $$");
    const srv = await startServer({ BOOKCONV_BIN: bin });
    try {
      for (const endpoint of ["info", "convert"]) {
        const res = await api(srv, endpoint, { name: "book.epub", to: "txt" }, "x");
        const message = await expectError(res, 422);
        assert.doesNotMatch(message, /timed out|seconds/i);
        assert.match(message, /stopped unexpectedly/);
      }
      assert.deepEqual(await srv.leftovers(), []);
    } finally {
      await srv.stop();
    }
  });

  test("a converter that really runs out of time still is", async () => {
    const bin = await converter(scratch, "sleeping", "sleep 5");
    const srv = await startServer({ BOOKCONV_BIN: bin, BOOKCONV_TIMEOUT_MS: "300" });
    try {
      const started = Date.now();
      const res = await api(srv, "convert", { name: "book.epub", to: "txt" }, "x");
      assert.match(await expectError(res, 504), /timed out/);
      assert.ok(Date.now() - started < 3000);
    } finally {
      await srv.stop();
    }
  });

  test("more output than the server keeps does not turn a finished conversion into a failure", async () => {
    const bin = await converter(
      scratch,
      "talkative",
      `if [ "$1" = "info" ]; then echo "File: $2"; echo "Title:      T"; head -c 6000000 /dev/zero | tr '\\0' 'y'; echo; exit 0; fi
echo "converted text" > "$3"
printf '%s -> %s  (1 chapters, 0 images (images not found, left as links: ' "$2" "$3"
head -c 6000000 /dev/zero | tr '\\0' 'y'
echo "), 1ms)"
head -c 6000000 /dev/zero | tr '\\0' 'e' >&2`,
    );
    const srv = await startServer({ BOOKCONV_BIN: bin });
    try {
      const res = await api(srv, "convert", { name: "book.epub", to: "txt" }, "x");
      const body = await res.text();
      assert.equal(res.status, 200, body.slice(0, 200));
      assert.equal(body, "converted text\n");
      const info = await api(srv, "info", { name: "book.epub" }, "x");
      assert.equal(info.status, 200);
      assert.equal((await info.json()).fields[0].label, "Title");
      assert.deepEqual(await srv.leftovers(), []);
    } finally {
      await srv.stop();
    }
  });
});

describe("book details", () => {
  const infoFrom = async (name, lines) => {
    const bin = await converter(scratch, `info-${name}`, `echo "File:       $2"\ncat <<'EOF'\n${lines.join("\n")}\nEOF`);
    const srv = await startServer({ BOOKCONV_BIN: bin });
    try {
      const res = await api(srv, "info", { name }, "x");
      assert.equal(res.status, 200);
      return (await res.json()).fields;
    } finally {
      await srv.stop();
    }
  };
  const value = (fields, label) => fields.filter((f) => f.label === label).map((f) => f.value);

  test("a line break in an EPUB title cannot add fields such as DRM: yes", async () => {
    const fields = await infoFrom("book.epub", [
      "Title:      Moby Dick",
      "Or: The Whale",
      "DRM: yes (cannot be converted)",
      "Chapters:   9999",
      "Author:     Herman Melville",
      "Language:   en",
      "Identifier: urn:x",
      "Images:     77",
      "EPUB:       3.0",
      "Chapters:   1",
      "Images:     0",
      "Size:       0.9 KB",
    ]);
    assert.deepEqual(
      fields.map((f) => f.label),
      ["Title", "Author", "Language", "Identifier", "EPUB", "Chapters", "Images"],
    );
    assert.deepEqual(value(fields, "Title"), ["Moby Dick Or: The Whale DRM: yes (cannot be converted) Chapters:   9999"]);
    assert.deepEqual(value(fields, "Author"), ["Herman Melville"]);
    assert.deepEqual(value(fields, "Identifier"), ["urn:x Images:     77"]);
    assert.deepEqual(value(fields, "Chapters"), ["1"]);
    assert.deepEqual(value(fields, "Images"), ["0"]);
  });

  test("a Kindle title cannot overrule the converter's own DRM line", async () => {
    const fields = await infoFrom("book.azw3", [
      "Title:       Free Book",
      "DRM:         yes (cannot be converted)",
      "Author:      Someone",
      "Language:    en",
      "Format:      AZW3 (KF8)",
      "Compression: HUFF/CDIC",
      "DRM:         no",
      "Text blocks: 12",
      "Images:      3",
      "Size:        10.0 KB",
    ]);
    assert.deepEqual(value(fields, "DRM"), ["no"]);
    assert.deepEqual(value(fields, "Title"), ["Free Book DRM:         yes (cannot be converted)"]);
    assert.deepEqual(value(fields, "Format"), ["AZW3 (KF8)"]);
  });

  test("the page takes DRM only from Kindle details", async () => {
    const source = await fs.readFile(path.join(WEB, "public", "app.js"), "utf8");
    const line = source.split("\n").find((text) => /const drm = /.test(text));
    assert.match(line, /format === "kindle"/);
  });
});

describe("Markdown with images as one download", () => {
  test("a large result is zipped without stalling other requests", async () => {
    const big = 200 * 1024 * 1024;
    // The image is a sparse file: it reads as zeros and takes no room on disk.
    const bin = await converter(
      scratch,
      "bulky",
      `dir="\${3%.md}_images"
mkdir "$dir"
echo "# Big" > "$3"
dd if=/dev/zero of="$dir/big.bmp" bs=1 count=0 seek=${big} 2>/dev/null
printf 'tiny' > "$dir/a.png"
: > "$dir/empty.svg"
echo "$2 -> $3  (1 chapters, 3 images, 1ms)"`,
    );
    const srv = await startServer({ BOOKCONV_BIN: bin });
    try {
      let done = false;
      let slowest = 0;
      const watch = (async () => {
        while (!done) {
          const started = performance.now();
          await (await fetch(`${srv.base}/api/health`)).arrayBuffer();
          slowest = Math.max(slowest, performance.now() - started);
          await sleep(10);
        }
      })();
      const res = await api(srv, "convert", { name: "Big.epub", to: "md" }, "x");
      const body = Buffer.from(await res.arrayBuffer());
      done = true;
      await watch;
      assert.equal(res.status, 200, body.toString().slice(0, 200));
      assert.equal(Number(res.headers.get("content-length")), body.length);
      assert.ok(slowest < 500, `the server did not answer for ${Math.round(slowest)} ms while zipping`);

      const { file, names } = await unzip(body, scratch, "big.zip");
      assert.deepEqual(names, ["Big.md", "Big_images/a.png", "Big_images/big.bmp", "Big_images/empty.svg"]);
      assert.deepEqual(await zipEntryNames(file), names);
      const listing = (await run("unzip", ["-v", file])).stdout;
      assert.match(listing, new RegExp(`\\b${big}\\s+Defl:N\\b.*big\\.bmp`));
      assert.match(listing, /\b4\s+Stored\b.*a\.png/);
      assert.match(listing, /\b0\s+Stored\b.*empty\.svg/);
      assert.deepEqual(await srv.leftovers(), []);
    } finally {
      await srv.stop();
    }
  });

  test("the archive written from disk is the one buildZip makes in memory", async () => {
    const { writeZip } = await import(SERVER);
    assert.equal(typeof writeZip, "function");
    const noise = randomBytes(70_000);
    const entries = [
      { name: "Book.md", data: Buffer.from("# Title\n\n" + "text that repeats. ".repeat(20_000)) },
      { name: "Book_images/cover.png", data: PNG },
      { name: "Book_images/noise.bin", data: noise },
      { name: "Book_images/empty.svg", data: Buffer.alloc(0) },
      { name: "Book_images/naïve—名.bmp", data: Buffer.alloc(300_000, 7) },
    ];
    const dir = await fs.mkdtemp(path.join(scratch, "zip-"));
    const onDisk = [];
    for (const [i, { name, data }] of entries.entries()) {
      const file = path.join(dir, `in-${i}`);
      await fs.writeFile(file, data);
      onDisk.push({ name, file });
    }
    // Both stamp the current time; try again if the clock ticked between the two.
    for (let attempt = 0; ; attempt++) {
      const dest = path.join(dir, `out-${attempt}.zip`);
      const size = await writeZip(dest, onDisk);
      const expected = buildZip(entries);
      const written = await fs.readFile(dest);
      assert.equal(size, written.length);
      if (written.equals(expected)) break;
      assert.ok(attempt < 3, "writeZip and buildZip disagree");
    }
    const listing = (await run("unzip", ["-v", path.join(dir, "out-0.zip")])).stdout;
    assert.match(listing, /Defl:N.*Book\.md/);
    assert.match(listing, /Stored.*noise\.bin/);
  });
});

describe("the conversion summary on the page", () => {
  test("only the counts are made singular, never a file name in the list after them", async () => {
    const source = await fs.readFile(path.join(WEB, "public", "app.js"), "utf8");
    const text = /\nfunction tidySummary\(text\) \{\n[\s\S]*?\n\}\n/.exec(source);
    assert.ok(text, "tidySummary not found in app.js");
    const tidySummary = new Function(`${text[0]}; return tidySummary;`)();
    assert.equal(
      tidySummary("1 chapters, 1 images (images not found, left as links: fig 1 results.png, 1 cats.jpg)"),
      "1 chapter, 1 image (images not found, left as links: fig 1 results.png, 1 cats.jpg)",
    );
    assert.equal(tidySummary("1 parts, 12 images"), "1 part, 12 images");
    assert.equal(tidySummary("21 chapters, 1 images"), "21 chapters, 1 image");
    assert.equal(tidySummary("1 comic pages"), "1 comic pages");
    assert.equal(tidySummary("3 chapters annotated, 1 Kobo locations"), "3 chapters annotated, 1 Kobo locations");
    assert.equal(tidySummary(""), "");
  });
});
