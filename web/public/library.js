// Keep the index small. Reading or searching the list never loads book data.
export const events = new EventTarget();
let connection;

export function open() {
  if (!connection) {
    connection = new Promise((resolve, reject) => {
      const request = indexedDB.open("bookconv-library", 2);
      request.onupgradeneeded = event => {
        const db = request.result;
        if (event.oldVersion < 1) {
          db.createObjectStore("books", { keyPath: "id", autoIncrement: true });
          db.createObjectStore("files");
        }
        // Version 1 records have no owner and are omitted from this compound index.
        request.transaction.objectStore("books").createIndex("remote", ["owner", "remoteId"], { unique: true });
        db.createObjectStore("locks");
        db.createObjectStore("deletions", { keyPath: ["owner", "remoteId"] });
      };
      request.onerror = () => reject(request.error);
      request.onsuccess = () => {
        const db = request.result;
        db.onversionchange = () => {
          db.close();
          connection = null;
        };
        db.onclose = () => { connection = null; };
        resolve(db);
      };
    }).catch(error => {
      connection = null;
      throw error;
    });
  }
  return connection;
}

async function transaction(write, run, signal) {
  const db = await open();
  return new Promise((resolve, reject) => {
    signal?.throwIfAborted();
    const tx = db.transaction(["books", "files", "deletions"], write ? "readwrite" : "readonly");
    const abort = () => tx.abort();
    signal?.addEventListener("abort", abort, { once: true });
    tx.onabort = () => {
      signal?.removeEventListener("abort", abort);
      reject(tx.error || signal?.reason);
    };
    const result = run(tx.objectStore("books"), tx.objectStore("files"), tx.objectStore("deletions"));
    tx.oncomplete = () => {
      signal?.removeEventListener("abort", abort);
      if (write) events.dispatchEvent(new Event("change"));
      if (write === "edit") events.dispatchEvent(new Event("edit"));
      resolve(result?.());
    };
  });
}

export function list() {
  return transaction(false, books => {
    const items = books.getAll();
    return () => items.result.reverse();
  });
}

export function get(id) {
  return transaction(false, (books, files) => {
    const book = books.get(id);
    const file = files.get(id);
    return () => book.result && { ...book.result, blob: file.result };
  });
}

function identity(owner) {
  return owner ? { owner, remoteId: crypto.randomUUID(), pending: true } : {};
}

function insert(books, files, metadata, blob) {
  const book = books.add(metadata);
  book.onsuccess = () => files.add(blob, book.result);
  return () => book.result;
}

export function add({ name, title, author, format, blob }, owner) {
  return transaction("edit", (books, files) => insert(books, files,
    { name, title, author, format, size: blob.size, date: Date.now(), ...identity(owner) }, blob));
}

// Recheck ownership inside the write transaction, including for a stale tab.
function changeBooks(write, match, change, signal) {
  return transaction(write, (books, files, deletions) => {
    const request = books.openCursor();
    request.onsuccess = () => {
      const cursor = request.result;
      if (!cursor) return;
      const book = cursor.value;
      if (match(book)) {
        const next = change(book, deletions);
        if (next) cursor.update(next);
        else {
          cursor.delete();
          files.delete(book.id);
        }
      }
      cursor.continue();
    };
  }, signal);
}

export function claim(ids, owner, signal) {
  return changeBooks(true, book => !book.owner && ids.has(book.id),
    book => ({ ...book, ...identity(owner) }), signal);
}

export function release(owner) {
  return transaction(true, (books, files, deletions) => {
    const saved = books.getAll();
    saved.onsuccess = () => {
      for (const { owner: user, remoteId, pending, ...book } of saved.result) {
        if (user === owner) books.put(book);
      }
    };
    const queued = deletions.getAll();
    queued.onsuccess = () => {
      for (const book of queued.result) {
        if (book.owner === owner) deletions.delete([owner, book.remoteId]);
      }
    };
  });
}

export function remove(id, owner) {
  return changeBooks("edit", book => (id == null || book.id === id) &&
    (!owner || !book.owner || book.owner === owner), (book, deletions) => {
    if (owner && book.owner === owner) deletions.put(book);
  });
}

export function clear(owner) {
  return remove(null, owner);
}

// Local-only removal on explicit sign-out or receipt of a server tombstone.
export function forget(owner, remoteIds, signal) {
  return changeBooks(true, book => book.owner === owner && (remoteIds ? remoteIds.has(book.remoteId) : !book.pending),
    () => null, signal);
}

export function pendingDeletes(owner) {
  return transaction(false, (books, files, deletions) => {
    const items = deletions.getAll();
    return () => items.result.filter(book => book.owner === owner);
  });
}

export function finishDelete({ owner, remoteId }, signal) {
  return transaction(true, (books, files, deletions) => {
    deletions.delete([owner, remoteId]);
  }, signal);
}

export function downloaded(book, blob, signal) {
  return transaction(true, (books, files, deletions) => {
    const key = [book.owner, book.remoteId];
    const queued = deletions.get(key);
    const existing = books.index("remote").getKey(key);
    existing.onsuccess = () => {
      if (!queued.result && !existing.result) insert(books, files, book, blob);
    };
  }, signal);
}

export function uploaded({ id, owner, remoteId }, signal) {
  return transaction(true, books => {
    const request = books.get(id);
    request.onsuccess = () => {
      const book = request.result;
      if (book?.owner === owner && book.remoteId === remoteId) books.put({ ...book, pending: false });
    };
  }, signal);
}

export async function usage(books = list()) {
  return (await books).reduce((bytes, book) => bytes + book.size, 0);
}

// Browsers without Web Locks can still serialize tabs with an atomic IDB
// read-modify-write. Expiry lets another tab recover after a crash.
export async function syncLease(holder, release = false) {
  const db = await open();
  return new Promise((resolve, reject) => {
    const tx = db.transaction("locks", "readwrite");
    const locks = tx.objectStore("locks");
    const request = locks.get("sync");
    let acquired = false;
    request.onsuccess = () => {
      const current = request.result;
      if (release) {
        if (current?.holder === holder) locks.delete("sync");
      } else if (!current || current.holder === holder || current.expires < Date.now()) {
        locks.put({ holder, expires: Date.now() + 60000 }, "sync");
        acquired = true;
      }
    };
    tx.oncomplete = () => resolve(acquired);
    tx.onabort = () => reject(tx.error);
  });
}
