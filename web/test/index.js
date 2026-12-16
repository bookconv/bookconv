import "./sync.js";
import { test, after } from 'node:test';
import assert from 'node:assert/strict';
import { Worker } from 'node:worker_threads';
import { readFileSync, writeFileSync, mkdtempSync, rmSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { Engine, formats, detect, ConversionError } from '../public/engine.js';
import { zip } from '../public/archive.js';

let loads = 0;
globalThis.fetch = async url => {
  assert.equal(url.href, new URL('../public/bookconv.wasm', import.meta.url).href);
  loads++;
  return new Response(readFileSync(url));
};
globalThis.Worker = class extends Worker {
  constructor(url) {
    assert.equal(url.href, new URL('../public/engine-worker.js', import.meta.url).href);
    super(new URL('./worker.mjs', import.meta.url));
    this.on('message', data => this.onmessage?.({ data }));
    this.on('error', e => this.onerror?.(e));
  }
};

const engine = new Engine();
const fixture = name => readFileSync('tests/fixtures/' + name);
const md = fixture('cross-chapter.md');
const file = (data, ext, stem = 'Sample') => new File([data], stem + '.' + ext);
const convert = (data, from, to) => engine.convert(file(data, from), { to });
const comic = zip([['page1.png', fixture('cbz/page1.png')]]);
const dir = mkdtempSync(join(tmpdir(), 'bookconv-'));
after(() => {
  engine.dispose();
  rmSync(dir, { recursive: true });
  assert.equal(loads, 1);
});

test('all advertised conversions and inspection', async t => {
  const html = '<html><body><h1>Test</h1><p>Hello!</p></body></html>';
  const fb2 = fixture('fb2-field-notes.fb2');
  const inputs = {
    md, markdown: md, txt: md, html, htm: html, xhtml: html, cbz: comic,
    docx: fixture('field-journal.docx'), fb2, 'fb2.zip': zip([['notes.fb2', fb2]]),
    epub: (await convert(md, 'md', 'epub')).blob,
  };
  for (const to of ['kepub.epub', 'htmlz', 'mobi', 'azw3']) {
    inputs[to] = (await convert(inputs.epub, 'epub', to)).blob;
  }
  inputs.kepub = inputs['kepub.epub'];
  inputs.azw = inputs.prc = inputs.mobi;
  for (const [from, targets] of Object.entries(formats)) {
    await t.test(from, async () => {
      assert.ok(inputs[from]);
      const info = await engine.inspect(file(inputs[from], from));
      assert.ok(info.format && info.details.length);
      for (const to of targets) {
        const result = await convert(inputs[from], from, to);
        assert.ok(result.blob.size && result.summary && result.milliseconds > 0, to);
        assert.equal(result.name, 'Sample.' + (result.zipped ? 'zip' : to));
        if (to === 'epub') assert.ok((await engine.inspect(file(result.blob, to))).title);
      }
    });
  }
});

test('UTF-8 names, metadata flags and pictured Markdown ZIP', async () => {
  const stem = '--夏 #1 (é)';
  assert.equal(detect(stem + '.KePub.EPUB'), 'kepub.epub');
  const { blob } = await engine.convert(file(comic, 'CBZ', stem),
    { to: 'epub', title: '-夏', author: 'Zoë', lang: 'fr' });
  const book = file(blob, 'EPUB', stem);
  const { title, author, language, images } = await engine.inspect(book);
  assert.deepEqual([title, author, language, images], ['-夏', 'Zoë', 'fr', 1]);
  const result = await engine.convert(book, { to: 'md' });
  assert.ok(result.zipped);
  assert.equal(result.name, stem + '.zip');
  const path = join(dir, 'assets.zip');
  writeFileSync(path, new Uint8Array(await result.blob.arrayBuffer()));
  execFileSync('unzip', ['-t', path]);
  const bytes = Buffer.from(await result.blob.arrayBuffer());
  assert.ok(bytes.includes(stem + '.md'));
  assert.ok(bytes.includes(stem + '_images/'));
  assert.ok(bytes.includes(fixture('cbz/page1.png')));
});

test('errors and cancellation', async () => {
  const drm = zip([['META-INF/encryption.xml', new TextEncoder().encode('xmlenc#aes')]]);
  for (const [input, code] of [
    [file('bad', 'epub'), 'damaged'], [file(drm, 'epub'), 'drm'],
    [file(md, 'pdf'), 'unsupported'], [{ name: 'big.epub', size: 200 * 1024 ** 2 + 1 }, 'too-large'],
  ]) {
    await assert.rejects(engine.convert(input, { to: 'md' }),
      e => e instanceof ConversionError && e.code === code);
  }
  assert.ok((await engine.inspect(file(drm, 'epub'))).drm);
  const controller = new AbortController();
  const pending = Array.from({ length: 3 }, () => engine.convert(file(md, 'md'),
    { to: 'epub', signal: controller.signal }));
  await Promise.resolve();
  controller.abort();
  await Promise.all(pending.map(p => assert.rejects(p, { code: 'aborted' })));
});

test('a trap rejects one job and concurrent books stay isolated', async t => {
  // (module (func (export "_start") unreachable))
  const trap = new WebAssembly.Module(Buffer.from(
    '0061736d0100000001040160000003020100070a01065f737461727400000a05010300000b', 'hex'));
  const post = Worker.prototype.postMessage;
  t.mock.method(globalThis.Worker.prototype, 'postMessage', function (job) {
    post.call(this, { ...job, module: trap });
  }, { times: 1 });
  await assert.rejects(convert(md, 'md', 'epub'), { code: 'crashed' });
  const titles = ['One', 'Two', '三'];
  const books = await Promise.all(titles.map(title =>
    engine.convert(file(md, 'md'), { to: 'epub', title })));
  const info = await Promise.all(books.map(({ blob }) => engine.inspect(file(blob, 'epub'))));
  assert.deepEqual(info.map(book => book.title), titles);
});

test('native byte parity for every EPUB export', async () => {
  const { blob } = await convert(md, 'md', 'epub');
  const input = join(dir, 'Sample.epub');
  writeFileSync(input, new Uint8Array(await blob.arrayBuffer()));
  execFileSync('cargo', ['build', '--locked', '--offline']);
  const binary = join(process.env.CARGO_TARGET_DIR || 'target', 'debug', 'bookconv');
  const source = join(dir, 'Sample.md');
  const native = join(dir, 'native.epub');
  writeFileSync(source, md);
  execFileSync(binary, ['convert', source, native]);
  const contents = path => execFileSync('unzip', ['-p', path], { encoding: 'utf8' })
    .replace(/<meta property="dcterms:modified">[^<]+/, '');
  assert.equal(contents(input), contents(native));
  for (const to of formats.epub) {
    const out = join(dir, 'Sample.' + to);
    execFileSync(binary, ['convert', input, out]);
    const result = await convert(blob, 'epub', to);
    assert.deepEqual(Buffer.from(await result.blob.arrayBuffer()), readFileSync(out));
  }
});
