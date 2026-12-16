const epub = ['md', 'docx', 'azw3', 'mobi', 'kepub.epub', 'htmlz', 'txt'];
const kepub = epub.filter(to => to !== 'kepub.epub');
const kindle = ['epub', 'md'];
export const formats = {
  'kepub.epub': kepub, kepub,
  epub,
  mobi: kindle, azw: kindle, azw3: kindle, prc: kindle,
  md: ['epub'], markdown: ['epub'], txt: ['epub'], docx: ['epub'],
  fb2: ['epub'], 'fb2.zip': ['epub'], cbz: ['epub'],
  html: ['epub'], htm: ['epub'], xhtml: ['epub'], htmlz: ['epub'],
};

const extensions = Object.keys(formats).sort((a, b) => b.length - a.length);
export function detect(fileName) {
  const name = fileName.toLowerCase();
  return extensions.find(ext => name.endsWith('.' + ext)) ?? null;
}

const messages = {
  unsupported: 'Bookconv does not support this file type or conversion.',
  drm: 'This book is protected by DRM. Please choose a DRM-free copy.',
  damaged: 'Bookconv could not read this book. Check the file format or try another copy.',
  'too-large': 'Please choose a file no larger than 200 MiB.',
  aborted: 'Conversion cancelled.',
  crashed: 'The converter stopped unexpectedly. Please try again.',
};

export class ConversionError extends Error {
  constructor(code) {
    super(messages[code]);
    this.name = 'ConversionError';
    this.code = code;
  }
}

let compiled;
function load() {
  return compiled ??= fetch(new URL('./bookconv.wasm', import.meta.url))
    .then(response => {
      if (!response.ok) throw new Error(response.statusText);
      return response.arrayBuffer();
    })
    .then(bytes => WebAssembly.compile(bytes))
    .catch(error => {
      compiled = undefined;
      throw error;
    });
}

export class Engine {
  #jobs = new Set();
  #active = 0;
  #idle = [];

  convert(file, { to, title, author, lang, signal }) {
    return this.#submit(file, { to, title, author, lang }, signal);
  }

  inspect(file, { signal } = {}) {
    return this.#submit(file, null, signal);
  }

  /** What a conversion keeps: the original and the result counted side by side. */
  report(file, { to, title, author, lang, signal }) {
    return this.#submit(file, { to, title, author, lang, report: true }, signal);
  }

  /** Problems in an EPUB, such as missing pictures and broken links. */
  check(file, { signal } = {}) {
    return this.#submit(file, null, signal, true);
  }

  dispose() {
    for (const job of this.#jobs) job.abort();
    for (const worker of this.#idle) worker.terminate();
    this.#idle.length = 0;
  }

  async #submit(file, options, signal, check = false) {
    if (signal?.aborted) throw new ConversionError('aborted');
    if (file.size > 200 * 1024 ** 2) throw new ConversionError('too-large');
    const from = detect(file.name);
    if (!from || (check && !from.endsWith('epub')) || (options && !formats[from].includes(options.to))) {
      throw new ConversionError('unsupported');
    }
    return new Promise((resolve, reject) => {
      let worker;
      const finish = (code, result) => {
        if (!this.#jobs.delete(job)) return;
        signal?.removeEventListener('abort', job.abort);
        if (worker) {
          worker.onmessage = worker.onerror = worker.onmessageerror = null;
          if (code === 'aborted' || code === 'crashed') worker.terminate();
          else this.#idle.push(worker);
        }
        if (job.started) this.#active--;
        if (code) reject(new ConversionError(code));
        else resolve(result);
        this.#pump();
      };
      const job = {
        abort: () => finish('aborted'),
        start: async () => {
          job.started = true;
          this.#active++;
          try {
            const module = await load();
            if (!this.#jobs.has(job)) return;
            worker = this.#idle.pop() ?? new Worker(new URL('./engine-worker.js', import.meta.url), { type: 'module' });
            worker.onmessage = ({ data }) => finish(data.error, data.result);
            worker.onerror = worker.onmessageerror = () => finish('crashed');
            worker.postMessage({ module, file, name: file.name, from, options, check });
          } catch {
            finish('crashed');
          }
        },
      };
      signal?.addEventListener('abort', job.abort);
      this.#jobs.add(job);
      this.#pump();
    });
  }

  #pump() {
    for (const job of this.#jobs) {
      if (this.#active >= 2) break;
      if (!job.started) job.start();
    }
  }
}
