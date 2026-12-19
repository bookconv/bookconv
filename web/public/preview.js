// Only read pagemink's own output archives. Never unpack resources or mount book markup.
const LIMIT = 4 * 1024 * 1024;
const decoder = new TextDecoder();

async function view(blob, start, length) {
  return new DataView(await blob.slice(start, start + length).arrayBuffer());
}

// Both writers emit plain ZIPs without archive comments. Look up individual members
// so a book with hundreds of illustrations doesn't require another full copy.
async function directory(blob) {
  const end = await view(blob, blob.size - 22, 22);
  if (end.getUint32(0, true) !== 0x06054b50) throw Error("Unexpected archive");
  const size = end.getUint32(12, true);
  if (size > 2 * LIMIT) throw Error("Large directory");
  const index = await view(blob, end.getUint32(16, true), size);
  const entries = new Map();
  for (let i = 0; i < size;) {
    if (index.getUint32(i, true) !== 0x02014b50) throw Error("Invalid entry");
    const length = index.getUint16(i + 28, true);
    const name = decoder.decode(new Uint8Array(index.buffer, i + 46, length));
    entries.set(name, {
      offset: index.getUint32(i + 42, true),
      method: index.getUint16(i + 10, true),
      compressed: index.getUint32(i + 20, true),
      size: index.getUint32(i + 24, true),
    });
    i += 46 + length + index.getUint16(i + 30, true) + index.getUint16(i + 32, true);
  }
  return entries;
}

async function readMember(blob, entry, signal) {
  const { offset, method, compressed, size } = entry;
  if (method !== 0 && method !== 8) throw Error("Unexpected compression");
  const header = await view(blob, offset, 30);
  if (header.getUint32(0, true) !== 0x04034b50) throw Error("Invalid header");
  const start = offset + 30 + header.getUint16(26, true) + header.getUint16(28, true);
  let stream = blob.slice(start, start + compressed).stream();
  if (method === 8) stream = stream.pipeThrough(new DecompressionStream("deflate-raw"));
  const reader = stream.getReader();
  const bytes = new Uint8Array(Math.min(size, LIMIT));
  let written = 0;
  try {
    while (written < bytes.length) {
      signal.throwIfAborted();
      const { done, value } = await reader.read();
      if (done) throw Error("Incomplete output");
      const chunk = value.subarray(0, bytes.length - written);
      bytes.set(chunk, written);
      written += chunk.length;
    }
  } finally {
    await reader.cancel();
  }
  return decoder.decode(bytes);
}

function xml(text) {
  const doc = new DOMParser().parseFromString(text, "application/xml");
  if (doc.querySelector("parsererror")) throw Error("Invalid XML");
  return doc;
}

function chapterText(source) {
  const body = xml(source).querySelector("body");
  body.querySelectorAll("script,style,svg").forEach((node) => node.remove());
  body.querySelectorAll("br,li,tr,p,div,h1,h2,h3,h4,h5,h6,blockquote").forEach((node) => {
    node.after(node.localName === "br" ? "\n" : "\n\n");
  });
  return body.textContent.trim().replace(/\n[ \t\n]*\n/g, "\n\n");
}

async function openBook(result, epub, signal) {
  const blob = result.blob;
  if (!epub && !result.isZip) {
    return { count: 1, clipped: blob.size > LIMIT, read: () => blob.slice(0, LIMIT).text() };
  }
  const files = await directory(blob);
  if (!epub) {
    const name = [...files.keys()].find((key) => key.endsWith(".md"));
    const entry = files.get(name);
    return { count: 1, clipped: entry.size > LIMIT, read: () => readMember(blob, entry, signal) };
  }
  const manifest = xml(await readMember(blob, files.get("OEBPS/content.opf"), signal));
  const parts = new Map(Array.from(manifest.querySelectorAll("manifest item"), (item) =>
    [item.getAttribute("id"), "OEBPS/" + decodeURIComponent(item.getAttribute("href"))]));
  const chapters = Array.from(manifest.querySelectorAll("spine itemref"), (item) =>
    files.get(parts.get(item.getAttribute("idref"))));
  return {
    count: chapters.length,
    async read(index) {
      if (chapters[index].size > LIMIT) throw Error("Large chapter");
      return chapterText(await readMember(blob, chapters[index], signal));
    },
  };
}

