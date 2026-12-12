// 11. Responsive layout, target sizes, reduced motion.
import fs from "node:fs/promises";
import path from "node:path";
import { test, expect, openApp, addFiles, rowFor, populate, convertRow, saveDownload, showDetails, isZip, EPUBS, SHOTS_DIR } from "./helpers.mjs";

const WIDTHS = [320, 360, 390, 768, 1024, 1440, 1600];

async function overflow(page) {
  return page.evaluate(() => {
    const root = document.documentElement;
    const wide = [];
    if (root.scrollWidth > root.clientWidth) {
      for (const node of document.querySelectorAll("body *")) {
        const r = node.getBoundingClientRect();
        if (r.width > 0 && r.right > root.clientWidth + 0.5) {
          wide.push(`${node.tagName.toLowerCase()}.${String(node.className?.baseVal ?? node.className).replace(/\s+/g, ".")} right=${Math.round(r.right)}`);
        }
      }
    }
    return { scrollWidth: root.scrollWidth, clientWidth: root.clientWidth, wide: wide.slice(0, 8) };
  });
}

/** Rendered size of everything a pointer can activate. Hidden inputs are measured by their label. */
async function controlSizes(page) {
  return page.evaluate(() => {
    const out = [];
    const nodes = document.querySelectorAll("a[href], button, input:not(.sr-only), select, textarea, summary, label[for]");
    for (const node of nodes) {
      if (node.closest("[hidden]")) continue;
      if (node.tagName === "LABEL" && !document.getElementById(node.htmlFor)?.classList.contains("sr-only")) continue; // a text label beside a visible field
      const cs = getComputedStyle(node);
      if (cs.display === "none" || cs.visibility === "hidden") continue;
      const r = node.getBoundingClientRect();
      if (r.width === 0 && r.height === 0) continue;
      out.push({
        what: `${node.tagName.toLowerCase()}${node.id ? "#" + node.id : ""}${node.className ? "." + String(node.className).trim().replace(/\s+/g, ".") : ""} "${(node.getAttribute("aria-label") || node.textContent.trim()).slice(0, 40)}"`,
        w: Math.round(r.width * 10) / 10,
        h: Math.round(r.height * 10) / 10,
      });
    }
    return out;
  });
}

/** Content that pokes out past the right edge is cut off (the page clips sideways overflow), so look for it directly. */
async function clipped(page) {
  return page.evaluate(() => {
    const limit = document.documentElement.clientWidth + 0.5;
    const out = [];
    for (const node of document.querySelectorAll("main *, header *")) {
      if (node.closest("[hidden], .sr-only, svg")) continue;
      const cs = getComputedStyle(node);
      if (cs.display === "none" || cs.visibility === "hidden" || cs.position === "fixed") continue;
      const r = node.getBoundingClientRect();
      if (r.width > 0 && (r.right > limit || r.left < -0.5)) {
        out.push(`${node.tagName.toLowerCase()}.${String(node.className).replace(/\s+/g, ".")} left=${Math.round(r.left)} right=${Math.round(r.right)}`);
      }
    }
    return out.slice(0, 8);
  });
}

async function checkLayout(page, testInfo, width, state, notes) {
  const o = await overflow(page);
  expect(o.scrollWidth, `${state} at ${width}px scrolls sideways; overflowing: ${o.wide.join(", ")}`).toBeLessThanOrEqual(o.clientWidth);
  expect(await clipped(page), `${state} at ${width}px: content cut off at the edge of the page`).toEqual([]);
  const sizes = await controlSizes(page);
  expect(sizes.length).toBeGreaterThan(3);
  const tooSmall = sizes.filter((s) => s.w < 24 || s.h < 24);
  expect(tooSmall, `${state} at ${width}px: controls under 24x24 CSS px`).toEqual([]);
  for (const s of sizes.filter((s) => s.w < 40 || s.h < 40)) {
    notes.add(`${state} @${width}: ${s.what} is ${s.w}x${s.h}`);
  }
}

