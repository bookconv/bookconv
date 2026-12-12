import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import fs from "node:fs/promises";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { after, afterEach, before, describe, test } from "node:test";
import {
  BIN, BOOKS, KINDLE_SAMPLES, REPO, SERVER, WEB, run, startServer, api, raw, expectError, assertNoTempPath, field, unzip,
} from "./helpers.mjs";

/** The same minimal MOBI 6 book that tests/kindle.rs builds: one text record, one image. */
function buildMobi() {
  const PNG = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGMAAQAABQABDQottAAAAABJRU5ErkJggg==",
    "base64",
  );
  const title = Buffer.from("Tiny Book");
  const author = Buffer.from("A. Writer");
  const HLEN = 232;
  let head = "<html><head><guide></guide></head><body><p>Hello <a filepos=XXXXXXXXXX>jump</a> &amp; café<br><font size=3>unclosed</p><mbp:pagebreak/>";
  head = head.replace("XXXXXXXXXX", String(Buffer.byteLength(head)).padStart(10, "0"));
  const text = Buffer.from(`${head}<h1>Two</h1><p><img recindex="00001" hirecindex="00009"></p></body></html>`);

  const exthHead = Buffer.alloc(20);
  exthHead.write("EXTH", 0, "latin1");
  exthHead.writeUInt32BE(12 + 8 + author.length, 4);
  exthHead.writeUInt32BE(1, 8);
  exthHead.writeUInt32BE(100, 12);
  exthHead.writeUInt32BE(8 + author.length, 16);
  const exth = Buffer.concat([exthHead, author]);

  const rec0 = Buffer.alloc(16 + HLEN);
  rec0.writeUInt16BE(1, 0); // no compression
  rec0.writeUInt32BE(text.length, 4);
  rec0.writeUInt16BE(1, 8);
  rec0.writeUInt16BE(4096, 10);
  rec0.writeUInt16BE(0, 12); // no encryption
  rec0.write("MOBI", 16, "latin1");
  rec0.writeUInt32BE(HLEN, 20);
  rec0.writeUInt32BE(2, 24);
  rec0.writeUInt32BE(65001, 28);
  rec0.writeUInt32BE(6, 36);
  for (let o = 0x28; o < 0x50; o += 4) rec0.writeUInt32BE(0xffffffff, o);
  rec0.writeUInt32BE(2, 0x50);
  rec0.writeUInt32BE(16 + HLEN + exth.length, 0x54);
  rec0.writeUInt32BE(title.length, 0x58);
  rec0.writeUInt32BE(9, 0x5c);
  rec0.writeUInt32BE(2, 0x6c);
  rec0.writeUInt32BE(0x40, 0x80);
  rec0.writeUInt32BE(0xffffffff, 0xa8);
  rec0.writeUInt32BE(0xffffffff, 0xf4);

  const records = [Buffer.concat([rec0, exth, title]), text, PNG];
  const pdb = Buffer.alloc(78 + 8 * records.length);
  pdb.write("Tiny_Book", 0, "latin1");
  pdb.write("BOOKMOBI", 60, "latin1");
  pdb.writeUInt16BE(records.length, 76);
  let offset = pdb.length;
  records.forEach((r, i) => {
    pdb.writeUInt32BE(offset, 78 + 8 * i);
    pdb[78 + 8 * i + 7] = i;
    offset += r.length;
  });
  return Buffer.concat([pdb, ...records]);
}

// ------------------------------------------------------------ main suite

