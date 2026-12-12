// 14. Folders.  15. Download all as one archive.  16. One target for all Kindle books.  17. Footer.
import { execFile } from "node:child_process";
import { existsSync } from "node:fs";
import fs from "node:fs/promises";
import path from "node:path";
import { promisify } from "node:util";
import AxeBuilder from "@axe-core/playwright";
import {
  test, expect, openApp, addFiles, rowFor, rows, waitForDetails, convertRow, saveDownload, isZip, zipEntries,
  EPUBS, KINDLE, NO_KINDLE, MARKDOWN,
} from "./helpers.mjs";

const run = promisify(execFile);
const b64 = async (file) => (await fs.readFile(file)).toString("base64");
const names = (page) => page.locator("#rows > li.row .row-file .fname").evaluateAll((nodes) => nodes.map((n) => n.title));

/**
 * Drop a made-up folder tree on the page. Entries follow the FileSystemEntry interface the page
 * uses (isDirectory, name, createReader().readEntries in batches, file()); the books in it are real.
 * A node is { name, base64 } for a file, { name, children } for a folder; `unreadable` makes file() fail.
 */
async function dropTree(page, tree, { batch = 2 } = {}) {
  await page.evaluate(
    ({ tree, batch }) => {
      let stamp = 1_700_000_000_000;
      const fileOf = (node) =>
        new File([Uint8Array.from(atob(node.base64 ?? ""), (c) => c.charCodeAt(0))], node.name, { lastModified: node.stamp ?? (node.stamp = stamp++) });
      const entryOf = (node) =>
        node.children
          ? {
              isDirectory: true,
              isFile: false,
              name: node.name,
              createReader() {
                const left = node.children.map(entryOf);
                // Like the real thing: a few entries per call, then an empty batch.
                return { readEntries: (ok) => setTimeout(() => ok(left.splice(0, batch)), 0) };
              },
            }
          : {
              isDirectory: false,
              isFile: true,
              name: node.name,
              file: (ok, fail) => (node.unreadable ? fail(new Error("not readable")) : ok(fileOf(node))),
            };
      const items = tree.map((node) => ({
        kind: "file",
        webkitGetAsEntry: () => entryOf(node),
        getAsFile: () => (node.children ? null : fileOf(node)),
      }));
      const event = new Event("drop", { bubbles: true, cancelable: true });
      Object.defineProperty(event, "dataTransfer", { value: { types: ["Files"], items, files: [] } });
      document.getElementById("drop").dispatchEvent(event);
    },
    { tree, batch },
  );
}

