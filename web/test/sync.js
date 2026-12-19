import { Worker } from "node:worker_threads";
import { createHash } from "node:crypto";
import { solve } from "../public/pow.js";
import { sha256 } from "../public/pow-worker.js";
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, writeFileSync, mkdtempSync, mkdirSync, rmSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createAccount } from "../public/account.js";
import { setupAccount } from "../public/account-ui.js";
import { reconcile, startSync } from "../public/sync.js";
import * as library from "../public/library.js";

const config = { supabaseUrl: "https://example.invalid", supabaseKey: "sb_publishable_test" };
const alice = crypto.randomUUID();
const bob = crypto.randomUUID();
const sample = { name: "A.epub", title: "A", author: "B", format: "epub", blob: new Blob(["book"]) };
const tick = () => new Promise(resolve => setImmediate(resolve));

// Only the requests used by library.js. Start with the two stores from v1.
async function database() {
  const { blob, ...fields } = sample;
  const books = new Map([[1, { id: 1, ...fields, date: 123, size: blob.size }]]);
  const files = new Map([[1, blob]]);
  const stores = { books, files };
  let id = 1;
  function request(result) {
    const req = { result };
    queueMicrotask(() => req.onsuccess?.());
    return req;
  }
  function store(name) {
    const map = stores[name];
    return {
      createIndex() {},
      index: () => ({ getKey: ([owner, remoteId]) => request([...books.values()]
        .find(b => b.owner === owner && b.remoteId === remoteId)?.id) }),
      getAll: () => request([...map.values()]),
      get: key => request(map.get(String(key)) ?? map.get(key)),
      delete: key => map.delete(Array.isArray(key) ? String(key) : key),
      add(value, key) {
        if (name === "books") value = { ...value, id: key = ++id };
        map.set(key, value);
        return request(key);
      },
      put: (value, key) => map.set(key ?? (name === "books" ? value.id : String([value.owner, value.remoteId])), value),
      openCursor() {
        const rows = [...map.values()];
        const req = {};
        function next() {
          const value = rows.shift();
          req.result = value && { value, continue: next, delete: () => map.delete(value.id),
            update: book => map.set(value.id, book) };
          queueMicrotask(() => req.onsuccess());
        }
        next();
        return req;
      },
    };
  }
  const db = {
    createObjectStore(name) {
      assert.ok(!stores[name]);
      stores[name] = new Map();
    },
    transaction() {
      const tx = { objectStore: store };
      setImmediate(() => tx.oncomplete());
      return tx;
    },
  };
  globalThis.indexedDB = {
    open(name, version) {
      assert.equal(version, 2);
      const req = { result: db, transaction: { objectStore: store } };
      queueMicrotask(() => {
        req.onupgradeneeded({ oldVersion: 1 });
        req.onsuccess();
      });
      return req;
    },
  };
  await library.open();
  return { ...library, events: new EventTarget(), close: () => db.onclose() };
}

class ProofWorker extends Worker {
  constructor(url) {
    super(new URL("./worker.mjs", import.meta.url), { workerData: url.href });
    this.on("message", data => this.onmessage({ data }));
    this.on("error", error => this.onerror(error));
  }
}

