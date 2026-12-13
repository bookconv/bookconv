// Render an inline SVG and its packaged image at the same CSS dimensions.
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { chromium } from '../../web/node_modules/playwright/index.mjs';

const runs = JSON.parse(await readFile(process.argv[2], 'utf8'));
const browser = await chromium.launch({ channel: 'chrome', headless: true });
try {
    const context = await browser.newContext({ viewport: { width: 800, height: 1200 } });
    await context.route('http://**/*', route => route.abort());
    await context.route('https://**/*', route => route.abort());
    const page = await context.newPage();
    const width = 492;
    const height = 775;
    for (const run of runs) {
        await page.goto(pathToFileURL(resolve(run.source)).href);
        const svg = page.locator('svg').nth(run.index);
        await svg.evaluate((element, dimensions) => {
            const [width, height] = dimensions;
            element.style.setProperty('width', `${width}px`, 'important');
            element.style.setProperty('height', `${height}px`, 'important');
            element.style.setProperty('position', 'fixed', 'important');
            element.style.setProperty('inset', '0 auto auto 0', 'important');
            document.body.style.setProperty('margin', '0', 'important');
        }, [width, height]);
        await page.evaluate(() => document.fonts.ready.then(() => undefined));
        await svg.screenshot({ path: run.source_png, animations: 'disabled' });

        // Replace the source page with a minimal image viewer while retaining
        // the file URL so that Chromium permits loading the local packaged SVG.
        await page.goto(pathToFileURL(resolve(run.viewer)).href);
        const image = page.locator('img');
        await image.evaluate(element => Promise.race([
            element.decode(),
            new Promise((_, reject) => setTimeout(() => reject(new Error("SVG decode timed out")), 8000)),
        ]));
        await image.screenshot({ path: run.rebuilt_png, animations: 'disabled' });
    }
    console.log(JSON.stringify({ browser: `Chrome ${browser.version()}`, width, height }));
} finally {
    await browser.close();
}