test.describe("folders", () => {
  test("the folder control is labelled, outlined, and leaves one filled button", async ({ page }) => {
    await openApp(page);
    const input = page.locator("#folder-input");
    await expect(input).toHaveAttribute("webkitdirectory", "");
    await expect(page.getByLabel("Choose folder")).toHaveCount(1);
    await expect(page.locator("#folder-label")).toBeVisible();
    await expect(page.locator("#folder-label")).toHaveText("Choose folder");
    await expect(page.locator("#folder-label")).not.toHaveClass(/\bbtn-primary\b/);
    await expect(page.locator("#choose-label")).toHaveClass(/\bbtn-primary\b/);
    await expect(page.locator(".drop .btn-primary")).toHaveCount(1);
    await expect(page.locator(".drop-hint")).toHaveText("A folder adds every book inside it. You can also paste books.");
  });

  test("the folder control stays hidden where the browser cannot pick a folder", async ({ page }) => {
    await page.addInitScript(() => {
      delete HTMLInputElement.prototype.webkitdirectory;
    });
    await openApp(page);
    expect(await page.evaluate(() => "webkitdirectory" in document.createElement("input"))).toBe(false);
    await expect(page.locator("#folder-label")).toBeHidden();
    await expect(page.locator("#folder-input")).toBeHidden();
    await expect(page.locator("#choose-label")).toBeVisible();
  });

  test("choosing a real folder adds the books at every depth, with one note for the rest", async ({ page, tmp }) => {
    const root = path.join(await fs.mkdtemp(path.join(tmp.dir, "pick-")), "My Library");
    await fs.mkdir(path.join(root, "Fiction", "Deeper"), { recursive: true });
    await fs.mkdir(path.join(root, ".cache"), { recursive: true });
    await fs.copyFile(EPUBS[0].file, path.join(root, EPUBS[0].name));
    await fs.copyFile(EPUBS[1].file, path.join(root, "Fiction", EPUBS[1].name));
    await fs.copyFile(EPUBS[2].file, path.join(root, "Fiction", "Deeper", EPUBS[2].name));
    await fs.writeFile(path.join(root, "Fiction", "notes-in-folder.md"), MARKDOWN);
    await fs.writeFile(path.join(root, "readme.log"), "not a book\n");
    await fs.writeFile(path.join(root, "Fiction", "cover.jpg"), "not a book either\n");
    await fs.writeFile(path.join(root, ".DS_Store"), "Bud1 not a book");
    await fs.writeFile(path.join(root, "Fiction", ".DS_Store"), "Bud1 not a book");
    await fs.copyFile(EPUBS[3].file, path.join(root, ".cache", EPUBS[3].name));

    await openApp(page);
    await page.locator("#folder-input").setInputFiles(root);

    await expect(rows(page)).toHaveCount(4);
    // The folder's own books first, then each subfolder's.
    expect(await names(page)).toEqual([EPUBS[0].name, "notes-in-folder.md", EPUBS[1].name, EPUBS[2].name]);
    await waitForDetails(page);
    await expect(page.locator('#rows > li.row[data-status="ready"]')).toHaveCount(4);

    const note = page.locator("#notes li.note-row");
    await expect(note).toHaveCount(1);
    await expect(note).toHaveText(/^2\sfiles in My Library were not added because they are not EPUB, Markdown, TXT, DOCX, FictionBook, HTML, CBZ, or Kindle books\.$/);
    // Hidden files and folders are passed over without a word.
    await expect(page.locator("#queue")).not.toContainText(".DS_Store");
    await expect(rowFor(page, EPUBS[3].name)).toHaveCount(0);
    await expect(page.locator("#queue-count")).toHaveText("4 added");

    // The same folder again: nothing is added twice, and that is one note too.
    await page.locator("#folder-input").setInputFiles(root);
    await expect(rows(page)).toHaveCount(4);
    await expect(note).toHaveCount(3);
    await expect(note.nth(2)).toHaveText(/^4\sbooks in My Library are already in the list\.$/);

    await convertRow(rowFor(page, EPUBS[2].name));
  });

  test("a dropped folder is walked to any depth, in batches, skipping hidden entries", async ({ page }) => {
    const epub = await Promise.all(EPUBS.slice(0, 4).map((b) => b64(b.file)));
    const md = Buffer.from(MARKDOWN).toString("base64");
    const tree = [
      {
        name: "Library",
        children: [
          { name: "zeta.epub", base64: epub[0] },
          { name: ".DS_Store", base64: "" },
          { name: "cover.jpg", base64: "" },
          {
            name: "Sub",
            children: [
              { name: "thumbs.db", base64: "" },
              { name: ".hidden.epub", base64: epub[1] },
              { name: "alpha.md", base64: md },
              {
                name: "Deeper",
                children: [
                  { name: "book10.epub", base64: epub[2] },
                  { name: "book2.epub", base64: epub[3] },
                ],
              },
            ],
          },
          { name: "notes.log", base64: "" },
          { name: ".git", children: [{ name: "inside.epub", base64: epub[1] }] },
          { name: "__MACOSX", children: [{ name: "resource.epub", base64: epub[1] }] },
          { name: "locked.epub", base64: epub[1], unreadable: true },
        ],
      },
    ];
    await openApp(page);
    await page.evaluate(() => {
      const live = document.getElementById("live");
      const messages = [];
      window.folderAnnouncements = messages;
      new MutationObserver(() => messages.push(live.textContent)).observe(live, { childList: true });
    });
    await dropTree(page, tree, { batch: 2 });

    await expect(rows(page)).toHaveCount(4);
    expect(await names(page)).toEqual(["zeta.epub", "alpha.md", "book2.epub", "book10.epub"]);
    const note = page.locator("#notes li.note-row");
    await expect(note).toHaveCount(2);
    await expect(note.nth(0)).toHaveText(/^3\sfiles in Library were not added because they are not EPUB, Markdown, TXT, DOCX, FictionBook, HTML, CBZ, or Kindle books\.$/);
    await expect(note.nth(1)).toHaveText(/^1\sitem in Library could not be read\. Check that you are allowed to open them\.$/);
    await expect.poll(() => page.evaluate(() => window.folderAnnouncements)).toEqual(
      expect.arrayContaining([expect.stringMatching(/^Added 4\sbooks\. 4\sfiles were not added\.\s?$/)]),
    );
    await expect(page.locator("#drop-title")).not.toHaveText("Reading the folder…");
    await waitForDetails(page);
    await expect(page.locator('#rows > li.row[data-status="ready"]')).toHaveCount(4);
    await expect(note.nth(0).getByRole("button", { name: "Dismiss the note about Library" })).toBeVisible();
  });

  test("a folder with one stray file, an empty folder, and a loose file beside a folder", async ({ page }) => {
    const epub = await b64(EPUBS[0].file);
    await openApp(page);
    await dropTree(page, [
      { name: "One", children: [{ name: "a.epub", base64: epub }, { name: "todo.log", base64: "" }] },
      { name: "Empty", children: [{ name: ".DS_Store", base64: "" }] },
      { name: "loose.md", base64: Buffer.from(MARKDOWN).toString("base64") },
      { name: "<img src=x onerror=alert(1)>", children: [{ name: "x.log", base64: "" }] },
    ]);
    await expect(rows(page)).toHaveCount(2);
    expect(await names(page)).toEqual(["loose.md", "a.epub"]);
    const note = page.locator("#notes li.note-row");
    await expect(note).toHaveCount(3);
    await expect(note.nth(0)).toHaveText(/^1\sfile in One was not added because it is not an EPUB, Markdown, TXT, DOCX, FictionBook, HTML, CBZ, or Kindle book\.$/);
    await expect(note.nth(1)).toHaveText("Empty has no books in it.");
    // A folder name is untrusted text like any file name.
    await expect(note.nth(2)).toContainText("in <img src=x onerror=alert(1)> was not added");
    expect(await page.locator("img").count()).toBe(0);
  });

  test("one go takes at most 500 books and says so", async ({ page }) => {
    // The details of 500 one-line files are not the point here; answer for the server.
    await page.route("**/api/info?*", (route) =>
      route.fulfill({ json: { format: "markdown", fields: [], targets: ["epub"] } }),
    );
    const children = [];
    for (let i = 1; i <= 507; i++) children.push({ name: `chapter-${i}.md`, base64: Buffer.from(`# ${i}\n`).toString("base64") });
    children.push({ name: "zz-not-a-book.log", base64: "" });
    await openApp(page);
    await dropTree(page, [{ name: "Big", children }], { batch: 100 });
    await expect(rows(page)).toHaveCount(500, { timeout: 20_000 });
    expect((await names(page)).slice(0, 3)).toEqual(["chapter-1.md", "chapter-2.md", "chapter-3.md"]);
    const note = page.locator("#notes li.note-row");
    await expect(note.last()).toHaveText("Only 500 books can be added at a time, so the rest were left out. Add them in smaller groups.");
    await expect(note.last().getByRole("button", { name: "Dismiss the note about the limit of 500 books" })).toBeVisible();
    await expect(page.locator("#queue-count")).toHaveText("500 added");
  });
});

