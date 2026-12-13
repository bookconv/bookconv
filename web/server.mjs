// Local web server for the bookconv web UI.
// Node built-ins only. Listens on 127.0.0.1 and shells out (spawn, no shell)
// to the bookconv binary inside a throwaway per-request directory.
//
// Security model in short (see README.md): loopback only; every request must
// name this server in Host (and in Origin when present); uploads live in a
// private temp folder that is removed when the request ends; Markdown is
// converted as text only, never together with image files from this computer.

import { spawn } from "node:child_process";
import { createReadStream, createWriteStream, accessSync, constants as FS, existsSync, rmSync } from "node:fs";
import fs from "node:fs/promises";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { Transform, Writable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { fileURLToPath } from "node:url";
import zlib from "node:zlib";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const PUBLIC_DIR = path.join(HERE, "public");
const BIN_NAME = process.platform === "win32" ? "bookconv.exe" : "bookconv";
const BUNDLED_BIN = path.resolve(HERE, "..", BIN_NAME);
const BIN = process.env.BOOKCONV_BIN
  ? path.resolve(process.env.BOOKCONV_BIN)
  : existsSync(BUNDLED_BIN) ? BUNDLED_BIN : path.resolve(HERE, "..", "target", "release", BIN_NAME);
const HOST = "127.0.0.1";
const WANTED_PORT = intEnv("PORT", 4173, 0, 65535);
const MAX_BODY_BYTES = intEnv("BOOKCONV_MAX_BYTES", 300 * 1024 * 1024, 1);
const EXEC_TIMEOUT_MS = intEnv("BOOKCONV_TIMEOUT_MS", 60_000, 1);
// At most this many converter processes run at once; further requests wait in a FIFO queue.
const CONCURRENCY = intEnv("BOOKCONV_CONCURRENCY", Math.min(4, os.availableParallelism()), 1, 256);
const QUEUE_LIMIT = intEnv("BOOKCONV_QUEUE", 64, 0, 100_000);
// Time allowed for the request headers, and for the whole request (headers and upload) to arrive.
const HEADERS_TIMEOUT_MS = intEnv("BOOKCONV_HEADERS_TIMEOUT_MS", 10_000, 1);
const REQUEST_TIMEOUT_MS = intEnv("BOOKCONV_REQUEST_TIMEOUT_MS", 300_000, 1);
const DRAIN_TIMEOUT_MS = 30_000;
const SHUTDOWN_GRACE_MS = 5_000;
const STARTUP_PROBE_TIMEOUT_MS = 10_000;
const MAX_NAME_CHARS = 1000;
const MAX_SUMMARY_CHARS = 300;
// Markdown with images is zipped into the request directory, so its total size is bounded.
const MAX_ZIP_BYTES = 1024 * 1024 * 1024;
// What the binary prints beyond this is read and dropped.
const MAX_OUTPUT_BYTES = 4 * 1024 * 1024;
// A Markdown file may name this many distinct image paths outside its own folder before it is refused.
const MAX_OUTSIDE_IMAGE_PATHS = 10_000;
const MAX_IMAGE_PATH_CHARS = 64 * 1024;
const QUERY_KEYS = ["name", "to", "title", "author", "lang"];
const LOCAL_IMAGES_MESSAGE =
  "This Markdown file refers to image files on this computer. The web app converts the text only; " +
  "use the bookconv command line to include local images.";

const INPUT_FORMATS = new Map([
  ["epub", "epub"],
  ["md", "markdown"],
  ["txt", "txt"],
  ["markdown", "markdown"],
  ["docx", "docx"],
  ["kepub", "kepub"],
  ["kepub.epub", "kepub"],
  ["htm", "html"],
  ["html", "html"],
  ["xhtml", "html"],
  ["htmlz", "html"],
  ["cbz", "cbz"],
  ["fb2", "fb2"],
  ["fb2.zip", "fb2"],
  ["mobi", "kindle"],
  ["azw", "kindle"],
  ["azw3", "kindle"],
  ["prc", "kindle"],
]);
const EPUB_EXPORTS = ["md", "txt", "htmlz", "mobi", "azw3", "docx"];
const TARGETS = { epub: [...EPUB_EXPORTS, "kepub"], kepub: EPUB_EXPORTS, txt: ["epub"], markdown: ["epub"], docx: ["epub"], html: ["epub"], cbz: ["epub"], fb2: ["epub"], kindle: ["epub", "md"] };
const FORMAT_LABEL = { epub: "EPUB", kepub: "Kobo KEPUB", markdown: "Markdown", txt: "TXT", docx: "DOCX", html: "HTML", cbz: "CBZ", fb2: "FictionBook", kindle: "Kindle" };
const TARGET_LABEL = { epub: "EPUB", md: "Markdown", txt: "TXT", htmlz: "HTMLZ", mobi: "MOBI", azw3: "AZW3", docx: "DOCX", kepub: "KEPUB" };

const CONTENT_TYPES = {
  ".epub": "application/epub+zip",
  ".htmlz": "application/zip",
  ".mobi": "application/x-mobipocket-ebook",
  ".azw3": "application/vnd.amazon.mobi8-ebook",
  ".kepub": "application/epub+zip",
  ".docx": "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
  ".html": "text/html; charset=utf-8",
  ".htm": "text/html; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".map": "application/json; charset=utf-8",
  ".webmanifest": "application/manifest+json; charset=utf-8",
  ".txt": "text/plain; charset=utf-8",
  ".md": "text/markdown; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".gif": "image/gif",
  ".webp": "image/webp",
  ".avif": "image/avif",
  ".ico": "image/x-icon",
  ".woff": "font/woff",
  ".woff2": "font/woff2",
  ".ttf": "font/ttf",
  ".otf": "font/otf",
  ".wasm": "application/wasm",
  ".xml": "application/xml; charset=utf-8",
};

const CSP =
  "default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; " +
  "font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

function intEnv(name, fallback, min, max = Number.MAX_SAFE_INTEGER) {
  const raw = process.env[name];
  if (raw === undefined || raw === "") return fallback;
  const n = Number(raw);
  if (!Number.isInteger(n) || n < min || n > max) {
    console.error(`Invalid ${name}=${raw} (expected an integer from ${min} to ${max}).`);
    process.exit(1);
  }
  return n;
}

class HttpError extends Error {
  constructor(status, message, headers = {}) {
    super(message);
    this.status = status;
    this.headers = headers;
  }
}
class ClientAbort extends Error {}

// ---------------------------------------------------------------- names

/** Lower-case extension of an untrusted file name, without the dot ("" if none). */
function extensionOf(name) {
  const base = name.split(/[\\/]/).pop() ?? "";
  if (base.length > 11 && base.toLowerCase().endsWith(".kepub.epub")) return "kepub.epub";
  if (base.length > 8 && base.toLowerCase().endsWith(".fb2.zip")) return "fb2.zip";
  const dot = base.lastIndexOf(".");
  if (dot <= 0) return "";
  return base.slice(dot + 1).toLowerCase();
}

/** A file-system-safe base name (no extension) derived from an untrusted name. */
export function safeBaseName(name) {
  let base = String(name).normalize("NFC").split(/[\\/]/).pop() ?? "";
  const ext = extensionOf(base);
  if (ext) base = base.slice(0, -(ext.length + 1));
  base = base
    .replace(/[\p{C}\p{Zl}\p{Zp}]/gu, "") // control, format, unassigned, surrogates, line separators
    .replace(/[<>:"/\\|?*]/g, "_")
    .replace(/\s+/gu, " ")
    .replace(/^[.\-\s]+/u, "") // no hidden files, nothing that looks like a flag
    .replace(/[.\s]+$/u, "");
  let chars = Array.from(base).slice(0, 100);
  while (chars.length && Buffer.byteLength(chars.join("")) > 180) chars.pop();
  base = chars.join("").replace(/[.\s]+$/u, "");
  return base || "book";
}

function asciiFallback(filename) {
  const dot = filename.lastIndexOf(".");
  const ext = filename.slice(dot);
  let stem = filename.slice(0, dot).replace(/[^\x20-\x7e]|["\\%;]/g, "_");
  if (!/[A-Za-z0-9]/.test(stem)) stem = "book";
  return stem + ext;
}

function rfc5987(value) {
  return encodeURIComponent(value).replace(/['()*]/g, (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase());
}

// ---------------------------------------------------------------- responses

function baseHeaders(res) {
  res.setHeader("X-Content-Type-Options", "nosniff");
  res.setHeader("Referrer-Policy", "no-referrer");
  res.setHeader("Content-Security-Policy", CSP);
  res.setHeader("X-Frame-Options", "DENY");
  res.setHeader("Cross-Origin-Resource-Policy", "same-origin");
  res.setHeader("Cross-Origin-Opener-Policy", "same-origin");
}

function sendJson(res, status, body, extra = {}) {
  if (res.headersSent || res.destroyed) return;
  const buf = Buffer.from(JSON.stringify(body));
  res.writeHead(status, {
    "Content-Type": "application/json; charset=utf-8",
    "Content-Length": buf.length,
    "Cache-Control": "no-store",
    ...extra,
  });
  res.end(buf);
}

/** Discard whatever is left of the request body so the client can read our reply. */
function drain(req) {
  if (req.complete || req.destroyed) return Promise.resolve();
  return new Promise((resolve) => {
    const done = () => {
      clearTimeout(timer);
      resolve();
    };
    const timer = setTimeout(done, DRAIN_TIMEOUT_MS);
    req.once("end", done);
    req.once("close", done);
    req.once("error", done);
    req.resume();
  });
}

async function sendError(req, res, status, message, extra = {}) {
  if (res.headersSent) {
    res.destroy();
    return;
  }
  await drain(req);
  if (res.destroyed) return;
  const headers = { ...extra };
  if (!req.complete) headers.Connection = "close";
  sendJson(res, status, { error: message }, headers);
  if (!req.complete) res.once("finish", () => req.destroy());
}

// ---------------------------------------------------------------- request body

/** Stream the request body to a file, enforcing the size limit as bytes arrive. */
function receiveBody(req, dest) {
  if (req.destroyed) return Promise.reject(new ClientAbort("client went away"));
  const declared = Number(req.headers["content-length"]);
  if (Number.isFinite(declared) && declared > MAX_BODY_BYTES) {
    return Promise.reject(tooLarge());
  }
  return new Promise((resolve, reject) => {
    const out = createWriteStream(dest, { flags: "wx", mode: 0o600 });
    let bytes = 0;
    let settled = false;
    const finish = (err) => {
      if (settled) return;
      settled = true;
      req.off("data", onData);
      req.off("end", onEnd);
      req.off("close", onClose);
      req.off("error", onError);
      if (err) {
        req.pause();
        if (out.closed) reject(err);
        else {
          out.once("close", () => reject(err));
          out.destroy();
        }
      } else {
        out.end(() => resolve(bytes));
      }
    };
    const onData = (chunk) => {
      bytes += chunk.length;
      if (bytes > MAX_BODY_BYTES) return finish(tooLarge());
      if (!out.write(chunk)) {
        req.pause();
        out.once("drain", () => !settled && req.resume());
      }
    };
    const onEnd = () => finish();
    const onClose = () => finish(req.complete ? undefined : new ClientAbort("client went away"));
    const onError = () => finish(new ClientAbort("client went away"));
    out.on("error", (e) => finish(e));
    req.on("data", onData);
    req.on("end", onEnd);
    req.on("close", onClose);
    req.on("error", onError);
  });
}

function tooLarge() {
  const mb = Math.max(1, Math.round(MAX_BODY_BYTES / (1024 * 1024)));
  return new HttpError(413, `File is too large (the limit is ${mb} MB).`);
}

// ---------------------------------------------------------------- running the binary

const activeDirs = new Set();

/**
 * Requests that hold a work folder: uploading, waiting for a slot, or
 * converting. Requests that never start the converter (Markdown info) are
 * counted apart, so they are still answered while the converter is busy.
 */
const openWork = { converter: 0, light: 0 };

async function withWorkDir(fn, kind = "converter") {
  // An upload takes its place here, before its body arrives. Counting only
  // finished uploads would let any number of them fill the disk at once.
  if (openWork[kind] >= CONCURRENCY + QUEUE_LIMIT) throw busyError();
  openWork[kind]++;
  try {
    return await inWorkDir(fn);
  } finally {
    openWork[kind]--;
  }
}

async function inWorkDir(fn) {
  const dir = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-web-")));
  activeDirs.add(dir);
  try {
    await fs.mkdir(path.join(dir, "in"));
    await fs.mkdir(path.join(dir, "out"));
    await fs.mkdir(path.join(dir, "tmp"));
    return await fn(dir);
  } finally {
    await fs.rm(dir, { recursive: true, force: true, maxRetries: 3 }).catch(() => {});
    activeDirs.delete(dir);
  }
}

// ---- concurrency: a fixed number of slots and a bounded FIFO queue

const slots = { running: 0, waiting: [] };

const busyError = () =>
  new HttpError(503, "The converter is busy with other files. Try again in a few seconds.", { "Retry-After": "5" });
const shuttingDownError = () =>
  new HttpError(503, "The server is shutting down.", { "Retry-After": "5", Connection: "close" });

/** True when a new conversion could neither start nor wait. */
function queueFull() {
  return slots.running >= CONCURRENCY && slots.waiting.length >= QUEUE_LIMIT;
}

/** Wait for a free slot. A request whose client goes away while waiting leaves the queue. */
function acquireSlot(signal) {
  if (shuttingDown) return Promise.reject(shuttingDownError());
  if (signal?.aborted) return Promise.reject(new ClientAbort("client went away"));
  if (slots.running < CONCURRENCY) {
    slots.running++;
    return Promise.resolve();
  }
  if (slots.waiting.length >= QUEUE_LIMIT) return Promise.reject(busyError());
  return new Promise((resolve, reject) => {
    const entry = { resolve, reject, signal, onAbort: null };
    entry.onAbort = () => {
      const at = slots.waiting.indexOf(entry);
      if (at >= 0) slots.waiting.splice(at, 1);
      reject(new ClientAbort("client went away"));
    };
    signal?.addEventListener("abort", entry.onAbort, { once: true });
    slots.waiting.push(entry);
  });
}

function releaseSlot() {
  const next = slots.waiting.shift();
  if (!next) {
    slots.running--;
    return;
  }
  // The slot passes straight to the longest-waiting request.
  next.signal?.removeEventListener("abort", next.onAbort);
  next.resolve();
}

/** Run the binary once a slot is free. The time limit starts with the process, not with the wait. */
async function runBinary(args, options = {}) {
  await acquireSlot(options.signal);
  try {
    return await execBinary(args, options);
  } finally {
    releaseSlot();
  }
}

function execBinary(args, { dir, signal, timeout = EXEC_TIMEOUT_MS } = {}) {
  return new Promise((resolve) => {
    const started = performance.now();
    const tempDir = dir ? path.join(dir, "tmp") : os.tmpdir();
    const env = { PATH: process.env.PATH ?? "", TMPDIR: tempDir };
    if (process.platform === "win32") {
      env.SystemRoot = process.env.SystemRoot ?? "";
      env.TMP = tempDir;
      env.TEMP = tempDir;
    }
    const output = { stdout: [], stderr: [] };
    let timedOut = false;
    let failure = null;
    let settled = false;
    const finish = (error) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve({
        error,
        stdout: Buffer.concat(output.stdout).toString(),
        stderr: Buffer.concat(output.stderr).toString(),
        ms: Math.round(performance.now() - started),
      });
    };
    const child = spawn(BIN, args, {
      cwd: dir,
      // The binary writes its own scratch files to TMPDIR; keep those inside the request directory.
      env,
      killSignal: "SIGKILL",
      stdio: ["ignore", "pipe", "pipe"],
      windowsHide: true,
      signal,
    });
    // Something the binary started may still hold its output open; do not wait for that.
    const letGo = () => {
      child.stdout?.destroy();
      child.stderr?.destroy();
    };
    const timer = setTimeout(() => {
      timedOut = true;
      child.kill("SIGKILL");
      letGo();
    }, timeout);
    for (const name of ["stdout", "stderr"]) {
      let kept = 0;
      child[name].on("data", (chunk) => {
        if (kept >= MAX_OUTPUT_BYTES) return;
        const part = chunk.subarray(0, MAX_OUTPUT_BYTES - kept);
        kept += part.length;
        output[name].push(part);
      });
    }
    child.on("error", (err) => {
      failure ??= err;
      letGo();
      if (child.pid === undefined) finish(failure); // never started, so there is no close event to wait for
    });
    child.on("close", (code, killedBy) => {
      if (failure) return finish(failure);
      if (timedOut) return finish(Object.assign(new Error("timed out"), { timedOut: true }));
      if (killedBy) return finish(Object.assign(new Error(`stopped by ${killedBy}`), { signal: killedBy }));
      if (code !== 0) return finish(Object.assign(new Error(`exit code ${code}`), { code }));
      finish(null);
    });
  });
}

/** Turn a failed run into an HttpError whose message never mentions a temp path. */
function binaryFailure(result, replacements, dir, uploadName) {
  const { error, stderr } = result;
  if (error.name === "AbortError" || error.code === "ABORT_ERR") return new ClientAbort("client went away");
  if (error.timedOut) {
    return new HttpError(504, `Conversion timed out after ${Math.round(EXEC_TIMEOUT_MS / 1000)} seconds.`);
  }
  if (error.signal) {
    return new HttpError(422, "The converter stopped unexpectedly while reading this file, so it cannot be converted.");
  }
  if (typeof error.code !== "number") {
    return new HttpError(500, "The bookconv program could not be started.");
  }
  let msg = stderr.trim().replace(/^error:\s*/i, "");
  for (const [from, to] of replacements) msg = msg.split(from).join(to);
  for (const root of new Set([dir, os.tmpdir()])) {
    for (const prefix of [`${root}/tmp/`, `${root}/in/`, `${root}/out/`, `${root}/`, root]) {
      msg = msg.split(prefix).join("");
      if (prefix.startsWith("/private/")) msg = msg.split(prefix.slice("/private".length)).join("");
    }
  }
  // Kindle to Markdown goes through a scratch EPUB named by the binary; show the upload's name instead.
  msg = msg.replace(/\bbookconv-\d+-\d+\.epub\b/g, uploadName);
  msg = msg.replace(/\s*\n\s*/g, " ").trim();
  if (msg.length > 1000) msg = msg.slice(0, 1000) + "…";
  // Last line of defence: if any trace of a server path survived, say nothing specific.
  const leaks = [path.basename(dir), os.tmpdir(), HERE, os.homedir()].some((part) => part.length > 1 && msg.includes(part));
  if (leaks || /bookconv-web-/.test(msg)) msg = "";
  return new HttpError(422, msg || `Conversion failed (exit code ${error.code}).`);
}

// ---------------------------------------------------------------- zip writer

const STORED_EXT = new Set([".jpg", ".jpeg", ".png", ".gif", ".webp", ".avif", ".zip", ".epub", ".woff", ".woff2"]);

function zipStamp() {
  const now = new Date();
  return {
    dosTime: (now.getHours() << 11) | (now.getMinutes() << 5) | (now.getSeconds() >> 1),
    dosDate: (Math.max(0, now.getFullYear() - 1980) << 9) | ((now.getMonth() + 1) << 5) | now.getDate(),
  };
}

/** The local header and central directory record of one entry (both without the name). */
function zipRecords(nameBuf, method, crc, packed, size, offset, dosTime, dosDate) {
  const local = Buffer.alloc(30);
  local.writeUInt32LE(0x04034b50, 0);
  local.writeUInt16LE(20, 4); // version needed
  local.writeUInt16LE(0x0800, 6); // UTF-8 names
  local.writeUInt16LE(method, 8);
  local.writeUInt16LE(dosTime, 10);
  local.writeUInt16LE(dosDate, 12);
  local.writeUInt32LE(crc, 14);
  local.writeUInt32LE(packed, 18);
  local.writeUInt32LE(size, 22);
  local.writeUInt16LE(nameBuf.length, 26);
  local.writeUInt16LE(0, 28);

  const cd = Buffer.alloc(46);
  cd.writeUInt32LE(0x02014b50, 0);
  cd.writeUInt16LE(0x0314, 4); // made by: unix, 2.0
  cd.writeUInt16LE(20, 6);
  cd.writeUInt16LE(0x0800, 8);
  cd.writeUInt16LE(method, 10);
  cd.writeUInt16LE(dosTime, 12);
  cd.writeUInt16LE(dosDate, 14);
  cd.writeUInt32LE(crc, 16);
  cd.writeUInt32LE(packed, 20);
  cd.writeUInt32LE(size, 24);
  cd.writeUInt16LE(nameBuf.length, 28);
  cd.writeUInt32LE((0o100644 << 16) >>> 0, 38); // external attrs: regular file rw-r--r--
  cd.writeUInt32LE(offset, 42);
  return { local, cd };
}

function zipEnd(count, cdSize, cdOffset) {
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(count, 8);
  end.writeUInt16LE(count, 10);
  end.writeUInt32LE(cdSize, 12);
  end.writeUInt32LE(cdOffset, 16);
  return end;
}

/** Build a zip archive (store or deflate, UTF-8 names) from [{name, data}]. */
export function buildZip(entries) {
  if (entries.length > 0xffff) throw new Error("too many files for a zip archive");
  const { dosTime, dosDate } = zipStamp();
  const parts = [];
  const central = [];
  let offset = 0;
  for (const { name, data } of entries) {
    const nameBuf = Buffer.from(name, "utf8");
    const crc = zlib.crc32(data) >>> 0;
    let method = 0;
    let body = data;
    if (data.length > 0 && !STORED_EXT.has(path.extname(name).toLowerCase())) {
      const deflated = zlib.deflateRawSync(data, { level: 6 });
      if (deflated.length < data.length) {
        method = 8;
        body = deflated;
      }
    }
    if (data.length > 0xfffffffe || offset + body.length > 0xfffffffe) {
      throw new Error("result is too large for a zip archive");
    }
    const { local, cd } = zipRecords(nameBuf, method, crc, body.length, data.length, offset, dosTime, dosDate);
    central.push(cd, nameBuf);

    parts.push(local, nameBuf, body);
    offset += 30 + nameBuf.length + body.length;
  }
  const cdSize = central.reduce((n, b) => n + b.length, 0);
  return Buffer.concat([...parts, ...central, zipEnd(entries.length, cdSize, offset)]);
}

/**
 * Write the same kind of archive to `dest` from files on disk, [{name, file}], a chunk at a time, so a large
 * result is neither held in memory nor compressed in one blocking call. Returns the archive's size.
 */
export async function writeZip(dest, entries, signal) {
  if (entries.length > 0xffff) throw new Error("too many files for a zip archive");
  const { dosTime, dosDate } = zipStamp();
  const central = [];
  let offset = 0;
  const out = await fs.open(dest, "wx", 0o600);
  try {
    for (const { name, file } of entries) {
      const nameBuf = Buffer.from(name, "utf8");
      const start = offset + 30 + nameBuf.length;
      let crc = 0;
      let size = 0;
      const copy = async (...packer) => {
        crc = 0;
        size = 0;
        const sum = new Transform({
          transform(chunk, _encoding, done) {
            crc = zlib.crc32(chunk, crc);
            size += chunk.length;
            done(null, chunk);
          },
        });
        let at = start;
        const sink = new Writable({
          write(chunk, _encoding, done) {
            out.write(chunk, 0, chunk.length, at).then(() => {
              at += chunk.length;
              done();
            }, done);
          },
        });
        await pipeline(createReadStream(file), sum, ...packer, sink, { signal });
        return at - start;
      };
      let method = STORED_EXT.has(path.extname(name).toLowerCase()) ? 0 : 8;
      let packed = await copy(...(method === 8 ? [zlib.createDeflateRaw({ level: 6 })] : []));
      if (method === 8 && packed >= size) {
        method = 0;
        packed = await copy();
      }
      if (size > 0xfffffffe || start + packed > 0xfffffffe) throw new Error("result is too large for a zip archive");
      const { local, cd } = zipRecords(nameBuf, method, crc >>> 0, packed, size, offset, dosTime, dosDate);
      const header = Buffer.concat([local, nameBuf]);
      await out.write(header, 0, header.length, offset);
      central.push(cd, nameBuf);
      offset = start + packed;
    }
    const cdSize = central.reduce((n, b) => n + b.length, 0);
    const closing = Buffer.concat([...central, zipEnd(entries.length, cdSize, offset)]);
    await out.write(closing, 0, closing.length, offset);
    await out.truncate(offset + closing.length);
    return offset + closing.length;
  } finally {
    await out.close();
  }
}

/** Entry names of a zip file, read from its central directory. Throws when the file is not a plain zip. */
export async function zipEntryNames(file) {
  const handle = await fs.open(file, "r");
  try {
    const { size } = await handle.stat();
    const tailLength = Math.min(size, 22 + 0xffff);
    const tail = Buffer.alloc(tailLength);
    await handle.read(tail, 0, tailLength, size - tailLength);
    let eocd = -1;
    for (let i = tailLength - 22; i >= 0; i--) {
      if (tail.readUInt32LE(i) === 0x06054b50) {
        eocd = i;
        break;
      }
    }
    if (eocd < 0) throw new Error("no end-of-central-directory record");
    const count = tail.readUInt16LE(eocd + 10);
    const cdSize = tail.readUInt32LE(eocd + 12);
    const cdOffset = tail.readUInt32LE(eocd + 16);
    if (count === 0xffff || cdSize === 0xffffffff || cdOffset === 0xffffffff) throw new Error("zip64 is not expected here");
    if (cdOffset + cdSize > size || cdSize > 64 * 1024 * 1024) throw new Error("bad central directory");
    const cd = Buffer.alloc(cdSize);
    await handle.read(cd, 0, cdSize, cdOffset);
    const names = [];
    let at = 0;
    for (let i = 0; i < count; i++) {
      if (at + 46 > cdSize || cd.readUInt32LE(at) !== 0x02014b50) throw new Error("bad central directory entry");
      const nameLength = cd.readUInt16LE(at + 28);
      const next = at + 46 + nameLength + cd.readUInt16LE(at + 30) + cd.readUInt16LE(at + 32);
      if (next > cdSize) throw new Error("bad central directory entry");
      names.push(cd.toString("utf8", at + 46, at + 46 + nameLength));
      at = next;
    }
    return names;
  } finally {
    await handle.close();
  }
}

/** The only files a text-only Markdown conversion puts in an EPUB. */
const TEXT_ONLY_EPUB_ENTRY = /^(?:mimetype|META-INF\/container\.xml|OEBPS\/[A-Za-z0-9._-]+\.(?:opf|xhtml|ncx|css))$/;

/**
 * The upload folder holds nothing but the Markdown file, so any image the binary put in the EPUB was
 * read from somewhere else on this computer (an absolute or ../ path in the Markdown). Such a result is
 * never sent. The EPUB's own file list decides; the binary's image count is a second opinion.
 */
async function refuseLocalImages(summary, epubPath) {
  let names;
  try {
    names = await zipEntryNames(epubPath);
  } catch {
    throw new HttpError(500, "The converted book could not be checked, so it was not sent.");
  }
  const counted = /^\d+ chapters, (\d+) images\b/.exec(summary);
  if ((counted && counted[1] !== "0") || names.some((name) => !TEXT_ONLY_EPUB_ENTRY.test(name))) {
    throw new HttpError(422, LOCAL_IMAGES_MESSAGE);
  }
}

/** Names for the download archive: no backslashes or control characters (a book chooses its image names). */
function zipSafeNames(files) {
  const used = new Set();
  return files.map((rel) => {
    let name = rel
      .split("/")
      .map((part) => part.replace(/[\\:\p{C}\p{Zl}\p{Zp}]/gu, "_").replace(/^\.+$/, "_") || "_")
      .join("/");
    for (let n = 2; used.has(name.toLowerCase()); n++) {
      const dot = name.lastIndexOf(".");
      const slash = name.lastIndexOf("/");
      name = dot > slash + 1 ? `${name.slice(0, dot)}-${n}${name.slice(dot)}` : `${name}-${n}`;
    }
    used.add(name.toLowerCase());
    return name;
  });
}

/** Regular files under `root`, as sorted forward-slash relative paths. Symlinks are ignored. */
async function listFiles(root, rel = "") {
  const found = [];
  const items = await fs.readdir(path.join(root, rel), { withFileTypes: true });
  items.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
  for (const item of items) {
    const child = rel ? `${rel}/${item.name}` : item.name;
    if (item.isDirectory()) found.push(...(await listFiles(root, child)));
    else if (item.isFile()) found.push(child);
  }
  return found;
}

// ---------------------------------------------------------------- Markdown image check

// The named character references that stand for ASCII characters, which is all a path needs.
const ENTITY_CHARS = {
  Tab: "\t", NewLine: "\n", excl: "!", quot: '"', QUOT: '"', num: "#", dollar: "$", percnt: "%", amp: "&", AMP: "&",
  apos: "'", lpar: "(", rpar: ")", ast: "*", midast: "*", plus: "+", comma: ",", period: ".", sol: "/", colon: ":",
  semi: ";", lt: "<", LT: "<", equals: "=", gt: ">", GT: ">", quest: "?", commat: "@", lsqb: "[", lbrack: "[",
  bsol: "\\", rsqb: "]", rbrack: "]", Hat: "^", lowbar: "_", UnderBar: "_", grave: "`", DiacriticalGrave: "`",
  lcub: "{", lbrace: "{", verbar: "|", vert: "|", VerticalLine: "|", rcub: "}", rbrace: "}", fjlig: "fj",
};

function decodeEntities(text) {
  return text.replace(/&(?:#0*(\d{1,7});?|#[xX]0*([0-9a-fA-F]{1,6});?|([A-Za-z][A-Za-z0-9]*);)/g, (all, dec, hex, name) => {
    if (name !== undefined) return Object.hasOwn(ENTITY_CHARS, name) ? ENTITY_CHARS[name] : all;
    const code = dec !== undefined ? Number(dec) : parseInt(hex, 16);
    return code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : all;
  });
}

/** Percent-decoding as the binary does it: every %XX is a byte, and the bytes are read as UTF-8. */
function percentDecode(text) {
  if (!text.includes("%")) return text;
  const bytes = Buffer.from(text, "utf8");
  const out = Buffer.alloc(bytes.length);
  let n = 0;
  for (let i = 0; i < bytes.length; i++) {
    const hex = bytes[i] === 0x25 ? bytes.toString("latin1", i + 1, i + 3) : "";
    if (/^[0-9a-fA-F]{2}$/.test(hex)) {
      out[n++] = parseInt(hex, 16);
      i += 2;
    } else {
      out[n++] = bytes[i];
    }
  }
  return out.toString("utf8", 0, n);
}

const isRemote = (src) => src.includes("://") || src.startsWith("//") || src.startsWith("data:");

/**
 * The destination written after "](": `plain` is true only for the simplest complete form, `](dest)` or
 * `](<dest>)`. Anything else might not be an inline link at all, in which case a link definition applies.
 */
function inlineDestination(text, at) {
  let i = at;
  while (i < text.length && text.charCodeAt(i) <= 0x20) i++;
  const limit = Math.min(text.length, i + MAX_IMAGE_PATH_CHARS + 2);
  const bracketed = text[i] === "<";
  if (bracketed) i++;
  let j = i;
  let depth = 0;
  let plain = true;
  for (; j < limit; j++) {
    const code = text.charCodeAt(j);
    if (bracketed ? code === 0x3e || code === 0x0a : code <= 0x20 || (code === 0x29 && depth === 0)) break;
    if (code === 0x28) depth++;
    else if (code === 0x29) depth--;
    if (code === 0x5c || code === 0x28 || code === 0x3c || code === 0x7f) plain = false;
    if (code === 0x5c && text.charCodeAt(j + 1) > 0x20) j++;
  }
  let end = bracketed && text[j] === ">" ? j + 1 : j;
  if (bracketed && text[j] !== ">") plain = false;
  while (end < text.length && text.charCodeAt(end) <= 0x20) end++;
  return { destination: text.slice(i, Math.min(j, limit)), plain: plain && text[end] === ")" };
}

/**
 * Everything in a Markdown text that the binary may treat as the source of an image: inline images,
 * link definitions when an image may refer to one, and src attributes in raw HTML. The scan errs on the
 * side of reporting too much (it does not skip code blocks, for instance).
 */
async function imageSources(text, signal) {
  const found = new Set();
  let viaDefinition = false;
  let open = [];
  let openImages = 0;
  let overflow = false;
  let steps = 0;
  const pause = async () => {
    await new Promise((resolve) => setImmediate(resolve));
    if (signal?.aborted) throw new ClientAbort("client went away");
  };
  const token = /\\[\s\S]|!?\[|\]|\n[ \t\r]*\n/g;
  for (let m; (m = token.exec(text)); ) {
    if (++steps % 20_000 === 0) await pause();
    const t = m[0];
    if (t === "[" || t === "![") {
      if (open.length >= 4096) overflow = true;
      else if (open.push(t === "![") && t === "![") openImages++;
    } else if (t === "]") {
      const image = overflow || open.length === 0 || openImages > 0;
      if (open.pop()) openImages--;
      if (!image) continue;
      const inline = text[token.lastIndex] === "(" ? inlineDestination(text, token.lastIndex + 1) : null;
      if (inline) found.add(inline.destination);
      if (!inline?.plain) viaDefinition = true;
    } else if (t[0] === "\n") {
      open = [];
      openImages = 0;
      overflow = false;
    }
  }
  if (viaDefinition) {
    const definition = /\]:[ \t]*(?:\r?\n[ \t>]*)?(?:<([^<>\n]*)>|(\S+))/g;
    for (let m; (m = definition.exec(text)); ) {
      if (++steps % 20_000 === 0) await pause();
      found.add(m[1] ?? m[2]);
    }
  }
  const attribute = /\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))/gi;
  for (let m; (m = attribute.exec(text)); ) {
    if (++steps % 20_000 === 0) await pause();
    found.add(m[1] ?? m[2] ?? m[3]);
  }
  return found;
}

/**
 * The binary looks for a Markdown file's images on disk, relative to the file or wherever an absolute or
 * ../ path points. The upload folder holds only the Markdown file, so a path that leaves it names something
 * else on this computer. When such a path exists the file is refused here, before the binary runs and
 * opens it. Paths that do not exist are harmless: the binary leaves those images as links.
 */
async function refuseOutsideImages(inPath, signal) {
  let text;
  try {
    text = await fs.readFile(inPath, "utf8");
  } catch (err) {
    if (err.code === "ERR_STRING_TOO_LONG") throw new HttpError(413, "This Markdown file is too large to convert here.");
    throw err;
  }
  const folder = path.dirname(inPath);
  const refuse = () => new HttpError(422, LOCAL_IMAGES_MESSAGE);
  const outside = new Set();
  let steps = 0;
  for (const raw of await imageSources(text, signal)) {
    // A relative path with no "..", escape, character reference or space cannot leave the folder.
    if (isRemote(raw) || !/^[/\\]|^[A-Za-z]:|\.\.|[\\&%\s]/.test(raw)) continue;
    if (++steps % 1_000 === 0) {
      await new Promise((resolve) => setImmediate(resolve));
      if (signal?.aborted) throw new ClientAbort("client went away");
    }
    if (raw.length > MAX_IMAGE_PATH_CHARS) throw refuse();
    const unescaped = raw.replace(/\\([!-/:-@[-`{-~])/g, "$1");
    for (const written of new Set([raw, unescaped])) {
      const src = decodeEntities(written);
      if (isRemote(src)) continue;
      const decoded = percentDecode(src);
      const spaced = decoded.replace(/[\t\n\r]/g, " ");
      for (const target of new Set([decoded, decoded.trim(), spaced, spaced.trim()])) {
        if (target.includes("\0")) continue;
        const full = path.resolve(folder, target);
        if (full === folder || full.startsWith(folder + path.sep)) continue;
        // A reference this scan cannot decode might still name an existing file.
        if (/&[A-Za-z]/.test(src)) throw refuse();
        // Checked as written, the way the binary will open it: "/a/../b" need not be "/b" when "a" is a link.
        const rooted = path.isAbsolute(target) || (process.platform === "win32" && /^[A-Za-z]:/.test(target));
        outside.add(rooted ? target : folder + path.sep + target);
        if (outside.size > MAX_OUTSIDE_IMAGE_PATHS) throw refuse();
      }
    }
  }
  for (const candidate of outside) {
    if (signal?.aborted) throw new ClientAbort("client went away");
    if (await fs.lstat(candidate).then(() => true, () => false)) throw refuse();
  }
}

// ---------------------------------------------------------------- API

/** Each parameter may appear once: a repeated one would make it unclear which value is meant. */
function checkQuery(query) {
  for (const key of QUERY_KEYS) {
    if (query.getAll(key).length > 1) throw new HttpError(400, `The "${key}" parameter is given more than once.`);
  }
}

function parseUpload(query) {
  checkQuery(query);
  const name = query.get("name");
  if (name === null || name.trim() === "") throw new HttpError(400, "Missing the file name (the name query parameter).");
  if (name.length > MAX_NAME_CHARS) throw new HttpError(400, "The file name is too long.");
  const ext = extensionOf(name);
  const format = INPUT_FORMATS.get(ext);
  if (!format) {
    throw new HttpError(
      415,
      `Unsupported file type${ext ? ` ".${ext.slice(0, 20).replace(/[^\p{L}\p{N}]/gu, "")}"` : ""}. ` +
        "Supported: .epub, .kepub, .kepub.epub, .md, .markdown, .txt, .docx, .fb2, .fb2.zip, .htm, .html, .xhtml, .htmlz, .cbz, .mobi, .azw, .azw3, .prc.",
    );
  }
  const base = safeBaseName(name);
  return { name, ext, format, base, safeName: `${base}.${ext}` };
}

function textOption(query, key, label) {
  const value = query.get(key);
  if (value === null || value === "") return null;
  if (value.startsWith("-")) throw new HttpError(400, `${label} must not start with "-".`);
  if (/\p{Cc}/u.test(value)) throw new HttpError(400, `${label} must not contain control characters.`);
  if (key === "lang") {
    if (value.length > 35 || !/^[A-Za-z0-9-]+$/.test(value)) {
      throw new HttpError(400, "Language must be a code such as en or pt-BR (letters, digits and hyphens, at most 35 characters).");
    }
  } else if (Array.from(value).length > 300) {
    throw new HttpError(400, `${label} is too long (at most 300 characters).`);
  }
  return value;
}

async function receiveUpload(req, dir, upload) {
  const inPath = path.join(dir, "in", upload.safeName);
  const sizeBytes = await receiveBody(req, inPath);
  if (sizeBytes === 0) throw new HttpError(400, "The uploaded file is empty.");
  return { inPath, sizeBytes };
}

/**
 * The labels `bookconv info` prints for each kind of book, in its order. `head` and `tail` are written by
 * the binary itself; the `text` values in between come from the book and may contain line breaks.
 */
const BOOK_INFO = { head: ["Format"], text: ["Title", "Author", "Language", "Translator"], tail: ["Headings", "Images"] };
const EPUB_TAIL = ["EPUB", "Chapters", "Images", "Size"];
const INFO_LAYOUT = {
  epub: { head: [], text: ["Title", "Author", "Language", "Identifier"], tail: EPUB_TAIL },
  kepub: { head: [], text: ["Title", "Author", "Language", "Identifier"], tail: ["Format", ...EPUB_TAIL] },
  kindle: { head: [], text: ["Title", "Author", "Language"], tail: ["Format", "Compression", "DRM", "Text blocks", "Images", "Size"] },
  cbz: { head: ["Format"], text: ["Title", "Author", "Language"], tail: ["Pages", "Direction"] },
  docx: BOOK_INFO,
  fb2: BOOK_INFO,
  html: BOOK_INFO,
  txt: BOOK_INFO,
};

/**
 * Only the binary's own lines count as fields: its leading labels from the top, its closing labels from the
 * bottom, each once and in order. A line inside a title or author that looks like "DRM: yes" stays text.
 */
export function parseInfo(stdout, format) {
  const layout = INFO_LAYOUT[format];
  const lines = stdout.split(/\r?\n/);
  while (lines.length && !lines.at(-1).trim()) lines.pop();
  if (!layout || !lines.length) return [];
  const labelled = (line, label) => (line.startsWith(`${label}:`) ? line.slice(label.length + 1).trim() : null);
  let from = labelled(lines[0], "File") === null ? 0 : 1;
  const head = [];
  for (const label of layout.head) {
    const value = from < lines.length ? labelled(lines[from], label) : null;
    if (value === null) break;
    head.push({ label, value });
    from++;
  }
  const tail = [];
  let to = lines.length;
  for (let i = layout.tail.length - 1; i >= 0 && to > from; i--) {
    const value = labelled(lines[to - 1], layout.tail[i]);
    if (value === null) continue;
    tail.unshift({ label: layout.tail[i], value });
    to--;
  }
  const text = [];
  let next = 0;
  for (const line of lines.slice(from, to)) {
    let at = -1;
    for (let i = next; i < layout.text.length && at < 0; i++) if (labelled(line, layout.text[i]) !== null) at = i;
    if (at >= 0) {
      text.push({ label: layout.text[at], value: labelled(line, layout.text[at]) });
      next = at + 1;
    } else if (text.length && line.trim()) {
      text.at(-1).value += " " + line.trim();
    }
  }
  return [...head, ...text, ...tail].filter((f) => f.label !== "Size");
}

async function apiInfo(req, res, query, signal) {
  const upload = parseUpload(query);
  if (upload.format !== "markdown" && queueFull()) throw busyError();
  await withWorkDir(async (dir) => {
    const { inPath, sizeBytes } = await receiveUpload(req, dir, upload);
    let fields = [];
    if (upload.format !== "markdown") {
      const result = await runBinary(["info", inPath], { dir, signal });
      if (result.error) throw binaryFailure(result, [[inPath, upload.safeName]], dir, upload.safeName);
      fields = parseInfo(result.stdout.split(inPath).join(upload.safeName), upload.format);
    }
    sendJson(res, 200, { name: upload.name, format: upload.format, sizeBytes, fields, targets: TARGETS[upload.format] });
  }, upload.format === "markdown" ? "light" : "converter");
}

/** The text in brackets after "<input> -> <output>", without the trailing timing. */
function parseSummary(stdout, inPath, outPath) {
  const prefix = `${inPath} -> ${outPath}  (`;
  const at = stdout.indexOf(prefix);
  const rest = at < 0 ? "" : stdout.slice(at + prefix.length).trimEnd();
  const comma = rest.lastIndexOf(", ");
  if (comma < 0 || !rest.endsWith(")")) return "";
  return rest.slice(0, comma).replace(/\s+/g, " ");
}

function shorten(text, max) {
  const chars = Array.from(text);
  return chars.length <= max ? text : chars.slice(0, max - 1).join("") + "…";
}

async function apiConvert(req, res, query, signal) {
  const upload = parseUpload(query);
  const to = query.get("to");
  if (!Object.hasOwn(TARGET_LABEL, to)) {
    throw new HttpError(400, 'Choose an output format: the "to" parameter must be "epub", "md", "txt", "htmlz", "mobi", "azw3", "docx", or "kepub".');
  }
  if (!TARGETS[upload.format].includes(to)) {
    const from = FORMAT_LABEL[upload.format];
    throw new HttpError(
      400,
      (upload.format === "markdown" ? "md" : upload.format) === to
        ? `This file is already ${from}; choose a different output format.`
        : `Converting ${from} to ${TARGET_LABEL[to]} is not supported.`,
    );
  }
  const omitImageDescriptions = query.get("omitImageDescriptions");
  if (omitImageDescriptions !== null && (to !== "txt" || omitImageDescriptions !== "1")) {
    throw new HttpError(400, "Image descriptions can only be omitted in TXT output.");
  }
  const options = [
    ["--title", textOption(query, "title", "Title")],
    ["--author", textOption(query, "author", "Author")],
    ["--lang", textOption(query, "lang", "Language")],
  ];

  if (queueFull()) throw busyError();

  await withWorkDir(async (dir) => {
    const { inPath } = await receiveUpload(req, dir, upload);
    if (upload.format === "markdown") await refuseOutsideImages(inPath, signal);
    const outDir = path.join(dir, "out");
    const outName = `${upload.base}.${to === "kepub" ? "kepub.epub" : to}`;
    const outPath = path.join(outDir, outName);
    // Absolute paths never look like flags; option values follow their flag as separate argv entries.
    const args = ["convert", inPath, outPath];
    if (omitImageDescriptions === "1") args.push("--omit-image-descriptions");
    if (["markdown", "txt", "docx", "fb2", "html", "cbz"].includes(upload.format)) {
      for (const [flag, value] of options) if (value !== null) args.push(flag, value);
    }
    const result = await runBinary(args, { dir, signal });
    if (result.error) {
      throw binaryFailure(result, [[inPath, upload.safeName], [outPath, outName]], dir, upload.safeName);
    }
    const summary = parseSummary(result.stdout, inPath, outPath);

    const files = await listFiles(outDir);
    if (!files.includes(outName)) throw new HttpError(500, "The converter did not produce an output file.");
    if (upload.format === "markdown") await refuseLocalImages(summary, outPath);

    let filename = outName;
    let type = CONTENT_TYPES[`.${to}`];
    let zip = null;
    let zipBytes = 0;
    if (to === "md" && files.length > 1) {
      const ordered = [outName, ...files.filter((f) => f !== outName)];
      let total = 0;
      for (const rel of ordered) total += (await fs.stat(path.join(outDir, rel))).size;
      if (total > MAX_ZIP_BYTES) throw new HttpError(422, "The converted book and its images are too large to send as one archive.");
      const names = zipSafeNames(ordered);
      zip = path.join(dir, "tmp", "download.zip");
      zipBytes = await writeZip(zip, ordered.map((rel, i) => ({ name: names[i], file: path.join(outDir, rel) })), signal);
      filename = `${upload.base}.zip`;
      type = "application/zip";
    }
    const length = zip ? zipBytes : (await fs.stat(outPath)).size;
    res.writeHead(200, {
      "Content-Type": type,
      "Content-Length": length,
      "Content-Disposition": `attachment; filename="${asciiFallback(filename)}"; filename*=UTF-8''${rfc5987(filename)}`,
      "Cache-Control": "no-store",
      "X-Bookconv-Filename": encodeURIComponent(filename),
      "X-Bookconv-Summary": encodeURIComponent(shorten(summary, MAX_SUMMARY_CHARS)),
      "X-Bookconv-Ms": String(result.ms),
    });
    await pipeline(createReadStream(zip ?? outPath), res);
  });
}

const API_ROUTES = {
  "/api/health": { method: "GET", handler: async (req, res) => sendJson(res, 200, { ok: true, version: VERSION }) },
  "/api/info": { method: "POST", handler: apiInfo },
  "/api/convert": { method: "POST", handler: apiConvert },
};

// ---------------------------------------------------------------- static files

async function serveStatic(req, res, rawPath) {
  if (req.method !== "GET" && req.method !== "HEAD") {
    throw new HttpError(405, "Method not allowed.", { Allow: "GET, HEAD" });
  }
  let decoded;
  try {
    decoded = decodeURIComponent(rawPath);
  } catch {
    throw new HttpError(400, "Bad request path.");
  }
  const notFound = new HttpError(404, "Not found.");
  if (decoded.includes("\0") || decoded.includes("\\")) throw notFound;
  if (decoded.split("/").some((part) => part.startsWith("."))) throw notFound;
  const target = path.resolve(PUBLIC_DIR, "." + decoded);
  if (target !== PUBLIC_DIR && !target.startsWith(PUBLIC_DIR + path.sep)) throw notFound;

  let file = target;
  let stat;
  try {
    stat = await fs.stat(file);
    if (stat.isDirectory()) {
      file = path.join(file, "index.html");
      stat = await fs.stat(file);
    }
    if (!stat.isFile()) throw notFound;
    // Symlinks must not lead out of the public folder either.
    const [realFile, realRoot] = await Promise.all([fs.realpath(file), fs.realpath(PUBLIC_DIR)]);
    if (!realFile.startsWith(realRoot + path.sep)) throw notFound;
  } catch {
    throw notFound;
  }
  res.writeHead(200, {
    "Content-Type": CONTENT_TYPES[path.extname(file).toLowerCase()] ?? "application/octet-stream",
    "Content-Length": stat.size,
    "Cache-Control": "no-cache",
  });
  if (req.method === "HEAD") return void res.end();
  await pipeline(createReadStream(file), res);
}

// ---------------------------------------------------------------- server

let VERSION = "";
let PORT = WANTED_PORT;
let shuttingDown = false;
const shutdownController = new AbortController();

/**
 * Only requests addressed to this server by its own loopback name are answered. That stops other
 * websites from reaching it through DNS rebinding (wrong Host) or cross-site requests (wrong Origin).
 */
function requestAllowed(req, isApi) {
  let hosts = 0;
  let origins = 0;
  for (let i = 0; i < req.rawHeaders.length; i += 2) {
    const name = req.rawHeaders[i].toLowerCase();
    if (name === "host") hosts++;
    else if (name === "origin") origins++;
  }
  if (hosts !== 1 || origins > 1) return false;
  const allowed = [`127.0.0.1:${PORT}`, `localhost:${PORT}`];
  if (PORT === 80) allowed.push("127.0.0.1", "localhost"); // browsers leave out the default port
  const host = String(req.headers.host).toLowerCase();
  if (!allowed.includes(host)) return false;
  // Browsers attach Origin to cross-site requests; anything not from this app is refused.
  const origin = req.headers.origin;
  if (origin !== undefined && !allowed.some((h) => origin.toLowerCase() === `http://${h}`)) return false;
  // Newer browsers also say where a request comes from. Another site may link to the page, nothing more.
  const site = req.headers["sec-fetch-site"];
  if (site !== undefined && site !== "same-origin" && site !== "none") {
    const followedLink =
      !isApi && req.method === "GET" && req.headers["sec-fetch-mode"] === "navigate" && req.headers["sec-fetch-dest"] === "document";
    if (!followedLink) return false;
  }
  return true;
}

async function handle(req, res) {
  baseHeaders(res);
  const controller = new AbortController();
  res.on("close", () => {
    if (!res.writableFinished) controller.abort();
  });
  try {
    const url = req.url ?? "/";
    const q = url.indexOf("?");
    const pathname = q < 0 ? url : url.slice(0, q);
    const isApi = pathname === "/api" || pathname.startsWith("/api/");
    if (!requestAllowed(req, isApi)) {
      throw new HttpError(403, "Forbidden: this server only answers requests made to its own local address.");
    }
    if (shuttingDown) throw shuttingDownError();
    const query = new URLSearchParams(q < 0 ? "" : url.slice(q + 1));
    if (!pathname.startsWith("/")) throw new HttpError(400, "Bad request path.");

    if (isApi) {
      const route = API_ROUTES[pathname];
      if (!route) throw new HttpError(404, "Unknown API endpoint.");
      if (req.method !== route.method) {
        throw new HttpError(405, `Method not allowed; use ${route.method}.`, { Allow: route.method });
      }
      await route.handler(req, res, query, AbortSignal.any([controller.signal, shutdownController.signal]));
    } else {
      await serveStatic(req, res, pathname);
    }
  } catch (err) {
    if (err instanceof ClientAbort || controller.signal.aborted) {
      res.destroy();
    } else if (err instanceof HttpError) {
      await sendError(req, res, err.status, err.message, err.headers);
    } else {
      console.error("Unexpected error:", err);
      await sendError(req, res, 500, "Internal server error.");
    }
  }
}

function removeWorkDirs() {
  for (const dir of activeDirs) {
    try {
      rmSync(dir, { recursive: true, force: true });
    } catch {}
  }
}

async function main() {
  try {
    accessSync(BIN, FS.X_OK);
  } catch {
    console.error(
      `bookconv binary not found at ${BIN}\n` +
        "Extract a Bookconv release and keep the binary beside its web folder, " +
        "or set BOOKCONV_BIN to the path to an existing binary.\n" +
        "In a source checkout, run cargo build --release --locked first.",
    );
    process.exit(1);
  }
  const probe = await execBinary(["--version"], { timeout: STARTUP_PROBE_TIMEOUT_MS });
  if (probe.error) {
    console.error(`Could not run ${BIN} --version: ${probe.error.message}`);
    process.exit(1);
  }
  VERSION = probe.stdout.trim().replace(/^bookconv\s+/, "");

  const activeRequests = new Map();
  const server = http.createServer(
    {
      // Slow or silent clients: headers must arrive promptly, and the whole upload within the request limit.
      headersTimeout: Math.min(HEADERS_TIMEOUT_MS, REQUEST_TIMEOUT_MS),
      requestTimeout: REQUEST_TIMEOUT_MS,
      keepAliveTimeout: 5_000,
      connectionsCheckingInterval: Math.max(100, Math.min(2_000, Math.floor(HEADERS_TIMEOUT_MS / 2))),
    },
    (req, res) => {
      const socket = req.socket;
      activeRequests.set(socket, (activeRequests.get(socket) ?? 0) + 1);
      res.once("close", () => {
        if (!activeRequests.has(socket)) return;
        const remaining = activeRequests.get(socket) - 1;
        activeRequests.set(socket, remaining);
        if (shuttingDown && remaining === 0) socket.end();
      });
      handle(req, res).catch((err) => {
        console.error("Unhandled error:", err);
        res.destroy();
      });
    },
  );
  server.maxConnections = 512;
  server.on("connection", (socket) => {
    activeRequests.set(socket, 0);
    socket.once("close", () => activeRequests.delete(socket));
  });
  server.on("error", (err) => {
    if (err.code === "EADDRINUSE") {
      console.error(
        `Port ${WANTED_PORT} on ${HOST} is already in use (another bookconv web UI may be running). ` +
          "Stop that program, or choose another port, for example: PORT=4174 npm start",
      );
    } else if (err.code === "EACCES") {
      console.error(`Not allowed to listen on port ${WANTED_PORT}. Choose a port above 1023, for example: PORT=4174 npm start`);
    } else {
      console.error(`Server error: ${err.message}`);
    }
    removeWorkDirs();
    process.exit(1);
  });
  server.listen(WANTED_PORT, HOST, () => {
    PORT = server.address().port;
    console.log(`bookconv ${VERSION} web UI: http://${HOST}:${PORT}/`);
  });

  // Stop accepting, let running conversions finish (up to SHUTDOWN_GRACE_MS), remove our temp folders, exit 0.
  const finish = () => {
    shutdownController.abort(); // stops any converter still running
    removeWorkDirs();
    process.exit(0);
  };
  const shutdown = () => {
    if (shuttingDown) return finish(); // a second signal does not wait
    shuttingDown = true;
    server.close(finish); // runs once every connection has ended
    for (const entry of slots.waiting.splice(0)) {
      entry.signal?.removeEventListener("abort", entry.onAbort);
      entry.reject(shuttingDownError());
    }
    setTimeout(finish, SHUTDOWN_GRACE_MS);
    // End connections with no active request, including clients that connected without sending headers.
    for (const [socket, requests] of activeRequests) {
      if (requests === 0) socket.end();
    }
  };
  process.on("SIGINT", shutdown);
  process.on("SIGTERM", shutdown);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  await main();
}
