// 9. Keyboard-only use.  10. Accessibility (axe) and the live region.
import path from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { test, expect, openApp, addFiles, rowFor, rows, waitForDetails, populate, showDetails, EPUBS, KINDLE, NO_KINDLE } from "./helpers.mjs";

/** Tag every control a keyboard user should be able to reach, in DOM order; returns their labels. */
async function tagFocusable(page) {
  return page.evaluate(() => {
    for (const old of document.querySelectorAll("[data-e2e-k]")) old.removeAttribute("data-e2e-k");
    const out = [];
    const seenGroups = new Set();
    for (const node of document.querySelectorAll("a[href], button, input, select, textarea, summary, [tabindex]")) {
      if (node.tabIndex < 0 || node.disabled) continue;
      if (node.closest("[hidden]")) continue;
      const cs = getComputedStyle(node);
      if (cs.display === "none" || cs.visibility === "hidden") continue;
      if (node.type === "radio") {
        // A radio group is one tab stop: the checked radio.
        if (!node.checked || seenGroups.has(node.name)) continue;
        seenGroups.add(node.name);
      }
      node.setAttribute("data-e2e-k", String(out.length));
      out.push(node.getAttribute("aria-label") || node.id || node.textContent.trim().slice(0, 40));
    }
    return out;
  });
}

/** What the focused element is, and whether a focus indicator is painted for it. */
async function focusState(page) {
  return page.evaluate(() => {
    const node = document.activeElement;
    if (!node || node === document.body || node === document.documentElement) return null;
    // Visually hidden inputs show their indicator on the visible label.
    let painted = node;
    if (node.classList.contains("sr-only")) {
      painted = node.id === "file-input" ? document.querySelector(".drop-btn") : node.nextElementSibling;
    }
    const cs = getComputedStyle(painted);
    const transparent = /^transparent$|rgba\(\s*\d+,\s*\d+,\s*\d+,\s*0\s*\)|\/\s*0\s*\)$/.test(cs.outlineColor);
    const outline = cs.outlineStyle !== "none" && parseFloat(cs.outlineWidth) > 0 && !transparent;
    const shadow = cs.boxShadow !== "none";
    const rect = painted.getBoundingClientRect();
    return {
      k: node.getAttribute("data-e2e-k"),
      label: node.getAttribute("aria-label") || node.id || node.textContent.trim().slice(0, 40),
      indicator: outline || shadow,
      outline: `${cs.outlineStyle} ${cs.outlineWidth} ${cs.outlineColor}`,
      focusVisible: node.matches(":focus-visible"),
      onScreen: rect.width > 0 && rect.height > 0 && rect.bottom > 0 && rect.top < innerHeight,
    };
  });
}

/** Tab through the whole page once, asserting order and a visible indicator at every stop. */
async function tabThrough(page, tabKey, { fromTop = false } = {}) {
  const expected = await tagFocusable(page);
  expect(expected.length).toBeGreaterThan(3);
  const visited = [];
  if (fromTop) {
    // Focus is somewhere in the queue. Put the starting point on the first control, then
    // arrive at it by keyboard (forward one stop and back) so it is a real keyboard focus.
    await page.locator('[data-e2e-k="0"]').focus();
    await page.keyboard.press(tabKey);
  }
  for (let i = 0; i < expected.length; i++) {
    await page.keyboard.press(fromTop && i === 0 ? `Shift+${tabKey}` : tabKey);
    const state = await focusState(page);
    expect(state, `Tab press ${i + 1} should land on "${expected[i]}"`).not.toBeNull();
    visited.push(state.label);
    expect(state.k, `Tab press ${i + 1} landed on "${state.label}", expected "${expected[i]}"`).toBe(String(i));
    expect(state.focusVisible, `"${state.label}" matches :focus-visible`).toBe(true);
    expect(state.indicator, `"${state.label}" shows a focus indicator (outline: ${state.outline})`).toBe(true);
    // Scrolling the focused control into view may take a frame or two.
    await expect
      .poll(async () => (await focusState(page))?.onScreen, { message: `"${state.label}" is scrolled into view when focused`, timeout: 3_000 })
      .toBe(true);
  }
  return visited;
}

// Safari only tabs to every control with Option held, unless the system "keyboard navigation" setting is on.
const tabKeyFor = (browserName) => (browserName === "webkit" ? "Alt+Tab" : "Tab");