function supabase() {
  const env = new EventTarget();
  const entries = new Map();
  const rows = new Map();
  const objects = new Map();
  const calls = [];
  let generation = 0;
  env.localStorage = {
    getItem: key => entries.get(key) ?? null,
    setItem: (key, value) => entries.set(key, value),
    removeItem: key => entries.delete(key),
  };
  env.Worker = ProofWorker;
  env.navigator = { onLine: true };
  env.confirm = () => false;
  env.fetch = async (url, options) => {
    const { pathname: path, searchParams } = new URL(url);
    assert.equal(options.headers.get("apikey"), config.supabaseKey);
    const method = options.method || "GET";
    const body = typeof options.body === "string" ? JSON.parse(options.body) : options.body;
    const call = { path, method, searchParams, ...options, body };
    calls.push(call);
    const override = await env.intercept?.(call);
    if (override) return override;
    if (path === "/functions/v1/gate/challenge") {
      assert.equal(method, "POST");
      return Response.json({ challenge: crypto.randomUUID(), bits: 14, expires: Date.now() + 60000 });
    }
    if (path === "/functions/v1/gate/start") {
      assert.equal(method, "POST");
      assert.match(body.nonce, /^\d+$/);
      const digest = createHash("sha256").update(body.challenge + ":" + body.nonce).digest();
      assert.ok(Math.clz32(digest.readUInt32BE()) >= 14);
      return Response.json({});
    }
    if (path === "/auth/v1/logout") return Response.json({});
    if (path === "/auth/v1/verify" || path === "/auth/v1/token") {
      generation++;
      return Response.json({ user: { id: alice, email: "a@example.invalid" }, expires_in: env.expiry ?? 3600,
        access_token: "access" + generation, refresh_token: "refresh" + generation });
    }
    assert.ok(options.headers.get("Authorization")?.startsWith("Bearer access"));
    if (path === "/rest/v1/rpc/library_uploaded") {
      assert.equal(method, "POST");
      assert.ok(objects.has(alice + "/" + body.book));
      rows.get(body.book).uploaded_at = new Date().toISOString();
      return Response.json({});
    }
    if (path === "/rest/v1/rpc/library_usage" || path === "/functions/v1/account/delete") {
      assert.equal(method, "POST");
      assert.deepEqual(body, {});
      if (path.endsWith("/delete")) return Response.json({});
      return Response.json({ books: 12, bytes: 34000000, max_books: 200, max_bytes: 500000000 });
    }
    if (path === "/rest/v1/library_books") {
      if (method === "GET") {
        assert.equal(searchParams.get("user_id"), "eq." + alice);
        return Response.json([...rows.values()].filter(r => r.user_id === alice));
      }
      assert.equal(body.user_id, alice);
      if (!rows.has(body.id) || options.headers.get("Prefer").includes("merge")) rows.set(body.id, { uploaded_at: null, ...body });
      return new Response(null, { status: 201 });
    }
    assert.ok(path.startsWith("/storage/v1/object/"));
    if (method === "DELETE") {
      for (const key of body.prefixes) objects.delete(key);
    } else {
      const key = path.split("/library/")[1];
      assert.ok(key.startsWith(alice + "/"));
      if (method === "GET") return new Response(objects.get(key));
      assert.equal(options.headers.get("x-upsert"), "true");
      objects.set(key, body);
    }
    return Response.json({});
  };
  return Object.assign(env, { calls, rows, objects, entries });
}

async function fixture(t) {
  const env = supabase();
  const db = await database();
  t.after(db.close);
  const account = createAccount(config, env);
  await account.verify("a@example.invalid", "123456");
  return { env, db, account };
}

test("empty configuration bypasses UI, storage and requests", () => {
  assert.equal(setupAccount(), null);
  for (const key of Object.keys(config)) assert.equal(createAccount({ ...config, [key]: "" }, {}), null);
});

test("OTP, restored session, single-flight early refresh, one retry per 401 and local logout", async () => {
  const env = supabase();
  const account = createAccount(config, env);
  const email = "a@example.invalid";
  assert.equal(env.entries.size, 0);
  assert.equal(env.calls.length, 0);
  Object.defineProperty(env.navigator, "platform", { get() { throw new Error("blocked"); } });
  env.navigator.userAgent = "private";
  await account.sendCode(email);
  const { device } = env.calls[0].body;
  assert.match(device.id, /^[a-f0-9]{32}$/);
  assert.match(device.traits, /^[a-f0-9]{64}$/);
  assert.deepEqual([...env.entries.values()], [device.id]);
  assert.deepEqual(env.calls[0].body, { device: { id: device.id, traits: device.traits } });
  assert.deepEqual(env.calls[1].body, { device, email, challenge: env.calls[1].body.challenge,
    nonce: env.calls[1].body.nonce });
  await account.sendCode(email);
  assert.deepEqual(env.calls[2].body, { device });
  env.expiry = 1;
  await account.verify(email, "001234");
  assert.deepEqual(env.calls.at(-1).body, { email, token: "001234", type: "email" });
  const restored = createAccount(config, env);
  assert.equal(restored.user.id, alice);
  env.expiry = 3600;
  const get = () => restored.request("/test");
  env.intercept = ({ path }) => path === "/test" ? Response.json({}) : null;
  await Promise.all([get(), get(), get()]);
  const refreshes = () => env.calls.filter(c => c.path.endsWith("/token"));
  assert.equal(refreshes().length, 1);
  assert.equal(refreshes()[0].body.refresh_token, "refresh1");
  assert.equal(env.calls.at(-1).headers.get("Authorization"), "Bearer access2");
  env.intercept = ({ path, headers }) => path === "/test"
    ? new Response(null, { status: headers.get("Authorization") === "Bearer access2" ? 401 : 200 }) : null;
  await Promise.all([get(), get()]);
  assert.equal(refreshes().length, 2);
  env.intercept = ({ path }) => path === "/test" ? new Response(null, { status: 401 }) : null;
  await assert.rejects(get(), { status: 401 });
  assert.equal(refreshes().length, 3);
  await restored.signOut();
  assert.equal(env.calls.at(-1).path, "/auth/v1/logout");
  assert.equal(env.calls.at(-1).searchParams.get("scope"), "local");
  assert.equal(createAccount(config, env).user, undefined);
});