test.describe("Download all as one archive", () => {
  test("two books with the same name both land in the archive, the second with (2)", async ({ page, tmp }) => {
    const base = await fs.mkdtemp(path.join(tmp.dir, "same-"));
    const copies = [];
    for (const [i, book] of [EPUBS[0], EPUBS[1], EPUBS[2]].entries()) {
      const dir = path.join(base, String(i));
      await fs.mkdir(dir);
      const file = path.join(dir, i < 2 ? "Same Name.epub" : "ünïcode ‘title’.epub");
      await fs.copyFile(book.file, file);
      copies.push(file);
    }
    const downloads = [];
    page.on("download", (d) => downloads.push(d.suggestedFilename()));
    await openApp(page);
    await addFiles(page, copies);
    await waitForDetails(page);
    await expect(rows(page)).toHaveCount(3);
    await page.locator("#convert-all").click();
    await expect(page.locator('#rows > li.row[data-status="done"]')).toHaveCount(3);
    await expect(page.locator("#download-all")).toBeVisible();
    await page.waitForTimeout(600); // the accidental-click guard

    const all = await saveDownload(page, tmp, () => page.locator("#download-all").click());
    expect(all.name).toBe("bookconv-3-books.zip");
    expect(isZip(all.bytes)).toBe(true);
    const entries = await zipEntries(all.file);
    const rowDownloads = await rows(page).locator(".action a[download]").evaluateAll((links) =>
      links.map((link) => link.download),
    );
    expect(rowDownloads.slice(0, 2)).toEqual(["Same Name.zip", "Same Name.zip"]);
    expect(entries).toEqual(["Same Name.zip", "Same Name (2).zip", rowDownloads[2]]);
    await page.waitForTimeout(800);
    expect(downloads).toEqual(["bookconv-3-books.zip"]);

    // Stored, not recompressed: each entry is the very file its own Download link gives.
    const out = await fs.mkdtemp(path.join(tmp.dir, "unzipped-"));
    await run("python3", ["-m", "zipfile", "-e", all.file, out]);
    for (const [i, entry] of entries.entries()) {
      const single = await saveDownload(page, tmp, () => rows(page).nth(i).locator(".action a[download]").click());
      const inner = await fs.readFile(path.join(out, entry));
      expect(inner.equals(single.bytes), `${entry} is byte-identical to the row's own download`).toBe(true);
      if (entry.endsWith(".zip")) {
        const innerEntries = await zipEntries(path.join(out, entry));
        expect(innerEntries.some((e) => e.endsWith(".md"))).toBe(true);
      } else {
        expect(entry).toMatch(/\.md$/);
      }
    }
    // Everything has been downloaded, so leaving the page needs no warning.
    expect(await page.evaluate(() => {
      const event = new Event("beforeunload", { cancelable: true });
      window.dispatchEvent(event);
      return event.defaultPrevented;
    })).toBe(false);
  });

  test("Download all keeps its slot and its label while it works", async ({ page }) => {
    await openApp(page);
    await addFiles(page, [EPUBS[0].file, EPUBS[1].file]);
    await waitForDetails(page);
    await page.locator("#convert-all").click();
    const button = page.locator("#download-all");
    await expect(button).toBeVisible();
    const before = await button.boundingBox();
    await page.waitForTimeout(600);
    const [download] = await Promise.all([page.waitForEvent("download"), button.click()]);
    expect(download.suggestedFilename()).toBe("bookconv-2-books.zip");
    await expect(button).toHaveText("Download all");
    await expect(button).not.toHaveAttribute("aria-disabled", "true");
    expect(await button.boundingBox()).toEqual(before);
  });
});