test.describe("keyboard", () => {
  test("Tab reaches every control of the empty page, each with a visible focus indicator", async ({ page, browserName }) => {
    await openApp(page);
    const visited = await tabThrough(page, tabKeyFor(browserName));
    expect(visited[0]).toBe("Skip to the converter");
    expect(visited[1]).toBe("file-input");
    expect(visited).toContain("Copy the convert command");
    expect(visited).toContain("Copy the batch command");
    expect(visited).toContain("Copy the info command");
  });

  test("Tab reaches every control of a populated queue, each with a visible focus indicator", async ({ page, tmp, browserName }) => {
    await openApp(page);
    const { rowCount } = await populate(page, tmp);
    await expect(rows(page)).toHaveCount(rowCount);
    const visited = await tabThrough(page, tabKeyFor(browserName), { fromTop: true });
    for (const label of [
      "clear-all",
      "convert-all",
      `Download ${EPUBS[0].stem}.zip`,
      `Remove ${EPUBS[0].name}`,
      `Convert to Markdown: ${EPUBS[1].name}`,
      "Set title, author and language",
      "Remove corrupt.epub",
      "Dismiss the note about readme.log",
      "Copy the info command",
    ]) {
      expect(visited, `tab order includes "${label}"`).toContain(label);
    }
    expect(visited.filter((v) => /^opt-(title|author|lang)-/.test(v))).toHaveLength(3);
    // A failed row has exactly one control: nothing to retry, one way to remove it.
    expect(visited.filter((v) => /corrupt\.epub/.test(v))).toEqual(["Remove corrupt.epub"]);
    // Bar order: Clear all, then Convert all (Download all is out of play with one book converted).
    expect(visited.indexOf("clear-all")).toBeLessThan(visited.indexOf("convert-all"));
    expect(visited).not.toContain("download-all");
  });

  test("the skip link moves focus to the converter", async ({ page, browserName }) => {
    await openApp(page);
    await page.keyboard.press(tabKeyFor(browserName));
    await expect(page.locator("a.skip")).toBeFocused();
    await expect(page.locator("a.skip")).toBeInViewport();
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/#tool$/);
    await expect(page.locator("main#tool")).toBeFocused();
  });

  test("Space on the file control opens the file chooser", async ({ page, browserName }) => {
    await openApp(page);
    await page.keyboard.press(tabKeyFor(browserName));
    await page.keyboard.press(tabKeyFor(browserName));
    await expect(page.locator("#file-input")).toBeFocused();
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), page.keyboard.press("Space")]);
    expect(chooser.isMultiple()).toBe(true);
    await chooser.setFiles(EPUBS[0].file);
    await expect(rowFor(page, EPUBS[0].name)).toHaveAttribute("data-status", "ready");
  });

  test("Enter and Space activate Convert, Download, Convert all, Remove and Undo", async ({ page, tmp }) => {
    await openApp(page);
    await addFiles(page, [EPUBS[0].file, EPUBS[1].file, EPUBS[2].file]);
    await waitForDetails(page);
    const first = rowFor(page, EPUBS[0].name);

    await first.locator(".action button").focus();
    await page.keyboard.press("Enter");
    await expect(first).toHaveAttribute("data-status", "done");
    // Focus follows the control that replaced the Convert button.
    const link = first.locator(".action a[download]");
    await expect(link).toBeFocused();
    const [download] = await Promise.all([page.waitForEvent("download"), page.keyboard.press("Enter")]);
    expect(download.suggestedFilename()).toBe(`${EPUBS[0].stem}.zip`);

    await page.locator("#convert-all").focus();
    await page.keyboard.press("Space");
    await expect(page.locator('#rows > li.row[data-status="done"]')).toHaveCount(3);
    // The button it was on is gone at once (nothing is left to convert), so focus is handed
    // to the queue heading rather than dropped to <body>.
    await expect(page.locator("#queue-title")).toBeFocused();

    await first.locator(".row-rm").focus();
    await page.keyboard.press("Space");
    await expect(rows(page)).toHaveCount(2);
    await expect(page.getByRole("button", { name: `Remove ${EPUBS[1].name}` })).toBeFocused();
    await page.locator("#toast-undo").focus();
    await page.keyboard.press("Enter");
    await expect(rows(page)).toHaveCount(3);
    await expect(page.getByRole("button", { name: `Remove ${EPUBS[0].name}` })).toBeFocused();
  });

  test("typing in the Markdown fields and pressing Enter on Convert works", async ({ page, tmp }) => {
    await openApp(page);
    await addFiles(page, tmp.markdown);
    const row = rowFor(page, path.basename(tmp.markdown));
    await expect(row).toHaveAttribute("data-status", "ready");
    await showDetails(row);
    await row.getByLabel("Title").focus();
    await page.keyboard.type("Typed Title");
    await page.keyboard.press("Tab");
    await expect(row.getByLabel("Author")).toBeFocused();
    await page.keyboard.type("K. Board");
    await page.keyboard.press("Tab");
    await expect(row.getByLabel("Language code")).toBeFocused();
    await page.keyboard.type("en");
    await row.locator(".action button").focus();
    await page.keyboard.press("Enter");
    await expect(row).toHaveAttribute("data-status", "done");
    await expect(row.getByLabel("Title")).toHaveValue("Typed Title");
  });

  test("the copy buttons copy the command text", async ({ page, context, browserName }, testInfo) => {
    const canRead = browserName === "chromium";
    if (canRead) await context.grantPermissions(["clipboard-read", "clipboard-write"]);
    await openApp(page);
    const buttons = page.locator(".ref .btn-copy");
    await expect(buttons).toHaveCount(3);
    const expected = ["bookconv convert in.epub out.md", "bookconv batch <dir> --to md", "bookconv info <file>"];
    for (let i = 0; i < 3; i++) {
      const btn = buttons.nth(i);
      await expect(btn).toHaveAttribute("data-copy", expected[i]);
      await expect(btn.locator("xpath=preceding-sibling::code")).toHaveText(expected[i]);
      await btn.focus();
      await page.keyboard.press(i % 2 ? "Space" : "Enter");
      if (canRead) {
        await expect(btn.locator(".btn-label")).toHaveText("Copied");
        await expect(page.locator("#live")).toHaveText(/Command copied\./);
        await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe(expected[i]);
      } else {
        // The clipboard cannot be read back here; the page reports which of its two paths ran.
        await expect(btn.locator(".btn-label")).toHaveText(/^(Copied|Selected)$/);
        const label = await btn.locator(".btn-label").textContent();
        testInfo.annotations.push({ type: "note", description: `${browserName}: copy button ${i + 1} reported "${label}" (clipboard not readable in this browser)` });
        if (label === "Selected") {
          expect(await page.evaluate(() => getSelection().toString())).toBe(expected[i]);
        }
      }
    }
    if (canRead) {
      // The label goes back to "Copy" by itself.
      await expect(buttons.nth(2).locator(".btn-label")).toHaveText("Copy", { timeout: 6_000 });
    }
  });
});

