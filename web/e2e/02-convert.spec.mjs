// 2. EPUB -> Markdown.  3. Markdown -> EPUB and back.  4. Kindle.  5. Several files at once.
import { existsSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { buildZip } from "../server.mjs";
import path from "node:path";
import {
  test, expect, openApp, addFiles, rowFor, rows, waitForDetails, convertRow, saveDownload, isZip, zipEntries,
  bookInfo, sizePattern, sizeOf, showDetails, EPUBS, KINDLE, NO_KINDLE, REPO,
} from "./helpers.mjs";

test("EPUB: real metadata, convert, and a real download", async ({ page, tmp }) => {
  const book = EPUBS[0];
  const truth = bookInfo(book.file);
  await openApp(page);
  await addFiles(page, book.file);

  const row = rowFor(page, book.name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await expect(row.locator("h3.row-title")).toHaveText(truth.title);
  await expect(row.locator(".row-author")).toHaveText(truth.author);
  await expect(row.locator(".row-file .size")).toHaveText(sizePattern(sizeOf(book.file)));
  await expect(row.locator("dl.meta")).toContainText(`Language${truth.language}`);
  await expect(row.locator("dl.meta")).toContainText(`Chapters${truth.chapters}`);
  await expect(row.getByRole("radio", { name: "Markdown" })).toBeChecked();
  await expect(row.getByRole("radio", { name: "TXT" })).toBeVisible();
  await expect(page.locator("#queue-title")).toHaveText("Books");
  await expect(page.locator("#queue-count")).toHaveText("1 added");

  await row.getByRole("button", { name: `Convert to Markdown: ${book.name}` }).click();
  await expect(row).toHaveAttribute("data-status", "done");
  await expect(row.locator(".out-summary")).toHaveText(/\d+ chapters?/);
  await expect(row.locator(".action .ms")).toHaveText(/^[\d.,]+\s(ms|s)$/);
  await expect(row.locator(".out-file .fname")).toHaveAttribute("title", `${book.stem}.zip`);
  await expect(page.locator("#queue-count")).toHaveText(/^1 added, 1 converted in [\d.,]+\s(ms|s)$/);

  const link = row.getByRole("link", { name: `Download ${book.stem}.zip` });
  await expect(link).toHaveAttribute("download", `${book.stem}.zip`);
  const got = await saveDownload(page, tmp, () => link.click());
  expect(got.name).toBe(`${book.stem}.zip`);
  expect(isZip(got.bytes)).toBe(true);
  await expect(row.locator(".out .size")).toHaveText(sizePattern(got.bytes.length));
  const entries = await zipEntries(got.file);
  expect(entries).toContain(`${book.stem}.md`);
  expect(entries.some((e) => e.startsWith(`${book.stem}_images/`) && e.length > `${book.stem}_images/`.length)).toBe(true);
});

test("EPUB exports a linked HTMLZ archive", async ({ page, tmp }) => {
  const book = EPUBS[0];
  await openApp(page);
  await addFiles(page, book.file);
  const row = rowFor(page, book.name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await row.locator(".seg label", { hasText: "HTMLZ" }).click();
  await convertRow(row);
  const download = row.getByRole("link", { name: `Download ${book.stem}.htmlz` });
  const got = await saveDownload(page, tmp, () => download.click());
  const entries = await zipEntries(got.file);
  expect(entries).toContain("index.html");
  expect(entries).toContain("metadata.opf");
  expect(entries.some((name) => name.startsWith("book/") && /\.(?:xhtml|html)$/i.test(name))).toBe(true);
  await expect(row.locator(".out-summary")).toContainText("reading-order documents");
});

test("EPUB exports a legacy MOBI download", async ({ page, tmp }) => {
  const book = EPUBS[0];
  await openApp(page);
  await addFiles(page, book.file);
  const row = rowFor(page, book.name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await row.locator(".seg label", { hasText: "MOBI" }).click();
  await convertRow(row);
  const download = row.getByRole("link", { name: `Download ${book.stem}.mobi` });
  const got = await saveDownload(page, tmp, () => download.click());
  expect(got.bytes.subarray(60, 68).toString("ascii")).toBe("BOOKMOBI");
});

test("EPUB exports a standalone AZW3 download", async ({ page, tmp }) => {
  const book = EPUBS[0];
  await openApp(page);
  await addFiles(page, book.file);
  const row = rowFor(page, book.name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await row.locator(".seg label", { hasText: "AZW3" }).click();
  await convertRow(row);
  const download = row.getByRole("link", { name: `Download ${book.stem}.azw3` });
  const got = await saveDownload(page, tmp, () => download.click());
  expect(got.bytes.subarray(60, 68).toString("ascii")).toBe("BOOKMOBI");
});

test("EPUB exports an editable Word document", async ({ page, tmp }) => {
  const book = EPUBS[0];
  await openApp(page);
  await addFiles(page, book.file);
  const row = rowFor(page, book.name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await row.locator(".seg label", { hasText: "DOCX" }).click();
  await convertRow(row);
  const download = row.getByRole("link", { name: `Download ${book.stem}.docx` });
  const got = await saveDownload(page, tmp, () => download.click());
  expect(await zipEntries(got.file)).toContain("word/document.xml");
});

test("EPUB exports a Kobo KEPUB that can be reopened", async ({ page, tmp }) => {
  const book = EPUBS[0];
  const name = `${book.stem}.kepub.epub`;
  await openApp(page);
  await addFiles(page, book.file);
  const row = rowFor(page, book.name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await row.locator(".seg label", { hasText: "KEPUB" }).click();
  await convertRow(row);
  const download = row.getByRole("link", { name: `Download ${name}` });
  const got = await saveDownload(page, tmp, () => download.click());
  expect(await zipEntries(got.file)).toContain("META-INF/container.xml");
  await addFiles(page, got.file);
  const imported = rowFor(page, name);
  await expect(imported).toHaveAttribute("data-status", "ready");
  await expect(imported.locator(".seg label")).toHaveText(["Markdown", "TXT", "HTMLZ", "MOBI", "AZW3", "DOCX"]);
  await imported.locator(".seg label", { hasText: "TXT" }).click();
  await convertRow(imported);
  const plain = await saveDownload(page, tmp, () => imported.getByRole("link", { name: `Download ${book.stem}.txt` }).click());
  expect(plain.bytes.length).toBeGreaterThan(0);
});

test("TXT imports as EPUB and exports as UTF-8 text", async ({ page, tmp }) => {
  const name = "chapters.txt";
  const text = "CHAPTER I\n\nCafé & <Ink>.\n  Line two.\n";
  await openApp(page);
  await page.locator("#file-input").setInputFiles({ name, mimeType: "text/plain", buffer: Buffer.from(text) });
  const input = rowFor(page, name);
  await expect(input).toHaveAttribute("data-status", "ready");
  await convertRow(input);
  const epub = await saveDownload(page, tmp, () => input.getByRole("link", { name: "Download chapters.epub" }).click());
  await addFiles(page, epub.file);
  const output = rowFor(page, "chapters.epub");
  await expect(output).toHaveAttribute("data-status", "ready");
  await output.locator(".seg label", { hasText: "TXT" }).click();
  await convertRow(output);
  const plain = await saveDownload(page, tmp, () => output.getByRole("link", { name: "Download chapters.txt" }).click());
  expect(plain.bytes.toString()).toBe(text);
});

test("TXT export can omit image descriptions and keep captions", async ({ page, tmp }) => {
  const name = "illustrated.epub";
  const members = [
    ["META-INF/container.xml", '<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>'],
    ["book.opf", '<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata/><manifest><item id="p" href="page.xhtml" media-type="application/xhtml+xml"/><item id="art" href="lake.svg" media-type="image/svg+xml"/></manifest><spine><itemref idref="p"/></spine></package>'],
    ["page.xhtml", '<html xmlns="http://www.w3.org/1999/xhtml"><body><p>Story text.</p><figure><img src="lake.svg" alt="A wide lake"/><figcaption>The lake at dawn.</figcaption></figure></body></html>'],
    ["lake.svg", '<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>'],
  ];
  const buffer = buildZip(members.map(([name, text]) => ({ name, data: Buffer.from(text) })));
  await openApp(page);
  await page.locator("#file-input").setInputFiles({ name, mimeType: "application/epub+zip", buffer });
  const row = rowFor(page, name);
  await expect(row).toHaveAttribute("data-status", "ready");
  const descriptions = row.getByRole("checkbox", { name: "Include image descriptions" });
  await expect(descriptions).toBeHidden();
  await row.locator(".seg label", { hasText: "TXT" }).click();
  await expect(descriptions).toBeChecked();
  await convertRow(row);
  const download = row.getByRole("link", { name: "Download illustrated.txt" });
  const described = await saveDownload(page, tmp, () => download.click());
  expect(described.bytes.toString()).toBe("Story text.\n\nA wide lake\n\nThe lake at dawn.\n");

  await descriptions.uncheck();
  await expect(download).toBeHidden();
  await convertRow(row);
  const body = await saveDownload(page, tmp, () => download.click());
  expect(body.bytes.toString()).toBe("Story text.\n\nThe lake at dawn.\n");
});

test("DOCX upload shows metadata and downloads an EPUB", async ({ page, tmp }) => {
  const name = "field-journal.docx";
  await openApp(page);
  await addFiles(page, path.join(REPO, "tests", "fixtures", name));
  const row = rowFor(page, name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await expect(row.locator("h3.row-title")).toHaveText("Field journal");
  await expect(row.locator(".action button")).toHaveText("Convert to EPUB");
  await convertRow(row);
  const link = row.getByRole("link", { name: "Download field-journal.epub" });
  const got = await saveDownload(page, tmp, () => link.click());
  expect((await zipEntries(got.file))).toContain("OEBPS/document.xhtml");
});

test("FictionBook ZIP upload shows Cyrillic metadata and downloads a covered EPUB", async ({ page, tmp }) => {
  const member = "fb2-field-notes.fb2";
  const name = `${member}.ZIP`;
  const data = await readFile(path.join(REPO, "tests", "fixtures", member));
  const buffer = buildZip([{ name: member, data }]);
  await openApp(page);
  await page.locator("#file-input").setInputFiles({ name, mimeType: "application/zip", buffer });
  const row = rowFor(page, name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await expect(row.locator("h3.row-title")).toHaveText("Записки у реки");
  await expect(row.locator(".action button")).toHaveText("Convert to EPUB");
  await convertRow(row);
  const link = row.getByRole("link", { name: "Download fb2-field-notes.epub" });
  const got = await saveDownload(page, tmp, () => link.click());
  expect((await zipEntries(got.file))).toContain("OEBPS/cover.xhtml");
});

test("HTMLZ upload preserves a linked book and its illustration", async ({ page, tmp }) => {
  const name = "survey.htmlz";
  const root = path.join(REPO, "tests", "fixtures", "html-survey");
  const members = ["index.html", "chapters/upper.html", "chapters/lower.html", "styles/survey.css", "illustrations/river.png"];
  const buffer = buildZip(await Promise.all(members.map(async (name) => ({
    name, data: await readFile(path.join(root, name)),
  }))));
  await openApp(page);
  await page.locator("#file-input").setInputFiles({ name, mimeType: "application/zip", buffer });
  const row = rowFor(page, name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await expect(row.locator("h3.row-title")).toHaveText("River survey");
  await convertRow(row);
  const link = row.getByRole("link", { name: "Download survey.epub" });
  const got = await saveDownload(page, tmp, () => link.click());
  const entries = await zipEntries(got.file);
  expect(entries).toContain("OEBPS/part-3.xhtml");
  expect(entries).toContain("OEBPS/image-1.png");
});

test("CBZ upload shows reading direction and downloads a fixed-layout EPUB", async ({ page, tmp }) => {
  const name = "night-signals.CBZ";
  const root = path.join(REPO, "tests", "fixtures", "cbz");
  const members = ["page10.png", "ComicInfo.xml", "page2.png", "page1.png"];
  const buffer = buildZip(await Promise.all(members.map(async (name) => ({
    name, data: await readFile(path.join(root, name)),
  }))));
  await openApp(page);
  await page.locator("#file-input").setInputFiles({ name, mimeType: "application/zip", buffer });
  const row = rowFor(page, name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await expect(row.locator("h3.row-title")).toHaveText("Night Signals");
  await expect(row.locator("dl.meta")).toContainText("DirectionRight to left");
  await convertRow(row);
  const link = row.getByRole("link", { name: "Download night-signals.epub" });
  const got = await saveDownload(page, tmp, () => link.click());
  const entries = await zipEntries(got.file);
  expect(entries).toContain("OEBPS/page-0003.xhtml");
  expect(entries).toContain("OEBPS/image-0002.png");
});

test("Markdown -> EPUB with details, then the EPUB read back shows the title", async ({ page, tmp }) => {
  const title = "The Röund Trip: “Quotes” & <Angles>";
  const author = "Ada Tester";
  await openApp(page);
  await addFiles(page, tmp.markdown);
  const name = path.basename(tmp.markdown);
  const row = rowFor(page, name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await expect(row.locator(".action button")).toHaveText("Convert to EPUB");
  await expect(row.locator(".action button")).toHaveAccessibleName(`Convert to EPUB: ${name}`);
  // No filler metadata is invented for a Markdown file.
  await expect(row.locator("dl.meta")).toHaveCount(0);
  await expect(row.locator("details.opts > summary")).toHaveText("Set title, author and language");
  await showDetails(row);

  await row.getByLabel("Title").fill(title);
  await row.getByLabel("Author").fill(author);
  await row.getByLabel("Language code").fill("pt-BR");
  await convertRow(row);

  const got = await saveDownload(page, tmp, () => row.locator(".action a[download]").click());
  expect(got.name).toBe("notes-book.epub");
  expect(isZip(got.bytes)).toBe(true);
  expect(await zipEntries(got.file)).toContain("mimetype");
  // The binary itself agrees about what was written.
  const truth = bookInfo(got.file);
  expect(truth.title).toBe(title);
  expect(truth.author).toBe(author);
  expect(truth.language).toBe("pt-BR");

  await addFiles(page, got.file);
  const back = rowFor(page, "notes-book.epub");
  await expect(back).toHaveAttribute("data-status", "ready");
  await expect(back.locator("h3.row-title")).toHaveText(title);
  await expect(back.locator(".row-author")).toHaveText(author);
  await expect(back.locator("dl.meta")).toContainText("Languagept-BR");
  await expect(rows(page)).toHaveCount(2);
});

test("editing a detail after a conversion offers Convert again", async ({ page, tmp }) => {
  await openApp(page);
  await addFiles(page, tmp.markdown);
  const row = rowFor(page, path.basename(tmp.markdown));
  await expect(row).toHaveAttribute("data-status", "ready");
  await convertRow(row);
  await showDetails(row);
  await row.getByLabel("Title").fill("Second edition");
  await expect(row).toHaveAttribute("data-status", "ready");
  await expect(row.locator(".action a[download]")).toHaveCount(0);
  await convertRow(row);
  const got = await saveDownload(page, tmp, () => row.locator(".action a[download]").click());
  expect(bookInfo(got.file).title).toBe("Second edition");
});

test.describe("Kindle", () => {
  test.skip(!!NO_KINDLE, NO_KINDLE || "");

  test("both targets are offered, arrows switch, and each target converts", async ({ page, tmp }) => {
    const name = path.basename(KINDLE.sample);
    const truth = bookInfo(KINDLE.sample);
    await openApp(page);
    await addFiles(page, KINDLE.sample);
    const row = rowFor(page, name);
    await expect(row).toHaveAttribute("data-status", "ready");
    await expect(row.locator("h3.row-title")).toHaveText(truth.title);

    const group = row.getByRole("group", { name: "Convert to" });
    const epub = group.getByRole("radio", { name: "EPUB" });
    const md = group.getByRole("radio", { name: "Markdown" });
    await expect(group.getByRole("radio")).toHaveCount(2);
    await expect(epub).toBeChecked();

    await epub.focus();
    await page.keyboard.press("ArrowRight");
    await expect(md).toBeChecked();
    await expect(md).toBeFocused();
    await page.keyboard.press("ArrowLeft");
    await expect(epub).toBeChecked();
    await page.keyboard.press("ArrowDown");
    await expect(md).toBeChecked();
    await page.keyboard.press("ArrowUp");
    await expect(epub).toBeChecked();

    // -> EPUB
    await convertRow(row);
    const asEpub = await saveDownload(page, tmp, () => row.locator(".action a[download]").click());
    expect(asEpub.name).toBe("sample-ncx.epub");
    expect(isZip(asEpub.bytes)).toBe(true);
    expect(await zipEntries(asEpub.file)).toContain("mimetype");
    expect(bookInfo(asEpub.file).title).toBe(truth.title);

    // Switching the target drops the result and offers Convert again. -> Markdown
    await row.locator(".seg label", { hasText: "Markdown" }).click();
    await expect(md).toBeChecked();
    await expect(row).toHaveAttribute("data-status", "ready");
    await convertRow(row);
    const asMd = await saveDownload(page, tmp, () => row.locator(".action a[download]").click());
    expect(asMd.name).toMatch(/^sample-ncx\.(md|zip)$/);
    if (asMd.name.endsWith(".zip")) {
      expect(await zipEntries(asMd.file)).toContain("sample-ncx.md");
    } else {
      expect(isZip(asMd.bytes)).toBe(false);
      expect(asMd.bytes.toString("utf8").trim().length).toBeGreaterThan(20);
    }
  });


  test("the Convert button's accessible name follows the selected target", async ({ page }) => {
    const name = path.basename(KINDLE.sample);
    await openApp(page);
    await addFiles(page, KINDLE.sample);
    const row = rowFor(page, name);
    await expect(row).toHaveAttribute("data-status", "ready");
    await expect(row.locator(".action button")).toHaveAccessibleName(`Convert to EPUB: ${name}`);
    await expect(row.locator(".action button")).toHaveText("Convert");
    await row.locator(".seg label", { hasText: "Markdown" }).click();
    await expect(row.getByRole("radio", { name: "Markdown" })).toBeChecked();
    await expect(row.locator(".action button")).toHaveAccessibleName(`Convert to Markdown: ${name}`, { timeout: 3_000 });
    await expect(row.locator(".action button")).toHaveText("Convert");
  });

  test("a DRM-protected Kindle book is blocked with an explanation", async ({ page }) => {
    test.skip(!existsSync(KINDLE.drm), "no DRM sample");
    await openApp(page);
    await addFiles(page, KINDLE.drm);
    const row = rowFor(page, path.basename(KINDLE.drm));
    await expect(row).toHaveAttribute("data-status", "blocked");
    await expect(row.locator(".action button")).toBeDisabled();
    await expect(row.locator(".drm")).toContainText("protected by DRM");
    await expect(row.locator(".action button")).toHaveAccessibleDescription(/protected by DRM/);
    await expect(row.getByRole("radio").first()).toBeDisabled();
    await expect(page.locator("#convert-all")).toBeHidden();
  });
});

test.describe("several files at once", () => {
  test("Convert all: everything converts, the count updates, at most 3 conversions in flight, Download all", async ({ page, tmp }) => {
    let inFlight = 0;
    let maxInFlight = 0;
    let started = 0;
    const isConvert = (r) => new URL(r.url()).pathname === "/api/convert";
    page.on("request", (r) => {
      if (!isConvert(r)) return;
      started += 1;
      inFlight += 1;
      maxInFlight = Math.max(maxInFlight, inFlight);
    });
    const ended = (r) => {
      if (isConvert(r)) inFlight -= 1;
    };
    page.on("requestfinished", ended);
    page.on("requestfailed", ended);
    // Hold the real requests until the test has observed the queued and converting rows.
    const { promise: conversionsMayContinue, resolve: releaseConversions } = Promise.withResolvers();
    await page.route("**/api/convert?*", async (route) => {
      await conversionsMayContinue;
      await route.continue();
    });

    await openApp(page);
    const books = EPUBS;
    await addFiles(page, books.map((b) => b.file));
    await expect(rows(page)).toHaveCount(books.length);
    await waitForDetails(page);
    await expect(page.locator('#rows > li.row[data-status="ready"]')).toHaveCount(books.length);
    await expect(page.locator("#queue-count")).toHaveText(`${books.length} added`);
    await expect(page.locator("#download-all")).toBeHidden();

    try {
      await page.locator("#convert-all").click();
      // While the first three are being converted the others wait their turn.
      await expect(page.locator('#rows > li.row[data-status="converting"]')).toHaveCount(3);
      await expect(page.locator('#rows > li.row[data-status="queued"]')).toHaveCount(books.length - 3);
      await expect(page.locator("#convert-all")).toBeHidden();
      await expect.poll(() => started).toBe(3);
    } finally {
      releaseConversions();
    }

    await expect(page.locator('#rows > li.row[data-status="done"]')).toHaveCount(books.length);
    await expect(page.locator("#queue-count")).toHaveText(
      new RegExp(`^${books.length} added, ${books.length} converted in [\\d.,]+\\s(ms|s)$`),
    );
    expect(started).toBe(books.length);
    expect(maxInFlight).toBe(3);
    await expect.poll(() => inFlight).toBe(0);

    const downloads = [];
    page.on("download", (d) => downloads.push(d.suggestedFilename()));
    await expect(page.locator("#download-all")).toBeVisible();
    // Download all deliberately ignores clicks for 400 ms after it appears (see the double-click test).
    await page.waitForTimeout(600);
    // One file for the lot: an archive that holds every finished book as it is.
    const all = await saveDownload(page, tmp, () => page.locator("#download-all").click());
    expect(all.name).toBe(`bookconv-${books.length}-books.zip`);
    expect(isZip(all.bytes)).toBe(true);
    expect((await zipEntries(all.file)).sort()).toEqual(books.map((b) => `${b.stem}.zip`).sort());
    await page.waitForTimeout(1_000);
    expect(downloads).toEqual([all.name]);
    await expect(page.locator("#live")).toHaveText(new RegExp(`^Downloading bookconv-${books.length}-books\\.zip with ${books.length}\\sbooks\\.\\s?$`));
  });

  test("without any added delay the cap also holds and mixed formats all convert", async ({ page, tmp }) => {
    let inFlight = 0;
    let maxInFlight = 0;
    const isConvert = (r) => new URL(r.url()).pathname === "/api/convert";
    page.on("request", (r) => {
      if (isConvert(r)) maxInFlight = Math.max(maxInFlight, ++inFlight);
    });
    page.on("requestfinished", (r) => isConvert(r) && inFlight--);
    page.on("requestfailed", (r) => isConvert(r) && inFlight--);

    await openApp(page);
    const files = [...EPUBS.map((b) => b.file), tmp.markdown];
    if (!NO_KINDLE) files.push(KINDLE.sample);
    await addFiles(page, files);
    await waitForDetails(page);
    await page.locator("#convert-all").click();
    await expect(page.locator('#rows > li.row[data-status="done"]')).toHaveCount(files.length);
    expect(maxInFlight).toBeLessThanOrEqual(3);
    expect(maxInFlight).toBeGreaterThanOrEqual(1);
    await expect(page.locator("#queue-count")).toHaveText(new RegExp(`^${files.length} added, ${files.length} converted in `));
    await expect(page.locator("#convert-all")).toBeHidden();
    await expect(page.locator("#download-all")).toBeVisible();
  });

  test("adding the same file twice is refused with a note", async ({ page }) => {
    await openApp(page);
    await addFiles(page, EPUBS[0].file);
    await waitForDetails(page);
    await addFiles(page, EPUBS[0].file);
    await expect(rows(page)).toHaveCount(1);
    await expect(page.locator("#notes li")).toHaveCount(1);
    await expect(page.locator("#notes li")).toContainText(`${EPUBS[0].name} is already in the list.`);
  });
});
