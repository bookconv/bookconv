// 1. Clean page load.  13. Screenshots of the empty and populated states.
import fs from "node:fs/promises";
import path from "node:path";
import { test, expect, openApp, populate, dropTitle, SHOTS_DIR } from "./helpers.mjs";

test.describe("page load", () => {
  test("loads with no console errors, page errors or CSP violations", async ({ page, problems, request }) => {
    const failed = [];
    page.on("requestfailed", (r) => failed.push(r.url()));
    const bad = [];
    page.on("response", (r) => {
      if (r.status() >= 400) bad.push(`${r.status()} ${r.url()}`);
    });
    await page.goto("/");

    const health = await (await request.get("/api/health")).json();
    expect(health.ok).toBe(true);
    expect(health.version).toMatch(/^\d+\.\d+\.\d+/);
    await expect(page.locator("#version-line")).toBeVisible();
    await expect(page.locator("#version-line")).toHaveText(`Running bookconv ${health.version} on this computer.`);
    await expect(page.locator("#server-notice")).toBeHidden();

    await expect(page.locator("h1")).toHaveCount(1);
    await expect(page.locator("h1")).toHaveText("Convert ebooks");
    await expect(page.locator("html")).toHaveAttribute("lang", "en");
    await expect(page).toHaveTitle(/bookconv/);
    expect((await page.title()).trim().length).toBeGreaterThan(10);

    await expect(page.locator("#queue")).toBeHidden();
    await expect(page.locator("#drop-title")).toHaveText(await dropTitle(page));
    await expect(page.locator("#choose-label")).toHaveText("Choose books");
    // Web fonts are requested lazily; make sure they also arrive without errors.
    await page.evaluate(() => document.fonts.ready);
    await page.waitForLoadState("networkidle");

    expect(failed, "failed requests").toEqual([]);
    expect(bad, "4xx/5xx responses").toEqual([]);
    expect(problems.allConsoleErrors, "console errors").toEqual([]);
    expect(problems.pageErrors, "page errors").toEqual([]);
    expect(problems.csp, "CSP violations").toEqual([]);
  });

  test("the page is served with the expected security headers", async ({ request }) => {
    const res = await request.get("/");
    expect(res.headers()["content-security-policy"]).toContain("default-src 'self'");
    expect(res.headers()["x-content-type-options"]).toBe("nosniff");
  });
});

for (const scheme of ["light", "dark"]) {
  test.describe(`screenshots (${scheme})`, () => {
    test.use({ colorScheme: scheme });

    test(`empty and populated states, ${scheme}`, async ({ page, tmp }, testInfo) => {
      await fs.mkdir(SHOTS_DIR, { recursive: true });
      const shot = (state) => path.join(SHOTS_DIR, `${testInfo.project.name}-${scheme}-${state}.png`);
      await openApp(page);
      await page.evaluate(() => document.fonts.ready);
      expect(await page.evaluate(() => matchMedia("(prefers-color-scheme: dark)").matches)).toBe(scheme === "dark");
      await page.screenshot({ path: shot("empty"), fullPage: true });

      await populate(page, tmp);
      await page.screenshot({ path: shot("populated"), fullPage: true });
      for (const state of ["empty", "populated"]) {
        expect((await fs.stat(shot(state))).size).toBeGreaterThan(5_000);
      }
    });
  });
}