for (const width of WIDTHS) {
  test(`no sideways scroll and no tiny controls at ${width}px`, async ({ page, tmp }, testInfo) => {
    const notes = new Set();
    await page.setViewportSize({ width, height: 900 });
    await openApp(page);
    await page.evaluate(() => document.fonts.ready);
    expect(await page.evaluate(() => innerWidth)).toBe(width);
    await checkLayout(page, testInfo, width, "empty", notes);

    await populate(page, tmp);
    await checkLayout(page, testInfo, width, "populated", notes);

    // The toast and the server notice must fit as well.
    await page.getByRole("button", { name: `Remove ${EPUBS[1].name}` }).click();
    await expect(page.locator("#toast")).toBeVisible();
    await checkLayout(page, testInfo, width, "populated+toast", notes);

    if (notes.size) {
      testInfo.annotations.push({ type: "under-40px", description: [...notes].join("\n") });
      await fs.mkdir(SHOTS_DIR, { recursive: true });
      await fs.writeFile(path.join(SHOTS_DIR, `under-40px-${testInfo.project.name}-${width}.txt`), [...notes].join("\n") + "\n");
    }
  });
}

for (const width of [320, 360, 1440]) {
  test(`the server notice fits at ${width}px`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: 900 });
    await page.route("**/api/health", (route) => route.abort("connectionrefused"));
    await page.goto("/");
    await expect(page.locator("#server-notice")).toBeVisible();
    await checkLayout(page, testInfo, width, "server notice", new Set());
  });
}

test("long text does not break the layout at 360px", async ({ page, tmp }) => {
  await page.setViewportSize({ width: 360, height: 900 });
  await openApp(page);
  const longName = `${"a-very-long-file-name-without-any-spaces-".repeat(4)}.epub`;
  const file = path.join(tmp.dir, longName);
  await fs.copyFile(EPUBS[0].file, file);
  await addFiles(page, [file, tmp.markdown]);
  const row = rowFor(page, longName);
  await expect(row).toHaveAttribute("data-status", "ready");
  const md = rowFor(page, path.basename(tmp.markdown));
  await showDetails(md);
  await md.getByLabel("Title").fill("T".repeat(200));
  await convertRow(row);
  const o = await overflow(page);
  expect(o.scrollWidth, `overflowing: ${o.wide.join(", ")}`).toBeLessThanOrEqual(o.clientWidth);
  // The extension stays visible when the name is truncated in the middle.
  await expect(row.locator(".row-file .fname-tail")).toBeVisible();
  await expect(row.locator(".row-file .fname-tail")).toHaveText(/\.epub$/);
});

test.describe("reduced motion", () => {
  test.use({ reducedMotion: "reduce" });

  test("the page works with prefers-reduced-motion: reduce", async ({ page, tmp }) => {
    await openApp(page);
    expect(await page.evaluate(() => matchMedia("(prefers-reduced-motion: reduce)").matches)).toBe(true);
    await addFiles(page, [EPUBS[0].file, EPUBS[1].file]);
    const row = rowFor(page, EPUBS[0].name);
    // The loading skeleton does not animate.
    await expect(row).toHaveAttribute("data-status", "ready");
    await convertRow(row);
    const got = await saveDownload(page, tmp, () => row.locator(".action a[download]").click());
    expect(isZip(got.bytes)).toBe(true);
    await page.getByRole("button", { name: `Remove ${EPUBS[1].name}` }).click();
    await expect(page.locator("#toast")).toBeVisible();
    // No movement: the toast has no transform transition.
    const moving = await page.locator("#toast").evaluate((n) => getComputedStyle(n).transitionProperty);
    expect(moving).not.toMatch(/transform|all/);
    await page.locator("#toast-undo").click();
    await expect(page.locator("#rows > li.row")).toHaveCount(2);
  });
});