test("v1 migration keeps bytes, decline is remembered, another owner's books stay untouched", async t => {
  const { account, db, env } = await fixture(t);
  assert.equal(await (await db.get(1)).blob.text(), "book");
  const other = await db.add(sample, bob);
  const before = await db.get(other);
  let prompts = 0;
  env.confirm = text => { prompts++; assert.match(text, /Sync the 1 book saved/); return false; };
  const sync = startSync(account, () => {}, env, db);
  await sync();
  await sync();
  assert.equal(prompts, 1);
  assert.equal(env.objects.size, 0);
  assert.equal((await db.get(1)).owner, undefined);
  await db.clear(alice);
  assert.deepEqual(await db.get(other), before);
  assert.equal((await db.pendingDeletes(bob)).length, 0);
});

test("confirmed uploads persist the UUID before file transfer and retry failed inserts without duplicates", async t => {
  const { account, db, env } = await fixture(t);
  env.confirm = () => true;
  env.navigator.onLine = false;
  const sync = startSync(account, () => {}, env, db);
  await sync();
  const { remoteId, owner } = await db.get(1);
  assert.equal(owner, alice);
  assert.ok(remoteId);
  env.navigator.onLine = true;
  env.intercept = call => call.path.endsWith("library_books") && call.method === "POST"
    ? new Response(null, { status: 500 }) : null;
  await sync();
  assert.equal(env.objects.size, 0);
  assert.equal(env.rows.size, 0);
  assert.ok((await db.get(1)).pending);
  env.intercept = null;
  await sync();
  await sync();
  assert.equal(env.objects.size, 1);
  assert.equal(env.rows.size, 1);
  assert.equal(env.rows.get(remoteId).title, "A");
  const writes = env.calls.filter(c => c.method === "POST").slice(-3);
  assert.deepEqual(writes.map(c => c.path), ["/rest/v1/library_books",
    "/storage/v1/object/library/" + alice + "/" + remoteId, "/rest/v1/rpc/library_uploaded"]);
  assert.equal(writes[0].headers.get("Prefer"), "resolution=ignore-duplicates");
  assert.deepEqual(writes[2].body, { book: remoteId });
  assert.equal((await db.get(1)).pending, false);
});

test("download once, preserve on empty or failed list, remove only explicit matching tombstones", async t => {
  const { account, db, env } = await fixture(t);
  const id = crypto.randomUUID();
  const remote = { id, user_id: alice, name: "A.epub", size: 4, format: "epub", title: "A",
    author: "B", created_at: new Date().toISOString(), deleted_at: null };
  env.rows.set(id, remote);
  env.objects.set(alice + "/" + id, sample.blob);
  await reconcile(account, db);
  assert.equal((await db.list()).length, 1);
  assert.ok(!env.calls.some(c => c.path.startsWith("/storage/")));
  remote.uploaded_at = new Date().toISOString();
  await reconcile(account, db);
  await reconcile(account, db);
  assert.equal((await db.list()).length, 2);
  assert.equal(await (await db.get(2)).blob.text(), "book");
  env.rows.clear();
  await reconcile(account, db);
  env.intercept = () => new Response(null, { status: 500 });
  await assert.rejects(reconcile(account, db));
  assert.equal((await db.get(2)).remoteId, id);
  env.intercept = null;
  env.rows.set(id, { ...remote, deleted_at: new Date().toISOString() });
  await reconcile(account, db);
  assert.equal(await db.get(2), undefined);
  assert.ok(await db.get(1));
});