const KINDLE_DIR = path.dirname(KINDLE.sample);
const KINDLES = ["sample-ncx.mobi", "sample-cp1252.mobi", "sample-unicode-uncompressed.mobi"].map((name) => ({
  name,
  file: path.join(KINDLE_DIR, name),
}));
const NO_KINDLES = NO_KINDLE || (KINDLES.every((k) => existsSync(k.file)) ? false : "not all libmobi samples are present");

// Measure relative to the document because clicking a lower row can scroll on mobile.
const box = (locator) => locator.evaluate((node) => {
  const rect = node.getBoundingClientRect();
  return {
    x: Math.round(rect.x + window.scrollX),
    y: Math.round(rect.y + window.scrollY),
    width: Math.round(rect.width),
    height: Math.round(rect.height),
  };
});

test.describe("one target for all Kindle books", () => {
  test.skip(!!NO_KINDLES, NO_KINDLES || "");

  const group = (page) => page.getByRole("group", { name: "Kindle books to" });
  const rowRadio = (page, k, label) => rowFor(page, k.name).getByRole("radio", { name: label });

  test("appears with two unconverted Kindle books and moves nothing else in the bar", async ({ page }) => {
    await openApp(page);
    await addFiles(page, [KINDLES[0].file, EPUBS[0].file, EPUBS[1].file]);
    await waitForDetails(page);
    await expect(page.locator("#bulk")).toBeHidden();
    await expect(group(page)).toHaveCount(0);
    const before = {
      title: await box(page.locator("#queue-title")),
      clear: await box(page.locator("#clear-all")),
      convert: await box(page.locator("#convert-all")),
      download: await box(page.locator("#download-all")),
    };

    await addFiles(page, KINDLES[1].file);
    await waitForDetails(page);
    await expect(group(page)).toBeVisible();
    await expect(page.locator("#bulk .bulk-label")).toHaveText("Kindle books to");
    await expect(group(page).getByRole("radio")).toHaveCount(2);
    await expect(group(page).getByRole("radio", { name: "EPUB" })).toBeChecked();
    expect({
      title: await box(page.locator("#queue-title")),
      clear: await box(page.locator("#clear-all")),
      convert: await box(page.locator("#convert-all")),
      download: await box(page.locator("#download-all")),
    }).toEqual(before);
    // Still one filled button in the bar.
    await expect(page.locator(".bar .btn-primary:not([data-off])")).toHaveCount(1);
  });

  test("sets every Kindle book, a row can still differ, and then neither option is selected", async ({ page }) => {
    await openApp(page);
    await addFiles(page, [...KINDLES.map((k) => k.file), EPUBS[0].file]);
    await waitForDetails(page);
    const epub = group(page).getByRole("radio", { name: "EPUB" });
    const md = group(page).getByRole("radio", { name: "Markdown" });
    await expect(epub).toBeChecked();

    await page.locator('#bulk label[for="bulk-md"]').click();
    await expect(md).toBeChecked();
    for (const k of KINDLES) {
      await expect(rowRadio(page, k, "Markdown")).toBeChecked();
      await expect(rowFor(page, k.name).locator(".action button")).toHaveAccessibleName(`Convert to Markdown: ${k.name}`);
    }
    // The EPUB row keeps its selected target.
    await expect(rowFor(page, EPUBS[0].name).locator(".action button")).toHaveAccessibleName(`Convert to Markdown: ${EPUBS[0].name}`);
    await expect(page.locator("#live")).toHaveText(/^3\sKindle books set to Markdown\.\s?$/);

    // A row's own switch overrides; with the rows in disagreement neither option shows as selected.
    await rowFor(page, KINDLES[1].name).locator(".seg label", { hasText: "EPUB" }).click();
    await expect(rowRadio(page, KINDLES[1], "EPUB")).toBeChecked();
    await expect(rowRadio(page, KINDLES[0], "Markdown")).toBeChecked();
    await expect(epub).not.toBeChecked();
    await expect(md).not.toBeChecked();

    // Bringing the row back into line selects the option again.
    await rowFor(page, KINDLES[1].name).locator(".seg label", { hasText: "Markdown" }).click();
    await expect(md).toBeChecked();

    // Arrow keys work as in the row switch.
    await md.focus();
    await page.keyboard.press("ArrowLeft");
    await expect(epub).toBeChecked();
    await expect(epub).toBeFocused();
    for (const k of KINDLES) await expect(rowRadio(page, k, "EPUB")).toBeChecked();
    await page.keyboard.press("ArrowRight");
    await expect(md).toBeChecked();
    for (const k of KINDLES) await expect(rowRadio(page, k, "Markdown")).toBeChecked();
  });

  test("leaves converted books alone and steps aside, keeping its line, once fewer than two are left", async ({ page, tmp }) => {
    await openApp(page);
    await addFiles(page, KINDLES.map((k) => k.file));
    await waitForDetails(page);
    await expect(group(page)).toBeVisible();
    await convertRow(rowFor(page, KINDLES[0].name));
    await expect(group(page)).toBeVisible();
    await page.locator('#bulk label[for="bulk-md"]').click();
    // The converted book keeps its EPUB result.
    await expect(rowFor(page, KINDLES[0].name)).toHaveAttribute("data-status", "done");
    await expect(rowRadio(page, KINDLES[0], "EPUB")).toBeChecked();
    await expect(rowRadio(page, KINDLES[1], "Markdown")).toBeChecked();
    await expect(rowRadio(page, KINDLES[2], "Markdown")).toBeChecked();

    const slot = await box(page.locator("#bulk"));
    const firstRowTop = (await box(rows(page).first())).y;
    await convertRow(rowFor(page, KINDLES[1].name));
    await expect(page.locator("#bulk")).toBeHidden();
    await expect(page.locator("#bulk")).toHaveAttribute("inert", "");
    await expect(page.locator("#bulk")).toHaveAttribute("aria-hidden", "true");
    await expect(group(page)).toHaveCount(0);
    // Out of play, but its line stays, so the list under it does not jump.
    const hiddenSlot = await box(page.locator("#bulk"));
    for (const key of ["x", "y", "width", "height"]) expect(Math.abs(hiddenSlot[key] - slot[key])).toBeLessThanOrEqual(1);
    const firstRowAfter = (await box(rows(page).first())).y;
    expect(Math.abs((firstRowAfter - hiddenSlot.y) - (firstRowTop - slot.y))).toBeLessThanOrEqual(1);

    const got = await saveDownload(page, tmp, () => rowFor(page, KINDLES[1].name).locator(".action a[download]").click());
    expect(got.name).toMatch(/^sample-cp1252\.(md|zip)$/);

    // With the Kindle books gone the line goes too.
    await page.locator("#clear-all").click();
    await addFiles(page, EPUBS[0].file);
    await waitForDetails(page);
    expect(await page.locator("#bulk").evaluate((n) => getComputedStyle(n).display)).toBe("none");
  });

  test("a book still being read takes the chosen target when its details arrive", async ({ page }) => {
    let release;
    const gate = new Promise((resolve) => (release = resolve));
    await page.route("**/api/info?*", async (route) => {
      await gate;
      await route.continue().catch(() => {});
    });
    await openApp(page);
    await addFiles(page, [KINDLES[0].file, KINDLES[1].file]);
    await expect(page.locator('#rows > li.row[data-status="info"]')).toHaveCount(2);
    await expect(group(page)).toBeVisible();
    await expect(group(page).getByRole("radio", { name: "EPUB" })).not.toBeChecked();
    await page.locator('#bulk label[for="bulk-md"]').click();
    release();
    await waitForDetails(page);
    for (const k of KINDLES.slice(0, 2)) await expect(rowRadio(page, k, "Markdown")).toBeChecked();
    await expect(group(page).getByRole("radio", { name: "Markdown" })).toBeChecked();
  });

  for (const scheme of ["light", "dark"]) {
    test.describe(`with the new controls, ${scheme}`, () => {
      test.use({ colorScheme: scheme });
      test(`no serious or critical axe violations with the Kindle switch, a folder note and the footer, ${scheme}`, async ({ page }) => {
        await openApp(page);
        await page.evaluate(() => document.fonts.ready);
        await addFiles(page, KINDLES.map((k) => k.file));
        await waitForDetails(page);
        await dropTree(page, [{ name: "Shelf", children: [{ name: "a.log", base64: "" }, { name: "b.log", base64: "" }] }]);
        await expect(page.locator("#notes li.note-row")).toHaveCount(1);
        await rowFor(page, KINDLES[0].name).locator(".seg label", { hasText: "Markdown" }).click();
        await expect(group(page)).toBeVisible();
        const results = await new AxeBuilder({ page }).analyze();
        const serious = results.violations
          .filter((v) => v.impact === "serious" || v.impact === "critical")
          .map((v) => `${v.impact} ${v.id}: ${v.help} -> ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`);
        expect(serious).toEqual([]);
      });
    });
  }

  for (const width of [320, 360, 390, 560, 561, 768, 1024, 1440, 1600]) {
    test(`no sideways scroll with the Kindle switch at ${width}px`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      await openApp(page);
      await page.evaluate(() => document.fonts.ready);
      await addFiles(page, [...KINDLES.map((k) => k.file), EPUBS[0].file, EPUBS[1].file]);
      await waitForDetails(page);
      await convertRow(rowFor(page, EPUBS[0].name));
      await convertRow(rowFor(page, EPUBS[1].name));
      await expect(group(page)).toBeVisible();
      await expect(page.locator("#download-all")).toBeVisible();
      const result = await page.evaluate(() => {
        const root = document.documentElement;
        const limit = root.clientWidth + 0.5;
        const cut = [];
        for (const node of document.querySelectorAll(".drop *, .bar *, footer *")) {
          if (node.closest("[hidden], .sr-only, svg")) continue;
          const r = node.getBoundingClientRect();
          if (r.width > 0 && (r.right > limit || r.left < -0.5)) cut.push(`${node.tagName.toLowerCase()}.${node.className}`);
        }
        const rect = (id) => document.getElementById(id).getBoundingClientRect();
        const bulk = rect("bulk");
        const overlaps = ["clear-all", "download-all", "convert-all", "queue-title"].filter((id) => {
          const r = rect(id);
          return !(r.right <= bulk.left || r.left >= bulk.right || r.bottom <= bulk.top || r.top >= bulk.bottom);
        });
        const label = document.querySelector(".bulk-label").getBoundingClientRect();
        const seg = document.querySelector("#bulk .seg").getBoundingClientRect();
        return { scrollWidth: root.scrollWidth, clientWidth: root.clientWidth, cut, overlaps, oneLine: Math.abs(label.top + label.height / 2 - (seg.top + seg.height / 2)) < 2 };
      });
      expect(result.scrollWidth).toBeLessThanOrEqual(result.clientWidth);
      expect(result.cut, "content cut off at the edge").toEqual([]);
      expect(result.overlaps, "the switch has its own line").toEqual([]);
      expect(result.oneLine, "label and switch share a line").toBe(true);
      // The folder control fits beside Choose books in the compact drop zone.
      await expect(page.locator("#folder-label")).toBeVisible();
    });
  }
});

