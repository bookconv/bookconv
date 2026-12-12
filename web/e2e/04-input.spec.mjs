// 8. Drag and drop, paste.  12. A hostile file name.
import { test, expect, openApp, addFiles, rowFor, rows, waitForDetails, convertRow, saveDownload, dataTransferWith, isZip, bookInfo, dropTitle, EPUBS, HOSTILE_STEM } from "./helpers.mjs";

test.describe("drag and drop", () => {
  test("dragging a file over the page highlights the drop target, dropping adds it", async ({ page }) => {
    await openApp(page);
    const book = EPUBS[0];
    const dt = await dataTransferWith(page, [{ path: book.file, type: "application/epub+zip" }]);
    expect(await dt.evaluate((d) => Array.from(d.types))).toContain("Files");

    const drop = page.locator("#drop");
    const before = await drop.evaluate((n) => {
      const cs = getComputedStyle(n);
      return { style: cs.borderTopStyle, bg: cs.backgroundColor };
    });
    await drop.dispatchEvent("dragenter", { dataTransfer: dt });
    await expect(page.locator("body")).toHaveClass(/\bis-dragging\b/);
    await expect(drop).toHaveCSS("border-top-style", "solid");
    await expect(drop).not.toHaveCSS("background-color", before.bg);
    expect(before.style).not.toBe("solid");

    const overAccepted = await drop.evaluate((node, d) => {
      const event = new DragEvent("dragover", { bubbles: true, cancelable: true, dataTransfer: d });
      node.dispatchEvent(event);
      return event.defaultPrevented;
    }, dt);
    expect(overAccepted, "dragover is accepted (preventDefault)").toBe(true);

    await drop.dispatchEvent("drop", { dataTransfer: dt });
    await expect(page.locator("body")).not.toHaveClass(/\bis-dragging\b/);
    const row = rowFor(page, book.name);
    await expect(row).toHaveAttribute("data-status", "ready");
    await expect(row.locator("h3.row-title")).toHaveText(bookInfo(book.file).title);
    await expect(page.locator("#drop-title")).toHaveText(await dropTitle(page, true));
    await convertRow(row);
  });

  test("leaving the page clears the highlight; a drop anywhere on the page works", async ({ page }) => {
    await openApp(page);
    const dt = await dataTransferWith(page, [{ path: EPUBS[1].file }, { path: EPUBS[2].file }]);
    await page.locator("h1").dispatchEvent("dragenter", { dataTransfer: dt });
    await expect(page.locator("body")).toHaveClass(/\bis-dragging\b/);
    await page.locator("h1").dispatchEvent("dragleave", { dataTransfer: dt });
    await expect(page.locator("body")).not.toHaveClass(/\bis-dragging\b/);

    await page.locator(".ref").dispatchEvent("dragenter", { dataTransfer: dt });
    await page.locator(".ref").dispatchEvent("drop", { dataTransfer: dt });
    await expect(rows(page)).toHaveCount(2);
    await waitForDetails(page);
    await expect(page.locator('#rows > li.row[data-status="ready"]')).toHaveCount(2);
  });

  test("dragged text (no files) is ignored", async ({ page }) => {
    await openApp(page);
    const dt = await page.evaluateHandle(() => {
      const d = new DataTransfer();
      d.setData("text/plain", "just some text");
      return d;
    });
    await page.locator("#drop").dispatchEvent("dragenter", { dataTransfer: dt });
    await expect(page.locator("body")).not.toHaveClass(/\bis-dragging\b/);
    await page.locator("#drop").dispatchEvent("drop", { dataTransfer: dt });
    await expect(page.locator("#queue")).toBeHidden();
  });
});

