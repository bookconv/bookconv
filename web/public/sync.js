import * as library from "./library.js";

const table = "/rest/v1/library_books";
const storage = "/storage/v1/object";
const limit = 50 * 1024 ** 2;

function row(book) {
  const { remoteId, owner, name, title, author, format, size, date } = book;
  return { id: remoteId, user_id: owner, name, title, author, format, size,
    created_at: new Date(date).toISOString() };
}

function writeRow(data, resolution) {
  return { method: "POST", headers: { "Content-Type": "application/json",
    Prefer: "resolution=" + resolution + "-duplicates" }, body: JSON.stringify(data) };
}

async function remoteBooks(request, owner) {
  const result = new Map();
  // Keyset pagination also works with a project-specific PostgREST row cap.
  let after = "";
  while (true) {
    const response = await request(table + "?user_id=eq." + owner + "&order=id.asc&limit=500" + after);
    const page = await response.json();
    if (!Array.isArray(page)) throw new Error("Invalid list");
    if (!page.length) return result;
    for (const book of page) {
      if (book.user_id !== owner || !/^[a-f0-9-]{36}$/i.test(book.id) || result.has(book.id)) {
        throw new Error("Invalid book");
      }
      result.set(book.id, book);
    }
    after = "&id=gt." + page.at(-1).id;
    if (page.length < 500 && !response.headers.has("content-range")) return result;
  }
}

export async function reconcile(account, db = library, signal = account.signal) {
  const owner = account.user.id;
  function request(path, options) {
    signal.throwIfAborted();
    return account.request(path, { ...options, signal });
  }

  const removed = new Set();
  for (const book of await db.pendingDeletes(owner)) {
    if (book.owner !== owner) continue;
    // Even a file whose insert response was lost gets a durable tombstone.
    if (book.size <= limit) {
      await request(table, writeRow({ ...row(book), deleted_at: new Date().toISOString() }, "merge"));
      await request(storage + "/library", {
        method: "DELETE", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ prefixes: [owner + "/" + book.remoteId] }),
      });
    }
    removed.add(book.remoteId);
    await db.finishDelete(book, signal);
  }

  const remote = await remoteBooks(request, owner);
  signal.throwIfAborted();
  const local = new Map((await db.list()).filter(book => book.owner === owner)
    .map(book => [book.remoteId, book]));
  const tombstones = new Set();
  for (const [id, book] of remote) {
    if (book.deleted_at && Number.isFinite(Date.parse(book.deleted_at)) && local.has(id)) tombstones.add(id);
  }
  if (tombstones.size) await db.forget(owner, tombstones, signal);

  let quota;
  let tooLarge = false;
  for (const [id, book] of local) {
    if (!book.pending || tombstones.has(id)) continue;
    if (book.size > limit) {
      tooLarge = true;
      continue;
    }
    // A quota rejection blocks new reservations, not files with an existing row.
    if (quota && !remote.has(id)) continue;
    if (!remote.get(id)?.uploaded_at) {
      const file = await db.get(book.id);
      if (file?.owner !== owner || file.remoteId !== id) continue;
      if (!remote.has(id)) {
        try {
          await request(table, writeRow(row(book), "ignore"));
        } catch (error) {
          if (error.status !== 400) throw error;
          if (error.code === "library_full") quota = "Your library is full. Delete some books to make room.";
          else if (error.code === "too_many_uploads") quota = "Too many uploads. Sync continues later.";
          else throw error;
          continue;
        }
      }
      await request(storage + "/library/" + owner + "/" + id, {
        method: "POST", headers: { "x-upsert": "true", "Content-Type": "application/octet-stream" },
        body: file.blob,
      });
      await request("/rest/v1/rpc/library_uploaded", {
        method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ book: id }),
      });
    }
    await db.uploaded(book, signal);
  }

  for (const [id, book] of remote) {
    if (!book.uploaded_at || book.deleted_at || local.has(id) || removed.has(id)) continue;
    const response = await request(storage + "/authenticated/library/" + owner + "/" + id);
    const blob = await response.blob();
    if (blob.size !== book.size) throw new Error("Incomplete book");
    const { name, title, author, format, size, created_at } = book;
    await db.downloaded({ owner, remoteId: id, name, title, author, format, size,
      date: Date.parse(created_at) }, blob, signal);
  }
  return quota || (tooLarge && "Books over 50 MB stay in this browser.");
}

async function fallbackLock(db, signal, pass) {
  const holder = crypto.randomUUID();
  while (!await db.syncLease(holder)) {
    signal.throwIfAborted();
    await new Promise(resolve => setTimeout(resolve, 500));
  }
  const lease = new AbortController();
  const abort = () => lease.abort();
  signal.addEventListener("abort", abort, { once: true });
  const timer = setInterval(async () => {
    try {
      if (!await db.syncLease(holder)) abort();
    } catch { abort(); }
  }, 15000);
  try {
    signal.throwIfAborted();
    await pass(lease.signal);
  } finally {
    clearInterval(timer);
    signal.removeEventListener("abort", abort);
    await db.syncLease(holder, true);
  }
}

export function startSync(account, status, env = globalThis, db = library) {
  let running;
  let again = false;

  async function pass(signal) {
    signal.throwIfAborted();
    const owner = account.user.id;
    const consent = "bookconv-asked:" + owner;
    if (env.localStorage.getItem(consent) !== account.login) {
      const books = (await db.list()).filter(book => !book.owner);
      signal.throwIfAborted();
      if (books.length && env.confirm(`Sync the ${books.length} ${books.length === 1 ? "book" : "books"} saved in this browser?`)) {
        await db.claim(new Set(books.map(book => book.id)), owner, signal);
      }
      signal.throwIfAborted();
      env.localStorage.setItem(consent, account.login);
    }
    if (env.navigator.onLine === false) return status("Offline");
    status("Syncing…");
    const warning = await reconcile(account, db, signal);
    signal.throwIfAborted();
    status(warning ||
      "Synced at " + new Date().toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }));
  }

  async function run() {
    do {
      again = false;
      if (!account.user) return;
      const { signal } = account;
      try {
        const locks = env.navigator.locks;
        if (locks) await locks.request("bookconv-sync", { signal }, () => pass(signal));
        else await fallbackLock(db, signal, pass);
      } catch (error) {
        if (signal.aborted) continue;
        const full = error.name === "QuotaExceededError" || [413, 507].includes(error.status);
        status(env.navigator.onLine === false ? "Offline" :
          full ? "Storage full. Free up space and try again." : "Could not sync. Try again.");
      }
    } while (again);
  }

  function sync() {
    if (running) again = true;
    else if (account.user) running = run().finally(() => { running = null; });
    return running;
  }
  account.events.addEventListener("change", sync);
  db.events.addEventListener("edit", sync);
  env.addEventListener("online", sync);
  env.addEventListener("offline", () => { if (account.user) status("Offline"); });
  sync();
  return sync;
}
