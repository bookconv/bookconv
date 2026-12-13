// Compare complete fixed-layout spine pages at the original EPUB's viewport.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { access, mkdtemp, readdir, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { chromium } from '../../web/node_modules/playwright/index.mjs';

const [sourceDirectory, ...outputDirectories] = process.argv.slice(2);
if (!sourceDirectory || !outputDirectories.length) {
    throw new Error('Usage: node bench/kepub-export/audit_fixed_layout.mjs SOURCE_DIR OUTPUT_DIR [...]');
}

const readSpine = String.raw`
from hashlib import sha256
import io
import json
import posixpath
import re
import sys
from urllib.parse import unquote
from xml.etree import ElementTree as ET
from zipfile import ZipFile
from PIL import Image

RENDITION = "http://www.idpf.org/vocab/rendition/#"
with ZipFile(sys.argv[1]) as book:
    container = ET.fromstring(book.read("META-INF/container.xml"))
    path = container.find(".//{*}rootfile").get("full-path")
    package_bytes = book.read(path)
    package = ET.fromstring(package_bytes)
    words = package.get("prefix", "").split()
    prefixes = {"rendition": RENDITION, **dict(zip((s.removesuffix(":") for s in words[::2]), words[1::2]))}
    def property_name(value):
        prefix, _, name = value.partition(":")
        return name if prefixes.get(prefix) == RENDITION else ""
    default = next((
        (meta.text or "").strip() for meta in package.findall("./{*}metadata/{*}meta")
        if property_name(meta.get("property", "")) == "layout" and meta.get("refines") is None
    ), "reflowable")
    manifest = {item.get("id"): item for item in package.findall("./{*}manifest/{*}item")}
    book.extractall(sys.argv[2])
    spine = package.find("./{*}spine")
    pages = []
    for ref in spine.findall("./{*}itemref"):
        item = manifest[ref.get("idref")]
        file = posixpath.normpath(posixpath.join(posixpath.dirname(path), unquote(item.get("href"))))
        data = book.read(file)
        kind = item.get("media-type")
        override = next((prop[7:] for p in ref.get("properties", "").split()
                         if (prop := property_name(p)) in ("layout-pre-paginated", "layout-reflowable")), default)
        size = None
        if kind in ("application/xhtml+xml", "image/svg+xml"):
            doc = ET.fromstring(data)
            if kind == "image/svg+xml":
                numbers = re.split(r"[ ,]+", doc.get("viewBox", "").strip())
                if len(numbers) == 4:
                    size = [round(float(value)) for value in numbers[2:]]
            else:
                meta = next((m for m in doc.findall(".//{*}meta") if m.get("name", "").lower() == "viewport"), None)
                if meta is not None:
                    dims = dict(re.findall(r"(width|height)\s*=\s*(\d+)", meta.get("content", "")))
                    if "width" in dims and "height" in dims:
                        size = [int(dims["width"]), int(dims["height"])]
        elif kind.startswith("image/"):
            size = list(Image.open(io.BytesIO(data)).size)
        pages.append(dict(file=file, kind=kind, fixed=override == "pre-paginated",
                          sha256=sha256(data).hexdigest(), size=size))
    print(json.dumps(dict(package_sha256=sha256(package_bytes).hexdigest(),
                          direction=spine.get("page-progression-direction", "default"), pages=pages)))
`;

const hash = data => createHash('sha256').update(data).digest('hex');
const directory = await mkdtemp(join(tmpdir(), 'bookconv-fixed-layout-'));
try {
    const browser = await chromium.launch({ channel: 'chrome', headless: true });
    try {
        const page = await browser.newPage({ javaScriptEnabled: false, deviceScaleFactor: 1 });
        await page.route('**/*', route => route.request().url().startsWith('file:') ? route.continue() : route.abort());
        const render = async (root, member, [width, height]) => {
            await page.setViewportSize({ width, height });
            await page.goto(pathToFileURL(join(root, member)).href);
            await page.evaluate(async () => {
                await document.fonts.ready;
                await Promise.all(Array.from(document.images, image =>
                    image.decode().catch(() => undefined)));
                await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            });
            return hash(await page.screenshot({ animations: 'disabled' }));
        };
        const books = [];
        const names = (await readdir(sourceDirectory)).filter(name => name.endsWith('.epub')).sort();
        for (const [index, name] of names.entries()) {
            const base = join(directory, String(index), 'source');
            const read = (path, root) => JSON.parse(execFileSync('python3', ['-c', readSpine, path, root], { encoding: 'utf8' }));
            const source = read(join(sourceDirectory, name), base);
            const outputs = [];
            for (const [tool, folder] of outputDirectories.entries()) {
                const path = join(folder, name.replace(/\.epub$/, '.kepub.epub'));
                if (!await access(path).then(() => true, () => false)) {
                    outputs.push({ tool: folder, status: 'missing' });
                    continue;
                }
                const root = join(directory, String(index), String(tool));
                outputs.push({ tool: folder, root, ...read(path, root) });
            }
            const pages = [];
            for (const [position, entry] of source.pages.entries()) {
                if (!entry.fixed) continue;
                if (!entry.size?.every(n => Number.isInteger(n) && n > 0)) {
                    throw new Error(`${name} ${entry.file} has no supported intrinsic viewport`);
                }
                const pixels = await render(base, entry.file, entry.size);
                const comparisons = [];
                for (const output of outputs) {
                    if (output.status === 'missing') {
                        comparisons.push({ tool: output.tool, status: 'missing' });
                        continue;
                    }
                    const samePath = output.pages.find(candidate => candidate.file === entry.file);
                    const corresponding = samePath ?? (output.pages.length === source.pages.length ? output.pages[position] : null);
                    if (!corresponding) {
                        comparisons.push({ tool: output.tool, status: 'unpaired' });
                        continue;
                    }
                    comparisons.push({
                        tool: output.tool, status: 'paired', file: corresponding.file,
                        matched_by: samePath ? 'path' : 'spine-position',
                        position: output.pages.indexOf(corresponding) + 1,
                        page_bytes_match: entry.sha256 === corresponding.sha256,
                        fixed: corresponding.fixed, output_viewport: corresponding.size,
                        screenshot_sha256: await render(output.root, corresponding.file, entry.size),
                    });
                }
                pages.push({ spine_position: position + 1, ...entry, source_screenshot_sha256: pixels, comparisons });
            }
            books.push({
                file: name, source_spine: source.pages.length, direction: source.direction,
                package_sha256: source.package_sha256, pages,
                outputs: outputs.map(({ tool, status, package_sha256, direction, pages }) =>
                    ({ tool, status: status ?? 'converted', package_sha256, direction, spine: pages?.length })),
            });
            await rm(join(directory, String(index)), { recursive: true });
            console.error(`${name} — ${pages.length} fixed-layout pages`);
        }
        console.log(JSON.stringify({ browser: browser.version(), books }, null, 2));
    } finally {
        await browser.close();
    }
} finally {
    await rm(directory, { recursive: true, force: true });
}
