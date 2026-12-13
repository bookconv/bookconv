// 6. Failure paths.  7. Remove, Clear all, Undo, cancel in flight.
import fs from "node:fs/promises";
import path from "node:path";
import {
  test, expect, openApp, addFiles, rowFor, rows, waitForDetails, convertRow, saveDownload, bookInfo, dropTitle, showDetails,
  UNDO_HINT, EPUBS,
} from "./helpers.mjs";

const json = (status, error) => ({ status, contentType: "application/json", body: JSON.stringify({ error }) });

test.describe("failure paths", () => {
  test("a corrupt EPUB says what is wrong and what to do, with no Retry and one remove control", async ({ page, tmp, request }) => {
    const direct = await request.post("/api/info?name=corrupt.epub", {
      data: await fs.readFile(tmp.corrupt),
      headers: { "Content-Type": "application/octet-stream" },
    });
    expect(direct.status()).toBe(422);
    const serverMessage = (await direct.json()).error;
    // The server's reason starts with the file name; the page shows the rest of it, word for word.
    expect(serverMessage.startsWith("corrupt.epub is ")).toBe(true);
    const reason = serverMessage.slice("corrupt.epub is ".length);
    expect(reason.length).toBeGreaterThan(5);

    let infoRequests = 0;
    page.on("request", (r) => {
      if (new URL(r.url()).pathname === "/api/info") infoRequests += 1;
    });
    await openApp(page);
    await addFiles(page, tmp.corrupt);
    const row = rowFor(page, "corrupt.epub");
    await expect(row).toHaveAttribute("data-status", "failed");
    const alert = row.getByRole("alert");
    await expect(alert.locator(".err-lead")).toHaveText("bookconv cannot read this file.");
    const sentence = reason[0].toUpperCase() + reason.slice(1) + (/[.!?…]$/.test(reason) ? "" : ".");
    await expect(alert.locator(".err-why")).toHaveText(sentence);
    await expect(alert.locator(".err-text")).toHaveText(
      `bookconv cannot read this file. ${sentence} Check that it opens in a reading app, or export it again.`,
    );
    // The file name is in the row above, not repeated in the message.
    await expect(alert).not.toContainText("corrupt.epub");
    await expect(alert).not.toContainText(tmp.dir);
    await expect(alert).not.toContainText("/var/folders");

    // Asking again cannot help, so there is no Retry; the row's one action is its remove control.
    await expect(row.getByRole("button", { name: /Retry|Try again/ })).toHaveCount(0);
    await expect(alert.getByRole("button")).toHaveCount(0);
    await expect(row.getByRole("button")).toHaveCount(1);
    await expect(page.getByRole("button", { name: "Remove corrupt.epub" })).toHaveCount(1);
    await expect(page.locator("#convert-all")).toBeHidden();
    expect(infoRequests).toBe(1);

    await row.getByRole("button", { name: "Remove corrupt.epub" }).click();
    await expect(rows(page)).toHaveCount(0);
  });

  test("a server fault while reading details offers Retry, and Retry works", async ({ page }) => {
    let broken = true;
    await page.route("**/api/info?*", (route) => (broken ? route.fulfill(json(500, "Internal server error.")) : route.continue()));
    await openApp(page);
    await addFiles(page, EPUBS[0].file);
    const row = rowFor(page, EPUBS[0].name);
    await expect(row).toHaveAttribute("data-status", "failed");
    await expect(row.locator(".err-lead")).toHaveText("bookconv could not read this file.");
    await expect(row.locator(".err-text")).toHaveText("bookconv could not read this file. Internal server error.");
    const retry = row.getByRole("button", { name: `Retry ${EPUBS[0].name}` });
    await expect(retry).toBeVisible();
    broken = false;
    await retry.click();
    await expect(row).toHaveAttribute("data-status", "ready");
    await convertRow(row);
  });

  test("a simulated 500 on /api/convert shows Retry, and Retry works", async ({ page }) => {
    let broken = true;
    let attempts = 0;
    await page.route("**/api/convert?*", (route) => {
      attempts += 1;
      return broken ? route.fulfill(json(500, "Internal server error.")) : route.continue();
    });
    await openApp(page);
    await addFiles(page, EPUBS[0].file);
    const row = rowFor(page, EPUBS[0].name);
    await expect(row).toHaveAttribute("data-status", "ready");
    await row.locator(".action button").focus();
    await page.keyboard.press("Enter");
    await expect(row).toHaveAttribute("data-status", "failed");
    await expect(row.locator(".err-text")).toHaveText("The conversion failed. Internal server error.");
    const retry = row.getByRole("button", { name: `Retry ${EPUBS[0].name}` });
    await expect(retry).toBeVisible();
    await expect(retry).toHaveText("Retry");
    // Focus was on Convert, which is gone: it moves to the control that replaced it.
    await expect(retry).toBeFocused();
    await expect(row.getByRole("button")).toHaveCount(2); // Retry and the row's remove control
    broken = false;
    await retry.click();
    await expect(row).toHaveAttribute("data-status", "done");
    expect(attempts).toBe(2);
  });

  test("a conversion the converter rejects has no Retry and points at the command line", async ({ page }) => {
    const name = EPUBS[0].name;
    await page.route("**/api/convert?*", (route) => route.fulfill(json(422, `${name}: chapter 3 could not be written`)));
    await openApp(page);
    await addFiles(page, EPUBS[0].file);
    const row = rowFor(page, name);
    await expect(row).toHaveAttribute("data-status", "ready");
    await row.locator(".action button").focus();
    await page.keyboard.press("Enter");
    await expect(row).toHaveAttribute("data-status", "failed");
    await expect(row.locator(".err-text")).toHaveText(
      "The conversion failed. Chapter 3 could not be written. Run bookconv convert in a terminal to see the full log.",
    );
    await expect(row.locator(".err-text code")).toHaveText("bookconv convert");
    await expect(row.getByRole("button", { name: /Retry|Try again/ })).toHaveCount(0);
    await expect(row.getByRole("button")).toHaveCount(1);
    // With nothing left where Convert was, focus lands on the row's remove control.
    await expect(row.getByRole("button", { name: `Remove ${name}` })).toBeFocused();
  });

  test("an unsupported .log gives an inline notice and no row or request", async ({ page, tmp }) => {
    const api = [];
    page.on("request", (r) => {
      const p = new URL(r.url()).pathname;
      if (p === "/api/info" || p === "/api/convert") api.push(p);
    });
    await openApp(page);
    await addFiles(page, tmp.unsupported);
    const note = page.locator("#notes li.note-row");
    await expect(note).toHaveCount(1);
    await expect(note).toContainText("readme.log was not added. Files ending in .log cannot be converted. Supported: EPUB, KEPUB, Markdown, TXT, DOCX, FB2, FB2.ZIP, HTML, HTMLZ, CBZ, MOBI, AZW, AZW3, PRC.");
    await expect(note).toBeFocused();
    await expect(page.locator("#queue")).toBeVisible();
    await expect(rows(page)).toHaveCount(0);
    await expect(page.locator("#queue-count")).toHaveText("No books added");
    await expect(page.locator("#convert-all")).toBeHidden();
    await expect(page.locator("#live")).toHaveText(/1\sfile was not added\./);

    await note.getByRole("button", { name: "Dismiss the note about readme.log" }).click();
    await expect(page.locator("#queue")).toBeHidden();
    expect(api).toEqual([]);
  });

  test("an invalid language code shows the 400 message, keeps the details, and Try again succeeds once fixed", async ({ page, tmp }) => {
    await openApp(page);
    await addFiles(page, tmp.markdown);
    const row = rowFor(page, path.basename(tmp.markdown));
    await expect(row).toHaveAttribute("data-status", "ready");
    await showDetails(row);
    const title = row.getByLabel("Title");
    const lang = row.getByLabel("Language code");
    await title.fill("Kept Title");
    await lang.fill("!!");

    const refused = page.waitForResponse((r) => r.url().includes("/api/convert"));
    await row.locator(".action button").click();
    expect((await refused).status()).toBe(400);
    await expect(row).toHaveAttribute("data-status", "failed");
    await expect(row.locator(".err-lead")).toHaveText("The conversion failed.");
    await expect(row.locator(".err-text")).toHaveText(
      "The conversion failed. Language must be a code such as en or pt-BR (letters, digits and hyphens, at most 35 characters). Correct the details below, then try again.",
    );
    await expect(title).toHaveValue("Kept Title");
    await expect(lang).toHaveValue("!!");
    await expect(title).toBeEnabled();
    // Sending the same details again cannot work, so nothing offers to.
    await expect(row.getByRole("button", { name: /Retry|Try again/ })).toHaveCount(0);

    await lang.fill("en");
    const again = row.getByRole("button", { name: `Try again with ${path.basename(tmp.markdown)}` });
    await expect(again).toHaveText("Try again");
    await expect(lang).toBeFocused(); // offering Try again did not take the caret out of the field
    await again.click();
    await expect(row).toHaveAttribute("data-status", "done");
    await expect(title).toHaveValue("Kept Title");
    const got = await saveDownload(page, tmp, () => row.locator(".action a[download]").click());
    const truth = bookInfo(got.file);
    expect(truth.title).toBe("Kept Title");
    expect(truth.language).toBe("en");
  });

  test("Markdown details are closed by default, open when they hold a value, and survive a failed conversion", async ({ page, tmp }) => {
    await openApp(page);
    await addFiles(page, tmp.markdown);
    const row = rowFor(page, path.basename(tmp.markdown));
    await expect(row).toHaveAttribute("data-status", "ready");
    const details = row.locator("details.opts");
    const summary = details.locator("summary");
    await expect(details).not.toHaveAttribute("open", "");
    await expect(summary).toHaveText("Set title, author and language");
    await expect(row.getByLabel("Title")).toBeHidden();
    await expect(row.getByLabel("Language code")).toBeHidden();
    // Nothing set: converting leaves the disclosure closed.
    await convertRow(row);
    await expect(details).not.toHaveAttribute("open", "");

    // The summary is a keyboard control.
    await summary.focus();
    await page.keyboard.press("Enter");
    await expect(details).toHaveAttribute("open", "");
    await row.getByLabel("Title").fill("Held Title");
    await row.getByLabel("Author").fill("A. Writer");
    await expect(row).toHaveAttribute("data-status", "ready");

    // Fold it away by hand; the next render opens it again because it holds values.
    await summary.click();
    await expect(details).not.toHaveAttribute("open", "");
    await convertRow(row);
    await expect(details).toHaveAttribute("open", "");
    await expect(row.getByLabel("Title")).toHaveValue("Held Title");

    // A failed conversion keeps every value and keeps the form in view.
    await row.getByLabel("Language code").fill("not a code");
    await expect(row).toHaveAttribute("data-status", "ready");
    await summary.click();
    await expect(details).not.toHaveAttribute("open", "");
    await row.locator(".action button").click();
    await expect(row).toHaveAttribute("data-status", "failed");
    await expect(details).toHaveAttribute("open", "");
    await expect(row.getByLabel("Title")).toHaveValue("Held Title");
    await expect(row.getByLabel("Author")).toHaveValue("A. Writer");
    await expect(row.getByLabel("Language code")).toHaveValue("not a code");
    await expect(row.getByLabel("Title")).toBeEnabled();
  });

  test("the server-unreachable notice appears and recovers", async ({ page }) => {
    let blocked = true;
    await page.route("**/api/health", (route) => (blocked ? route.abort("connectionrefused") : route.continue()));
    await page.goto("/");
    const notice = page.locator("#server-notice");
    await expect(notice).toBeVisible();
    await expect(notice).toHaveAttribute("role", "alert");
    await expect(notice.locator(".notice-title")).toHaveText("The local server is not reachable");
    await expect(notice.locator("#start-cmd")).toHaveText("node web/server.mjs");
    await expect(page.locator("#version-line")).toBeHidden();
    // While the server is down the one filled button is "Check again".
    await expect(page.locator("body")).toHaveClass(/\bis-offline\b/);
    await expect(page.locator("#server-retry")).toHaveClass(/\bbtn-primary\b/);
    await expect(page.locator("#choose-label")).not.toHaveClass(/\bbtn-primary\b/);
    await expect(page.locator(".btn-primary:visible")).toHaveCount(1);

    // Still down: "Check again" says so.
    await page.locator("#server-retry").click();
    await expect(page.locator("#live")).toHaveText(/The local server is still not reachable\./);
    await expect(notice).toBeVisible();

    blocked = false;
    await page.locator("#server-retry").click();
    await expect(notice).toBeHidden();
    await expect(page.locator("#version-line")).toBeVisible();
    await expect(page.locator("#live")).toHaveText(/The local server is reachable again\./);
    await expect(page.locator("body")).not.toHaveClass(/\bis-offline\b/);
    await expect(page.locator("#choose-label")).toHaveClass(/\bbtn-primary\b/);
    await expect(page.locator(".btn-primary:visible")).toHaveCount(1);
  });

  test("a book added while the server is down waits, then loads by itself once it is back", async ({ page }) => {
    let blocked = true;
    const info = [];
    page.on("request", (r) => {
      if (new URL(r.url()).pathname === "/api/info") info.push(r.url());
    });
    await page.route("**/api/health", (route) => (blocked ? route.abort("connectionrefused") : route.continue()));
    await page.goto("/");
    await expect(page.locator("#server-notice")).toBeVisible();

    await addFiles(page, [EPUBS[0].file, EPUBS[1].file]);
    const row = rowFor(page, EPUBS[0].name);
    await expect(rows(page)).toHaveCount(2);
    await expect(row).toHaveAttribute("data-status", "info");
    await expect(row.locator(".meta-wait")).toHaveText("Waiting for the local server…");
    // It waits: no request is sent, and nothing fails one by one.
    await page.waitForTimeout(1_000);
    expect(info).toEqual([]);
    await expect(page.locator('#rows > li.row[data-status="failed"]')).toHaveCount(0);
    await expect(page.locator('#rows > li.row[data-status="info"]')).toHaveCount(2);
    await expect(page.locator(".btn-primary:visible")).toHaveCount(1);
    await expect(page.locator("#server-retry")).toHaveClass(/\bbtn-primary\b/);

    blocked = false; // the page's own polling notices
    await expect(page.locator("#server-notice")).toBeHidden({ timeout: 12_000 });
    await expect(row).toHaveAttribute("data-status", "ready");
    await expect(rowFor(page, EPUBS[1].name)).toHaveAttribute("data-status", "ready");
    expect(info).toHaveLength(2);
    await expect(row.locator("h3.row-title")).toHaveText(bookInfo(EPUBS[0].file).title);
    await convertRow(row);
  });

  test("losing the server while details are being read parks the book instead of failing it", async ({ page }) => {
    let down = false;
    await page.route("**/api/health", (route) => (down ? route.abort("connectionrefused") : route.continue()));
    await page.route("**/api/info?*", (route) => (down ? route.abort("connectionrefused") : route.continue()));
    await openApp(page);
    down = true;
    await addFiles(page, EPUBS[0].file);
    const row = rowFor(page, EPUBS[0].name);
    await expect(page.locator("#server-notice")).toBeVisible();
    await expect(row).toHaveAttribute("data-status", "info");
    await expect(row.locator(".meta-wait")).toHaveText("Waiting for the local server…");
    down = false;
    await page.locator("#server-retry").click();
    await expect(row).toHaveAttribute("data-status", "ready");
  });

  test("the notice also recovers by itself through polling", async ({ page }) => {
    let blocked = true;
    await page.route("**/api/health", (route) => (blocked ? route.abort("connectionrefused") : route.continue()));
    await page.goto("/");
    await expect(page.locator("#server-notice")).toBeVisible();
    blocked = false;
    await expect(page.locator("#server-notice")).toBeHidden({ timeout: 12_000 });
  });

  test("a conversion that cannot reach the server fails with the no-server message, then Retry works", async ({ page }) => {
    await openApp(page);
    await addFiles(page, EPUBS[0].file);
    const row = rowFor(page, EPUBS[0].name);
    await expect(row).toHaveAttribute("data-status", "ready");
    let blocked = true;
    await page.route("**/api/convert?*", (route) => (blocked ? route.abort("connectionrefused") : route.continue()));
    await row.locator(".action button").click();
    await expect(row).toHaveAttribute("data-status", "failed");
    await expect(row.locator(".err-text")).toContainText("The local server did not answer. Check that it is running, then retry.");
    blocked = false;
    await row.getByRole("button", { name: /^Retry / }).click();
    await expect(row).toHaveAttribute("data-status", "done");
  });
});

