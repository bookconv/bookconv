// Shared fixtures and helpers for the bookconv web UI end-to-end tests.
import { test as base, expect } from "@playwright/test";
import { execFile, execFileSync } from "node:child_process";
import { existsSync, statSync } from "node:fs";
import fs from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const run = promisify(execFile);
const HERE = path.dirname(fileURLToPath(import.meta.url));
export const REPO = path.resolve(HERE, "..", "..");
export const BIN = path.join(REPO, "target", "release", "bookconv");
const CORPUS = path.join(REPO, "corpus", "books");
// Same location and approach as web/test/server.test.mjs (see tests/KINDLE.md).
const KINDLE_SAMPLES = path.join(REPO, "target", "libmobi-reference", "tests", "samples");

export const SHOTS_DIR =
  process.env.E2E_SHOTS_DIR ?? path.join(REPO, "web", "test-results", "screenshots");

/** Small real EPUBs from the corpus (the smallest ones by `ls -S`). */
export const EPUBS = ["pg2838.epub", "pg20855.epub", "pg4771.epub", "pg22714.epub", "pg2938.epub"].map((name) => {
  const file = path.join(CORPUS, name);
  return { name, file, stem: name.replace(/\.epub$/, "") };
});

export const KINDLE = {
  sample: path.join(KINDLE_SAMPLES, "sample-ncx.mobi"),
  drm: path.join(KINDLE_SAMPLES, "sample-drm_pidLTKULBB^5V-v2.mobi"),
};
export const NO_KINDLE = existsSync(KINDLE.sample)
  ? false
  : "libmobi samples not present; see tests/KINDLE.md (git clone into target/libmobi-reference)";

export const HOSTILE_STEM = "<img src=x onerror=alert(1)>";

/** Ground truth straight from the binary, independent of the server and the UI. */
export function bookInfo(file) {
  const out = execFileSync(BIN, ["info", file], { encoding: "utf8" });
  const info = {};
  for (const line of out.split("\n")) {
    const m = /^([A-Za-z ]+):\s*(.*)$/.exec(line);
    if (m) info[m[1].trim().toLowerCase()] = m[2].trim();
  }
  return info;
}

/** The size text the UI is expected to show, as a regex tolerant of the no-break space. */
export function sizePattern(bytes) {
  let text;
  // Decimal units, like the UI: 1 KB = 1,000 bytes.
  if (bytes < 1000) text = `${bytes}\\sB`;
  else if (bytes < 1000 * 1000) text = `${String(Math.round((bytes / 1000) * 10) / 10).replace(".", "\\.")}\\sKB`;
  else text = `${String(Math.round((bytes / 1000 / 1000) * 10) / 10).replace(".", "\\.")}\\sMB`;
  return new RegExp(`^${text}$`);
}

export const sizeOf = (file) => statSync(file).size;

export const MARKDOWN = `# Chapter One

This is a small book written for the end-to-end tests.

## A section

Some *emphasis*, some **strong text** and a [link](https://example.com/).

# Chapter Two

The second chapter has a list:

- one
- two
- three
`;

const NOISE = /Failed to load resource/i;

export const test = base.extend({
  /** Per-worker temp folder in the OS temp dir holding generated fixtures. */
  tmp: [
    async ({}, use) => {
      const dir = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-e2e-")));
      const files = {
        dir,
        markdown: path.join(dir, "notes-book.md"),
        corrupt: path.join(dir, "corrupt.epub"),
        unsupported: path.join(dir, "readme.log"),
        hostileEpub: path.join(dir, `${HOSTILE_STEM}.epub`),
        hostileUnsupported: path.join(dir, `${HOSTILE_STEM}.log`),
      };
      await fs.writeFile(files.markdown, MARKDOWN);
      await fs.writeFile(files.corrupt, Buffer.from([0x00, 0x01, 0x02, 0x6a, 0x75, 0x6e, 0x6b, 0xff]));
      await fs.writeFile(files.unsupported, "plain text, not a book\n");
      await fs.copyFile(EPUBS[0].file, files.hostileEpub);
      await fs.writeFile(files.hostileUnsupported, "x\n");
      await use(files);
      await fs.rm(dir, { recursive: true, force: true });
    },
    { scope: "worker" },
  ],

  /**
   * Everything the page reported: console errors, uncaught errors, CSP violations, dialogs.
   * Uncaught errors, CSP violations, dialogs and script-originated console errors fail every test.
   * (The browser's own "Failed to load resource" line for an expected 4xx is kept in `allConsoleErrors`.)
   */
  problems: [
    async ({ page }, use) => {
      const problems = { allConsoleErrors: [], consoleErrors: [], pageErrors: [], csp: [], dialogs: [] };
      page.on("console", (msg) => {
        if (msg.type() !== "error") return;
        const text = msg.text();
        problems.allConsoleErrors.push(text);
        if (/content security policy/i.test(text)) problems.csp.push(text);
        if (!NOISE.test(text)) problems.consoleErrors.push(text);
      });
      page.on("pageerror", (err) => problems.pageErrors.push(String(err)));
      page.on("dialog", async (dialog) => {
        problems.dialogs.push(`${dialog.type()}: ${dialog.message()}`);
        await dialog.dismiss().catch(() => {});
      });
      await page.exposeFunction("__e2eCsp", (text) => problems.csp.push(text));
      await page.addInitScript(() => {
        document.addEventListener("securitypolicyviolation", (e) => {
          window.__e2eCsp(`${e.violatedDirective} blocked ${e.blockedURI || "inline"}`);
        });
      });
      await use(problems);
      expect.soft(problems.pageErrors, "uncaught page errors").toEqual([]);
      expect.soft(problems.csp, "CSP violations").toEqual([]);
      expect.soft(problems.dialogs, "unexpected dialogs").toEqual([]);
      expect.soft(problems.consoleErrors, "console errors").toEqual([]);
    },
    { auto: true },
  ],
});