test("offline delete survives restart and retries tombstone before object removal", async t => {
  const { account, db, env } = await fixture(t);
  const id = await db.add(sample, alice);
  await reconcile(account, db);
  const { remoteId } = await db.get(id);
  env.navigator.onLine = false;
  await db.remove(id, alice);
  assert.equal((await db.pendingDeletes(alice)).length, 1);
  const restored = createAccount(config, env);
  const sync = startSync(restored, () => {}, env, db);
  await sync();
  assert.ok(!env.rows.get(remoteId).deleted_at);
  env.navigator.onLine = true;
  env.intercept = ({ method }) => method === "DELETE" ? new Response(null, { status: 500 }) : null;
  await sync();
  assert.ok(env.rows.get(remoteId).deleted_at);
  assert.equal(env.objects.size, 1);
  assert.equal((await db.pendingDeletes(alice)).length, 1);
  env.intercept = null;
  env.dispatchEvent(new Event("online"));
  for (let i = 0; i < 20 && (await db.pendingDeletes(alice)).length; i++) await tick();
  assert.equal((await db.pendingDeletes(alice)).length, 0);
  await sync();
  assert.equal(env.objects.size, 0);
  assert.equal(await db.get(id), undefined);
});

test("Web Locks serialize tabs and sign-out aborts an in-flight list, retaining local copies", async t => {
  const { account, db, env } = await fixture(t);
  const id = await db.add(sample, alice);
  await reconcile(account, db);
  const other = await db.add(sample, bob);
  let queue = Promise.resolve();
  let locks = 0;
  env.navigator.locks = { request(name, options, fn) {
    assert.equal(name, "pagemink-sync");
    locks++;
    queue = queue.then(fn);
    return queue;
  } };
  const started = Promise.withResolvers();
  let reads = 0;
  env.intercept = ({ signal, method }) => {
    if (method !== "GET") return;
    reads++;
    started.resolve(signal);
    return new Promise((_, reject) => signal.addEventListener("abort", () => reject(signal.reason)));
  };
  startSync(account, () => {}, env, db);
  const signal = await started.promise;
  startSync(account, () => {}, env, db);
  await tick();
  assert.equal(locks, 2);
  assert.equal(reads, 1);
  await account.signOut();
  assert.ok(signal.aborted);
  assert.ok(await db.get(id));
  const unsent = await db.add(sample, alice);
  await db.forget(alice);
  assert.ok(await db.get(unsent));
  assert.equal(await db.get(id), undefined);
  assert.ok(await db.get(other));
  assert.ok(await db.get(1));
  assert.equal((await db.pendingDeletes(alice)).length, 0);
});

test("configure validates before writing and replaces the CSP origin", t => {
  const dir = mkdtempSync(join(tmpdir(), "pagemink-config-"));
  t.after(() => rmSync(dir, { recursive: true }));
  mkdirSync(join(dir, "public"));
  for (const file of ["configure.mjs", "public/index.html", "public/config.js"]) {
    writeFileSync(join(dir, file), readFileSync(new URL("../" + file, import.meta.url)));
  }
  const run = (url, key) => spawnSync(process.execPath, [join(dir, "configure.mjs"), url, key]).status;
  const jwt = role => "header." + Buffer.from(JSON.stringify({ role })).toString("base64url") + ".sig";
  const read = file => readFileSync(join(dir, "public", file), "utf8");
  const before = read("index.html");
  for (const url of ["http://a.invalid", "https://a.invalid/path", "https://user@a.invalid", "https://a.invalid;test", "bad"]) {
    assert.notEqual(run(url, config.supabaseKey), 0);
  }
  for (const key of ["", "sb_secret_abc", jwt("service_role"), "malformed"]) {
    assert.notEqual(run(config.supabaseUrl, key), 0);
  }
  assert.equal(read("index.html"), before);
  assert.equal(run(config.supabaseUrl, jwt("anon")), 0);
  assert.ok(read("index.html").includes(config.supabaseUrl));
  assert.equal(run("https://new.invalid/", config.supabaseKey), 0);
  assert.ok(!read("index.html").includes(config.supabaseUrl));
  assert.ok(read("index.html").includes("connect-src 'self' https://new.invalid\""));
  assert.ok(read("config.js").includes(config.supabaseKey));
});