test.describe("footer", () => {
  test("links to the project and names the licence", async ({ page }) => {
    await openApp(page);
    const footer = page.locator("footer");
    await expect(footer).toHaveCount(1);
    await expect(footer).toContainText("bookconv is developed at github.com/bookconv/bookconv");
    await expect(footer).toContainText("MIT licence");
    const link = footer.getByRole("link", { name: "github.com/bookconv/bookconv" });
    await expect(link).toHaveAttribute("href", "https://github.com/bookconv/bookconv");
    await expect(link).toHaveAttribute("rel", "noreferrer");
    expect(await link.getAttribute("target")).toBeNull();
    await expect(footer.locator("a")).toHaveCount(1);
    await expect(footer.locator("img, svg")).toHaveCount(0);
    // Secondary ink at the small size, underlined like any text link.
    const style = await link.evaluate((n) => {
      const cs = getComputedStyle(n);
      const secondary = getComputedStyle(document.querySelector(".lede")).color;
      return { size: cs.fontSize, line: cs.textDecorationLine, sameInk: cs.color === secondary, height: n.getBoundingClientRect().height };
    });
    expect(style.size).toBe("14px");
    expect(style.line).toContain("underline");
    expect(style.sameInk).toBe(true);
    expect(style.height).toBeGreaterThanOrEqual(24);
    // It sits under the reference section.
    const order = await page.evaluate(() => document.querySelector(".ref").getBoundingClientRect().bottom <= document.querySelector("footer").getBoundingClientRect().top + 0.5);
    expect(order).toBe(true);
  });
});
