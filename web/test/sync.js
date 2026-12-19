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
    if (path === "/auth/v1/otp" || path === "/auth/v1/logout") return Response.json({});
    if (path === "/auth/v1/verify" || path === "/auth/v1/token") {
      generation++;
      return Response.json({ user: { id: alice, email: "a@example.invalid" }, expires_in: env.expiry ?? 3600,
        access_token: "access" + generation, refresh_token: "refresh" + generation });
    }
    assert.ok(options.headers.get("Authorization")?.startsWith("Bearer access"));
    if (path === "/rest/v1/library_books") {
      if (method === "GET") {
        assert.equal(searchParams.get("user_id"), "eq." + alice);
        return Response.json([...rows.values()].filter(r => r.user_id === alice));
      }
      assert.equal(body.user_id, alice);
      if (!rows.has(body.id) || options.headers.get("Prefer").includes("merge")) rows.set(body.id, body);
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
  return Object.assign(env, { calls, rows, objects });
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
  await account.sendCode(email);
  env.expiry = 1;
  await account.verify(email, "001234");
  assert.deepEqual(env.calls[0].body, { email });
  assert.deepEqual(env.calls[1].body, { email, token: "001234", type: "email" });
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
  assert.ok(env.objects.has(alice + "/" + remoteId));
  assert.equal(env.rows.size, 0);
  assert.ok(env.calls.at(-2).path.endsWith("/" + remoteId));
  env.intercept = null;
  await sync();
  await sync();
  assert.equal(env.objects.size, 1);
  assert.equal(env.rows.size, 1);
  assert.equal(env.rows.get(remoteId).title, "A");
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

test("a lost insert response is reconciled without another upload", async t => {
  const { account, env, db } = await fixture(t);
  const id = await db.add(sample, alice);
  env.intercept = ({ path, method, body }) => {
    if (path.endsWith("library_books") && method === "POST") {
      env.rows.set(body.id, body);
      throw new TypeError("Connection lost");
    }
  };
  await assert.rejects(reconcile(account, db));
  assert.ok((await db.get(id)).pending);
  await reconcile(account, db);
  assert.equal(env.calls.filter(c => c.path.startsWith("/storage/")).length, 1);
  assert.equal((await db.get(id)).pending, false);
});
