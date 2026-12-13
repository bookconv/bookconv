// Security and robustness tests for the local web server: the Markdown image rule, crafted EPUBs,
// request checks, the concurrency cap, timeouts, shutdown and startup failures.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import fs from "node:fs/promises";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { after, afterEach, before, describe, test } from "node:test";
import { buildZip, zipEntryNames } from "../server.mjs";
import {
  BIN, PNG, SERVER, WEB, run, sleep, startServer, api, raw, socketExchange, expectError, assertNoTempPath, unzip, fakeBinary,
} from "./helpers.mjs";

const LOCAL_IMAGES =
  "This Markdown file refers to image files on this computer. The web app converts the text only; " +
  "use the bookconv command line to include local images.";

const summaryOf = (res) => decodeURIComponent(res.headers.get("x-bookconv-summary"));

// ------------------------------------------------------------ Markdown and local images

describe("Markdown never pulls image files from this computer into the EPUB", () => {
  let srv;
  let scratch; // stands for "somewhere else on this computer"
  let secretPng;

  before(async () => {
    srv = await startServer();
    scratch = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-webtest-img-")));
    secretPng = path.join(scratch, "secret.png");
    await fs.writeFile(secretPng, PNG);
    await fs.writeFile(path.join(scratch, "secret.txt"), "TOP-SECRET-TEXT-7f3a");
    await fs.symlink(path.join(scratch, "secret.txt"), path.join(scratch, "link.png"));
    await fs.writeFile(path.join(scratch, "pic with space.jpg"), PNG);
  });

  after(async () => {
    await srv?.stop();
    if (scratch) await fs.rm(scratch, { recursive: true, force: true });
  });

  afterEach(async () => {
    assert.deepEqual(await srv.leftovers(), [], "temp directories must be removed after every request");
  });

  /** Convert Markdown and require the refusal: 422, only the message, no download headers, no book bytes. */
  async function refused(markdown, label) {
    const res = await api(srv, "convert", { name: "notes.md", to: "epub" }, markdown);
    const body = Buffer.from(await res.arrayBuffer());
    assert.equal(res.status, 422, `${label}: ${body.toString().slice(0, 200)}`);
    assert.deepEqual(JSON.parse(body.toString()), { error: LOCAL_IMAGES }, label);
    for (const header of ["content-disposition", "x-bookconv-filename", "x-bookconv-summary", "x-bookconv-ms"]) {
      assert.equal(res.headers.get(header), null, `${label}: ${header}`);
    }
    assert.ok(!body.includes(PNG.subarray(0, 8)) && !body.includes("PK") && !body.includes("TOP-SECRET"), label);
    assertNoTempPath(body.toString(), srv);
  }

  /** Convert Markdown and require a text-only EPUB: no image entry, none of the outside bytes. */
  async function textOnly(markdown, label) {
    const res = await api(srv, "convert", { name: "notes.md", to: "epub" }, markdown);
    const epub = Buffer.from(await res.arrayBuffer());
    assert.equal(res.status, 200, `${label}: ${epub.toString().slice(0, 200)}`);
    assert.match(summaryOf(res), /^\d+ chapters, 0 images\b/, label);
    const file = path.join(scratch, "out.epub");
    await fs.writeFile(file, epub);
    const names = await zipEntryNames(file);
    assert.ok(names.includes("OEBPS/content.opf"), label);
    for (const name of names) assert.match(name, /^(mimetype|META-INF\/container\.xml|OEBPS\/[\w.-]+\.(opf|xhtml|ncx|css))$/, label);
    assert.ok(!epub.includes(PNG.subarray(0, 8)) && !epub.includes("TOP-SECRET"), label);
    const { stdout } = await run("unzip", ["-p", file, "OEBPS/ch0001.xhtml"]);
    return { res, chapter: stdout };
  }

  test("an absolute path to a real image is refused, in every Markdown spelling", async () => {
    const forms = {
      inline: `# T\n\n![x](${secretPng})\n`,
      "angle brackets": `# T\n\n![x](<${secretPng}>)\n`,
      "with a title": `# T\n\n![x](${secretPng} "title")\n`,
      "reference style": `# T\n\n![x][pic]\n\n[pic]: ${secretPng}\n`,
      "collapsed reference": `# T\n\n![pic][]\n\n[pic]: ${secretPng}\n`,
      "percent-encoded": `# T\n\n![x](${secretPng.replace("secret", "%73ecret")})\n`,
      "inside a link": `# T\n\n[![x](${secretPng})](https://example.org/)\n`,
      "inside a table": `# T\n\n| a |\n| --- |\n| ![x](${secretPng}) |\n`,
      "space in the name": `# T\n\n![x](<${path.join(scratch, "pic with space.jpg")}>)\n`,
      "second chapter": `# One\n\ntext\n\n# Two\n\n![x](${secretPng})\n`,
      "next to a missing one": `# T\n\n![a](missing.png) ![x](${secretPng})\n`,
    };
    for (const [label, markdown] of Object.entries(forms)) await refused(markdown, label);
  });

  test("a ../ path that reaches a real image is refused", async () => {
    // The upload sits in <TMPDIR>/bookconv-web-XXXX/in/, so ../../planted.png is a file in TMPDIR.
    const planted = path.join(srv.tmp, "planted.png");
    await fs.writeFile(planted, PNG);
    try {
      await refused("# T\n\n![x](../../planted.png)\n", "../../");
      await refused("# T\n\n![x](%2e%2e/%2e%2e/planted.png)\n", "encoded ../../");
      await refused("# T\n\n![x](./../.././planted.png)\n", "./../.././");
      await refused(`# T\n\n![x](../../../${path.basename(srv.tmp)}/planted.png)\n`, "up and back down");
    } finally {
      await fs.rm(planted);
    }
  });

  test("an image-named symlink to another file is refused and its content is not sent", async () => {
    await refused(`# T\n\n![x](${path.join(scratch, "link.png")})\n`, "symlink");
  });

  test("a relative path finds nothing in the upload folder and stays a link", async () => {
    for (const src of ["pic.png", "images/pic.png", "./pic.png", "../pic.png", "../../../../../../nope.png", "notes.md", "../out/notes.epub"]) {
      const { res, chapter } = await textOnly(`# T\n\n![x](${src})\n`, src);
      assert.ok(chapter.includes(`<img src="${src}"`), `${src}: ${chapter}`);
      assert.match(summaryOf(res), /images not found, left as links/);
    }
  });

  test("an existing file that is not an image type is refused, not read", async () => {
    for (const file of [path.join(scratch, "secret.txt"), "/etc/hosts", "/etc/passwd"]) {
      await refused(`# T\n\n![x](${file})\n`, file);
    }
  });

  test("http(s) images are left as links and never fetched", async () => {
    let hits = 0;
    const listener = http.createServer((req, res) => {
      hits++;
      res.end(PNG);
    });
    await new Promise((r) => listener.listen(0, "127.0.0.1", r));
    try {
      const url = `http://127.0.0.1:${listener.address().port}/a.png`;
      const { chapter } = await textOnly(`# T\n\n![x](${url})\n\n![y](https://example.invalid/b.png)\n`, "http");
      assert.ok(chapter.includes(`<img src="${url}"`), chapter);
      assert.ok(chapter.includes('<img src="https://example.invalid/b.png"'), chapter);
      assert.equal(hits, 0, "the converter must not fetch remote images");
    } finally {
      await new Promise((r) => listener.close(r));
    }
  });

  test("data: URIs stay inline text and file: URLs are not read", async () => {
    const data = `data:image/png;base64,${Buffer.from("not really a png").toString("base64")}`;
    const { chapter } = await textOnly(`# T\n\n![x](${data})\n\n![y](file://${secretPng})\n`, "data and file URLs");
    assert.ok(chapter.includes(`<img src="${data}"`), chapter);
    assert.ok(chapter.includes(`<img src="file://${secretPng}"`), chapter);
  });

  test("raw HTML <img> tags are refused when they name an existing file and otherwise stay links", async () => {
    await refused(`# T\n\n<img src="${secretPng}">\n`, "html img");
    const { chapter } = await textOnly("# T\n\n<p><img src='../../x.png'/></p>\n", "html img, missing file");
    assert.ok(chapter.includes("../../x.png"), chapter);
  });

  test("a long or misleading list of missing images cannot break the summary header", async () => {
    const many = Array.from({ length: 400 }, (_, i) => `![x](missing-${i}-${"y".repeat(40)}.png)`).join("\n\n");
    const res = await api(srv, "convert", { name: "notes.md", to: "epub" }, `# T\n\n${many}\n`);
    await res.arrayBuffer();
    assert.equal(res.status, 200);
    const summary = summaryOf(res);
    assert.ok(Array.from(summary).length <= 300, String(summary.length));
    assert.match(summary, /^1 chapters, 0 images \(images not found/);

    // Text that imitates the binary's own summary must not hide a real embedded image.
    await refused(`# T\n\n![x](<a  (1 chapters, 0 images, 1ms)>)\n\n![y](${secretPng})\n`, "fake summary");
    const fake = await api(srv, "convert", { name: "notes.md", to: "epub" }, "# T\n\n![x](<a  (7 chapters, 9 images, 1ms)>)\n");
    await fake.arrayBuffer();
    assert.equal(fake.status, 200);
    assert.match(summaryOf(fake), /^1 chapters, 0 images \(/);
  });

  test("info for Markdown does not start the converter", async () => {
    const res = await api(srv, "info", { name: "notes.md" }, `# T\n\n![x](${secretPng})\n`);
    assert.equal(res.status, 200);
    assert.deepEqual((await res.json()).fields, []);
  });

  test("zipEntryNames reads back what buildZip wrote and rejects non-zips", async () => {
    const file = path.join(scratch, "probe.zip");
    const names = ["mimetype", "OEBPS/images/img0001.png", "ünï/çødé.txt", "empty"];
    await fs.writeFile(file, buildZip(names.map((name) => ({ name, data: Buffer.from(name === "empty" ? "" : "x".repeat(500)) }))));
    assert.deepEqual(await zipEntryNames(file), names);
    await fs.writeFile(file, "not a zip at all");
    await assert.rejects(zipEntryNames(file));
    await fs.writeFile(file, "");
    await assert.rejects(zipEntryNames(file));
  });
});

// ------------------------------------------------------------ crafted EPUBs

/** A small EPUB whose only image has the given manifest href and zip entry name. */
function craftedEpub({ href, entry, data = PNG, extraBody = "" }) {
  const opf =
    '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="u">' +
    '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="u">x</dc:identifier>' +
    "<dc:title>Crafted</dc:title><dc:language>en</dc:language></metadata><manifest>" +
    '<item id="c" href="c.xhtml" media-type="application/xhtml+xml"/>' +
    `<item id="i" href="${href}" media-type="image/png"/></manifest>` +
    '<spine><itemref idref="c"/><itemref idref="i"/></spine></package>';
  return buildZip([
    { name: "mimetype", data: Buffer.from("application/epub+zip") },
    {
      name: "META-INF/container.xml",
      data: Buffer.from(
        '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles>' +
          '<rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>',
      ),
    },
    { name: "OEBPS/content.opf", data: Buffer.from(opf) },
    {
      name: "OEBPS/c.xhtml",
      data: Buffer.from(`<html xmlns="http://www.w3.org/1999/xhtml"><body><p>Hi</p><img src="${href}"/>${extraBody}</body></html>`),
    },
    { name: entry, data },
  ]);
}

describe("crafted EPUBs cannot read or write outside their request folder", () => {
  let srv;
  let scratch;
  const SENTINEL = Buffer.from("OUTSIDE-FILE-SENTINEL-51c9");

  before(async () => {
    srv = await startServer();
    scratch = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-webtest-epub-")));
  });
  after(async () => {
    await srv?.stop();
    if (scratch) await fs.rm(scratch, { recursive: true, force: true });
  });

  test("image hrefs with ../, absolute paths, backslashes and odd names stay inside", async () => {
    // Files an escaping href would name, holding bytes that must never show up in a response.
    const outside = [path.join(srv.tmp, "x.png"), path.join(srv.tmp, "y.png")];
    for (const file of outside) await fs.writeFile(file, SENTINEL);
    const before = await run("find", [srv.tmp, "-mindepth", "1"]);

    const cases = [
      { href: "img/ok.png", entry: "OEBPS/img/ok.png" },
      { href: "../../x.png", entry: "../../x.png" },
      { href: "../../../x.png", entry: "../../../x.png" },
      { href: "../../../../y.png", entry: "OEBPS/../../../../y.png" },
      { href: "%2e%2e/%2e%2e/%2e%2e/x.png", entry: "x.png" },
      { href: `${srv.tmp}/x.png`, entry: `${srv.tmp.slice(1)}/x.png` },
      { href: "/etc/hosts", entry: "etc/hosts" },
      { href: "..\\..\\..\\x.png", entry: "OEBPS/..\\..\\..\\x.png" },
      { href: "a:b\rc.png", entry: "OEBPS/a:b\rc.png" },
      { href: "Crafted.md", entry: "OEBPS/Crafted.md" },
      { href: "img/ok.png", entry: "OEBPS/img/ok.png", extraBody: `<img src="${srv.tmp}/x.png"/><img src="file://${srv.tmp}/y.png"/><img src="../../../../../x.png"/>` },
    ];
    for (const [i, c] of cases.entries()) {
      const label = JSON.stringify(c.href);
      const epub = craftedEpub(c);
      const info = await api(srv, "info", { name: "Crafted.epub" }, epub);
      const infoText = await info.text();
      assert.ok([200, 422].includes(info.status), `${label} info -> ${info.status}`);
      assertNoTempPath(info.status === 200 ? "" : JSON.parse(infoText).error.replaceAll(srv.tmp.slice(1), ""), srv);

      const res = await api(srv, "convert", { name: "Crafted.epub", to: "md" }, epub);
      const body = Buffer.from(await res.arrayBuffer());
      assert.ok([200, 422].includes(res.status), `${label} -> ${res.status} ${body.toString().slice(0, 200)}`);
      assert.ok(!body.includes(SENTINEL), `${label}: bytes from outside the book were returned`);
      if (res.status === 200 && res.headers.get("content-type") === "application/zip") {
        const file = path.join(scratch, `crafted-${i}.zip`);
        await fs.writeFile(file, body);
        const names = await zipEntryNames(file);
        assert.equal(names[0], "Crafted.md", label);
        for (const name of names) {
          assert.doesNotMatch(name, /\\|[\u0000-\u001f]|:|^\//, `${label}: ${JSON.stringify(name)}`);
          assert.ok(!name.split("/").includes(".."), `${label}: ${name}`);
          assert.ok(name === "Crafted.md" || name.startsWith("Crafted_images/"), `${label}: ${name}`);
        }
        assert.equal(new Set(names).size, names.length, label);
      }
      assert.deepEqual((await srv.leftovers()).sort(), ["x.png", "y.png"], label);
    }
    // Nothing was created or changed next to the request folders.
    const afterwards = await run("find", [srv.tmp, "-mindepth", "1"]);
    assert.equal(afterwards.stdout, before.stdout);
    for (const file of outside) {
      assert.deepEqual(await fs.readFile(file), SENTINEL);
      await fs.rm(file);
    }
  });

  test("the same crafted books do not escape on the way to EPUB via Markdown", async () => {
    // EPUB -> Markdown keeps "![](/abs/path.png)" as text; feeding that Markdown back must not embed the file.
    const target = path.join(scratch, "real.png");
    await fs.writeFile(target, PNG);
    const epub = craftedEpub({ href: "img/ok.png", entry: "OEBPS/img/ok.png", extraBody: `<img src="${target}"/>` });
    const toMd = await api(srv, "convert", { name: "Crafted.epub", to: "md" }, epub);
    const body = Buffer.from(await toMd.arrayBuffer());
    assert.equal(toMd.status, 200, body.toString().slice(0, 200));
    const { file } = await unzip(body, scratch, "crafted.zip");
    const md = (await run("unzip", ["-p", file, "Crafted.md"])).stdout;
    assert.ok(md.includes(target), md);
    const back = await api(srv, "convert", { name: "Crafted.md", to: "epub" }, md);
    assert.equal(await expectError(back, 422), LOCAL_IMAGES);
    assert.deepEqual(await srv.leftovers(), []);
  });
});

// ------------------------------------------------------------ request checks

describe("request checks", () => {
  let srv;
  let hostHeader;

  before(async () => {
    srv = await startServer();
    hostHeader = `127.0.0.1:${srv.port}`;
  });
  after(() => srv?.stop());
  afterEach(async () => {
    assert.deepEqual(await srv.leftovers(), []);
  });

  test("Host must be this server's loopback name and port", async () => {
    const p = srv.port;
    const allowed = [`127.0.0.1:${p}`, `localhost:${p}`, `LOCALHOST:${p}`, `LocalHost:${p}`];
    const refused = [
      `[::1]:${p}`, "[::1]", `[::ffff:127.0.0.1]:${p}`, `[0:0:0:0:0:0:0:1]:${p}`,
      `127.0.0.1.:${p}`, `localhost.:${p}`, `localhost.localdomain:${p}`,
      "127.0.0.1", "localhost", "127.0.0.1:", `127.0.0.1:${p}0`, `127.0.0.1:0${p}`, `127.0.0.1:+${p}`, `127.0.0.1:${p + 1}`, "127.0.0.1:80",
      `0.0.0.0:${p}`, `127.1:${p}`, `2130706433:${p}`, `0x7f.0.0.1:${p}`, `127.0.0.2:${p}`,
      `evil.example:${p}`, "evil.example", `127.0.0.1:${p}.evil.example`, `localhost:${p}.evil.example`,
      `evil.example@127.0.0.1:${p}`, `127.0.0.1:${p}@evil.example`, `127.0.0.1:${p}/`, `127.0.0.1:${p},evil.example`,
      `http://127.0.0.1:${p}`, `127.0.0.1:${p} evil.example`, "",
    ];
    for (const host of allowed) {
      const res = await raw(srv, { path: "/api/health", headers: { Host: host } });
      assert.equal(res.status, 200, host);
    }
    for (const host of refused) {
      for (const target of ["/api/health", "/", "/styles.css"]) {
        const res = await raw(srv, { path: target, headers: { Host: host } });
        assert.equal(res.status, 403, `${JSON.stringify(host)} ${target}`);
        assert.equal(typeof JSON.parse(res.body.toString()).error, "string");
      }
    }
    const post = await raw(srv, { method: "POST", path: "/api/convert?name=a.md&to=epub", headers: { Host: `[::1]:${p}` }, body: "# x" });
    assert.equal(post.status, 403);
  });

  test("a missing or repeated Host header is refused", async () => {
    const none = await socketExchange(srv.port, "GET /api/health HTTP/1.0\r\n\r\n");
    assert.match(none.text, /^HTTP\/1\.1 40[03] /);
    const twice = await socketExchange(
      srv.port,
      `GET /api/health HTTP/1.1\r\nHost: ${hostHeader}\r\nHost: evil.example\r\nConnection: close\r\n\r\n`,
    );
    assert.match(twice.text, /^HTTP\/1\.1 40[03] /);
    const twiceSame = await socketExchange(
      srv.port,
      `GET /api/health HTTP/1.1\r\nHost: evil.example\r\nHost: ${hostHeader}\r\nConnection: close\r\n\r\n`,
    );
    assert.match(twiceSame.text, /^HTTP\/1\.1 40[03] /);
  });

  test("Origin, when present, must be this server", async () => {
    const p = srv.port;
    const ok = [`http://127.0.0.1:${p}`, `http://localhost:${p}`, `HTTP://LOCALHOST:${p}`];
    const bad = [
      "null", "", "http://evil.example", `http://evil.example:${p}`, `https://127.0.0.1:${p}`, `http://127.0.0.1:${p}/`,
      "http://127.0.0.1", `http://127.0.0.1:${p + 1}`, `http://[::1]:${p}`, `http://127.0.0.1.:${p}`, `http://localhost.:${p}`,
      `http://127.0.0.1:${p}.evil.example`, `http://evil.example#http://127.0.0.1:${p}`, `http://127.0.0.1:${p}@evil.example`,
      `file://`, `http://127.0.0.1:${p}, http://evil.example`, `ws://127.0.0.1:${p}`,
    ];
    for (const origin of ok) {
      const res = await raw(srv, { path: "/api/health", headers: { Host: hostHeader, Origin: origin } });
      assert.equal(res.status, 200, origin);
    }
    for (const origin of bad) {
      const get = await raw(srv, { path: "/api/health", headers: { Host: hostHeader, Origin: origin } });
      assert.equal(get.status, 403, JSON.stringify(origin));
      const post = await raw(srv, {
        method: "POST",
        path: "/api/convert?name=a.md&to=epub",
        headers: { Host: hostHeader, Origin: origin },
        body: "# x",
      });
      assert.equal(post.status, 403, JSON.stringify(origin));
      assert.equal(post.headers["content-disposition"], undefined);
    }
    const two = await socketExchange(
      srv.port,
      `GET /api/health HTTP/1.1\r\nHost: ${hostHeader}\r\nOrigin: http://${hostHeader}\r\nOrigin: http://evil.example\r\nConnection: close\r\n\r\n`,
    );
    assert.match(two.text, /^HTTP\/1\.1 403 /);
  });

  test("Sec-Fetch-Site: other sites may link to the page but not call the API or load files", async () => {
    const h = (extra) => ({ Host: hostHeader, ...extra });
    const nav = { "Sec-Fetch-Mode": "navigate", "Sec-Fetch-Dest": "document" };
    const expectations = [
      [200, "GET", "/api/health", { "Sec-Fetch-Site": "same-origin" }],
      [200, "GET", "/", { "Sec-Fetch-Site": "none", ...nav }],
      [200, "GET", "/", { "Sec-Fetch-Site": "cross-site", ...nav }],
      [200, "GET", "/", { "Sec-Fetch-Site": "same-site", ...nav }],
      [403, "GET", "/api/health", { "Sec-Fetch-Site": "cross-site", ...nav }],
      [403, "GET", "/api/health", { "Sec-Fetch-Site": "cross-site", "Sec-Fetch-Mode": "no-cors", "Sec-Fetch-Dest": "image" }],
      [403, "GET", "/api/health", { "Sec-Fetch-Site": "same-site", "Sec-Fetch-Mode": "cors" }],
      [403, "GET", "/app.js", { "Sec-Fetch-Site": "cross-site", "Sec-Fetch-Mode": "no-cors", "Sec-Fetch-Dest": "script" }],
      [403, "GET", "/", { "Sec-Fetch-Site": "cross-site", "Sec-Fetch-Mode": "navigate", "Sec-Fetch-Dest": "iframe" }],
      [403, "POST", "/api/convert?name=a.md&to=epub", { "Sec-Fetch-Site": "cross-site", "Sec-Fetch-Mode": "no-cors" }],
      [403, "POST", "/api/convert?name=a.md&to=epub", { "Sec-Fetch-Site": "same-site", "Sec-Fetch-Mode": "cors" }],
      [403, "POST", "/api/info?name=a.md", { "Sec-Fetch-Site": "bogus" }],
      [200, "POST", "/api/info?name=a.md", { "Sec-Fetch-Site": "same-origin", Origin: `http://${hostHeader}` }],
    ];
    for (const [status, method, target, extra] of expectations) {
      const res = await raw(srv, { method, path: target, headers: h(extra), body: method === "POST" ? "# x" : undefined });
      assert.equal(res.status, status, `${method} ${target} ${JSON.stringify(extra)}`);
    }
  });

  test("no response grants cross-origin access", async () => {
    for (const [method, target] of [["GET", "/"], ["GET", "/api/health"], ["OPTIONS", "/api/convert"], ["OPTIONS", "/"], ["GET", "/nope"]]) {
      const res = await raw(srv, {
        method,
        path: target,
        headers: { Host: hostHeader, "Access-Control-Request-Method": "POST", "Access-Control-Request-Headers": "content-type" },
      });
      for (const name of Object.keys(res.headers)) assert.doesNotMatch(name, /^access-control-/i, `${method} ${target}`);
      assert.equal(res.headers["x-frame-options"], "DENY");
      assert.equal(res.headers["cross-origin-resource-policy"], "same-origin");
      assert.equal(res.headers["x-content-type-options"], "nosniff");
    }
  });

  test("methods: only GET/HEAD for files and the one documented method per endpoint", async () => {
    for (const method of ["PUT", "DELETE", "PATCH", "OPTIONS", "HEAD", "GET", "TRACE", "PROPFIND"]) {
      for (const target of ["/api/convert?name=a.md&to=epub", "/api/info?name=a.md"]) {
        const res = await raw(srv, { method, path: target });
        assert.equal(res.status, 405, `${method} ${target}`);
        assert.equal(res.headers.allow, "POST");
        if (method !== "HEAD") assert.equal(typeof JSON.parse(res.body.toString()).error, "string");
      }
    }
    for (const method of ["POST", "PUT", "DELETE", "PATCH", "OPTIONS", "HEAD", "TRACE"]) {
      const res = await raw(srv, { method, path: "/api/health" });
      assert.equal(res.status, 405, method);
      assert.equal(res.headers.allow, "GET");
    }
    for (const method of ["POST", "PUT", "DELETE", "PATCH", "OPTIONS", "TRACE", "PROPFIND"]) {
      for (const target of ["/", "/index.html", "/missing"]) {
        const res = await raw(srv, { method, path: target, body: method === "TRACE" ? undefined : "x" });
        assert.equal(res.status, 405, `${method} ${target}`);
        assert.equal(res.headers.allow, "GET, HEAD");
      }
    }
    const head = await raw(srv, { method: "HEAD", path: "/" });
    assert.equal(head.status, 200);
    assert.equal(head.body.length, 0);
    assert.equal(Number(head.headers["content-length"]), (await fs.stat(path.join(WEB, "public", "index.html"))).size);
    // An unknown method name is turned away by the HTTP parser and the server keeps running.
    const odd = await socketExchange(srv.port, `BREW / HTTP/1.1\r\nHost: ${hostHeader}\r\nConnection: close\r\n\r\n`);
    assert.match(odd.text, /^HTTP\/1\.1 (400|405) /);
    const connect = await socketExchange(srv.port, `CONNECT example.org:443 HTTP/1.1\r\nHost: example.org:443\r\n\r\n`, { waitMs: 3000 });
    assert.doesNotMatch(connect.text, /^HTTP\/1\.1 2/);
  });

  test("static: encoded, double-encoded, NUL and dot-file paths never leave public/", async () => {
    const attempts = [
      "/%252e%252e/server.mjs", "/%252e%252e%252fserver.mjs", "/%25252e%25252e/server.mjs", "/..%252fserver.mjs",
      "/%2e%2e%2fserver.mjs", "/.%2e/server.mjs", "/%2e./server.mjs", "/%2E%2E/%2E%2E/server.mjs",
      "/....//server.mjs", "/..././server.mjs", "/fonts/../../server.mjs", "/fonts/%2e%2e/%2e%2e/server.mjs",
      "/..;/server.mjs", "/..%00/server.mjs", "/%00", "/%00/../server.mjs", "/index.html%00", "/server.mjs%00.html",
      "/..%5c..%5cserver.mjs", "/%5c..%5cserver.mjs", "/..%c0%afserver.mjs", "/%c0%ae%c0%ae/server.mjs", "/%ff", "/%",
      "/%2e%2e/package.json", "/../package.json", "/../README.md", "/../test/server.test.mjs",
      "/.git/config", "/.env", "/.gitignore", "/fonts/.hidden", "/%2egitignore", "/.", "/..", "/%2e%2e",
      "/%2fetc%2fpasswd", "//etc/passwd", "///etc/passwd", "/etc/passwd", "/C:/Windows/win.ini", "/file:///etc/passwd",
      "/api/../server.mjs", "/api%2fhealth", "/api/health/..%2f..%2fserver.mjs", "/API/health",
    ];
    const serverSource = await fs.readFile(SERVER, "utf8");
    for (const p of attempts) {
      const res = await raw(srv, { path: p });
      assert.ok([400, 403, 404].includes(res.status), `${p} -> ${res.status}`);
      const body = res.body.toString();
      assert.ok(!body.includes("createServer") && !body.includes("root:") && !body.includes('"devDependencies"'), p);
      assert.notEqual(body, serverSource, p);
      assert.equal(typeof JSON.parse(body).error, "string", p);
    }
    // A request target that is not a path (absolute-form, authority-form or "*") is not served either.
    for (const target of [`http://evil.example/`, `http://${hostHeader}/../server.mjs`, "*", "index.html"]) {
      const out = await socketExchange(srv.port, `GET ${target} HTTP/1.1\r\nHost: ${hostHeader}\r\nConnection: close\r\n\r\n`);
      assert.match(out.text, /^HTTP\/1\.1 4\d\d /, target);
      assert.ok(!out.text.includes("createServer"), target);
    }
    // A raw NUL byte or a space in the target never reaches the file lookup.
    const nul = await socketExchange(srv.port, `GET /index.html\0.css HTTP/1.1\r\nHost: ${hostHeader}\r\nConnection: close\r\n\r\n`);
    assert.match(nul.text, /^HTTP\/1\.1 4\d\d /);
    // A symlink inside public/ would not be followed out of it (checked by real path).
    assert.equal((await raw(srv, { path: "/index.html" })).status, 200);
  });

  test("file names cannot inject or break download headers", async () => {
    const names = [
      "a\r\nSet-Cookie: pwned=1\r\n\r\n<script>.md",
      "a\nX-Injected: 1.md",
      "a\rb.md",
      'evil"; filename="run.exe.md',
      'q"uo"te.md',
      "back\\slash\\file.md",
      "semi;colon=1.md",
      "per%0d%0acent%22.md",
      "tab\there.md",
      "nul\u0000byte.md",
      "\u202Egnp.exe.md",
      "bell\u0007.md",
      "line\u2028sep\u2029.md",
      "Ünïcödé — 名前 🙂.md",
      "عربى.md",
      "'single' (paren) *star*.md",
      "𝒻𝒶𝓃𝒸𝓎.md",
      "\uFEFFbom.md",
      "x".repeat(900) + ".md",
    ];
    for (const name of names) {
      const res = await raw(srv, {
        method: "POST",
        path: `/api/convert?name=${encodeURIComponent(name)}&to=epub`,
        headers: { Host: hostHeader, "Content-Type": "application/octet-stream" },
        body: "# Title\n\nText.\n",
      });
      const label = JSON.stringify(name.slice(0, 40));
      assert.equal(res.status, 200, label);
      const headerNames = res.rawHeaders.filter((_, i) => i % 2 === 0).map((n) => n.toLowerCase());
      for (const n of headerNames) assert.ok(!["set-cookie", "x-injected"].includes(n), label);
      assert.equal(headerNames.filter((n) => n === "content-disposition").length, 1, label);
      for (let i = 1; i < res.rawHeaders.length; i += 2) assert.doesNotMatch(res.rawHeaders[i], /[\r\n\u0000]/, label);
      const cd = res.headers["content-disposition"];
      const m = /^attachment; filename="([\x20-\x7e]*)"; filename\*=UTF-8''([A-Za-z0-9%._~!$&+^`|#-]+)$/.exec(cd);
      assert.ok(m, `${label}: ${cd}`);
      assert.doesNotMatch(m[1], /["\\%;]/, label); // nothing that could end or confuse the quoted value
      assert.ok(m[1].endsWith(".epub"), label);
      const decoded = decodeURIComponent(m[2]);
      assert.equal(decodeURIComponent(res.headers["x-bookconv-filename"]), decoded, label);
      assert.match(res.headers["x-bookconv-filename"], /^[A-Za-z0-9%._~!'()*-]+$/, label);
      assert.doesNotMatch(decoded, /[\u0000-\u001f\u007f\u2028\u2029\u202e\ufeff"\\/<>|?*:]/u, label);
      assert.ok(decoded.endsWith(".epub") && !/^[.-]/.test(decoded), label);
      assert.equal(res.body.subarray(0, 2).toString(), "PK", label);

      // The JSON from /api/info echoes the name as data, never as a header.
      const info = await raw(srv, { method: "POST", path: `/api/info?name=${encodeURIComponent(name)}`, body: "# x" });
      assert.equal(info.status, 200, label);
      assert.equal(JSON.parse(info.body.toString()).name, name, label);
      assert.equal(info.headers["content-disposition"], undefined);
    }
  });

  test("query: repeated parameters are refused and over-long values do not reach the converter", async () => {
    const md = "# x\n";
    const dup = [
      "name=a.md&name=b.epub&to=epub",
      "name=a.md&to=epub&to=md",
      "name=a.md&to=epub&title=A&title=--help",
      "name=a.md&to=epub&author=A&author=B",
      "name=a.md&to=epub&lang=en&lang=fr",
      "name=a.epub&name=a.md&to=epub",
      "name=a.md&to=epub&name=",
    ];
    for (const qs of dup) {
      const res = await raw(srv, { method: "POST", path: `/api/convert?${qs}`, body: md });
      assert.equal(res.status, 400, qs);
      assert.match(JSON.parse(res.body.toString()).error, /more than once/, qs);
    }
    const dupInfo = await raw(srv, { method: "POST", path: "/api/info?name=a.epub&name=b.md", body: md });
    assert.equal(dupInfo.status, 400);
    // Unknown parameters are ignored, even when repeated.
    const extra = await raw(srv, { method: "POST", path: "/api/convert?name=a.md&to=epub&x=1&x=2&cwd=/etc", body: md });
    assert.equal(extra.status, 200);

    for (const [key, length] of [["title", 301], ["author", 5000], ["lang", 36], ["name", 1001]]) {
      const params = { name: "a.md", to: "epub", [key]: key === "name" ? "n".repeat(length - 3) + ".md" : "v".repeat(length) };
      await expectError(await api(srv, "convert", params, md), 400);
    }
    // Far beyond any limit: Node's header-size cap answers before our code runs, and the server stays up.
    const huge = await socketExchange(
      srv.port,
      `POST /api/convert?name=a.md&to=epub&title=${"A".repeat(100_000)} HTTP/1.1\r\nHost: ${hostHeader}\r\nContent-Length: 3\r\n\r\n# x`,
    );
    assert.match(huge.text, /^HTTP\/1\.1 431 /);
    assert.ok(huge.closed);
    const manyHeaders = await socketExchange(
      srv.port,
      `GET /api/health HTTP/1.1\r\nHost: ${hostHeader}\r\n${"X-Pad: y\r\n".repeat(5000)}\r\n`,
    );
    assert.match(manyHeaders.text, /^HTTP\/1\.1 431 /);
    assert.equal((await fetch(`${srv.base}/api/health`)).status, 200);
  });

  test("Content-Length that does not match the body", async () => {
    const head = (extra) => `POST /api/convert?name=a.md&to=epub HTTP/1.1\r\nHost: ${hostHeader}\r\n${extra}\r\n`;

    // Shorter body than declared, then the client hangs up: nothing is converted, nothing is left behind.
    const short = await socketExchange(srv.port, head("Content-Length: 5000\r\n") + "# only a little", { end: true, waitMs: 3000 });
    assert.doesNotMatch(short.text, /^HTTP\/1\.1 200/);
    assert.ok(!short.text.includes("PK"));
    assert.deepEqual(await srv.leftovers(), []);

    // Longer body than declared: only the declared bytes are the upload; the rest is not a valid request.
    const long = await socketExchange(srv.port, head("Content-Length: 7\r\n") + "# Short\n\n![x](/etc/hosts.png) trailing bytes\r\n\r\n", { waitMs: 3000 });
    // The parser can reject the malformed next request before conversion finishes.
    assert.match(long.text, /HTTP\/1\.1 400 Bad Request/);
    if (long.text.startsWith("HTTP/1.1 200 ")) {
      assert.equal(long.text.match(/HTTP\/1\.1 200 /g).length, 1);
      assert.match(long.text, /X-Bookconv-Summary: 1%20chapters%2C%200%20images\r\n/);
    } else {
      assert.match(long.text, /^HTTP\/1\.1 400 /);
      assert.doesNotMatch(long.text, /HTTP\/1\.1 200 |PK/);
    }
    assert.deepEqual(await srv.leftovers(), []);

    // Conflicting or malformed framing is rejected by the HTTP parser.
    for (const extra of [
      "Content-Length: 3\r\nTransfer-Encoding: chunked\r\n",
      "Content-Length: 3\r\nContent-Length: 4\r\n",
      "Content-Length: -1\r\n",
      "Content-Length: 3x\r\n",
      "Content-Length: 0x10\r\n",
      "Transfer-Encoding: chunked, identity\r\n",
      "Transfer-Encoding: gzip\r\n",
    ]) {
      const out = await socketExchange(srv.port, head(extra) + "3\r\n# x\r\n0\r\n\r\n", { waitMs: 3000, end: true });
      assert.match(out.text, /^HTTP\/1\.1 400 /, extra);
    }
    // No body at all for an upload endpoint.
    const empty = await socketExchange(srv.port, head("Content-Length: 0\r\nConnection: close\r\n"));
    assert.match(empty.text, /^HTTP\/1\.1 400 /);
    assert.match(empty.text, /empty/);
    const noLength = await socketExchange(srv.port, head("Connection: close\r\n"));
    assert.match(noLength.text, /^HTTP\/1\.1 400 /);
    assert.equal((await fetch(`${srv.base}/api/health`)).status, 200);
  });

  test("failed conversions name only the uploaded file, never a temp path or another request's file", async () => {
    const failing = [
      ["first-broken.epub", "md", Buffer.from("junk one")],
      ["second-broken.epub", "md", Buffer.from("PK\u0003\u0004 not really")],
      ["third-broken.mobi", "epub", Buffer.from("junk three")],
      ["fourth-broken.azw3", "md", Buffer.alloc(4096, 7)],
      ["fifth-broken.md", "epub", Buffer.from([0xff, 0xfe, 0x00, 0xc3, 0x28])],
      ["sixth-empty.md", "epub", Buffer.from("   \n\n")],
      ["seventh-broken.prc", "md", Buffer.concat([Buffer.alloc(60), Buffer.from("BOOKMOBI"), Buffer.alloc(200)])],
    ];
    const results = await Promise.all(
      [...failing, ...failing].map(async ([name, to, body]) => {
        const res = await api(srv, "convert", { name, to }, body);
        return { name, message: await expectError(res, 422), headers: res.headers };
      }),
    );
    const infoResults = await Promise.all(
      failing.filter(([name]) => !name.endsWith(".md")).map(async ([name, , body]) => {
        const res = await api(srv, "info", { name }, body);
        return { name, message: await expectError(res, 422), headers: res.headers };
      }),
    );
    for (const { name, message, headers } of [...results, ...infoResults]) {
      assertNoTempPath(message, srv);
      assert.doesNotMatch(message, /^error:/i, message);
      assert.doesNotMatch(message, /\/(in|out|tmp)\//, message);
      for (const [other] of failing) if (other !== name) assert.ok(!message.includes(other), `${name}: ${message}`);
      assert.equal(headers.get("content-disposition"), null);
      assert.equal(headers.get("x-bookconv-filename"), null);
    }
    assert.ok(results.some((r) => r.message.includes(r.name)), "at least the EPUB errors name the uploaded file");
  });
});

// ------------------------------------------------------------ concurrency cap

describe("concurrency cap and queue", () => {
  let dir;
  let fake;
  let srv;

  before(async () => {
    dir = await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-webtest-queue-"));
    fake = await fakeBinary(dir, { seconds: 0.8 });
    // The time limit is shorter than the time the last requests spend waiting.
    srv = await startServer({ BOOKCONV_BIN: fake.file, BOOKCONV_CONCURRENCY: "2", BOOKCONV_QUEUE: "3", BOOKCONV_TIMEOUT_MS: "1300" });
  });
  after(async () => {
    await srv?.stop();
    if (dir) await fs.rm(dir, { recursive: true, force: true });
  });

  const convert = (name, init) => api(srv, "convert", { name, to: "md" }, "x", init);
  const untilLogged = async (count) => {
    for (let i = 0; i < 200 && (await fake.lines()).length < count; i++) await sleep(20);
  };

  test("at most N run at once, the rest wait in order, and a full queue answers 503", async () => {
    await fs.writeFile(fake.log, "");
    const started = Date.now();
    const pending = [];
    for (const name of ["q1.epub", "q2.epub", "q3.epub", "q4.epub", "q5.epub"]) {
      pending.push(convert(name));
      await sleep(70);
    }
    // Two are running and three are waiting: the queue is full.
    const overflow = await convert("q6.epub");
    assert.equal(overflow.headers.get("retry-after"), "5");
    assert.match(await expectError(overflow, 503), /busy/i);
    const overflowInfo = await api(srv, "info", { name: "q7.epub" }, "x");
    assert.equal(overflowInfo.headers.get("retry-after"), "5");
    await expectError(overflowInfo, 503);
    // Markdown info needs no converter, so it is answered even now.
    assert.equal((await api(srv, "info", { name: "q8.md" }, "# x")).status, 200);
    assert.equal((await fetch(`${srv.base}/api/health`)).status, 200);

    const responses = await Promise.all(pending);
    for (const res of responses) {
      assert.equal(res.status, 200, await res.clone().text());
      assert.equal(await res.text(), "# converted\n");
    }
    // Three rounds of 0.8 s: the last request waited longer than the 1.3 s limit and still succeeded.
    assert.ok(Date.now() - started >= 2300, `finished after ${Date.now() - started} ms`);

    const lines = await fake.lines();
    let running = 0;
    let peak = 0;
    for (const line of lines) {
      running += line.startsWith("start ") ? 1 : -1;
      peak = Math.max(peak, running);
    }
    assert.equal(peak, 2, lines.join(" | "));
    assert.deepEqual(lines.filter((l) => l.startsWith("start ")).map((l) => l.slice(6)), ["q1.epub", "q2.epub", "q3.epub", "q4.epub", "q5.epub"]);
    assert.ok(!lines.join().includes("q6") && !lines.join().includes("q7"));
    assert.deepEqual(await srv.leftovers(), []);
  });

  test("a request whose client disconnects while queued never runs", async () => {
    await fs.writeFile(fake.log, "");
    const a = convert("d1.epub");
    await sleep(70);
    const b = convert("d2.epub");
    await sleep(70);
    const gone = new AbortController();
    const c = convert("d3-gone.epub", { signal: gone.signal });
    await sleep(70);
    const d = convert("d4.epub");
    await sleep(150);
    gone.abort();
    await assert.rejects(c);
    for (const res of await Promise.all([a, b, d])) {
      assert.equal(res.status, 200);
      await res.arrayBuffer();
    }
    await untilLogged(6);
    await sleep(900); // long enough for d3 to have run if it were still queued
    const lines = await fake.lines();
    assert.deepEqual(lines.filter((l) => l.startsWith("start ")).map((l) => l.slice(6)), ["d1.epub", "d2.epub", "d4.epub"]);
    assert.deepEqual(await srv.leftovers(), []);
    // The slot count is intact afterwards: two more run side by side.
    await fs.writeFile(fake.log, "");
    const again = await Promise.all([convert("e1.epub"), convert("e2.epub")]);
    for (const res of again) assert.equal(res.status, 200);
    assert.deepEqual((await fake.lines()).slice(0, 2).map((l) => l.slice(0, 5)), ["start", "start"]);
  });

  test("the time limit still applies to a conversion once it runs", async () => {
    const slowDir = await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-webtest-slow-"));
    const slowFake = await fakeBinary(slowDir, { seconds: 20 });
    const slow = await startServer({ BOOKCONV_BIN: slowFake.file, BOOKCONV_CONCURRENCY: "1", BOOKCONV_TIMEOUT_MS: "300" });
    try {
      const both = await Promise.all([
        api(slow, "convert", { name: "t1.epub", to: "md" }, "x"),
        api(slow, "convert", { name: "t2.epub", to: "md" }, "x"),
      ]);
      for (const res of both) assert.match(await expectError(res, 504), /timed out/i);
      assert.deepEqual((await slowFake.lines()).filter((l) => l.startsWith("start ")).length, 2);
      assert.deepEqual(await slow.leftovers(), []);
    } finally {
      await slow.stop();
      await fs.rm(slowDir, { recursive: true, force: true });
    }
  });

  test("invalid settings are rejected at startup", async () => {
    for (const env of [{ BOOKCONV_CONCURRENCY: "0" }, { BOOKCONV_CONCURRENCY: "many" }, { BOOKCONV_QUEUE: "-1" }, { PORT: "70000" }]) {
      const child = spawn(process.execPath, [SERVER], { cwd: WEB, env: { PATH: process.env.PATH, PORT: "0", ...env }, stdio: ["ignore", "pipe", "pipe"] });
      let output = "";
      child.stderr.on("data", (c) => (output += c));
      const code = await new Promise((r) => child.on("exit", r));
      assert.equal(code, 1, JSON.stringify(env));
      assert.match(output, new RegExp(`Invalid ${Object.keys(env)[0]}=`));
    }
  });
});

// ------------------------------------------------------------ slow clients

describe("slow and silent clients", () => {
  let dir;
  let srv;

  before(async () => {
    dir = await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-webtest-idle-"));
    const fake = await fakeBinary(dir, { seconds: 2 });
    srv = await startServer({ BOOKCONV_BIN: fake.file, BOOKCONV_HEADERS_TIMEOUT_MS: "400", BOOKCONV_REQUEST_TIMEOUT_MS: "1200" });
  });
  after(async () => {
    await srv?.stop();
    if (dir) await fs.rm(dir, { recursive: true, force: true });
  });

  test("a connection that never finishes its headers is closed", async () => {
    const host = `127.0.0.1:${srv.port}`;
    const partial = await socketExchange(srv.port, `GET /api/health HTTP/1.1\r\nHost: ${host}\r\nX-Slow: `, { waitMs: 6000 });
    assert.ok(partial.closed, "the server should close a connection with unfinished headers");
    assert.ok(partial.ms < 5000, `${partial.ms} ms`);
    assert.match(partial.text, /^(HTTP\/1\.1 408 |$)/);
    const firstLineOnly = await socketExchange(srv.port, "GET / HTTP/1.1\r\n", { waitMs: 6000 });
    assert.ok(firstLineOnly.closed);
  });

  test("an upload that stalls is closed and cleaned up", async () => {
    const host = `127.0.0.1:${srv.port}`;
    const stalled = await socketExchange(
      srv.port,
      `POST /api/convert?name=a.epub&to=md HTTP/1.1\r\nHost: ${host}\r\nContent-Length: 100000\r\n\r\n${"x".repeat(1000)}`,
      { waitMs: 8000 },
    );
    assert.ok(stalled.closed, "the server should close a stalled upload");
    assert.ok(stalled.ms < 7000, `${stalled.ms} ms`);
    assert.doesNotMatch(stalled.text, /^HTTP\/1\.1 200/);
    assert.deepEqual(await srv.leftovers(), []);
  });

  test("a conversion that outlasts the request timeout is still answered", async () => {
    // The limits above cover receiving the request, not the time the converter takes (2 s here).
    const res = await api(srv, "convert", { name: "a.epub", to: "md" }, "x");
    assert.equal(res.status, 200);
    assert.equal(await res.text(), "# converted\n");
    assert.deepEqual(await srv.leftovers(), []);
  });
});

// ------------------------------------------------------------ shutdown and startup

describe("shutdown and startup", () => {
  let dir;

  before(async () => {
    dir = await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-webtest-stop-"));
  });
  after(async () => {
    if (dir) await fs.rm(dir, { recursive: true, force: true });
  });

  for (const signal of ["SIGTERM", "SIGINT"]) {
    test(`${signal}: running conversions finish, waiting ones get 503, temp folders go, exit code 0`, async () => {
      const fake = await fakeBinary(dir, { seconds: 1, name: `fake-${signal}` });
      const srv = await startServer({ BOOKCONV_BIN: fake.file, BOOKCONV_CONCURRENCY: "1" });
      const running = api(srv, "convert", { name: "run.epub", to: "md" }, "x");
      await sleep(200);
      const waiting = api(srv, "convert", { name: "wait.epub", to: "md" }, "x");
      await sleep(200);
      assert.equal((await fs.readdir(srv.tmp)).length, 2);
      const started = Date.now();
      srv.child.kill(signal);

      const queued = await waiting;
      assert.match(await expectError(queued, 503), /shutting down/i);
      const res = await running;
      assert.equal(res.status, 200);
      assert.equal(await res.text(), "# converted\n");

      const exit = await srv.exited;
      assert.deepEqual(exit, { code: 0, signal: null });
      assert.ok(Date.now() - started < 4000, `exit took ${Date.now() - started} ms`);
      assert.deepEqual(await fs.readdir(srv.tmp), []);
      assert.deepEqual((await fake.lines()).map((l) => l.split(" ")[0]), ["start", "end"]);
      await assert.rejects(fetch(`${srv.base}/api/health`));
      await srv.stop();
    });
  }

  test("a conversion still running after 5 s is stopped; exit code 0 and nothing left behind", async () => {
    const fake = await fakeBinary(dir, { seconds: 30, name: "fake-stuck" });
    const srv = await startServer({ BOOKCONV_BIN: fake.file });
    const stuck = api(srv, "convert", { name: "stuck.epub", to: "md" }, "x");
    stuck.catch(() => {});
    await sleep(300);
    assert.equal((await fs.readdir(srv.tmp)).length, 1);
    const started = Date.now();
    srv.child.kill("SIGTERM");
    // New requests on a fresh connection are no longer accepted while it waits.
    await sleep(200);
    await assert.rejects(fetch(`${srv.base}/api/health`));
    const exit = await srv.exited;
    const took = Date.now() - started;
    assert.deepEqual(exit, { code: 0, signal: null });
    assert.ok(took >= 4500 && took < 8000, `exit took ${took} ms`);
    assert.deepEqual(await fs.readdir(srv.tmp), []);
    await assert.rejects(stuck.then((res) => res.arrayBuffer()));
    await srv.stop();
  });

  test("a second signal stops at once", async () => {
    const fake = await fakeBinary(dir, { seconds: 30, name: "fake-twice" });
    const srv = await startServer({ BOOKCONV_BIN: fake.file });
    const stuck = api(srv, "convert", { name: "stuck.epub", to: "md" }, "x");
    stuck.catch(() => {});
    await sleep(300);
    const started = Date.now();
    srv.child.kill("SIGINT");
    await sleep(200);
    srv.child.kill("SIGINT");
    assert.deepEqual(await srv.exited, { code: 0, signal: null });
    assert.ok(Date.now() - started < 3000);
    assert.deepEqual(await fs.readdir(srv.tmp), []);
    await srv.stop();
  });

  test("an idle server stops at once, even with open keep-alive connections", async () => {
    const srv = await startServer();
    const agent = new http.Agent({ keepAlive: true });
    await new Promise((resolve, reject) => {
      http.get({ host: "127.0.0.1", port: srv.port, path: "/api/health", agent }, (res) => res.resume().on("end", resolve)).on("error", reject);
    });
    const idle = net.connect({ host: "127.0.0.1", port: srv.port }); // connected, nothing sent
    idle.on("error", () => {});
    await sleep(100);
    const started = Date.now();
    srv.child.kill("SIGTERM");
    assert.deepEqual(await srv.exited, { code: 0, signal: null });
    assert.ok(Date.now() - started < 3000, `exit took ${Date.now() - started} ms`);
    agent.destroy();
    idle.destroy();
    await srv.stop();
  });

  test("folders the server did not create are never removed, at startup or at exit", async () => {
    const tmp = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-webtest-keep-")));
    const stale = path.join(tmp, "bookconv-web-stale1");
    await fs.mkdir(path.join(stale, "in"), { recursive: true });
    await fs.writeFile(path.join(stale, "in", "old.epub"), "left by an earlier run");
    await fs.writeFile(path.join(tmp, "bookconv-123-456.epub"), "someone else's file");
    const child = spawn(process.execPath, [SERVER], { cwd: WEB, env: { PATH: process.env.PATH, PORT: "0", TMPDIR: tmp }, stdio: ["ignore", "pipe", "pipe"] });
    try {
      const port = await new Promise((resolve, reject) => {
        let log = "";
        child.stdout.on("data", (c) => {
          log += c;
          const m = /127\.0\.0\.1:(\d+)\//.exec(log);
          if (m) resolve(Number(m[1]));
        });
        child.on("exit", () => reject(new Error("server exited")));
      });
      const res = await fetch(`http://127.0.0.1:${port}/api/convert?name=a.md&to=epub`, { method: "POST", body: "# x\n" });
      assert.equal(res.status, 200);
      await res.arrayBuffer();
      child.kill("SIGTERM");
      await new Promise((r) => child.once("exit", r));
      assert.deepEqual((await fs.readdir(tmp)).sort(), ["bookconv-123-456.epub", "bookconv-web-stale1"]);
      assert.equal(await fs.readFile(path.join(stale, "in", "old.epub"), "utf8"), "left by an earlier run");
    } finally {
      child.kill("SIGKILL");
      await fs.rm(tmp, { recursive: true, force: true });
    }
  });

  test("a port that is already in use gives a clear message and exit code 1", async () => {
    const srv = await startServer();
    try {
      const child = spawn(process.execPath, [SERVER], {
        cwd: WEB,
        env: { PATH: process.env.PATH, PORT: String(srv.port), TMPDIR: srv.tmp },
        stdio: ["ignore", "pipe", "pipe"],
      });
      let stdout = "";
      let stderr = "";
      child.stdout.on("data", (c) => (stdout += c));
      child.stderr.on("data", (c) => (stderr += c));
      const code = await new Promise((r) => child.on("exit", r));
      assert.equal(code, 1);
      assert.match(stderr, new RegExp(`Port ${srv.port} .*already in use`));
      assert.match(stderr, /PORT=/);
      assert.doesNotMatch(stderr, /\n\s+at /, "no stack trace");
      assert.equal(stdout, "");
      // The server that owns the port is unaffected.
      assert.equal((await fetch(`${srv.base}/api/health`)).status, 200);
      assert.deepEqual(await srv.leftovers(), []);
    } finally {
      await srv.stop();
    }
  });

  test("the real binary is what the default configuration runs", async () => {
    assert.ok(existsSync(BIN), "build the binary first: cargo build --release --locked");
  });
});