test.describe("remove, clear, undo", () => {
  test("removing a row, then Undo", async ({ page }) => {
    await openApp(page);
    await addFiles(page, [EPUBS[0].file, EPUBS[1].file]);
    await waitForDetails(page);
    await expect(rows(page)).toHaveCount(2);

    await page.getByRole("button", { name: `Remove ${EPUBS[0].name}` }).click();
    await expect(rows(page)).toHaveCount(1);
    await expect(rowFor(page, EPUBS[0].name)).toHaveCount(0);
    await expect(page.locator("#queue-count")).toHaveText("1 added");
    const toast = page.locator("#toast");
    await expect(toast).toBeVisible();
    await expect(toast.locator("#toast-text")).toHaveText(`Removed ${EPUBS[0].name}.`);
    await expect(page.locator("#live")).toHaveText(UNDO_HINT);
    await expect(page.locator("#live")).toContainText(`Removed ${EPUBS[0].name}.`);
    // The toast is the first thing in <main>, so the keyboard reaches Undo before the rest of the page.
    expect(await page.evaluate(() => document.querySelector("main").firstElementChild.id)).toBe("toast");
    // Focus moves to the neighbouring row.
    await expect(page.getByRole("button", { name: `Remove ${EPUBS[1].name}` })).toBeFocused();

    await toast.getByRole("button", { name: "Undo" }).click();
    await expect(rows(page)).toHaveCount(2);
    await expect(rows(page).first().locator(".row-file .fname")).toHaveAttribute("title", EPUBS[0].name);
    await expect(rowFor(page, EPUBS[0].name)).toHaveAttribute("data-status", "ready");
    await expect(toast).toBeHidden();
  });

  test("Clear all, then Undo restores every row; the toast goes away by itself", async ({ page, tmp }) => {
    await openApp(page);
    await addFiles(page, [EPUBS[0].file, EPUBS[1].file, EPUBS[2].file, tmp.unsupported]);
    await waitForDetails(page);
    await convertRow(rowFor(page, EPUBS[1].name));
    await expect(page.locator("#notes li")).toHaveCount(1);

    await page.locator("#clear-all").click();
    await expect(rows(page)).toHaveCount(0);
    await expect(page.locator("#queue")).toBeHidden();
    await expect(page.locator("#drop-title")).toHaveText(await dropTitle(page));
    await expect(page.locator("#toast-text")).toHaveText(/^Removed 3\sbooks\.$/);

    await page.locator("#toast-undo").click();
    await expect(rows(page)).toHaveCount(3);
    // The "not added" note was cleared with the rows and comes back with them.
    await expect(page.locator("#notes li")).toHaveCount(1);
    await expect(page.locator("#notes li")).toContainText("readme.log was not added.");
    await expect(rowFor(page, EPUBS[1].name)).toHaveAttribute("data-status", "done");
    await expect(rowFor(page, EPUBS[1].name).locator(".action a[download]")).toBeVisible();
    await expect(page.locator("#queue-count")).toHaveText(/^3 added, 1 converted in /);

    await page.locator("#clear-all").click();
    await expect(page.locator("#toast")).toBeVisible();
    // Keep the pointer off the toast: pointing at it holds it open.
    await page.mouse.move(1, 1);
    await expect(page.locator("#toast")).toBeHidden({ timeout: 15_000 });
    await expect(rows(page)).toHaveCount(0);
    await expect(page.locator("#notes li")).toHaveCount(0);
  });

  test("Clear all with only a note is undoable too", async ({ page, tmp }) => {
    await openApp(page);
    await addFiles(page, tmp.unsupported);
    await expect(page.locator("#notes li")).toHaveCount(1);
    await page.locator("#clear-all").click();
    await expect(page.locator("#queue")).toBeHidden();
    await expect(page.locator("#toast-text")).toHaveText(/^Removed 1\snote\.$/);
    await page.locator("#toast-undo").click();
    await expect(page.locator("#notes li")).toHaveCount(1);
    await expect(page.locator("#queue")).toBeVisible();
  });

  test("Ctrl/Cmd+Z restores a removed row, but not while typing in a field", async ({ page, tmp }) => {
    await openApp(page);
    await addFiles(page, [EPUBS[0].file, tmp.markdown]);
    await waitForDetails(page);
    const md = rowFor(page, path.basename(tmp.markdown));

    await page.getByRole("button", { name: `Remove ${EPUBS[0].name}` }).click();
    await expect(rows(page)).toHaveCount(1);
    await expect(page.locator("#live")).toHaveText(UNDO_HINT);

    // In a text field the shortcut is the field's own undo.
    await showDetails(md);
    await md.getByLabel("Title").fill("Typed");
    await md.getByLabel("Title").press("ControlOrMeta+z");
    await expect(rows(page)).toHaveCount(1);
    await expect(page.locator("#toast")).toBeVisible();

    // Anywhere else it undoes the removal.
    await page.getByRole("button", { name: `Remove ${path.basename(tmp.markdown)}` }).focus();
    await page.keyboard.press("ControlOrMeta+z");
    await expect(rows(page)).toHaveCount(2);
    await expect(rows(page).first().locator(".row-file .fname")).toHaveAttribute("title", EPUBS[0].name);
    await expect(rowFor(page, EPUBS[0].name)).toHaveAttribute("data-status", "ready");
    await expect(page.locator("#toast")).toBeHidden();
    await expect(page.getByRole("button", { name: `Remove ${EPUBS[0].name}` })).toBeFocused();

    // With nothing to undo the shortcut does nothing.
    await page.keyboard.press("ControlOrMeta+z");
    await expect(rows(page)).toHaveCount(2);
  });

  test("the undo window pauses while the toast has focus or the pointer, and restarts after", async ({ page }) => {
    await page.clock.install();
    await openApp(page);
    await addFiles(page, [EPUBS[0].file, EPUBS[1].file]);
    await waitForDetails(page);
    const toast = page.locator("#toast");

    await page.getByRole("button", { name: `Remove ${EPUBS[0].name}` }).click();
    await expect(toast).toBeVisible();
    // Still there just short of ten seconds, gone after.
    await page.clock.runFor(9_000);
    await expect(toast).toBeVisible();
    await page.clock.runFor(1_500);
    await expect(toast).toBeHidden();

    // Focus on Undo holds it open for as long as the focus stays.
    await page.getByRole("button", { name: `Remove ${EPUBS[1].name}` }).click();
    await expect(toast).toBeVisible();
    await page.locator("#toast-undo").focus();
    await page.clock.runFor(30_000);
    await expect(toast).toBeVisible();
    // Leaving starts a full window again.
    await page.locator("#file-input").focus();
    await page.clock.runFor(9_000);
    await expect(toast).toBeVisible();

    // So does the pointer.
    await toast.dispatchEvent("pointerenter");
    await page.clock.runFor(30_000);
    await expect(toast).toBeVisible();
    await toast.dispatchEvent("pointerleave");
    await page.clock.runFor(10_500);
    await expect(toast).toBeHidden();
    await expect(rows(page)).toHaveCount(0);
  });

  test("a second click where Convert all was does not download everything", async ({ page }) => {
    const downloads = [];
    page.on("download", (d) => downloads.push(d.suggestedFilename()));
    await openApp(page);
    await addFiles(page, [EPUBS[0].file, EPUBS[1].file, EPUBS[2].file]);
    await waitForDetails(page);
    const convertAll = page.locator("#convert-all");
    const downloadAll = page.locator("#download-all");
    await expect(convertAll).toBeVisible();
    await expect(downloadAll).toBeHidden();
    // Hidden means out of play, not out of the layout: it keeps its slot.
    await expect(downloadAll).toHaveAttribute("inert", "");
    await expect(downloadAll).toHaveAttribute("aria-hidden", "true");
    const slot = await downloadAll.boundingBox();
    expect(slot.width).toBeGreaterThan(40);

    const box = await convertAll.boundingBox();
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    await page.mouse.click(x, y);
    await page.waitForTimeout(250);
    await page.mouse.click(x, y);

    await expect(page.locator('#rows > li.row[data-status="done"]')).toHaveCount(3);
    await expect(downloadAll).toBeVisible();
    await expect(convertAll).toBeHidden();
    // Download all did not move into the place that was clicked.
    const now = await downloadAll.boundingBox();
    expect(now.x).toBeCloseTo(slot.x, 0);
    expect(x < now.x || x > now.x + now.width).toBe(true);
    await page.waitForTimeout(1_200);
    expect(downloads).toEqual([]);

    // The button itself works once it has been there a moment.
    await downloadAll.click();
    await expect.poll(() => downloads, { timeout: 15_000 }).toEqual(["bookconv-3-books.zip"]);
  });

  test("Download all ignores a click in the 400 ms after it appears", async ({ page }) => {
    const downloads = [];
    page.on("download", (d) => downloads.push(d.suggestedFilename()));
    await openApp(page);
    await addFiles(page, [EPUBS[0].file, EPUBS[1].file]);
    await waitForDetails(page);
    // Click it from inside the page at the very moment it becomes available.
    await page.evaluate(() => {
      const button = document.getElementById("download-all");
      window.__early = 0;
      new MutationObserver(() => {
        if (button.hasAttribute("data-off") || window.__early) return;
        window.__early = 1;
        button.click();
      }).observe(button, { attributes: true });
    });
    await page.locator("#convert-all").click();
    await expect(page.locator('#rows > li.row[data-status="done"]')).toHaveCount(2);
    await expect.poll(() => page.evaluate(() => window.__early)).toBe(1);
    await page.waitForTimeout(1_200);
    expect(downloads).toEqual([]);
    await page.locator("#download-all").click();
    await expect.poll(() => downloads, { timeout: 15_000 }).toEqual(["bookconv-2-books.zip"]);
  });

  test("removing a row during an in-flight conversion cancels it cleanly", async ({ page, problems }) => {
    let release;
    const gate = new Promise((resolve) => (release = resolve));
    const failures = [];
    page.on("requestfailed", (r) => {
      if (r.url().includes("/api/convert")) failures.push(r.failure()?.errorText ?? "failed");
    });
    await page.route("**/api/convert?*", async (route) => {
      await gate;
      await route.continue().catch(() => {}); // the page has already cancelled this request
    });

    await openApp(page);
    await addFiles(page, [EPUBS[0].file, EPUBS[1].file]);
    await waitForDetails(page);
    const row = rowFor(page, EPUBS[0].name);
    await row.locator(".action button").click();
    await expect(row).toHaveAttribute("data-status", "converting");
    await expect(row).toHaveAttribute("aria-busy", "true");
    await expect(row.locator(".action button")).toHaveText("Converting…");

    await page.getByRole("button", { name: `Cancel and remove ${EPUBS[0].name}` }).click();
    await expect(rows(page)).toHaveCount(1);
    await expect.poll(() => failures.length).toBe(1);
    release();

    // The other row is unaffected and a conversion slot is free again.
    const other = rowFor(page, EPUBS[1].name);
    await convertRow(other);
    await expect(page.locator("#queue-count")).toHaveText(/^1 added, 1 converted in /);

    // Undo brings the cancelled row back, ready to convert, and it then converts.
    await page.locator("#toast-undo").click();
    await expect(row).toHaveAttribute("data-status", "ready");
    await convertRow(row);

    expect(problems.allConsoleErrors, "console errors").toEqual([]);
    expect(problems.pageErrors).toEqual([]);
  });
});
