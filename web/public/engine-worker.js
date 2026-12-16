import { run } from './wasi.js';
import { zip } from './archive.js';

function metadata(stdout, from) {
  const details = [];
  for (const line of stdout.trimEnd().split('\n')) {
    const match = /^([^:]+):\s*(.*)$/.exec(line);
    if (match && match[1] !== 'File') details.push(match.slice(1));
  }
  const fields = Object.fromEntries(details);
  return {
    title: fields.Title === '-' ? '' : fields.Title,
    author: fields.Author === '-' ? '' : fields.Author,
    language: fields.Language === '-' ? '' : fields.Language,
    chapters: Number(fields.Chapters ?? fields.Headings ?? fields.Pages ?? 0),
    images: Number(fields.Images ?? fields.Pages ?? 0),
    format: fields.Format || from.toUpperCase(),
    drm: fields.DRM?.startsWith('yes') ?? false,
    details,
  };
}

async function processBook({ module, file, name, from, options, check }) {
  const start = performance.now();
  const stem = name.slice(0, -from.length - 1).replace(/[\\/\x00-\x1f]/g, '_') || 'book';
  const input = '/in/' + stem + '.' + from;
  const data = new Uint8Array(await file.arrayBuffer());
  if (check) {
    // The command fails when it finds errors, but still prints its findings.
    const { stdout, error } = run(module, ['check', input, '--json'], input, data);
    const found = stdout ? JSON.parse(stdout) : [];
    return found.length ? { result: found[0].problems } : { error: error ?? 'damaged' };
  }
  const markdown = from === 'md' || from === 'markdown';
  if (!options && !markdown) {
    const info = run(module, ['info', input], input, data);
    if (info.error === 'drm') return { result: { drm: true, format: from.toUpperCase(),
      title: '', author: '', language: '', chapters: 0, images: 0, details: [] } };
    if (info.error) return info;
    return { result: metadata(info.stdout, from) };
  }

  const to = options?.to ?? 'epub';
  const output = '/out/' + (to === 'md' ? stem : 'book') + '.' + to;
  const args = ['convert', input, output];
  for (const key of ['title', 'author', 'lang']) {
    if (options?.[key]) args.push('--' + key + '=' + options[key].replaceAll('\0', ''));
  }
  if (options?.report) args.push('--report=json');
  const conversion = run(module, args, input, data);
  if (conversion.error) return conversion;
  if (options?.report) return { result: JSON.parse(conversion.stdout).items };
  const { stdout, files } = conversion;
  if (!files.has(output)) return { error: 'crashed' };
  if (!options) {
    // The CLI has no Markdown info command. Read the generated publication.
    const info = run(module, ['info', output], output, files.get(output));
    if (info.error) return info;
    const result = metadata(info.stdout, from);
    result.format = 'Markdown';
    result.details = result.details.filter(([key]) => !['EPUB', 'Size', 'Identifier'].includes(key));
    return { result };
  }
  const zipped = to === 'md' && files.size > 1;
  const type = to.endsWith('epub') ? 'application/epub+zip' : 'application/octet-stream';
  const blob = zipped
    ? zip(Array.from(files, ([path, bytes]) => [path.slice('/out/'.length), bytes]))
    : new Blob([files.get(output)], { type });
  const summary = stdout.slice((input + ' -> ' + output + '  (').length).replace(/, [^,]+\)\s*$/, '');
  return { result: { blob, name: stem + '.' + (zipped ? 'zip' : to), summary,
    milliseconds: performance.now() - start, zipped } };
}

self.onmessage = async ({ data }) => {
  try {
    self.postMessage(await processBook(data));
  } catch {
    self.postMessage({ error: 'crashed' });
  }
};
