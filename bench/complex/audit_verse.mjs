// Measure the first glyph of paired verse lines in EPUB spine documents.
import { execFileSync } from 'node:child_process';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { chromium } from '../../web/node_modules/playwright/index.mjs';

const [reference, target, ...files] = process.argv.slice(2);
if (!reference || !target || files.length === 0) {
    throw new Error('Usage: node bench/complex/audit_verse.mjs "reference line prefix" "indented line prefix" source.epub [converted.epub ...]');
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

const directory = await mkdtemp(join(tmpdir(), 'pagemink-verse-'));
try {
    const browser = await chromium.launch({ channel: 'chrome', headless: true });
    try {
        const page = await browser.newPage({ viewport: { width: 1200, height: 800 }, javaScriptEnabled: false });
        await page.route('**/*', route => route.request().url().startsWith('file:') ? route.continue() : route.abort());
        const readings = [];
        for (const [index, file] of files.entries()) {
            const unpacked = join(directory, String(index));
            const spine = execFileSync('python3', ['-c', readSpine, file, unpacked], { encoding: 'utf8' }).trim().split('\n');
            let pair;
            for (const member of spine.filter(Boolean)) {
                await page.goto(pathToFileURL(join(unpacked, member)).href);
                pair = await page.evaluate(async ([reference, target]) => {
                    await document.fonts.ready;
                    if (!document.body) return null;
                    const found = {};
                    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
                    while (walker.nextNode()) {
                        const node = walker.currentNode;
                        for (const prefix of [reference, target]) {
                            if (prefix in found) continue;
                            const offset = node.data.indexOf(prefix);
                            if (offset < 0) continue;
                            const range = document.createRange();
                            range.setStart(node, offset);
                            range.setEnd(node, offset + 1);
                            const rect = range.getBoundingClientRect();
                            if (!rect.height) continue;
                            found[prefix] = { x: rect.x, y: rect.y };
                        }
                    }
                    return reference in found && target in found ? [found[reference], found[target]] : null;
                }, [reference, target]);
                if (pair) {
                    const [start, indent] = pair;
                    readings.push({
                        file, member, reference: start, target: indent,
                        offset_px: indent.x - start.x, vertical_order: Math.sign(indent.y - start.y),
                    });
                    break;
                }
            }
            if (!pair) readings.push({ file, status: 'pair missing' });
        }
        console.log(JSON.stringify({ browser: browser.version(), viewport: [1200, 800], reference, target, readings }, null, 2));
    } finally {
        await browser.close();
    }
} finally {
    await rm(directory, { recursive: true, force: true });
}