describe("bookconv web server", () => {
  let srv;
  let scratch;
  let smallEpubs; // [{file, bytes}] smallest first

  before(async () => {
    srv = await startServer();
    scratch = await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-webtest-out-"));
    const names = (await fs.readdir(BOOKS)).filter((n) => n.endsWith(".epub"));
    const sized = await Promise.all(names.map(async (n) => ({ file: n, size: (await fs.stat(path.join(BOOKS, n))).size })));
    sized.sort((a, b) => a.size - b.size);
    smallEpubs = await Promise.all(
      sized.slice(0, 3).map(async (s) => ({ file: s.file, bytes: await fs.readFile(path.join(BOOKS, s.file)) })),
    );
  });

  after(async () => {
    await srv?.stop();
    if (scratch) await fs.rm(scratch, { recursive: true, force: true });
  });

  afterEach(async () => {
    assert.deepEqual(await srv.leftovers(), [], "temp directories must be removed after every request");
  });

  test("health reports the binary version", async () => {
    const res = await fetch(`${srv.base}/api/health`);
    assert.equal(res.status, 200);
    const json = await res.json();
    assert.equal(json.ok, true);
    assert.match(json.version, /^\d+\.\d+\.\d+/);
    const { stdout } = await run(BIN, ["--version"]);
    assert.equal(`bookconv ${json.version}`, stdout.trim());
  });

  test("every response carries the hardening headers", async () => {
    for (const p of ["/", "/api/health", "/api/nope", "/missing.css"]) {
      const res = await fetch(srv.base + p);
      await res.arrayBuffer();
      assert.equal(res.headers.get("x-content-type-options"), "nosniff", p);
      assert.equal(res.headers.get("referrer-policy"), "no-referrer", p);
      const csp = res.headers.get("content-security-policy");
      assert.match(csp, /default-src 'self'/, p);
      assert.match(csp, /frame-ancestors 'none'/, p);
      assert.match(csp, /object-src 'none'/, p);
    }
  });

  test("static: index.html at / with no-cache", async () => {
    const res = await fetch(srv.base + "/");
    assert.equal(res.status, 200);
    assert.match(res.headers.get("content-type"), /^text\/html; charset=utf-8/);
    assert.equal(res.headers.get("cache-control"), "no-cache");
    assert.equal(await res.text(), await fs.readFile(path.join(WEB, "public", "index.html"), "utf8"));
    const again = await fetch(srv.base + "/index.html");
    assert.equal(again.status, 200);
    await again.arrayBuffer();
  });

  test("static: path traversal is refused", async () => {
    const attempts = [
      "/..%2f..%2fserver.mjs",
      "/..%2fserver.mjs",
      "/../server.mjs",
      "/%2e%2e/server.mjs",
      "/..%5cserver.mjs",
      "/%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2fetc/passwd",
      "//etc/passwd",
      "/index.html%00.css",
    ];
    for (const p of attempts) {
      const res = await raw(srv, { path: p, headers: { Host: `127.0.0.1:${srv.port}` } });
      assert.ok([403, 404].includes(res.status), `${p} -> ${res.status}`);
      const body = res.body.toString();
      assert.ok(!body.includes("createServer") && !body.includes("root:"), p);
      assert.equal(typeof JSON.parse(body).error, "string");
    }
  });

  test("bad Host header and foreign Origin are refused", async () => {
    for (const host of ["evil.example", `evil.example:${srv.port}`, "127.0.0.1", `127.0.0.1:${srv.port + 1}`]) {
      const res = await raw(srv, { path: "/api/health", headers: { Host: host } });
      assert.equal(res.status, 403, host);
      assert.equal(typeof JSON.parse(res.body.toString()).error, "string");
      const page = await raw(srv, { path: "/", headers: { Host: host } });
      assert.equal(page.status, 403, host);
    }
    const ok = await raw(srv, { path: "/api/health", headers: { Host: `localhost:${srv.port}` } });
    assert.equal(ok.status, 200);
    const cross = await raw(srv, {
      path: "/api/health",
      headers: { Host: `127.0.0.1:${srv.port}`, Origin: "http://evil.example" },
    });
    assert.equal(cross.status, 403);
    const same = await raw(srv, {
      path: "/api/health",
      headers: { Host: `127.0.0.1:${srv.port}`, Origin: `http://127.0.0.1:${srv.port}` },
    });
    assert.equal(same.status, 200);
  });

  test("unknown API path is 404 JSON, wrong method is 405 JSON", async () => {
    await expectError(await fetch(srv.base + "/api/nope"), 404);
    await expectError(await fetch(srv.base + "/api/"), 404);
    await expectError(await fetch(srv.base + "/api/info"), 405);
    await expectError(await fetch(srv.base + "/api/convert"), 405);
    await expectError(await fetch(srv.base + "/api/health", { method: "POST", body: "x" }), 405);
    await expectError(await fetch(srv.base + "/", { method: "POST", body: "x" }), 405);
  });

  test("info for real EPUBs from the corpus", async () => {
    for (const { file, bytes } of smallEpubs) {
      const res = await api(srv, "info", { name: file }, bytes);
      assert.equal(res.status, 200, file);
      const info = await res.json();
      assert.equal(info.name, file);
      assert.equal(info.format, "epub");
      assert.equal(info.sizeBytes, bytes.length);
      assert.deepEqual(info.targets, ["md", "txt", "htmlz", "mobi", "azw3", "docx", "kepub"]);
      assert.deepEqual(
        info.fields.map((f) => f.label),
        ["Title", "Author", "Language", "Identifier", "EPUB", "Chapters", "Images"],
      );
      for (const f of info.fields) assert.equal(typeof f.value, "string");
      assert.ok(field(info, "Title").length > 0);
      assert.match(field(info, "Chapters"), /^\d+$/);
    }
  });

  test("convert EPUB to a DRM-free legacy MOBI download", async () => {
    const { bytes } = smallEpubs[0];
    const response = await api(srv, "convert", { name: "library.epub", to: "mobi" }, bytes);
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("content-type"), "application/x-mobipocket-ebook");
    assert.equal(decodeURIComponent(response.headers.get("x-bookconv-filename")), "library.mobi");
    const output = Buffer.from(await response.arrayBuffer());
    assert.equal(output.subarray(60, 68).toString("ascii"), "BOOKMOBI");
    const metadata = await api(srv, "info", { name: "library.mobi" }, output);
    assert.equal(metadata.status, 200);
    const info = await metadata.json();
    assert.equal(info.format, "kindle");
    assert.equal(field(info, "DRM"), "no");
  });

  test("convert EPUB to a standalone AZW3 download", async () => {
    const { bytes } = smallEpubs[0];
    const response = await api(srv, "convert", { name: "library.epub", to: "azw3" }, bytes);
    assert.equal(response.status, 200);
    assert.equal(response.headers.get("content-type"), "application/vnd.amazon.mobi8-ebook");
    assert.equal(decodeURIComponent(response.headers.get("x-bookconv-filename")), "library.azw3");
    const output = Buffer.from(await response.arrayBuffer());
    assert.equal(output.subarray(60, 68).toString("ascii"), "BOOKMOBI");
    const info = await (await api(srv, "info", { name: "library.azw3" }, output)).json();
    assert.equal(field(info, "Format"), "AZW3 (KF8)");
    assert.equal(field(info, "DRM"), "no");
  });

  test("info for Markdown returns no fields and the epub target", async () => {
    for (const name of ["notes.md", "NOTES.MARKDOWN"]) {
      const res = await api(srv, "info", { name }, "# Hello\n\nText.\n");
      assert.equal(res.status, 200);
      assert.deepEqual(await res.json(), { name, format: "markdown", sizeBytes: 15, fields: [], targets: ["epub"] });
    }
  });

  test("convert EPUB -> Markdown with images returns a valid zip", async () => {
    const { file, bytes } = smallEpubs[0];
    const stem = file.replace(/\.epub$/, "");
    const info = await (await api(srv, "info", { name: file }, bytes)).json();
    const images = Number(field(info, "Images"));
    assert.ok(images > 0, "expected the smallest corpus book to contain an image");

    const res = await api(srv, "convert", { name: file, to: "md" }, bytes);
    assert.equal(res.status, 200);
    assert.equal(res.headers.get("content-type"), "application/zip");
    assert.equal(decodeURIComponent(res.headers.get("x-bookconv-filename")), `${stem}.zip`);
    assert.equal(
      res.headers.get("content-disposition"),
      `attachment; filename="${stem}.zip"; filename*=UTF-8''${stem}.zip`,
    );
    assert.equal(
      decodeURIComponent(res.headers.get("x-bookconv-summary")),
      `${field(info, "Chapters")} chapters, ${images} images`,
    );
    assert.match(res.headers.get("x-bookconv-ms"), /^\d+$/);

    const { file: zipFile, names } = await unzip(Buffer.from(await res.arrayBuffer()), scratch, "with-images.zip");
    assert.equal(names[0], `${stem}.md`);
    assert.equal(names.length, 1 + images);
    for (const n of names.slice(1)) assert.ok(n.startsWith(`${stem}_images/`), n);

    // The archive must hold exactly what the CLI writes.
    const direct = path.join(scratch, "direct");
    const unpacked = path.join(scratch, "unpacked");
    await fs.mkdir(direct);
    await fs.writeFile(path.join(direct, file), bytes);
    await run(BIN, ["convert", path.join(direct, file), path.join(direct, `${stem}.md`)]);
    await run("unzip", ["-q", zipFile, "-d", unpacked]);
    for (const n of names) {
      assert.deepEqual(await fs.readFile(path.join(unpacked, n)), await fs.readFile(path.join(direct, n)), n);
    }
  });

  test("Markdown -> EPUB with title/author, then info and EPUB -> Markdown without images", async () => {
    const md = "# Chapter One\n\nHello *world*.\n\n# Chapter Two\n\nMore text.\n";
    const title = "Ünïcode Títle: «test» & more";
    const res = await api(srv, "convert", { name: "My Notes.md", to: "epub", title, author: "Jane Q. Author", lang: "pt-BR" }, md);
    assert.equal(res.status, 200, res.status === 200 ? "" : await res.clone().text());
    assert.equal(res.headers.get("content-type"), "application/epub+zip");
    assert.equal(decodeURIComponent(res.headers.get("x-bookconv-filename")), "My Notes.epub");
    assert.equal(
      res.headers.get("content-disposition"),
      `attachment; filename="My Notes.epub"; filename*=UTF-8''My%20Notes.epub`,
    );
    assert.equal(decodeURIComponent(res.headers.get("x-bookconv-summary")), "2 chapters, 0 images");
    const epub = Buffer.from(await res.arrayBuffer());
    assert.equal(epub.subarray(0, 2).toString(), "PK");
    assert.equal(Number(res.headers.get("content-length")), epub.length);
    await unzip(epub, scratch, "from-md.epub");

    const info = await (await api(srv, "info", { name: "My Notes.epub" }, epub)).json();
    assert.equal(field(info, "Title"), title);
    assert.equal(field(info, "Author"), "Jane Q. Author");
    assert.equal(field(info, "Language"), "pt-BR");
    assert.equal(field(info, "Images"), "0");

    // No images in this book, so the Markdown comes back as a plain file, not a zip.
    const back = await api(srv, "convert", { name: "My Notes.epub", to: "md" }, epub);
    assert.equal(back.status, 200);
    assert.equal(back.headers.get("content-type"), "text/markdown; charset=utf-8");
    assert.equal(decodeURIComponent(back.headers.get("x-bookconv-filename")), "My Notes.md");
    const text = await back.text();
    assert.match(text, /Chapter One/);
    assert.match(text, /Hello [*_]world[*_]/);
  });

  test("Markdown -> EPUB without options falls back to the file name as title", async () => {
    const res = await api(srv, "convert", { name: "Plain Notes.md", to: "epub", title: "", author: "" }, "Just a paragraph.\n");
    assert.equal(res.status, 200);
    const epub = Buffer.from(await res.arrayBuffer());
    const info = await (await api(srv, "info", { name: "x.epub" }, epub)).json();
    assert.equal(field(info, "Title"), "Plain Notes");
  });

  test("non-ASCII file names survive in the download headers", async () => {
    const name = "Война и мир — 日本語.md";
    const res = await api(srv, "convert", { name, to: "epub" }, "# Привет\n");
    assert.equal(res.status, 200);
    await res.arrayBuffer();
    const expected = "Война и мир — 日本語.epub";
    assert.equal(decodeURIComponent(res.headers.get("x-bookconv-filename")), expected);
    const cd = res.headers.get("content-disposition");
    const m = /^attachment; filename="([\x20-\x7e]+)"; filename\*=UTF-8''([A-Za-z0-9%._~!$&+^`|#-]+)$/.exec(cd);
    assert.ok(m, cd);
    assert.ok(m[1].endsWith(".epub"));
    assert.equal(decodeURIComponent(m[2]), expected);
  });

  test("Kindle (synthetic MOBI): info, -> epub, -> md", async () => {
    const mobi = buildMobi();
    const infoRes = await api(srv, "info", { name: "tiny.mobi" }, mobi);
    assert.equal(infoRes.status, 200, infoRes.status === 200 ? "" : await infoRes.clone().text());
    const info = await infoRes.json();
    assert.equal(info.format, "kindle");
    assert.deepEqual(info.targets, ["epub", "md"]);
    assert.equal(field(info, "Title"), "Tiny Book");
    assert.equal(field(info, "Author"), "A. Writer");
    assert.equal(field(info, "DRM"), "no");
    assert.ok(!info.fields.some((f) => f.label === "File" || f.label === "Size"));

    const toEpub = await api(srv, "convert", { name: "tiny.mobi", to: "epub" }, mobi);
    assert.equal(toEpub.status, 200);
    assert.equal(toEpub.headers.get("content-type"), "application/epub+zip");
    assert.match(decodeURIComponent(toEpub.headers.get("x-bookconv-summary")), /^\d+ parts, 1 images$/);
    const epub = Buffer.from(await toEpub.arrayBuffer());
    await unzip(epub, scratch, "tiny.epub");
    const epubInfo = await (await api(srv, "info", { name: "tiny.epub" }, epub)).json();
    assert.equal(field(epubInfo, "Title"), "Tiny Book");

    const toMd = await api(srv, "convert", { name: "tiny.mobi", to: "md" }, mobi);
    assert.equal(toMd.status, 200);
    assert.equal(toMd.headers.get("content-type"), "application/zip");
    const { names } = await unzip(Buffer.from(await toMd.arrayBuffer()), scratch, "tiny.zip");
    assert.equal(names[0], "tiny.md");
    assert.ok(names.slice(1).every((n) => n.startsWith("tiny_images/")));
  });

  test("DOCX uploads expose metadata and convert to EPUB", async () => {
    const input = await fs.readFile(path.join(REPO, "tests", "fixtures", "field-journal.docx"));
    const name = "field-journal.DOCX";
    const response = await api(srv, "info", { name }, input);
    assert.equal(response.status, 200);
    const info = await response.json();
    assert.equal(info.format, "docx");
    assert.deepEqual(info.targets, ["epub"]);
    assert.equal(field(info, "Title"), "Field journal");
    const converted = await api(srv, "convert", { name, to: "epub", title: "Edited journal" }, input);
    assert.equal(converted.status, 200);
    const epub = Buffer.from(await converted.arrayBuffer());
    const epubInfo = await (await api(srv, "info", { name: "field-journal.epub" }, epub)).json();
    assert.equal(field(epubInfo, "Title"), "Edited journal");
  });

  test("FB2 uploads expose title and translator and produce a readable EPUB", async () => {
    const input = await fs.readFile(path.join(REPO, "tests", "fixtures", "fb2-field-notes.fb2"));
    const name = "field-notes.FB2";
    const response = await api(srv, "info", { name }, input);
    assert.equal(response.status, 200);
    const info = await response.json();
    assert.equal(info.format, "fb2");
    assert.deepEqual(info.targets, ["epub"]);
    assert.equal(field(info, "Title"), "Записки у реки");
    assert.equal(field(info, "Translator"), "Ирина Лес");
    const converted = await api(srv, "convert", { name, to: "epub" }, input);
    assert.equal(converted.status, 200);
    const epub = Buffer.from(await converted.arrayBuffer());
    const epubInfo = await (await api(srv, "info", { name: "field-notes.epub" }, epub)).json();
    assert.equal(field(epubInfo, "Title"), "Записки у реки");
  });

  const sample = path.join(KINDLE_SAMPLES, "sample-ncx.mobi");
  const drmSample = path.join(KINDLE_SAMPLES, "sample-drm-v1.mobi");
  const noSamples = existsSync(sample)
    ? false
    : "libmobi samples not present; see tests/KINDLE.md (git clone into target/libmobi-reference)";

  test("Kindle (libmobi KindleGen sample): info, -> epub, -> md", { skip: noSamples }, async () => {
    const bytes = await fs.readFile(sample);
    for (const name of ["sample-ncx.mobi", "sample-ncx.azw3", "sample-ncx.AZW", "sample-ncx.prc"]) {
      const info = await (await api(srv, "info", { name }, bytes)).json();
      assert.equal(info.format, "kindle", name);
      assert.deepEqual(info.targets, ["epub", "md"]);
      assert.ok(field(info, "Title").length > 0);
    }
    const toEpub = await api(srv, "convert", { name: "sample-ncx.mobi", to: "epub" }, bytes);
    assert.equal(toEpub.status, 200);
    assert.equal(decodeURIComponent(toEpub.headers.get("x-bookconv-filename")), "sample-ncx.epub");
    const { names } = await unzip(Buffer.from(await toEpub.arrayBuffer()), scratch, "sample-ncx.epub");
    assert.ok(names.includes("mimetype"));

    const toMd = await api(srv, "convert", { name: "sample-ncx.mobi", to: "md" }, bytes);
    assert.equal(toMd.status, 200);
    const type = toMd.headers.get("content-type");
    const body = Buffer.from(await toMd.arrayBuffer());
    if (type === "application/zip") {
      const zip = await unzip(body, scratch, "sample-ncx.zip");
      assert.equal(zip.names[0], "sample-ncx.md");
    } else {
      assert.equal(type, "text/markdown; charset=utf-8");
      assert.ok(body.length > 0);
    }
  });

  test("Kindle with DRM fails with a readable 422", { skip: noSamples || (existsSync(drmSample) ? false : "no DRM sample") }, async () => {
    const bytes = await fs.readFile(drmSample);
    const message = await expectError(await api(srv, "convert", { name: "locked.mobi", to: "epub" }, bytes), 422);
    assertNoTempPath(message, srv);
    assert.doesNotMatch(message, /^error:/);
  });

  test("unsupported extensions are 415", async () => {
    for (const name of ["book.pdf", "book.log", "book", "book.epub.exe", ".epub", "epub", "book.epub/"]) {
      await expectError(await api(srv, "info", { name }, "data"), 415);
      await expectError(await api(srv, "convert", { name, to: "epub" }, "data"), 415);
    }
  });

  test("missing name and empty body are 400", async () => {
    await expectError(await api(srv, "info", {}, "data"), 400);
    await expectError(await api(srv, "convert", { to: "md" }, "data"), 400);
    await expectError(await api(srv, "info", { name: "a.epub" }, ""), 400);
    await expectError(await api(srv, "info", { name: "a".repeat(2000) + ".epub" }, "x"), 400);
  });

  test("same-format and unsupported conversions are 400", async () => {
    const epub = smallEpubs[0].bytes;
    assert.match(await expectError(await api(srv, "convert", { name: "a.epub", to: "epub" }, epub), 400), /already EPUB/);
    assert.match(await expectError(await api(srv, "convert", { name: "a.md", to: "md" }, "# x"), 400), /already Markdown/);
    await expectError(await api(srv, "convert", { name: "a.epub" }, epub), 400);
    await expectError(await api(srv, "convert", { name: "a.epub", to: "azw" }, epub), 400);
  });

  test("a corrupt EPUB is a 422 with a readable message and no temp path", async () => {
    for (const endpoint of ["info", "convert"]) {
      const res = await api(srv, endpoint, { name: "broken book.epub", to: "md" }, "this is not a zip archive");
      const message = await expectError(res, 422);
      assert.equal(message, "broken book.epub is not a valid EPUB (it is not a zip archive)");
      assertNoTempPath(message, srv);
    }
    // A real zip that is not an EPUB, and a truncated real EPUB.
    const truncated = smallEpubs[0].bytes.subarray(0, 5000);
    const message = await expectError(await api(srv, "convert", { name: "cut.epub", to: "md" }, truncated), 422);
    assertNoTempPath(message, srv);
    assert.match(message, /cut\.epub/);
    assert.doesNotMatch(message, /^error:/);
  });

  test("hostile file names cannot escape the work directory or act as flags", async () => {
    const { bytes } = smallEpubs[0];
    const cases = [
      ["../../etc/passwd.epub", "passwd"],
      ["..\\..\\windows\\system32\\evil.epub", "evil"],
      ["/etc/cron.d/job.epub", "job"],
      ["-x.epub", "x"],
      ["--help.epub", "help"],
      ["...hidden.epub", "hidden"],
      ["a\u0000b\nc‮.epub", "abc"],
      ["con<>:\"|?*.epub", "con_______"],
      ["....epub", "book"],
      ["\u{1F600}".repeat(300) + ".epub", null],
    ];
    for (const [name, stem] of cases) {
      const infoRes = await api(srv, "info", { name }, bytes);
      assert.equal(infoRes.status, 200, JSON.stringify(name));
      const info = await infoRes.json();
      assert.equal(info.name, name);
      assert.equal(info.format, "epub");
      assert.ok(info.fields.length > 0);

      const res = await api(srv, "convert", { name, to: "md" }, bytes);
      assert.equal(res.status, 200, JSON.stringify(name));
      const filename = decodeURIComponent(res.headers.get("x-bookconv-filename"));
      if (stem !== null) assert.equal(filename, `${stem}.zip`);
      assert.doesNotMatch(filename, /[\/\\\u0000-\u001f]|^[.-]/);
      assert.ok(Buffer.byteLength(filename) < 255);
      const { names } = await unzip(Buffer.from(await res.arrayBuffer()), scratch, `hostile-${cases.findIndex((c) => c[0] === name)}.zip`);
      for (const n of names) {
        assert.ok(!n.startsWith("/") && !n.split("/").includes(".."), n);
      }

      // The same name on a corrupt file: the error must not leak or follow the path.
      const message = await expectError(await api(srv, "convert", { name, to: "md" }, "junk"), 422);
      assertNoTempPath(message, srv);
      assert.doesNotMatch(message, /etc\/|system32|cron\.d/);
    }
    assert.ok(!existsSync("/etc/passwd.md"));
  });

  test("flag injection through title/author/lang is rejected", async () => {
    const md = "# Hello\n";
    const bad = [
      { title: "--help" },
      { title: "-h" },
      { author: "--version" },
      { author: "-" },
      { lang: "--lang" },
      { lang: "-en" },
      { lang: "en US" },
      { lang: "en;rm" },
      { lang: "a".repeat(36) },
      { title: "t".repeat(301) },
      { author: "a".repeat(301) },
      { title: "line\nbreak" },
      { title: "nul\u0000byte" },
    ];
    for (const extra of bad) {
      const res = await api(srv, "convert", { name: "a.md", to: "epub", ...extra }, md);
      const text = await res.clone().text();
      assert.doesNotMatch(text, /Usage:|Fast native ebook conversion/, JSON.stringify(extra));
      await expectError(res, 400);
    }
    // Rejected even when the conversion would ignore the option.
    await expectError(await api(srv, "convert", { name: "a.epub", to: "md", title: "--help" }, smallEpubs[0].bytes), 400);

    // Awkward but legitimate values are passed through verbatim as single arguments.
    const title = `a "quoted" $(touch /tmp/pwned) ; -- --author x`;
    const ok = await api(srv, "convert", { name: "a.md", to: "epub", title, author: "t".repeat(300), lang: "a".repeat(35) }, md);
    assert.equal(ok.status, 200);
    const info = await (await api(srv, "info", { name: "a.epub" }, Buffer.from(await ok.arrayBuffer()))).json();
    assert.equal(field(info, "Title"), title);
    assert.equal(field(info, "Author"), "t".repeat(300));
  });

  test("a client that disconnects mid-upload leaves nothing behind", async () => {
    await new Promise((resolve, reject) => {
      const req = http.request({
        host: "127.0.0.1",
        port: srv.port,
        method: "POST",
        path: "/api/convert?name=big.epub&to=md",
        headers: { "Content-Type": "application/octet-stream", "Content-Length": 5_000_000 },
      });
      req.on("error", () => {});
      req.on("close", resolve);
      req.write(Buffer.alloc(200_000, 1), () => setTimeout(() => req.destroy(), 100));
      setTimeout(() => reject(new Error("request did not close")), 5000).unref();
    });
    assert.deepEqual(await srv.leftovers(), []);
    const res = await fetch(`${srv.base}/api/health`);
    assert.equal(res.status, 200);
    await res.arrayBuffer();
  });

  test("parallel conversions do not interfere", async () => {
    const results = await Promise.all(
      Array.from({ length: 8 }, async (_, i) => {
        const { file, bytes } = smallEpubs[i % smallEpubs.length];
        const res = await api(srv, "convert", { name: file, to: "md" }, bytes);
        return { file, status: res.status, name: decodeURIComponent(res.headers.get("x-bookconv-filename")), size: (await res.arrayBuffer()).byteLength };
      }),
    );
    for (const r of results) {
      assert.equal(r.status, 200);
      assert.equal(r.name, r.file.replace(/\.epub$/, ".zip"));
      assert.equal(r.size, results.find((o) => o.file === r.file).size);
    }
  });
});

// ------------------------------------------------------------ limits and startup

describe("limits and startup", () => {
  let dir;
  let slow;

  before(async () => {
    dir = await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-webtest-bin-"));
    const fake = path.join(dir, "fake-bookconv");
    await fs.writeFile(fake, '#!/bin/sh\nif [ "$1" = "--version" ]; then echo "bookconv 9.9.9"; exit 0; fi\nsleep 20\n', { mode: 0o755 });
    slow = await startServer({ BOOKCONV_BIN: fake, BOOKCONV_TIMEOUT_MS: "400", BOOKCONV_MAX_BYTES: "1000" });
  });

  after(async () => {
    await slow?.stop();
    if (dir) await fs.rm(dir, { recursive: true, force: true });
  });

  test("BOOKCONV_BIN is honoured", async () => {
    assert.deepEqual(await (await fetch(`${slow.base}/api/health`)).json(), { ok: true, version: "9.9.9" });
  });

  test("a hung conversion times out, answers JSON and is cleaned up", async () => {
    const started = Date.now();
    const message = await expectError(await api(slow, "convert", { name: "a.epub", to: "md" }, "x"), 504);
    assert.match(message, /timed out/i);
    assert.ok(Date.now() - started < 10_000);
    assert.deepEqual(await slow.leftovers(), []);
  });

  test("oversized bodies get a 413 (declared length and chunked)", async () => {
    const big = Buffer.alloc(200_000, 65);
    const message = await expectError(await api(slow, "info", { name: "a.epub" }, big), 413);
    assert.match(message, /too large/i);

    const chunked = await raw(slow, {
      method: "POST",
      path: "/api/convert?name=a.md&to=epub",
      headers: { Host: `127.0.0.1:${slow.port}`, "Transfer-Encoding": "chunked" },
      body: big,
    });
    assert.equal(chunked.status, 413);
    assert.match(JSON.parse(chunked.body.toString()).error, /too large/i);
    assert.deepEqual(await slow.leftovers(), []);

    // Exactly at the limit is accepted (and then runs into the fake binary's timeout, not a 413).
    const atLimit = await api(slow, "info", { name: "a.md" }, Buffer.alloc(1000, 65));
    assert.equal(atLimit.status, 200);
    assert.equal((await atLimit.json()).sizeBytes, 1000);
  });

  test("a missing binary gives a clear message and exit code 1", async () => {
    const child = spawn(process.execPath, [SERVER], {
      cwd: WEB,
      env: { PATH: process.env.PATH, PORT: "0", BOOKCONV_BIN: path.join(dir, "does-not-exist") },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let output = "";
    child.stdout.on("data", (c) => (output += c));
    child.stderr.on("data", (c) => (output += c));
    const code = await new Promise((r) => child.on("exit", r));
    assert.equal(code, 1);
    assert.match(output, /binary not found/);
    assert.match(output, /BOOKCONV_BIN/);
    assert.match(output, /does-not-exist/);
  });
});