async function seriousViolations(page) {
  const results = await new AxeBuilder({ page }).analyze();
  return results.violations
    .filter((v) => v.impact === "serious" || v.impact === "critical")
    .map((v) => `${v.impact} ${v.id}: ${v.help} -> ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`);
}

for (const scheme of ["light", "dark"]) {
  test.describe(`accessibility (${scheme})`, () => {
    test.use({ colorScheme: scheme });

    test(`no serious or critical axe violations on the empty page, ${scheme}`, async ({ page }) => {
      await openApp(page);
      await page.evaluate(() => document.fonts.ready);
      expect(await seriousViolations(page)).toEqual([]);
    });

    test(`no serious or critical axe violations on a populated queue, ${scheme}`, async ({ page, tmp }) => {
      await openApp(page);
      await populate(page, tmp);
      // Also include the toast in the audit.
      await page.getByRole("button", { name: `Remove ${EPUBS[1].name}` }).click();
      await expect(page.locator("#toast")).toBeVisible();
      await expect(page.locator("#toast")).toHaveCSS("opacity", "1");
      expect(await seriousViolations(page)).toEqual([]);
    });

    test(`no serious or critical axe violations with the server notice shown, ${scheme}`, async ({ page }) => {
      await page.route("**/api/health", (route) => route.abort("connectionrefused"));
      await page.goto("/");
      await expect(page.locator("#server-notice")).toBeVisible();
      expect(await seriousViolations(page)).toEqual([]);
    });
  });
}

test("the live region announces additions and the finished conversion", async ({ page }) => {
  await openApp(page);
  const live = page.locator("#live");
  await expect(live).toHaveAttribute("aria-live", "polite");
  await expect(live).toHaveAttribute("role", "status");
  await expect(live).toBeEmpty();

  // Record every message the region receives.
  await page.evaluate(() => {
    window.__said = [];
    const node = document.getElementById("live");
    new MutationObserver(() => window.__said.push(node.textContent.trim())).observe(node, { childList: true, characterData: true, subtree: true });
  });
  await addFiles(page, EPUBS[0].file);
  const row = rowFor(page, EPUBS[0].name);
  await expect(row).toHaveAttribute("data-status", "ready");
  await expect(live).toHaveText(/1\sbook is ready to convert\./);
  await row.locator(".action button").click();
  await expect(live).toHaveText(new RegExp(`^Converted ${EPUBS[0].name} to ${EPUBS[0].stem}\\.zip in [\\d.,]+\\s(ms|s)\\.\\s?$`));
  const said = await page.evaluate(() => window.__said);
  expect(said.some((s) => /^Added 1\sbook\.$/.test(s))).toBe(true);
  expect(said.some((s) => s.startsWith("Converted "))).toBe(true);
});

test.describe("Kindle target control semantics", () => {
  test.skip(!!NO_KINDLE, NO_KINDLE || "");
  test("the segmented control is a labelled radio group that is disabled while converting", async ({ page }) => {
    let release;
    const gate = new Promise((resolve) => (release = resolve));
    await page.route("**/api/convert?*", async (route) => {
      await gate;
      await route.continue().catch(() => {});
    });
    await openApp(page);
    await addFiles(page, KINDLE.sample);
    const row = rowFor(page, path.basename(KINDLE.sample));
    await expect(row).toHaveAttribute("data-status", "ready");
    const radios = row.getByRole("group", { name: "Convert to" }).getByRole("radio");
    await row.locator(".action button").click();
    await expect(row).toHaveAttribute("data-status", "converting");
    await expect(radios.first()).toBeDisabled();
    await expect(radios.last()).toBeDisabled();
    release();
    await expect(row).toHaveAttribute("data-status", "done");
    await expect(radios.first()).toBeEnabled();
  });
});
