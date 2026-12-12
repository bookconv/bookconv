// Shared helpers for the server tests (not a test file itself).
import assert from "node:assert/strict";
import { execFile, spawn } from "node:child_process";
import fs from "node:fs/promises";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

export const run = promisify(execFile);
const HERE = path.dirname(fileURLToPath(import.meta.url));
export const WEB = path.resolve(HERE, "..");
export const REPO = path.resolve(WEB, "..");
export const SERVER = path.join(WEB, "server.mjs");
export const BIN = path.join(REPO, "target", "release", "bookconv");
export const BOOKS = path.join(REPO, "corpus", "books");
export const KINDLE_SAMPLES = path.join(REPO, "target", "libmobi-reference", "tests", "samples");

export const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGMAAQAABQABDQottAAAAABJRU5ErkJggg==",
  "base64",
);

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Start server.mjs on a free port with a private TMPDIR. */
export async function startServer(extraEnv = {}) {
  const tmp = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(), "bookconv-webtest-")));
  const child = spawn(process.execPath, [SERVER], {
    cwd: WEB,
    env: { PATH: process.env.PATH, PORT: "0", TMPDIR: tmp, ...extraEnv },
    stdio: ["ignore", "pipe", "pipe"],
  });
  const state = { log: "" };
  const exited = new Promise((resolve) => child.once("exit", (code, signal) => resolve({ code, signal })));
  const port = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("server did not start:\n" + state.log)), 15000);
    const onData = (chunk) => {
      state.log += chunk;
      const m = /http:\/\/127\.0\.0\.1:(\d+)\//.exec(state.log);
      if (m) {
        clearTimeout(timer);
        resolve(Number(m[1]));
      }
    };
    child.stdout.on("data", onData);
    child.stderr.on("data", onData);
    child.once("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`server exited with ${code}:\n${state.log}`));
    });
  });
  const base = `http://127.0.0.1:${port}`;
  return {
    base,
    port,
    tmp,
    child,
    exited,
    get log() {
      return state.log;
    },
    async leftovers() {
      // Removal runs just after the response is sent, so allow it a moment.
      let names = [];
      for (let i = 0; i < 100; i++) {
        names = await fs.readdir(tmp);
        if (names.length === 0) break;
        await sleep(30);
      }
      return names;
    },
    async stop() {
      if (child.exitCode === null && child.signalCode === null) child.kill("SIGTERM");
      const result = await exited;
      await fs.rm(tmp, { recursive: true, force: true });
      return result;
    },
  };
}

export function api(srv, endpoint, params, body, init = {}) {
  const qs = new URLSearchParams(params).toString();
  return fetch(`${srv.base}/api/${endpoint}?${qs}`, {
    method: "POST",
    headers: { "Content-Type": "application/octet-stream" },
    body,
    ...init,
  });
}

/** Raw request: lets us send paths and headers that fetch would normalise. */
export function raw(srv, { method = "GET", path: p = "/", headers, body } = {}) {
  headers = { ...headers };
  if (!Object.keys(headers).some((key) => key.toLowerCase() === "host")) {
    headers.Host = `127.0.0.1:${srv.port}`;
  }
  if (body !== undefined && !Object.keys(headers).some((key) => /^(content-length|transfer-encoding)$/i.test(key))) {
    headers["Content-Length"] = Buffer.byteLength(body);
  }
  return new Promise((resolve, reject) => {
    const req = http.request({ host: "127.0.0.1", port: srv.port, method, path: p, headers, setHost: false }, (res) => {
      const chunks = [];
      res.on("data", (c) => chunks.push(c));
      res.on("end", () =>
        resolve({ status: res.statusCode, headers: res.headers, rawHeaders: res.rawHeaders, body: Buffer.concat(chunks) }),
      );
    });
    req.on("error", reject);
    req.end(body);
  });
}

/**
 * Write bytes straight to a socket and collect whatever comes back until the server closes the
 * connection or `waitMs` passes. Returns { text, closed, ms }.
 */
export function socketExchange(port, data, { waitMs = 5000, end = false } = {}) {
  return new Promise((resolve, reject) => {
    const started = Date.now();
    const chunks = [];
    const socket = net.connect({ host: "127.0.0.1", port });
    const done = (closed) => {
      clearTimeout(timer);
      socket.destroy();
      resolve({ text: Buffer.concat(chunks).toString("latin1"), closed, ms: Date.now() - started });
    };
    const timer = setTimeout(() => done(false), waitMs);
    socket.on("connect", () => {
      if (data) socket.write(data);
      if (end) socket.end();
    });
    socket.on("data", (c) => chunks.push(c));
    socket.on("close", () => done(true));
    socket.on("error", (err) => (err.code === "ECONNRESET" ? done(true) : reject(err)));
  });
}

export async function expectError(res, status) {
  const text = await res.text();
  assert.equal(res.status, status, text);
  assert.match(res.headers.get("content-type"), /^application\/json/);
  const json = JSON.parse(text);
  assert.equal(typeof json.error, "string");
  assert.ok(json.error.length > 0);
  assert.deepEqual(Object.keys(json), ["error"]);
  return json.error;
}

export function assertNoTempPath(message, srv) {
  assert.ok(!message.includes(srv.tmp), message);
  assert.ok(!message.includes(os.tmpdir()), message);
  assert.ok(!message.includes(os.homedir()), message);
  assert.doesNotMatch(message, /bookconv-web-|bookconv-\d+-\d+|\/var\/folders|\/tmp\/|\/private\//);
}

export const field = (info, label) => info.fields.find((f) => f.label === label)?.value;

/** Write a response body to disk and list the archive with `unzip`. */
export async function unzip(buf, scratch, name) {
  const file = path.join(scratch, name);
  await fs.writeFile(file, buf);
  const tested = await run("unzip", ["-t", file]);
  assert.match(tested.stdout, /No errors detected/);
  const listed = await run("unzip", ["-Z1", file]);
  return { file, names: listed.stdout.trim().split("\n") };
}

/**
 * A stand-in for the bookconv binary: answers --version, appends "start <input name>" and
 * "end <input name>" to `log`, sleeps `seconds`, and for `convert` writes a small output file.
 */
export async function fakeBinary(dir, { seconds = 0, name = "fake-bookconv" } = {}) {
  const file = path.join(dir, name);
  const log = path.join(dir, `${name}.log`);
  await fs.writeFile(log, "");
  await fs.writeFile(
    file,
    `#!/bin/sh
if [ "$1" = "--version" ]; then echo "bookconv 9.9.9"; exit 0; fi
echo "start \${2##*/}" >> '${log}'
sleep ${seconds}
if [ "$1" = "convert" ]; then
  echo "# converted" > "$3"
  echo "$2 -> $3  (1 chapters, 0 images, 1ms)"
fi
echo "end \${2##*/}" >> '${log}'
`,
    { mode: 0o755 },
  );
  return { file, log, lines: async () => (await fs.readFile(log, "utf8")).split("\n").filter(Boolean) };
}
