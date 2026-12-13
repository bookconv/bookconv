// Score authored EPUB visibility against Chromium's rendered text.
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { chromium } from '../../web/node_modules/playwright/index.mjs';

const [source, baseline, candidate, calibre] = process.argv.slice(2);
if (!calibre) {
    throw new Error('Usage: node bench/complex/audit_visibility.mjs source.epub baseline.md candidate.md calibre.txt');
}

const directory = await mkdtemp(join(tmpdir(), 'bookconv-visibility-'));
const files = ['first.xhtml', 'second.xhtml', 'base.css', 'alternate.css'];
const marker = /\bMarker\d+/g;
try {
    for (const file of files) {
        await writeFile(join(directory, file), execFileSync('unzip', ['-p', source, `EPUB/${file}`]));
    }
    const browser = await chromium.launch({ channel: 'chrome', headless: true });
    let rendered = '';
    try {
        const page = await browser.newPage({ viewport: { width: 1200, height: 800 } });
        for (const document of files.slice(0, 2)) {
            await page.goto(pathToFileURL(join(directory, document)).href);
            rendered += await page.locator('body').innerText();
            if (document === 'first.xhtml') {
                if (await page.getByText('NoteOnDemand', { exact: true }).isVisible()) {
                    throw new Error('The source note must be hidden before following the link');
                }
                await page.getByRole('link', { name: 'Reveal the note' }).click();
                await page.getByText('NoteOnDemand', { exact: true }).waitFor({ state: 'visible' });
            }
            rendered += '\n';
        }
        console.error(`Chrome ${browser.version()}`);
    } finally {
        await browser.close();
    }

    const authored = new Set((await readFile(join(directory, 'first.xhtml'), 'utf8') +
        await readFile(join(directory, 'second.xhtml'), 'utf8')).match(marker));
    const visible = new Set(rendered.match(marker));
    console.log('converter,visible_total,visible_kept,hidden_total,hidden_leaked,linked_note_text,linked_note_target');
    for (const [label, path] of [['baseline', baseline], ['candidate', candidate], ['calibre', calibre]]) {
        const output = await readFile(path, 'utf8');
        const retained = new Set(output.match(marker));
        const seen = [...retained].filter(token => visible.has(token)).length;
        const hidden = [...retained].filter(token => authored.has(token) && !visible.has(token)).length;
        const note = output.includes('NoteOnDemand');
        const linked = note && /\]\(#reader-note\)/.test(output) && /id=["']reader-note["']/.test(output);
        console.log([label, visible.size, seen, authored.size - visible.size, hidden, note, linked].join(','));
    }
} finally {
    await rm(directory, { recursive: true, force: true });
}