const dialog = document.getElementById("reader");
const page = document.getElementById("reader-text");
const jump = document.getElementById("reader-jump");
const label = document.getElementById("reader-location");
const previous = document.getElementById("reader-prev");
const next = document.getElementById("reader-next");
const copy = document.getElementById("reader-copy");
let active;

async function show(index) {
  const session = active;
  const { book, epub } = session;
  session.index = index;
  jump.selectedIndex = index;
  jump.disabled = true;
  previous.disabled = next.disabled = copy.disabled = true;
  copy.textContent = epub ? "Copy chapter" : "Copy text";
  label.textContent = epub ? `Chapter ${index + 1} of ${book.count}` : (book.clipped ? "First 4 MiB of " : "") + session.label;
  page.textContent = "Opening…";
  try {
    const text = await book.read(index);
    if (session !== active) return;
    page.textContent = text || "This chapter contains no readable text.";
    copy.disabled = !text;
  } catch {
    if (session !== active) return;
    page.textContent = "This section cannot be previewed. Download the file to read it.";
  }
  jump.disabled = false;
  previous.disabled = index === 0;
  next.disabled = index + 1 >= book.count;
  page.scrollTop = 0;
}

jump.onchange = () => show(jump.selectedIndex);
previous.onclick = () => show(active.index - 1);
next.onclick = () => show(active.index + 1);
copy.onclick = async () => {
  const session = active;
  const index = session.index;
  try {
    await navigator.clipboard.writeText(page.textContent);
    if (active === session && index === session.index) copy.textContent = "Copied";
  } catch {
    if (active !== session || index !== session.index) return;
    getSelection().selectAllChildren(page);
    copy.textContent = "Text selected";
  }
};
document.getElementById("reader-close").onclick = () => dialog.close();
dialog.addEventListener("close", () => {
  active?.ctrl.abort();
  active = null;
  jump.replaceChildren();
  page.textContent = "";
  dialog.hidden = true;
});

export async function preview(result, format, engine) {
  // Reuse the converter for binary formats. Only text reaches the reader.
  const epub = ["epub", "docx", "htmlz"].includes(format);
  const session = { ctrl: new AbortController(), epub };
  session.label = format === "txt" || format === "kepub.epub" ? "Plain text" : "Markdown";
  active = session;
  document.getElementById("reader-title").textContent = result.filename;
  previous.hidden = next.hidden = jump.hidden = true;
  label.classList.remove("sr-only");
  copy.textContent = "Copy text";
  copy.disabled = true;
  page.classList.toggle("source", !epub);
  page.textContent = "Opening…";
  label.textContent = "Text preview";
  dialog.hidden = false;
  dialog.showModal();
  try {
    const signal = session.ctrl.signal;
    if (!["epub", "md", "txt"].includes(format)) {
      const file = new File([result.blob], result.filename);
      const to = epub ? "epub" : format === "kepub.epub" ? "txt" : "md";
      const { blob, zipped } = await engine.convert(file, { to, signal });
      result = { blob, isZip: zipped };
    }
    session.book = await openBook(result, epub, signal);
    if (active !== session) return;
    if (!session.book.count) throw Error("Empty book");
    if (session.book.count > 1) {
      const choices = document.createDocumentFragment();
      for (let n = 1; n <= session.book.count; n++) {
        choices.append(new Option(`Chapter ${n} of ${session.book.count}`));
      }
      jump.replaceChildren(choices);
      label.classList.add("sr-only");
      previous.hidden = next.hidden = jump.hidden = false;
    }
    await show(0);
  } catch {
    if (active === session) page.textContent = "Preview unavailable. Download the file to read it.";
  }
}