test("fallback lock excludes another tab and recovers from a stale holder", async t => {
  const { db } = await fixture(t);
  assert.equal(await db.syncLease("first"), true);
  assert.equal(await db.syncLease("second"), false);
  await db.syncLease("second", true);
  assert.equal(await db.syncLease("second"), false);
  const later = Date.now() + 61000;
  t.mock.method(Date, "now", () => later);
  assert.equal(await db.syncLease("second"), true);
  await db.syncLease("first", true);
  assert.equal(await db.syncLease("first"), false);
});

test("quota errors keep the book pending until the next Library sync", async t => {
  const { account, env, db } = await fixture(t);
  const id = await db.add(sample, alice);
  env.intercept = ({ path }) => path.startsWith("/storage/")
    ? Response.json({ code: "StorageQuotaExceeded" }, { status: 400 }) : null;
  const states = [];
  const sync = startSync(account, state => states.push(state), env, db);
  await sync();
  assert.match(states.at(-1), /Storage full/);
  assert.ok((await db.get(id)).pending);
  env.intercept = null;
  await sync();
  assert.match(states.at(-1), /Synced at/);
  assert.equal((await db.get(id)).pending, false);
});

test("a late refresh response cannot restore a signed-out session", async () => {
  const env = supabase();
  env.expiry = 1;
  const account = createAccount(config, env);
  await account.verify("a@example.invalid", "000001");
  const resume = Promise.withResolvers();
  env.intercept = ({ path }) => path.endsWith("/token") ? resume.promise : null;
  const read = account.request("/test");
  await account.signOut();
  resume.resolve();
  await assert.rejects(read, { name: "AbortError" });
  assert.equal(createAccount(config, env).user, undefined);
  assert.ok(!env.calls.some(call => call.path === "/test"));
});

test("a lost insert response resumes with file upload", async t => {
  const { account, env, db } = await fixture(t);
  const id = await db.add(sample, alice);
  env.intercept = ({ path, method, body }) => {
    if (path.endsWith("library_books") && method === "POST") {
      env.rows.set(body.id, { uploaded_at: null, ...body });
      throw new TypeError("Connection lost");
    }
  };
  await assert.rejects(reconcile(account, db));
  assert.ok((await db.get(id)).pending);
  await reconcile(account, db);
  assert.equal(env.calls.filter(c => c.path.startsWith("/storage/")).length, 1);
  assert.equal((await db.get(id)).pending, false);
});

