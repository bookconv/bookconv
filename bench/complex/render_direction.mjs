// Compare Chromium's computed direction or writing mode across EPUBs.
import { execFileSync } from 'node:child_process';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { chromium } from '../../web/node_modules/playwright/index.mjs';

const args = process.argv.slice(2);
const compareWriting = args[0] === '--writing-mode';
if (compareWriting) args.shift();
const [source, ...outputs] = args;
if (!source || !outputs.length) {
    throw new Error('Usage: node bench/complex/render_direction.mjs [--writing-mode] SOURCE.epub OUTPUT.epub [...]');
}

const readSpine = String.raw`
import posixpath
from pathlib import Path
import re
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
    if sys.argv[3] == "normalize-writing":
        # Chromium implements CSS Writing Modes without the legacy EPUB
        # prefix. Normalize the aliases in the extracted source copy.
        for path in Path(sys.argv[2]).rglob("*"):
            if path.suffix.lower() not in (".css", ".xhtml", ".html"):
                continue
            original = path.read_bytes()
            modern = re.sub(rb"-epub-writing-mode(?=\s*:)", b"writing-mode", original, flags=re.I)
            modern = re.sub(rb"-epub-text-orientation(?=\s*:)", b"text-orientation", modern, flags=re.I)
            modern = re.sub(rb"-epub-text-combine(?:-horizontal)?\s*:\s*(horizontal|all|none)",
                            lambda m: b"text-combine-upright:" + (b"none" if m[1].lower() == b"none" else b"all"),
                            modern, flags=re.I)
            if original != modern:
                path.write_bytes(modern)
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
            const normalization = index === 0 && compareWriting ? 'normalize-writing' : '';
            const spine = execFileSync('python3', ['-c', readSpine, file, unpacked, normalization], { encoding: 'utf8' }).trim().split('\n');
            const directions = new Map();
            const combined = new Map();
            for (const member of spine.filter(Boolean)) {
                await page.goto(pathToFileURL(join(unpacked, member)).href);
                const { blocks, groups } = await page.evaluate(writing => {
                    const normalized = element => element.textContent.replace(/\s+/g, ' ').trim();
                    const visible = element => element.getClientRects().length > 0;
                    const blocks = [...document.body.querySelectorAll('p,h1,h2,h3,h4,h5,h6')]
                        .filter(visible)
                        .map(element => {
                            const style = getComputedStyle(element);
                            return [normalized(element), writing ? style.writingMode : style.direction];
                        })
                        .filter(([text]) => text.length >= 12 &&
                            (writing ? /[\u3040-\u30ff\u3400-\u9fff]/.test(text) : /[\u0590-\u08ff]/.test(text)));
                    const groups = writing ? [...document.body.querySelectorAll('span')]
                        .filter(element => {
                            const style = getComputedStyle(element);
                            return style.textCombineUpright === 'all' && style.writingMode.startsWith('vertical-') && visible(element);
                        })
                        .map(normalized)
                        .filter(Boolean) : [];
                    return { blocks, groups };
                }, compareWriting);
                for (const [text, direction] of blocks) {
                    const known = directions.get(text);
                    directions.set(text, known === undefined || known === direction ? direction : null);
                }
                for (const group of groups) combined.set(group, (combined.get(group) ?? 0) + 1);
            }
            return { directions, combined };
        };
        const reference = await measure(source, 0);
        const converted = [];
        for (const [index, file] of outputs.entries()) {
            converted.push({ file, ...await measure(file, index + 1) });
        }
        const pairs = [...reference.directions].filter(([text, direction]) =>
            (compareWriting ? /^(vertical|sideways)-/.test(direction) : direction === 'rtl') &&
            converted.every(result => result.directions.get(text)));
        if (!pairs.length) {
            throw new Error(`No matching ${compareWriting ? 'vertical' : 'right-to-left'} text blocks in every output of ${source}`);
        }
        console.log(JSON.stringify({
            browser: browser.version(),
            source,
            matched_text_blocks: pairs.length,
            ...(compareWriting && {
                source_combined_groups: [...reference.combined.values()].reduce((total, count) => total + count, 0),
            }),
            outputs: converted.map(({ file, directions, combined }) => ({
                file,
                same_direction: pairs.filter(([text, direction]) => direction === directions.get(text)).length,
                ...(compareWriting && {
                    matched_combined_groups: [...reference.combined].reduce(
                        (total, [group, count]) => total + Math.min(count, combined.get(group) ?? 0), 0
                    ),
                }),
            })),
        }, null, 2));
    } finally {
        await browser.close();
    }
} finally {
    await rm(directory, { recursive: true, force: true });
}
