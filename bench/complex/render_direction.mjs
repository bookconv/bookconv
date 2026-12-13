// Compare Chromium's computed base direction on paired chapter text blocks.
import { execFileSync } from 'node:child_process';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { chromium } from '../../web/node_modules/playwright/index.mjs';

const [source, ...outputs] = process.argv.slice(2);
if (!source || !outputs.length) {
    throw new Error('Usage: node bench/complex/render_direction.mjs SOURCE.epub OUTPUT.epub [...]');
}

const readSpine = `
import posixpath
import sys
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile

with ZipFile(sys.argv[1]) as book:
    container = ET.fromstring(book.read("META-INF/container.xml"))
    package = container.find(".//{*}rootfile").get("full-path")
    opf = ET.fromstring(book.read(package))
    manifest = {item.get("id"): item for item in opf.findall("./{*}manifest/{*}item")}
    book.extractall(sys.argv[2])
    for ref in opf.findall("./{*}spine/{*}itemref"):
        item = manifest[ref.get("idref")]
        if item.get("media-type") in ("application/xhtml+xml", "text/html"):
            print(posixpath.normpath(posixpath.join(posixpath.dirname(package), unquote(item.get("href")))))
`;

const directory = await mkdtemp(join(tmpdir(), 'bookconv-direction-'));
try {
    const browser = await chromium.launch({ channel: 'chrome', headless: true });
    try {
        const page = await browser.newPage({ javaScriptEnabled: false });
        await page.route('**/*', route => route.request().url().startsWith('file:') ? route.continue() : route.abort());
        const measure = async (file, index) => {
            const unpacked = join(directory, String(index));
            const spine = execFileSync('python3', ['-c', readSpine, file, unpacked], { encoding: 'utf8' }).trim().split('\n');
            const directions = new Map();
            for (const member of spine.filter(Boolean)) {
                await page.goto(pathToFileURL(join(unpacked, member)).href);
                const blocks = await page.evaluate(() =>
                    [...document.body.querySelectorAll('p,h1,h2,h3,h4,h5,h6')]
                        .filter(element => element.getClientRects().length)
                        .map(element => [element.textContent.replace(/\s+/g, ' ').trim(), getComputedStyle(element).direction])
                        .filter(([text]) => text.length >= 12 && /[\u0590-\u08ff]/.test(text))
                );
                for (const [text, direction] of blocks) {
                    const known = directions.get(text);
                    directions.set(text, known === undefined || known === direction ? direction : null);
                }
            }
            return directions;
        };
        const reference = await measure(source, 0);
        const converted = [];
        for (const [index, file] of outputs.entries()) {
            converted.push({ file, directions: await measure(file, index + 1) });
        }
        const pairs = [...reference].filter(([text, direction]) =>
            direction === 'rtl' && converted.every(result => result.directions.get(text)));
        if (!pairs.length) {
            throw new Error(`No right-to-left text blocks matched in every output of ${source}`);
        }
        console.log(JSON.stringify({
            browser: browser.version(),
            source,
            matched_text_blocks: pairs.length,
            outputs: converted.map(({ file, directions }) => ({
                file,
                same_direction: pairs.filter(([text, direction]) => direction === directions.get(text)).length,
            })),
        }, null, 2));
    } finally {
        await browser.close();
    }
} finally {
    await rm(directory, { recursive: true, force: true });
}