test("SHA-256 known vectors and padding boundaries", () => {
  const hex = words => Array.from(words, w => w.toString(16).padStart(8, "0")).join("");
  assert.equal(hex(sha256("")()), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
  assert.equal(hex(sha256("abc")()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
  for (const size of [54, 55, 56, 63, 64, 120, 255]) {
    const prefix = "a".repeat(size);
    const hash = sha256(prefix);
    for (const nonce of ["0", "12", "12345678", "1"]) {
      assert.equal(hex(hash(nonce)), createHash("sha256").update(prefix + nonce).digest("hex"));
    }
  }
});

test("proof worker handles UTF-8, refuses excessive difficulty and stops on abort", async () => {
  const challenge = "夏".repeat(40);
  const controller = new AbortController();
  const run = bits => solve(challenge, bits, controller.signal, ProofWorker);
  await assert.rejects(run(25), /Invalid challenge/);
  const nonce = await run(14);
  const digest = createHash("sha256").update(challenge + ":" + nonce).digest();
  assert.ok(Math.clz32(digest.readUInt32BE()) >= 14);
  const pending = run(24);
  controller.abort();
  await assert.rejects(pending, { name: "AbortError" });
  await assert.rejects(run(14), { name: "AbortError" });
});

test("expired proof gets one new challenge, throttling passes through without retry", async () => {
  const env = supabase();
  const account = createAccount(config, env);
  const send = () => account.sendCode("a@example.invalid");
  let starts = 0;
  env.intercept = ({ path }) => path.endsWith("/start") && ++starts !== 2
    ? Response.json({ error: "challenge" }, { status: 409 }) : null;
  await send();
  assert.equal(starts, 2);
  assert.notEqual(env.calls[1].body.challenge, env.calls[3].body.challenge);
  await assert.rejects(send(), { status: 409 });
  assert.equal(starts, 4);
  for (const [status, code] of [[429, "slow_down"], [503, "busy"]]) {
    const before = env.calls.length;
    env.intercept = () => Response.json({ error: code, retry: 90 }, { status });
    await assert.rejects(send(), { status, code, retry: 90 });
    assert.equal(env.calls.length, before + 1);
  }
});

test("a crash after storage retries the file, a lost completion response skips it", async t => {
  const { account, env, db } = await fixture(t);
  const id = await db.add(sample, alice);
  const { remoteId } = await db.get(id);
  env.intercept = ({ path }) => {
    if (path.endsWith("/library_uploaded")) throw new Error("offline");
  };
  await assert.rejects(reconcile(account, db), /offline/);
  assert.equal(env.rows.get(remoteId).uploaded_at, null);
  assert.ok((await db.get(id)).pending);
  env.intercept = null;
  await assert.rejects(reconcile(account, { ...db, uploaded() { throw new Error("crash"); } }), /crash/);
  assert.ok(env.rows.get(remoteId).uploaded_at);
  assert.ok((await db.get(id)).pending);
  await reconcile(account, db);
  assert.equal(env.calls.filter(c => c.path.startsWith("/storage/")).length, 2);
  assert.equal((await db.get(id)).pending, false);
});

for (const [message, expected] of [
  ["library_full", "Your library is full. Delete some books to make room."],
  ["too_many_uploads", "Too many uploads. Sync continues later."],
]) {
  test(message + " keeps uploads pending while deletes and downloads continue", async t => {
    const { account, env, db } = await fixture(t);
    await db.remove(await db.add(sample, alice), alice);
    const local = await db.add(sample, alice);
    const id = crypto.randomUUID();
    env.rows.set(id, { id, user_id: alice, size: 4, uploaded_at: new Date().toISOString() });
    env.objects.set(alice + "/" + id, sample.blob);
    env.intercept = ({ path, method, body }) =>
      path.endsWith("library_books") && method === "POST" && !body.deleted_at
        ? Response.json({ code: "P0001", message }, { status: 400 }) : null;
    let status;
    const sync = startSync(account, text => { status = text; }, env, db);
    await sync();
    assert.equal(status, expected);
    assert.ok((await db.get(local)).pending);
    assert.equal((await db.pendingDeletes(alice)).length, 0);
    assert.ok((await db.list()).some(book => book.remoteId === id));
    assert.equal(env.objects.size, 1);
    env.intercept = null;
    await sync();
    assert.equal((await db.get(local)).pending, false);
  });
}

test("usage and account deletion keep local files and release only this owner", async t => {
  const { account, env, db } = await fixture(t);
  assert.equal((await account.usage()).books, 12);
  const saved = await db.add(sample, alice);
  await reconcile(account, db);
  const pending = await db.add(sample, alice);
  const other = await db.add(sample, bob);
  await db.remove(await db.add(sample, alice), alice);
  env.intercept = () => new Response(null, { status: 500 });
  await assert.rejects(account.deleteAccount(), { status: 500 });
  assert.equal(account.user.id, alice);
  env.intercept = null;
  const signal = account.signal;
  await account.deleteAccount();
  await db.release(alice);
  assert.ok(signal.aborted);
  assert.equal(createAccount(config, env).user, undefined);
  assert.equal((await db.pendingDeletes(alice)).length, 0);
  for (const id of [saved, pending]) {
    const book = await db.get(id);
    assert.equal(await book.blob.text(), "book");
    assert.equal(book.owner, undefined);
    assert.equal(book.remoteId, undefined);
    assert.equal(book.pending, undefined);
  }
  assert.equal((await db.get(other)).owner, bob);
});
