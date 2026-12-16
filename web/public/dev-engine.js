// Demo only. Outputs are fixtures for exercising the UI, not real conversions.
import { zipStore } from "./zip.js";

const kobo = ["md", "docx", "azw3", "mobi", "htmlz", "txt"];
const kindle = ["epub", "md"];
export const formats = {
  epub: ["md", "docx", "azw3", "mobi", "kepub.epub", "htmlz", "txt"],
  "kepub.epub": kobo, kepub: kobo,
  md: ["epub"], markdown: ["epub"], txt: ["epub"], docx: ["epub"], fb2: ["epub"],
  "fb2.zip": ["epub"], html: ["epub"], htm: ["epub"], xhtml: ["epub"], htmlz: ["epub"], cbz: ["epub"],
  mobi: kindle, azw: kindle, azw3: kindle, prc: kindle,
};
const extensions = Object.keys(formats).sort((a, b) => b.length - a.length);
export function detect(name) {
  return extensions.find(ext => name.toLowerCase().endsWith("." + ext)) ?? null;
}

export class ConversionError extends Error {
  constructor(code, message) {
    super(message);
    this.code = code;
  }
}

function check(signal) {
  if (signal.aborted) throw new ConversionError("aborted", "Conversion stopped.");
}

async function fixture(file, signal) {
  check(signal);
  await new Promise(resolve => {
    const timer = setTimeout(resolve, 180);
    signal.addEventListener("abort", () => { clearTimeout(timer); resolve(); }, { once: true });
  });
  check(signal);
  const format = detect(file.name);
  if (!format) throw new ConversionError("unsupported", "Choose a supported book.");
  if (/^damaged\b/i.test(file.name)) throw new ConversionError("damaged", "This book is damaged.");
  const title = file.name.slice(0, -format.length - 1);
  const drm = /^drm\b/i.test(title);
  return { title, author: "", language: "en", format, drm, chapters: 1, images: 0,
    details: [["Format", format.toUpperCase()], ["Language", "en"]] };
}

async function demoEpub(text) {
  const chapters = text.split(/^# /m).filter(part => part.trim()).slice(0, 100);
  const files = chapters.map((part, i) => {
    const safe = part.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
    return { name: `OEBPS/${i}.xhtml`, blob: new Blob([`<html><body><p>${safe}</p></body></html>`]) };
  });
  const items = chapters.map((_, i) => `<item id="c${i}" href="${i}.xhtml"/>`).join("");
  const spine = chapters.map((_, i) => `<itemref idref="c${i}"/>`).join("");
  files.push({ name: "OEBPS/content.opf", blob: new Blob([
    `<package><manifest>${items}</manifest><spine>${spine}</spine></package>`]) });
  return zipStore(files);
}

export class Engine {
  #stop = new AbortController();

  inspect(file, { signal } = {}) {
    return fixture(file, signal ? AbortSignal.any([signal, this.#stop.signal]) : this.#stop.signal);
  }

  async convert(file, { to, title, author, lang, signal }) {
    const start = performance.now();
    const stop = signal ? AbortSignal.any([signal, this.#stop.signal]) : this.#stop.signal;
    const info = await fixture(file, stop);
    if (info.drm) throw new ConversionError("drm", "This book is protected by DRM.");
    if (!formats[info.format].includes(to)) throw new ConversionError("unsupported", "Choose another output.");
    const text = ["md", "markdown", "txt"].includes(info.format)
      ? await file.slice(0, 1024 * 1024).text() : "Demo preview of " + info.title;
    const blob = to === "epub" ? await demoEpub(text || info.title) : new Blob([text], { type: "text/plain" });
    check(stop);
    const summary = ["Demo", title, author, lang].filter(Boolean).join(" · ");
    return { blob, name: info.title + "." + to, summary, milliseconds: performance.now() - start, zipped: false };
  }

  dispose() { this.#stop.abort(); }
}