test("pasting a file adds it", async ({ page }) => {
  await openApp(page);
  const book = EPUBS[3];
  const dt = await dataTransferWith(page, [{ path: book.file, type: "application/epub+zip" }]);
  const result = await page.evaluate((d) => {
    let event;
    try {
      event = new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: d });
    } catch {
      event = null;
    }
    if (!event || !event.clipboardData || event.clipboardData.files.length === 0) {
      // Engines that ignore clipboardData in the constructor: attach it to a plain paste event.
      event = new Event("paste", { bubbles: true, cancelable: true });
      Object.defineProperty(event, "clipboardData", { value: d });
    }
    document.body.dispatchEvent(event);
    return { prevented: event.defaultPrevented };
  }, dt);
  expect(result.prevented).toBe(true);
  const row = rowFor(page, book.name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await expect(row.locator("h3.row-title")).toHaveText(bookInfo(book.file).title);
  await expect(page.locator("#live")).toHaveText(/ready to convert\./);
});

test("pasting plain text does nothing", async ({ page }) => {
  await openApp(page);
  const prevented = await page.evaluate(() => {
    const d = new DataTransfer();
    d.setData("text/plain", "hello");
    const event = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(event, "clipboardData", { value: d });
    document.body.dispatchEvent(event);
    return event.defaultPrevented;
  });
  expect(prevented).toBe(false);
  await expect(page.locator("#queue")).toBeHidden();
});

test.describe("hostile file name", () => {
  const NAME = `${HOSTILE_STEM}.epub`;

  async function assertNothingInjected(page) {
    expect(await page.locator("img").count(), "no <img> element may exist").toBe(0);
    expect(await page.locator("[onerror]").count()).toBe(0);
    expect(await page.evaluate(() => document.querySelectorAll("#queue script, #toast script, #queue iframe").length)).toBe(0);
  }

  test("is rendered as text everywhere it appears and converts normally", async ({ page, tmp, problems }) => {
    await openApp(page);
    await addFiles(page, tmp.hostileEpub);
    const row = rows(page).first();
    await expect(row).toHaveAttribute("data-status", "ready");
    await expect(row.locator(".row-file .fname")).toHaveAttribute("title", NAME);
    await expect(row.locator(".row-file .fname")).toHaveText(NAME);
    await expect(row.locator(".row-file .fname")).toBeVisible();
    await expect(row.locator(".row-rm")).toHaveAttribute("aria-label", `Remove ${NAME}`);
    await assertNothingInjected(page);

    await convertRow(row);
    await expect(page.locator("#live")).toContainText(`Converted ${NAME} to`);
    const got = await saveDownload(page, tmp, () => row.locator(".action a[download]").click());
    expect(got.name).toMatch(/\.zip$/);
    expect(got.name).not.toMatch(/[<>]/);
    expect(isZip(got.bytes)).toBe(true);
    await assertNothingInjected(page);

    await row.locator(".row-rm").click();
    await expect(page.locator("#toast-text")).toHaveText(`Removed ${NAME}.`);
    await assertNothingInjected(page);
    expect(problems.dialogs).toEqual([]);
  });

  test("is rendered as text in the not-added note and in a failed row", async ({ page, tmp, problems }) => {
    await openApp(page);
    await addFiles(page, tmp.hostileUnsupported);
    const note = page.locator("#notes li");
    await expect(note).toContainText(`${HOSTILE_STEM}.log was not added.`);
    await assertNothingInjected(page);

    // The same name with junk content: the server's error message is shown as text too.
    const dt = await dataTransferWith(page, [{ path: tmp.corrupt, name: NAME }]);
    await page.locator("#drop").dispatchEvent("drop", { dataTransfer: dt });
    const row = rows(page).first();
    await expect(row).toHaveAttribute("data-status", "failed");
    await expect(row.locator(".err-text")).not.toBeEmpty();
    await expect(row.locator(".err-lead")).toHaveText("bookconv cannot read this file.");
    await expect(row.locator(".err-why")).toContainText("is not a valid EPUB");
    await assertNothingInjected(page);
    expect(problems.dialogs).toEqual([]);
  });
});
