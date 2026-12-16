// Keep the index small. Reading or searching the list never loads book data.
export const events = new EventTarget();
let connection;

export function open() {
  if (!connection) {
    connection = new Promise((resolve, reject) => {
      const request = indexedDB.open("bookconv-library", 1);
      request.onupgradeneeded = () => {
        request.result.createObjectStore("books", { keyPath: "id", autoIncrement: true });
        request.result.createObjectStore("files");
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

async function transaction(write, run) {
  const db = await open();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(["books", "files"], write ? "readwrite" : "readonly");
    tx.onabort = () => reject(tx.error);
    const result = run(tx.objectStore("books"), tx.objectStore("files"));
    tx.oncomplete = () => {
      if (write) events.dispatchEvent(new Event("change"));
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

export function add({ name, title, author, format, blob }) {
  return transaction(true, (books, files) => {
    const book = books.add({ name, title, author, format, size: blob.size, date: Date.now() });
    book.onsuccess = () => files.add(blob, book.result);
    return () => book.result;
  });
}

export function remove(id) {
  return transaction(true, (books, files) => {
    books.delete(id);
    files.delete(id);
  });
}

export function clear() {
  return transaction(true, (books, files) => {
    books.clear();
    files.clear();
  });
}

export async function usage(books = list()) {
  return (await books).reduce((bytes, book) => bytes + book.size, 0);
}