export { expect };

// ---------------------------------------------------------------- page helpers

export async function openApp(page) {
  await page.goto("/");
  await expect(page.locator("#version-line")).toBeVisible();
}

export async function addFiles(page, files) {
  await page.locator("#file-input").setInputFiles(files);
}

/** The queue row for a file name (matched on the full name kept in the title attribute). */
export function rowFor(page, name) {
  return page.locator("#rows > li.row").filter({
    has: page.locator(`.row-file .fname[title=${JSON.stringify(name)}]`),
  });
}

export const rows = (page) => page.locator("#rows > li.row");

export async function waitForDetails(page) {
  await expect(page.locator('#rows > li.row[data-status="info"]')).toHaveCount(0);
}

/** The drop-zone heading: devices that cannot hover are not told to drop anything. */
export async function dropTitle(page, more = false) {
  const touchOnly = await page.evaluate(() => matchMedia("(hover: none)").matches);
  if (touchOnly) return more ? "Add more books" : "Add books";
  return more ? "Drop more books anywhere" : "Drop books here";
}

/** Open a Markdown row's "Set title, author and language" disclosure (it starts closed). */
export async function showDetails(row) {
  const details = row.locator("details.opts");
  if (!(await details.evaluate((node) => node.open))) await row.locator("details.opts > summary").click();
  await expect(details).toHaveAttribute("open", "");
}

/** The modifier the page announces for undo on this platform. */
export const UNDO_HINT = /Press (Ctrl|Command)\+Z or use Undo\./;

export async function convertRow(row) {
  await row.locator(".action button").click();
  await expect(row).toHaveAttribute("data-status", "done");
}

/** Click something that starts a download and save the file in the temp folder. */
export async function saveDownload(page, tmp, trigger) {
  const [download] = await Promise.all([page.waitForEvent("download"), trigger()]);
  const dir = await fs.mkdtemp(path.join(tmp.dir, "dl-"));
  const file = path.join(dir, download.suggestedFilename());
  await download.saveAs(file);
  return { name: download.suggestedFilename(), file, bytes: await fs.readFile(file) };
}

export const isZip = (bytes) => bytes.length > 4 && bytes.readUInt32LE(0) === 0x04034b50;

/** Verify entry checksums and read filenames using the encoding declared by the ZIP. */
export async function zipEntries(file) {
  const { stdout } = await run("python3", ["-c", [
    "import json, sys, zipfile",
    "with zipfile.ZipFile(sys.argv[1]) as archive:",
    "    corrupt = archive.testzip()",
    "    if corrupt is not None: raise ValueError(f'Corrupt ZIP entry: {corrupt}')",
    "    print(json.dumps(archive.namelist()))",
  ].join("\n"), file]);
  return JSON.parse(stdout);
}

/**
 * A realistic mixed queue: a converted EPUB, a waiting EPUB, a Markdown row with its fields,
 * a Kindle row (when the samples exist), a failed row and a "not added" note.
 */
export async function populate(page, tmp) {
  const files = [EPUBS[0].file, EPUBS[1].file, tmp.markdown, tmp.corrupt, tmp.unsupported];
  if (!NO_KINDLE) files.splice(3, 0, KINDLE.sample);
  await addFiles(page, files);
  await waitForDetails(page);
  await expect(rowFor(page, "corrupt.epub")).toHaveAttribute("data-status", "failed");
  await showDetails(rowFor(page, path.basename(tmp.markdown)));
  await convertRow(rowFor(page, EPUBS[0].name));
  return { rowCount: files.length - 1 };
}

/** Build a DataTransfer in the page that holds real File objects. */
export async function dataTransferWith(page, files) {
  const payload = [];
  for (const file of files) {
    payload.push({
      name: file.name ?? path.basename(file.path),
      type: file.type ?? "",
      base64: (await fs.readFile(file.path)).toString("base64"),
    });
  }
  return page.evaluateHandle((items) => {
    const dt = new DataTransfer();
    for (const item of items) {
      const bytes = Uint8Array.from(atob(item.base64), (c) => c.charCodeAt(0));
      dt.items.add(new File([bytes], item.name, { type: item.type, lastModified: 1_700_000_000_000 }));
    }
    return dt;
  }, payload);
}
