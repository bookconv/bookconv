// bookconv web UI. One module, no dependencies.
// File names and book metadata are untrusted: they only ever reach the DOM through textContent.

const KIND_BY_EXT = {
  epub: "epub",
  md: "markdown",
  txt: "txt",
  markdown: "markdown",
  docx: "docx",
  kepub: "kepub",
  "kepub.epub": "kepub",
  htm: "html",
  html: "html",
  xhtml: "html",
  htmlz: "html",
  cbz: "cbz",
  fb2: "fb2",
  "fb2.zip": "fb2",
  mobi: "kindle",
  azw: "kindle",
  azw3: "kindle",
  prc: "kindle",
};
const TARGET_LABEL = { epub: "EPUB", md: "Markdown", txt: "TXT", htmlz: "HTMLZ", mobi: "MOBI", azw3: "AZW3", docx: "DOCX", kepub: "KEPUB" };
const HIDDEN_FIELDS = new Set(["title", "author", "identifier"]);
const MAX_CONVERTING = 3;
const MAX_READING = 4;
const SLOW_AFTER_MS = 15_000;
const UNDO_MS = 10_000;
const HEALTH_POLL_MS = 4_000;
const DOWNLOAD_ALL_GUARD_MS = 400;
const MAX_ADD = 500; // books taken from one drop or one choice
const MAX_WALK = 50_000; // folder entries looked at in one drop
const ZIP_MAX_BYTES = 0x7fffffff; // no zip64: past 2 GB the books download one by one
const ZIP_MAX_ENTRIES = 60_000;
const CRC_CHUNK = 8 * 1024 * 1024;
const UNDO_KEYS = /Mac|iPhone|iPad/.test(navigator.platform ?? "") ? "Command+Z" : "Ctrl+Z";
const touchOnly = matchMedia("(hover: none)");

const $ = (id) => document.getElementById(id);
const dom = {
  drop: $("drop"),
  dropTitle: $("drop-title"),
  chooseLabel: $("choose-label"),
  input: $("file-input"),
  folderInput: $("folder-input"),
  folderLabel: $("folder-label"),
  bulk: $("bulk"),
  queue: $("queue"),
  queueTitle: $("queue-title"),
  count: $("queue-count"),
  convertAll: $("convert-all"),
  downloadAll: $("download-all"),
  clearAll: $("clear-all"),
  notes: $("notes"),
  rows: $("rows"),
  live: $("live"),
  toast: $("toast"),
  toastText: $("toast-text"),
  toastUndo: $("toast-undo"),
  serverNotice: $("server-notice"),
  serverRetry: $("server-retry"),
  versionLine: $("version-line"),
  version: $("version"),
};

/** @type {Array<object>} */
const rows = [];
let nextId = 1;
let reading = 0;
let converting = 0;
let trash = null; // { items: [{ row, index }], notes: [li], timer }
let serverUp = null;
let healthTimer = 0;
let downloadAllSince = 0;
let walking = 0; // folders being read

// ---------------------------------------------------------------- formatting

const num1 = new Intl.NumberFormat("en", { maximumFractionDigits: 1 });
const num2 = new Intl.NumberFormat("en", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
const int = new Intl.NumberFormat("en");
const pluralRule = new Intl.PluralRules("en");
const NBSP = " ";

function plural(n, one, other) {
  return `${int.format(n)}${NBSP}${pluralRule.select(n) === "one" ? one : other}`;
}

/** Decimal units (1 KB = 1,000 bytes), the way file managers show sizes. */
function formatBytes(bytes) {
  if (bytes < 1000) return `${int.format(bytes)}${NBSP}B`;
  const units = ["KB", "MB", "GB"];
  let value = bytes / 1000;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return `${num1.format(value)}${NBSP}${units[unit]}`;
}

function msParts(ms) {
  return ms < 1000 ? [int.format(Math.round(ms)), "ms"] : [num2.format(ms / 1000), "s"];
}
function formatMs(ms) {
  return msParts(ms).join(NBSP);
}

function extensionOf(name) {
  if (name.length > 11 && name.toLowerCase().endsWith(".kepub.epub")) return "kepub.epub";
  if (name.length > 8 && name.toLowerCase().endsWith(".fb2.zip")) return "fb2.zip";
  const dot = name.lastIndexOf(".");
  return dot <= 0 ? "" : name.slice(dot + 1).toLowerCase();
}

/** The binary prints "1 images"; fix the grammar of the counts without touching the numbers or any file name listed after them. */
function tidySummary(text) {
  const names = text.indexOf(" (");
  const counts = names < 0 ? text : text.slice(0, names);
  return counts.replace(/\b1 ([a-z]+)s\b/g, "1 $1") + text.slice(counts.length);
}

// ---------------------------------------------------------------- DOM helpers

function el(tag, attrs, ...children) {
  const node = document.createElement(tag);
  if (attrs) {
    for (const [key, value] of Object.entries(attrs)) {
      if (value === undefined || value === null || value === false) continue;
      if (key === "class") node.className = value;
      else if (key === "text") node.textContent = value;
      else if (key in node && key !== "translate" && key !== "list" && key !== "form") node[key] = value;
      else node.setAttribute(key, value === true ? "" : value);
    }
  }
  for (const child of children) {
    if (child === null || child === undefined || child === false) continue;
    node.append(child);
  }
  return node;
}

const SVG_NS = "http://www.w3.org/2000/svg";
function icon(name, extraClass) {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("class", extraClass ? `icon ${extraClass}` : "icon");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(SVG_NS, "use");
  use.setAttribute("href", `#i-${name}`);
  svg.append(use);
  return svg;
}

/** A file name that truncates in the middle, so the extension stays visible. */
function fileName(name) {
  const chars = Array.from(name);
  const tailLen = chars.length > 18 ? 10 : 0;
  const head = tailLen ? chars.slice(0, -tailLen).join("") : name;
  const tail = tailLen ? chars.slice(-tailLen).join("") : "";
  return el(
    "span",
    { class: "fname", translate: "no", title: name },
    el("span", { class: "fname-head", text: head }),
    tail && el("span", { class: "fname-tail", text: tail }),
  );
}

function button(label, { cls = "btn", iconName, onClick, ariaLabel } = {}) {
  const b = el("button", { type: "button", class: cls, "aria-label": ariaLabel });
  if (iconName) b.append(icon(iconName));
  b.append(el("span", { class: "btn-label", text: label }));
  if (onClick) b.addEventListener("click", onClick);
  return b;
}

let liveFlip = false;
function announce(message) {
  // Alternate a trailing no-break space so a repeated message is still spoken.
  liveFlip = !liveFlip;
  dom.live.textContent = message + (liveFlip ? "" : NBSP);
}

// ---------------------------------------------------------------- server health

async function checkHealth() {
  clearTimeout(healthTimer);
  let ok = false;
  let version = "";
  try {
    const res = await fetch("/api/health", { cache: "no-store" });
    if (res.ok) {
      const body = await res.json();
      ok = body && body.ok === true;
      version = typeof body.version === "string" ? body.version : "";
    }
  } catch {
    ok = false;
  }
  const was = serverUp;
  serverUp = ok;
  dom.serverNotice.hidden = ok;
  document.body.classList.toggle("is-offline", !ok);
  if (ok) {
    dom.version.textContent = version;
    dom.versionLine.hidden = !version;
    if (was === false) announce("The local server is reachable again.");
  } else {
    clearTimeout(healthTimer);
    healthTimer = setTimeout(checkHealth, HEALTH_POLL_MS);
  }
  if (was !== ok) {
    // Books that are waiting for their details say what they are waiting for.
    for (const row of rows) if (row.status === "info") renderRow(row);
    updateChrome();
  }
  if (ok) pump();
  return ok;
}

/** An Error carrying the HTTP status, with the server's own message when it sent one. */
async function responseError(res) {
  let message = "";
  try {
    const body = await res.json();
    if (body && typeof body.error === "string") message = body.error;
  } catch {
    /* not JSON */
  }
  const err = new Error(message || `The local server answered with status ${res.status}.`);
  err.status = res.status;
  return err;
}

/** What a failed row remembers. Only a lost connection or a server-side fault is worth retrying as is. */
function failure(phase, err) {
  const network = err instanceof TypeError;
  const status = network ? 0 : Number(err.status) || 0;
  return { phase, network, status, message: network ? "" : err.message, retryable: network || status >= 500, edited: false };
}

/** The server's reason without the file name it starts with, as a sentence. The wording is the server's. */
function reasonSentence(message, name) {
  let text = message.trim();
  for (const lead of [`${name}: `, `${name} is `]) {
    if (text.startsWith(lead) && text.length > lead.length) {
      text = text.slice(lead.length);
      break;
    }
  }
  const first = Array.from(text)[0] ?? "";
  text = first.toLocaleUpperCase("en") + text.slice(first.length);
  return /[.!?…]$/.test(text) ? text : `${text}.`;
}

// ---------------------------------------------------------------- adding files

const SUPPORTED = "Supported: EPUB, KEPUB, Markdown, TXT, DOCX, FB2, FB2.ZIP, HTML, HTMLZ, CBZ, MOBI, AZW, AZW3, PRC.";
const mono = (text) => el("span", { class: "mono", translate: "no", text });
/** Dot files (.DS_Store and the like) and archive leftovers are never books and are passed over silently. */
const isHiddenName = (name) => name.startsWith(".") || name === "__MACOSX";

/**
 * Add loose files and the contents of folders.
 * A folder is { name, files, unsupported, unreadable, cut }: its books, and counts of what was left out.
 * Loose files that cannot be added get a note each; a folder gets one note per reason.
 */
function addFiles(files, folders = []) {
  const added = [];
  const notes = [];
  let rejected = 0;
  let found = 0;
  let over = false;

  /** "added", "twin" (already in the list) or "over" (past the limit for one go). */
  const take = (file, kind) => {
    if (found >= MAX_ADD) {
      over = true;
      return "over";
    }
    found += 1;
    const twin = rows.some(
      (r) => r.file.name === file.name && r.file.size === file.size && r.file.lastModified === file.lastModified,
    );
    if (twin) return "twin";
    const row = {
      id: nextId++,
      file,
      kind,
      status: "info", // info | ready | blocked | queued | converting | done | failed
      started: false,
      info: null,
      target: null,
      opts: { title: "", author: "", lang: "" },
      result: null,
      error: null,
      ctrl: null,
      slow: false,
      slowTimer: 0,
      attempt: 0,
      ui: null,
    };
    buildRow(row);
    rows.push(row);
    dom.rows.append(row.ui.root);
    renderRow(row);
    added.push(row);
    return "added";
  };

  for (const file of files) {
    const ext = extensionOf(file.name);
    const kind = KIND_BY_EXT[ext];
    if (!kind) {
      rejected += 1;
      notes.push(
        addNote(file.name, [
          mono(file.name),
          ext
            ? ` was not added. Files ending in .${ext.slice(0, 12)} cannot be converted. ${SUPPORTED}`
            : ` was not added. It has no file extension, so its type is unknown. ${SUPPORTED}`,
        ]),
      );
    } else if (take(file, kind) === "twin") {
      rejected += 1;
      notes.push(addNote(file.name, [mono(file.name), " is already in the list."]));
    }
  }

  for (const folder of folders) {
    const name = folder.name || "the folder";
    let twins = 0;
    let taken = 0;
    for (const file of folder.files) {
      const outcome = take(file, KIND_BY_EXT[extensionOf(file.name)]);
      if (outcome === "twin") twins += 1;
      else if (outcome === "added") taken += 1;
    }
    const other = folder.unsupported;
    if (other) {
      notes.push(
        addNote(name, [
          `${plural(other, "file", "files")} in `,
          mono(name),
          other === 1
            ? " was not added because it is not an EPUB, Markdown, TXT, DOCX, FictionBook, HTML, CBZ, or Kindle book."
            : " were not added because they are not EPUB, Markdown, TXT, DOCX, FictionBook, HTML, CBZ, or Kindle books.",
        ]),
      );
    }
    if (twins) {
      notes.push(
        addNote(name, [
          `${plural(twins, "book", "books")} in `,
          mono(name),
          twins === 1 ? " is already in the list." : " are already in the list.",
        ]),
      );
    }
    if (folder.unreadable) {
      notes.push(
        addNote(name, [
          `${plural(folder.unreadable, "item", "items")} in `,
          mono(name),
          " could not be read. Check that you are allowed to open them.",
        ]),
      );
    }
    if (folder.cut) {
      notes.push(
        addNote(name, [
          mono(name),
          " holds too many files to read in one go, so only part of it was looked at. Add its subfolders one at a time.",
        ]),
      );
    }
    if (!folder.files.length && !other && !folder.unreadable && !folder.cut) {
      notes.push(addNote(name, [mono(name), " has no books in it."]));
    }
    rejected += other + twins + folder.unreadable;
  }

  if (over) {
    notes.push(
      addNote(`the limit of ${int.format(MAX_ADD)} books`, [
        `Only ${int.format(MAX_ADD)} books can be added at a time, so the rest were left out. Add them in smaller groups.`,
      ]),
    );
  }
  updateChrome();
  pump();

  const parts = [];
  if (added.length) parts.push(`Added ${plural(added.length, "book", "books")}.`);
  if (rejected) parts.push(`${plural(rejected, "file was", "files were")} not added.`);
  if (over) parts.push(`Only ${int.format(MAX_ADD)} books can be added at a time.`);
  if (!parts.length && notes.length) parts.push(notes[0].querySelector("p").textContent);
  if (parts.length) announce(parts.join(" "));
  if (!added.length && notes.length) notes[0].focus();
}

/** A dismissible line above the list. `about` names it for its Dismiss button; `content` is text and nodes. */
function addNote(about, content) {
  const p = el("p", null, ...content);
  const li = el("li", { class: "note-row", tabIndex: -1 }, icon("info"), p);
  const close = el("button", { type: "button", class: "icon-btn", "aria-label": `Dismiss the note about ${about}` }, icon("x"));
  close.addEventListener("click", () => {
    const next = li.nextElementSibling ?? li.previousElementSibling;
    li.remove();
    updateChrome();
    (next?.querySelector("button") ?? dom.input).focus();
  });
  li.append(close);
  dom.notes.append(li);
  return li;
}

/** Loose files and folder entries from a drop. Must run inside the drop handler, while the items are readable. */
function itemsFromTransfer(dt) {
  const files = [];
  const dirs = [];
  const items = dt.items ? Array.from(dt.items) : [];
  if (items.length) {
    for (const item of items) {
      if (item.kind !== "file") continue;
      const entry = typeof item.webkitGetAsEntry === "function" ? item.webkitGetAsEntry() : null;
      if (entry && entry.isDirectory) {
        dirs.push(entry);
        continue;
      }
      const file = item.getAsFile();
      if (file) files.push(file);
    }
  } else if (dt.files) {
    files.push(...dt.files);
  }
  return { files, dirs };
}

/** Every entry of a directory: readEntries hands them over in batches and says it is done with an empty one. */
function readAllEntries(dir) {
  const reader = dir.createReader();
  return new Promise((resolve, reject) => {
    const all = [];
    const next = () =>
      reader.readEntries((batch) => {
        if (!batch.length) resolve(all);
        else {
          all.push(...batch);
          next();
        }
      }, reject);
    next();
  });
}

const byName = (a, b) => a.name.localeCompare(b.name, "en", { numeric: true });

/**
 * Walk a dropped folder to any depth. Books come back as files in reading order (a folder's own
 * books by name, then its subfolders); other files are only counted. `budget` is shared by one
 * drop, so the walk stops once it has more books than one go can take or has looked at too much.
 */
async function walkFolder(root, budget) {
  const folder = { name: root.name, files: [], unsupported: 0, unreadable: 0, cut: false };
  const visit = async (dir) => {
    let entries;
    try {
      entries = await readAllEntries(dir);
    } catch {
      folder.unreadable += 1;
      return;
    }
    entries = entries.filter((entry) => !isHiddenName(entry.name)).sort(byName);
    for (const entry of entries.filter((e) => !e.isDirectory)) {
      if (budget.books <= 0) return;
      if (budget.entries <= 0) {
        folder.cut = true;
        return;
      }
      budget.entries -= 1;
      if (!KIND_BY_EXT[extensionOf(entry.name)]) {
        folder.unsupported += 1;
        continue;
      }
      try {
        folder.files.push(await new Promise((resolve, reject) => entry.file(resolve, reject)));
        budget.books -= 1;
      } catch {
        folder.unreadable += 1;
      }
    }
    for (const entry of entries.filter((e) => e.isDirectory)) {
      if (budget.books <= 0 || folder.cut) return;
      await visit(entry);
    }
  };
  await visit(root);
  return folder;
}

/** The same folder shape from a folder picker, which lists every file with its path under the chosen folder. */
function foldersFromPicker(list) {
  const loose = [];
  const byRoot = new Map();
  for (const file of list) {
    const segments = (file.webkitRelativePath || "").split("/").filter(Boolean);
    if (segments.length < 2) {
      loose.push(file);
      continue;
    }
    let folder = byRoot.get(segments[0]);
    if (!folder) {
      folder = { name: segments[0], files: [], unsupported: 0, unreadable: 0, cut: false, paths: new Map() };
      byRoot.set(segments[0], folder);
    }
    if (segments.slice(1).some(isHiddenName)) continue;
    if (!KIND_BY_EXT[extensionOf(file.name)]) {
      folder.unsupported += 1;
      continue;
    }
    folder.files.push(file);
    folder.paths.set(file, segments.slice(1));
  }
  // The picker's order is the file system's; give it the reading order a dropped folder gets.
  for (const folder of byRoot.values()) {
    const key = (file) => {
      const path = folder.paths.get(file);
      return { dirs: path.slice(0, -1), name: path[path.length - 1] };
    };
    folder.files.sort((a, b) => {
      const ka = key(a);
      const kb = key(b);
      for (let i = 0; i < Math.min(ka.dirs.length, kb.dirs.length); i++) {
        const order = byName({ name: ka.dirs[i] }, { name: kb.dirs[i] });
        if (order) return order;
      }
      return ka.dirs.length - kb.dirs.length || byName(ka, kb);
    });
  }
  return { files: loose, folders: [...byRoot.values()] };
}

// ---------------------------------------------------------------- work scheduling

function pump() {
  // While the local server is down nothing starts: books wait and load when it is back.
  if (serverUp === false) return;
  for (const row of rows) {
    if (reading >= MAX_READING) break;
    if (row.status === "info" && !row.started) readInfo(row);
  }
  for (const row of rows) {
    if (converting >= MAX_CONVERTING) break;
    if (row.status === "queued") convert(row);
  }
}

async function readInfo(row) {
  row.started = true;
  reading += 1;
  const attempt = ++row.attempt;
  let lost = false;
  const ctrl = new AbortController();
  row.ctrl = ctrl;
  try {
    const res = await fetch(`/api/info?name=${encodeURIComponent(row.file.name)}`, {
      method: "POST",
      body: row.file,
      signal: ctrl.signal,
    });
    if (!res.ok) throw await responseError(res);
    const info = await res.json();
    if (ctrl.signal.aborted) return;
    const targets = Array.isArray(info.targets) ? info.targets.filter((t) => t in TARGET_LABEL) : [];
    const fields = Array.isArray(info.fields)
      ? info.fields.filter((f) => f && typeof f.label === "string" && typeof f.value === "string")
      : [];
    row.info = { fields, targets, format: String(info.format ?? row.kind) };
    if (!targets.includes(row.target)) row.target = targets[0] ?? null;
    const drm = row.info.format === "kindle" ? fields.find((f) => f.label.toLowerCase() === "drm") : undefined;
    row.status = drm && /^yes\b/i.test(drm.value) ? "blocked" : targets.length ? "ready" : "blocked";
    row.error = null;
  } catch (err) {
    if (ctrl.signal.aborted) return;
    if (err instanceof TypeError) {
      lost = true;
    } else {
      row.status = "failed";
      row.error = failure("info", err);
    }
  } finally {
    reading -= 1;
    if (row.ctrl === ctrl) row.ctrl = null;
    if (lost) {
      // The request never arrived. If the server is down the book waits for it (the health
      // check starts it again); if the server answers, this one request failed and can be retried.
      checkHealth().then((up) => {
        if (row.attempt !== attempt || row.status !== "info" || !rows.includes(row)) return;
        if (up) {
          row.status = "failed";
          row.error = failure("info", new TypeError("lost"));
        } else {
          row.started = false;
        }
        renderRow(row);
        updateChrome();
        pump();
      });
    } else if (!ctrl.signal.aborted) {
      renderRow(row);
      updateChrome();
      if (!rows.some((r) => r.status === "info")) {
        const ready = rows.filter((r) => r.status === "ready").length;
        if (ready) announce(`${plural(ready, "book is", "books are")} ready to convert.`);
      }
    }
    pump();
  }
}

function queueConvert(row) {
  if (row.status !== "ready" && !(row.status === "failed" && row.error?.phase === "convert")) return;
  row.status = "queued";
  row.error = null;
  renderRow(row);
}

async function convert(row) {
  converting += 1;
  row.status = "converting";
  row.slow = false;
  const ctrl = new AbortController();
  row.ctrl = ctrl;
  row.slowTimer = setTimeout(() => {
    row.slow = true;
    renderRow(row);
  }, SLOW_AFTER_MS);
  renderRow(row);
  updateChrome();

  const query = new URLSearchParams({ name: row.file.name, to: row.target });
  if (row.target === "txt" && row.ui.imageDescriptions?.checked === false) {
    query.set("omitImageDescriptions", "1");
  }
  if (row.kind === "markdown" || row.kind === "txt") {
    for (const key of ["title", "author", "lang"]) {
      const value = row.opts[key].trim();
      if (value) query.set(key, value);
    }
  }
  try {
    const res = await fetch(`/api/convert?${query}`, { method: "POST", body: row.file, signal: ctrl.signal });
    if (!res.ok) throw await responseError(res);
    const blob = await res.blob();
    if (ctrl.signal.aborted) return;
    const type = res.headers.get("Content-Type") ?? "";
    const isZip = row.target === "md" && type.startsWith("application/zip");
    let filename = "";
    let summary = "";
    try {
      filename = decodeURIComponent(res.headers.get("X-Bookconv-Filename") ?? "");
      summary = decodeURIComponent(res.headers.get("X-Bookconv-Summary") ?? "");
    } catch {
      /* fall through to the defaults below */
    }
    if (!filename) {
      const stem = row.file.name.replace(/\.[^.]*$/, "") || "book";
      filename = `${stem}.${isZip ? "zip" : row.target}`;
    }
    const ms = Number(res.headers.get("X-Bookconv-Ms"));
    row.result = {
      url: URL.createObjectURL(blob),
      blob,
      filename,
      size: blob.size,
      summary: tidySummary(summary),
      ms: Number.isFinite(ms) && res.headers.has("X-Bookconv-Ms") ? ms : null,
      isZip,
      downloaded: false,
    };
    row.status = "done";
    announce(
      `Converted ${row.file.name} to ${filename}` + (row.result.ms === null ? "." : ` in ${formatMs(row.result.ms)}.`),
    );
  } catch (err) {
    if (ctrl.signal.aborted) return;
    row.status = "failed";
    row.error = failure("convert", err);
    if (row.error.network) checkHealth();
    // A refused detail (a bad language code, say) is fixed in the form, so show the form.
    if (row.error.status === 400 && row.ui.details) row.ui.details.open = true;
  } finally {
    converting -= 1;
    clearTimeout(row.slowTimer);
    if (row.ctrl === ctrl) row.ctrl = null;
    if (!ctrl.signal.aborted) {
      renderRow(row);
      updateChrome();
    }
    pump();
  }
}

function dropResult(row) {
  if (row.result) URL.revokeObjectURL(row.result.url);
  row.result = null;
}

// ---------------------------------------------------------------- rows

function buildRow(row) {
  const name = row.file.name;
  const id = el("div", { class: "row-id" });
  const target = el("div", { class: "target" });
  const action = el("div", { class: "action" });
  const controls = el("div", { class: "row-controls" }, target, action);
  const opts = el("div", { class: "row-opts" });
  const out = el("div", { class: "row-out" });
  const remove = el("button", { type: "button", class: "icon-btn row-rm", "aria-label": `Remove ${name}` }, icon("x"));
  remove.addEventListener("click", () => removeRows([row]));
  const root = el("li", { class: "row" }, id, controls, remove, out, opts);
  root.dataset.kind = row.kind;
  row.ui = { root, id, target, action, opts, out, remove, targetKey: "", inputs: [], details: null, imageDescriptions: null };
  if (row.kind === "markdown" || row.kind === "txt") buildOptions(row);
  if (["epub", "kepub"].includes(row.kind)) {
    const input = el("input", { type: "checkbox", checked: true });
    input.addEventListener("change", () => {
      if (resetConversion(row)) {
        renderRow(row);
        updateChrome();
      }
    });
    row.ui.imageDescriptions = input;
    opts.append(el("label", { class: "text-option" }, input, "Include image descriptions"));
  }
}

function buildOptions(row) {
  const fields = [
    { key: "title", label: "Title", spellcheck: true, autocapitalize: "words" },
    { key: "author", label: "Author", spellcheck: false, autocapitalize: "words" },
    { key: "lang", label: "Language code", spellcheck: false, autocapitalize: "none", placeholder: "en", maxLength: 35 },
  ];
  const summary = el("summary", { class: "btn btn-quiet" }, icon("chevron"), el("span", { class: "btn-label", text: "Set title, author and language" }));
  const set = el("div", { class: "fields", role: "group", "aria-label": "EPUB details, optional" });
  const details = el("details", { class: "opts" }, summary, set);
  row.ui.details = details;
  for (const f of fields) {
    const inputId = `opt-${f.key}-${row.id}`;
    const input = el("input", {
      type: "text",
      id: inputId,
      name: inputId,
      autocomplete: "off",
      spellcheck: f.spellcheck,
      autocapitalize: f.autocapitalize,
      placeholder: f.placeholder,
      maxLength: f.maxLength,
    });
    input.addEventListener("input", () => {
      row.opts[f.key] = input.value;
      // New details make an earlier result stale: offer Convert again straight away,
      // so the row has settled before the pointer reaches it. A failed row keeps its
      // message and, once a detail has changed, offers to try again with the new details.
      if (row.status === "done") {
        dropResult(row);
        row.status = "ready";
        renderRow(row);
        updateChrome();
      } else if (row.status === "failed" && row.error.phase === "convert" && !row.error.retryable && !row.error.edited) {
        row.error.edited = true;
        renderOutcome(row);
      }
    });
    row.ui.inputs.push(input);
    set.append(el("div", { class: "field" }, el("label", { htmlFor: inputId, text: f.label }), input));
  }
  row.ui.opts.append(details);
}

function renderRow(row) {
  const ui = row.ui;
  const active = document.activeElement;
  const hadFocus = ui.action.contains(active) || ui.out.contains(active);
  const busy = row.status === "queued" || row.status === "converting";

  ui.root.dataset.status = row.status;
  ui.root.setAttribute("aria-busy", String(row.status === "info" || busy));
  ui.remove.setAttribute("aria-label", busy ? `Cancel and remove ${row.file.name}` : `Remove ${row.file.name}`);

  renderIdentity(row);
  renderTarget(row, busy);
  renderAction(row);
  renderOutcome(row);
  for (const input of ui.inputs) input.disabled = busy;
  // Details that hold something are never folded away out of sight.
  if (ui.details && Object.values(row.opts).some((v) => v.trim())) ui.details.open = true;

  if (hadFocus) {
    const next = ui.out.querySelector("button, a[href]") ?? ui.action.querySelector("button:not(:disabled), a[href]");
    (next ?? ui.remove).focus();
  }
}

function field(row, label) {
  return row.info?.fields.find((f) => f.label.toLowerCase() === label)?.value ?? "";
}

function renderIdentity(row) {
  const { id } = row.ui;
  const nodes = [];
  let lead = true;
  if (row.kind !== "markdown") {
    if (row.status === "info") {
      nodes.push(el("span", { class: "skel skel-title", "aria-hidden": "true" }));
      lead = false;
    } else if (row.info) {
      const title = field(row, "title");
      const author = field(row, "author");
      nodes.push(
        el(
          "div",
          { class: "row-head" },
          el("h3", { class: "row-title", text: title || "Untitled book", title: title || undefined }),
          author && el("span", { class: "row-author", text: author }),
        ),
      );
      lead = false;
    }
  }
  const waiting = row.status === "info" && (serverUp === false ? "Waiting for the local server…" : "Reading details…");
  const fileLine = el(
    "p",
    { class: lead ? "row-file is-lead" : "row-file" },
    fileName(row.file.name),
    el("span", { class: "size", text: formatBytes(row.file.size) }),
    // A row with no title line (Markdown) says it is waiting on the file line, which keeps its height.
    lead && waiting && el("span", { class: "wait", text: waiting }),
  );
  if (lead) {
    // No book title to show: the file name is the row heading.
    nodes.push(el("h3", { class: "sr-only", text: row.file.name }));
  }
  nodes.push(fileLine);

  if (waiting) {
    // The skeleton already shows that something is loading; the text says what.
    if (!lead) nodes.push(el("p", { class: "meta-wait", text: waiting }));
  } else if (row.info) {
    const shown = row.info.fields.filter((f) => !HIDDEN_FIELDS.has(f.label.toLowerCase()) && f.value);
    if (shown.length) {
      const dl = el("dl", { class: "meta" });
      for (const f of shown) {
        dl.append(el("div", null, el("dt", { text: f.label }), el("dd", { text: f.value })));
      }
      nodes.push(dl);
    }
  }
  id.replaceChildren(...nodes);
}

function renderTarget(row, busy) {
  const ui = row.ui;
  const targets = row.info?.targets ?? [];
  const key = row.status === "info" ? "wait" : targets.join(",");
  if (key !== ui.targetKey) {
    ui.targetKey = key;
    ui.target.replaceChildren();
    if (key === "wait") {
      if (row.kind === "kindle" || ["epub", "kepub"].includes(row.kind)) {
        ui.target.append(
          el("span", { class: "ctl-label", text: "Convert to" }),
          el("span", { class: "skel skel-seg", "aria-hidden": "true" }),
        );
      }
    } else if (targets.length > 1) {
      const group = el("fieldset", { class: "target-set" }, el("legend", { class: "ctl-label", text: "Convert to" }));
      const seg = el("div", { class: "seg" });
      for (const t of targets) {
        const inputId = `to-${t}-${row.id}`;
        const input = el("input", {
          type: "radio",
          class: "sr-only",
          name: `to-${row.id}`,
          id: inputId,
          value: t,
          checked: row.target === t,
        });
        input.addEventListener("change", () => {
          if (!input.checked) return;
          setTarget(row, t);
          updateChrome();
        });
        seg.append(input, el("label", { htmlFor: inputId, text: TARGET_LABEL[t] }));
      }
      group.append(seg);
      ui.target.append(group);
    }
  }
  for (const input of ui.target.querySelectorAll("input")) input.disabled = busy || row.status === "blocked";
  if (ui.imageDescriptions) {
    ui.opts.hidden = row.target !== "txt";
    ui.imageDescriptions.disabled = busy || row.status === "blocked";
  }
}

/** Point a row at a target, from its own switch or from the one for all Kindle books. */
function setTarget(row, t) {
  if (row.target === t) return;
  row.target = t;
  for (const input of row.ui.target.querySelectorAll("input")) input.checked = input.value === t;
  if (resetConversion(row) || row.status === "ready") renderRow(row);
}

function resetConversion(row) {
  if (row.status !== "done" && !(row.status === "failed" && row.error?.phase === "convert")) return false;
  dropResult(row);
  row.error = null;
  row.status = "ready";
  return true;
}

/** A Kindle book whose target can still be chosen: not converted, not being converted, not blocked. */
function canRetarget(row) {
  if (row.kind !== "kindle") return false;
  if (row.status === "info") return true;
  const open = row.status === "ready" || (row.status === "failed" && row.error?.phase === "convert");
  return open && row.info.targets.length > 1;
}

function renderAction(row) {
  const { action } = row.ui;
  const nodes = [];
  switch (row.status) {
    case "info":
      nodes.push(el("span", { class: "skel skel-ctl", "aria-hidden": "true" }));
      break;
    case "ready": {
      // One target: the button names it. A choice of targets: the switch beside it does.
      const single = row.info.targets.length === 1;
      nodes.push(
        button(single ? `Convert to ${TARGET_LABEL[row.target]}` : "Convert", {
          cls: "btn btn-act",
          ariaLabel: `Convert to ${TARGET_LABEL[row.target]}: ${row.file.name}`,
          onClick: () => {
            queueConvert(row);
            updateChrome();
            pump();
          },
        }),
      );
      break;
    }
    case "blocked": {
      const b = button("Convert", { cls: "btn btn-act" });
      b.disabled = true;
      b.setAttribute("aria-describedby", `why-${row.id}`);
      nodes.push(b);
      break;
    }
    case "queued": {
      const b = button("Queued…", { cls: "btn btn-act is-busy" });
      b.setAttribute("aria-disabled", "true");
      nodes.push(b);
      break;
    }
    case "converting": {
      const b = el(
        "button",
        { type: "button", class: "btn btn-act is-busy", "aria-disabled": "true" },
        el("span", { class: "spinner", "aria-hidden": "true" }),
        el("span", { class: "btn-label", text: row.slow ? "Still converting…" : "Converting…" }),
      );
      nodes.push(b);
      break;
    }
    case "done": {
      const r = row.result;
      if (r.ms !== null) {
        const [value, unit] = msParts(r.ms);
        nodes.push(
          el("span", { class: "ms", title: "Time the converter took" }, value, NBSP, el("small", { text: unit })),
        );
      }
      const link = el(
        "a",
        { class: "btn btn-act", href: r.url, download: r.filename, "aria-label": `Download ${r.filename}` },
        icon("download"),
        el("span", { class: "btn-label", text: "Download" }),
      );
      link.addEventListener("click", () => {
        r.downloaded = true;
      });
      row.ui.link = link;
      nodes.push(link);
      break;
    }
    default:
      break;
  }
  action.replaceChildren(...nodes);
}

function renderOutcome(row) {
  const { out } = row.ui;
  if (row.status === "done") {
    const r = row.result;
    out.replaceChildren(
      el(
        "p",
        { class: "out" },
        el("span", { class: "out-file" }, icon("out"), fileName(r.filename)),
        el("span", { class: "size", text: formatBytes(r.size) }),
        r.summary && el("span", { class: "out-summary", text: r.summary }),
        r.isZip && el("span", { text: "A .zip, because the book has images: the Markdown file and an images folder." }),
      ),
    );
  } else if (row.status === "failed") {
    const error = row.error;
    const name = row.file.name;
    // Retry only where the same request can succeed; a refused detail can be tried again once it has changed.
    const again = error.retryable || (error.phase === "convert" && error.status === 400 && error.edited);
    let lead;
    const rest = [];
    if (error.network) {
      lead = "The local server did not answer.";
      rest.push("Check that it is running, then retry.");
    } else if (error.phase === "info") {
      lead = error.retryable ? "bookconv could not read this file." : "bookconv cannot read this file.";
      rest.push(el("span", { class: "err-why", text: reasonSentence(error.message, name) }));
      if (!error.retryable) rest.push("Check that it opens in a reading app, or export it again.");
    } else {
      lead = "The conversion failed.";
      rest.push(el("span", { class: "err-why", text: reasonSentence(error.message, name) }));
      if (error.status === 400 && row.ui.details) {
        rest.push("Correct the details below, then try again.");
      } else if (!error.retryable) {
        rest.push(["Run ", el("code", { translate: "no", text: "bookconv convert" }), " in a terminal to see the full log."]);
      }
    }
    const text = el("p", { class: "err-text" }, el("span", { class: "err-lead", text: lead }));
    for (const sentence of rest) text.append(" ", ...[sentence].flat());
    const panel = el("div", { class: "err", role: "alert" }, icon("alert"), text);
    if (again) {
      const retry = button(error.retryable ? "Retry" : "Try again", {
        iconName: "retry",
        ariaLabel: error.retryable ? `Retry ${name}` : `Try again with ${name}`,
        onClick: () => {
          row.error = null;
          if (row.info) {
            row.status = "queued";
          } else {
            row.status = "info";
            row.started = false;
          }
          renderRow(row);
          updateChrome();
          pump();
        },
      });
      panel.append(el("div", { class: "err-actions" }, retry));
    }
    out.replaceChildren(panel);
  } else if (row.status === "blocked") {
    const drm = /^yes\b/i.test(field(row, "drm"));
    out.replaceChildren(
      el(
        "p",
        { class: "drm", id: `why-${row.id}` },
        icon("lock"),
        el("span", {
          text: drm
            ? "This Kindle book is protected by DRM, so it cannot be converted. bookconv does not remove DRM."
            : "The converter offers no output format for this file.",
        }),
      ),
    );
  } else {
    out.replaceChildren();
  }
}

// ---------------------------------------------------------------- remove, undo

function stopRow(row) {
  row.ctrl?.abort();
  row.ctrl = null;
  clearTimeout(row.slowTimer);
}

function removeRows(list, notes = []) {
  if (!list.length && !notes.length) return;
  emptyTrash();
  const items = [];
  const firstIndex = rows.indexOf(list[0]);
  for (const row of list) {
    const index = rows.indexOf(row);
    if (index < 0) continue;
    stopRow(row);
    items.push({ row, index });
  }
  for (const { row } of items) {
    rows.splice(rows.indexOf(row), 1);
    row.ui.root.remove();
  }
  for (const note of notes) note.remove();
  trash = { items, notes, timer: 0 };
  const message =
    items.length === 1
      ? `Removed ${items[0].row.file.name}.`
      : items.length
        ? `Removed ${plural(items.length, "book", "books")}.`
        : `Removed ${plural(notes.length, "note", "notes")}.`;
  dom.toastText.textContent = message;
  dom.toast.hidden = false;
  toastHeld.clear();
  armTrash();
  announce(`${message} Press ${UNDO_KEYS} or use Undo.`);
  updateChrome();
  pump();
  const neighbour = rows[Math.min(Math.max(firstIndex, 0), rows.length - 1)];
  (neighbour ? neighbour.ui.remove : dom.input).focus();
}

/** The undo window runs from the last moment the toast was neither pointed at nor focused. */
const toastHeld = new Set();
function armTrash() {
  if (!trash) return;
  clearTimeout(trash.timer);
  trash.timer = toastHeld.size ? 0 : setTimeout(emptyTrash, UNDO_MS);
}
function holdToast(why, held) {
  if (held) toastHeld.add(why);
  else toastHeld.delete(why);
  armTrash();
}

function emptyTrash() {
  if (!trash) return;
  clearTimeout(trash.timer);
  for (const { row } of trash.items) dropResult(row);
  trash = null;
  toastHeld.clear();
  dom.toast.hidden = true;
}

function undoRemove() {
  if (!trash) return;
  clearTimeout(trash.timer);
  const { items, notes } = trash;
  trash = null;
  toastHeld.clear();
  dom.toast.hidden = true;
  for (const note of notes) dom.notes.append(note);
  for (const { row, index } of items) {
    // Work that was cancelled by the removal starts from a clean state.
    if (row.status === "info") row.started = false;
    if (row.status === "queued" || row.status === "converting") row.status = "ready";
    const at = Math.min(index, rows.length);
    rows.splice(at, 0, row);
    dom.rows.insertBefore(row.ui.root, dom.rows.children[at] ?? null);
    renderRow(row);
  }
  updateChrome();
  pump();
  announce(
    items.length === 1
      ? `Restored ${items[0].row.file.name}.`
      : items.length
        ? `Restored ${plural(items.length, "book", "books")}.`
        : `Restored ${plural(notes.length, "note", "notes")}.`,
  );
  (items[0]?.row.ui.remove ?? notes[0]?.querySelector("button") ?? dom.input).focus();
}

// ---------------------------------------------------------------- page chrome

/** Take a bar action out of play without giving up its place in the bar. */
function setOff(btn, off) {
  btn.toggleAttribute("data-off", off);
  btn.toggleAttribute("inert", off);
  if (off) btn.setAttribute("aria-hidden", "true");
  else btn.removeAttribute("aria-hidden");
}

function updateChrome() {
  const hasNotes = dom.notes.childElementCount > 0;
  const any = rows.length > 0 || hasNotes;
  const offline = serverUp === false;
  dom.queue.hidden = !any;
  dom.drop.classList.toggle("is-compact", any);
  // One filled button at a time: while the server is down it is "Check again".
  dom.serverRetry.classList.toggle("btn-primary", offline);
  dom.chooseLabel.classList.toggle("btn-primary", !any && !offline);
  dom.dropTitle.textContent = walking
    ? "Reading the folder…"
    : touchOnly.matches
      ? any ? "Add more books" : "Add books"
      : any ? "Drop more books anywhere" : "Drop books here";

  const ready = rows.filter((r) => r.status === "ready").length;
  const done = rows.filter((r) => r.status === "done");
  let text = rows.length ? `${int.format(rows.length)} added` : "No books added";
  if (done.length) {
    text += `, ${int.format(done.length)} converted`;
    if (done.every((r) => r.result.ms !== null)) {
      text += ` in ${formatMs(done.reduce((sum, r) => sum + r.result.ms, 0))}`;
    }
  }
  dom.count.textContent = text;

  const active = document.activeElement;
  const showConvert = ready > 0;
  const showDownload = done.length >= 2;
  const losesFocus = (!showConvert && active === dom.convertAll) || (!showDownload && active === dom.downloadAll);
  if (showDownload && dom.downloadAll.hasAttribute("data-off")) downloadAllSince = performance.now();
  setOff(dom.convertAll, !showConvert);
  setOff(dom.downloadAll, !showDownload);
  dom.convertAll.classList.toggle("btn-primary", !offline);
  dom.downloadAll.classList.toggle("btn-primary", showDownload && !showConvert && !offline);
  if (losesFocus) (showDownload ? dom.downloadAll : dom.queueTitle).focus();

  // The switch for all Kindle books: in play with two or more still to convert. It keeps its line
  // while the list holds two Kindle books with a choice of target, converted or not.
  const open = rows.filter(canRetarget);
  const choosers = rows.filter((r) => r.kind === "kindle" && (r.status === "info" || r.info?.targets.length > 1));
  const showBulk = open.length >= 2;
  const bulkLosesFocus = !showBulk && dom.bulk.contains(active);
  dom.bulk.hidden = choosers.length < 2;
  setOff(dom.bulk, !showBulk);
  const chosen = new Set(open.map((r) => r.target).filter(Boolean));
  const agreed = chosen.size === 1 ? [...chosen][0] : null;
  for (const input of dom.bulk.querySelectorAll("input")) input.checked = input.value === agreed;
  if (bulkLosesFocus) dom.queueTitle.focus();
}

function retargetAll(t) {
  let count = 0;
  for (const row of rows.filter(canRetarget)) {
    if (row.info && !row.info.targets.includes(t)) continue;
    setTarget(row, t);
    count += 1;
  }
  updateChrome();
  if (count) announce(`${plural(count, "Kindle book", "Kindle books")} set to ${TARGET_LABEL[t]}.`);
}

function convertAll() {
  let count = 0;
  for (const row of rows) {
    if (row.status === "ready") {
      queueConvert(row);
      count += 1;
    }
  }
  if (count) announce(`Converting ${plural(count, "book", "books")}.`);
  updateChrome();
  pump();
}

// A store-only ZIP: each finished book is placed in the archive as it is, with no compression
// (EPUBs and the Markdown .zip files are compressed already).

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

/** CRC-32 of a Blob, read a slice at a time so the whole book is never held twice. */
async function blobCrc32(blob) {
  let crc = 0xffffffff;
  for (let at = 0; at < blob.size; at += CRC_CHUNK) {
    const bytes = new Uint8Array(await blob.slice(at, at + CRC_CHUNK).arrayBuffer());
    for (let i = 0; i < bytes.length; i++) crc = CRC_TABLE[(crc ^ bytes[i]) & 0xff] ^ (crc >>> 8);
  }
  return (crc ^ 0xffffffff) >>> 0;
}

/** Names safe to use inside one archive: no folders, and a repeated name gets " (2)" before its extension. */
function archiveNames(names) {
  const used = new Set();
  return names.map((raw) => {
    let clean = String(raw).replace(/[\\/\u0000-\u001f\u007f]/g, "_");
    if (/^\.*$/.test(clean)) clean = "book";
    const dot = clean.lastIndexOf(".");
    const stem = dot > 0 ? clean.slice(0, dot) : clean;
    const ext = dot > 0 ? clean.slice(dot) : "";
    let name = clean;
    // File systems that ignore case would put "Book.epub" and "book.epub" in the same place.
    for (let n = 2; used.has(name.toLowerCase()); n++) name = `${stem} (${n})${ext}`;
    used.add(name.toLowerCase());
    return name;
  });
}

/**
 * Build the archive from [{ name, blob }]. The result is a Blob made of the small headers and the
 * books' own Blobs, so no book is copied. Returns null when the archive would need zip64.
 */
async function zipStore(entries) {
  const encoder = new TextEncoder();
  const named = entries.map((entry) => ({ blob: entry.blob, name: encoder.encode(entry.name) }));
  const total = named.reduce((sum, e) => sum + 30 + 46 + 2 * e.name.length + e.blob.size, 22);
  if (named.length > ZIP_MAX_ENTRIES || total > ZIP_MAX_BYTES || named.some((e) => e.name.length > 0xffff)) return null;

  const now = new Date();
  const time = (now.getHours() << 11) | (now.getMinutes() << 5) | (now.getSeconds() >> 1);
  const date = ((Math.max(now.getFullYear(), 1980) - 1980) << 9) | ((now.getMonth() + 1) << 5) | now.getDate();
  const VERSION = 20;
  const UTF8_NAMES = 0x0800;
  const body = [];
  const directory = [];
  let offset = 0;
  for (const { blob, name } of named) {
    const crc = await blobCrc32(blob);
    const local = new DataView(new ArrayBuffer(30));
    local.setUint32(0, 0x04034b50, true);
    local.setUint16(4, VERSION, true);
    local.setUint16(6, UTF8_NAMES, true);
    local.setUint16(8, 0, true); // stored
    local.setUint16(10, time, true);
    local.setUint16(12, date, true);
    local.setUint32(14, crc, true);
    local.setUint32(18, blob.size, true);
    local.setUint32(22, blob.size, true);
    local.setUint16(26, name.length, true);
    body.push(local, name, blob);

    const central = new DataView(new ArrayBuffer(46));
    central.setUint32(0, 0x02014b50, true);
    central.setUint16(4, VERSION, true);
    central.setUint16(6, VERSION, true);
    central.setUint16(8, UTF8_NAMES, true);
    central.setUint16(10, 0, true);
    central.setUint16(12, time, true);
    central.setUint16(14, date, true);
    central.setUint32(16, crc, true);
    central.setUint32(20, blob.size, true);
    central.setUint32(24, blob.size, true);
    central.setUint16(28, name.length, true);
    central.setUint32(42, offset, true);
    directory.push(central, name);
    offset += 30 + name.length + blob.size;
  }
  const directorySize = named.reduce((sum, e) => sum + 46 + e.name.length, 0);
  const end = new DataView(new ArrayBuffer(22));
  end.setUint32(0, 0x06054b50, true);
  end.setUint16(8, named.length, true);
  end.setUint16(10, named.length, true);
  end.setUint32(12, directorySize, true);
  end.setUint32(16, offset, true);
  return new Blob([...body, ...directory, end], { type: "application/zip" });
}

function saveBlob(blob, filename) {
  const url = URL.createObjectURL(blob);
  const link = el("a", { href: url, download: filename, hidden: true });
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 120_000);
}

/** The fallback for a set of books too large for one archive: each row's own download, one after another. */
async function downloadEach(list) {
  for (const row of list) {
    if (row.status !== "done" || !row.ui.link?.isConnected) continue;
    row.ui.link.click();
    await new Promise((resolve) => setTimeout(resolve, 350));
  }
}

let downloading = false;
async function downloadAll() {
  // A click that was aimed at something else just before this button appeared is not a request to download.
  if (performance.now() - downloadAllSince < DOWNLOAD_ALL_GUARD_MS) return;
  if (downloading) return;
  downloading = true;
  const done = rows.filter((r) => r.status === "done");
  const results = done.map((r) => r.result);
  // Checking large books takes a moment; say so on the button itself, in place, if it does.
  const busy = setTimeout(() => {
    dom.downloadAll.classList.add("is-busy");
    dom.downloadAll.setAttribute("aria-disabled", "true");
  }, 300);
  try {
    let archive = null;
    try {
      const names = archiveNames(results.map((r) => r.filename));
      archive = await zipStore(results.map((r, i) => ({ name: names[i], blob: r.blob })));
    } catch {
      archive = null; // a book could not be read back: fall through to the separate downloads
    }
    if (archive) {
      const filename = `bookconv-${results.length}-books.zip`;
      saveBlob(archive, filename);
      for (const result of results) result.downloaded = true;
      announce(`Downloading ${filename} with ${plural(results.length, "book", "books")}.`);
    } else {
      await downloadEach(done);
    }
  } finally {
    clearTimeout(busy);
    dom.downloadAll.classList.remove("is-busy");
    dom.downloadAll.removeAttribute("aria-disabled");
    downloading = false;
  }
}

async function copyCommand(btn) {
  const text = btn.dataset.copy ?? "";
  const label = btn.querySelector(".btn-label");
  let copied = false;
  try {
    await navigator.clipboard.writeText(text);
    copied = true;
  } catch {
    const code = btn.parentElement?.querySelector("code");
    if (code) {
      const range = document.createRange();
      range.selectNodeContents(code);
      const selection = getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
    }
  }
  clearTimeout(Number(btn.dataset.timer));
  label.textContent = copied ? "Copied" : "Selected";
  btn.classList.toggle("is-copied", copied);
  announce(copied ? "Command copied." : "Command selected. Copy it with your keyboard.");
  btn.dataset.timer = String(
    setTimeout(() => {
      label.textContent = "Copy";
      btn.classList.remove("is-copied");
    }, 2500),
  );
}

// ---------------------------------------------------------------- events

dom.input.addEventListener("change", () => {
  const files = Array.from(dom.input.files ?? []);
  dom.input.value = "";
  if (files.length) addFiles(files);
});

// The folder picker exists only where the browser can hand over a folder's contents.
if ("webkitdirectory" in dom.folderInput) {
  dom.folderInput.hidden = false;
  dom.folderLabel.hidden = false;
  dom.folderInput.addEventListener("change", () => {
    const { files, folders } = foldersFromPicker(Array.from(dom.folderInput.files ?? []));
    dom.folderInput.value = "";
    if (files.length || folders.length) addFiles(files, folders);
  });
}

const hasFiles = (event) => Array.from(event.dataTransfer?.types ?? []).includes("Files");
let dragDepth = 0;
const endDrag = () => {
  dragDepth = 0;
  document.body.classList.remove("is-dragging");
};
window.addEventListener("dragenter", (event) => {
  if (!hasFiles(event)) return;
  event.preventDefault();
  dragDepth += 1;
  document.body.classList.add("is-dragging");
});
window.addEventListener("dragover", (event) => {
  if (!hasFiles(event)) return;
  event.preventDefault();
  event.dataTransfer.dropEffect = "copy";
});
window.addEventListener("dragleave", (event) => {
  if (!hasFiles(event)) return;
  dragDepth = Math.max(0, dragDepth - 1);
  if (dragDepth === 0) endDrag();
});
window.addEventListener("dragend", endDrag);
window.addEventListener("drop", (event) => {
  endDrag();
  if (!hasFiles(event)) return; // dragged text or links: leave them alone
  event.preventDefault();
  const { files, dirs } = itemsFromTransfer(event.dataTransfer);
  if (!dirs.length) {
    if (files.length) addFiles(files);
    return;
  }
  walking += 1;
  updateChrome();
  announce(dirs.length === 1 ? `Reading the folder ${dirs[0].name}.` : `Reading ${plural(dirs.length, "folder", "folders")}.`);
  (async () => {
    const budget = { books: MAX_ADD + 1, entries: MAX_WALK };
    const folders = [];
    try {
      for (const dir of dirs) folders.push(await walkFolder(dir, budget));
    } finally {
      walking -= 1;
      addFiles(files, folders);
    }
  })();
});

document.addEventListener("paste", (event) => {
  const files = Array.from(event.clipboardData?.files ?? []);
  if (!files.length) return; // ordinary text paste, for example into a Title field
  event.preventDefault();
  addFiles(files);
});

dom.convertAll.addEventListener("click", convertAll);
dom.downloadAll.addEventListener("click", downloadAll);
dom.bulk.addEventListener("change", (event) => {
  const input = event.target;
  if (input instanceof HTMLInputElement && input.checked) retargetAll(input.value);
});
dom.clearAll.addEventListener("click", () => removeRows([...rows], [...dom.notes.children]));
dom.toastUndo.addEventListener("click", undoRemove);
dom.toast.addEventListener("pointerenter", () => holdToast("pointer", true));
dom.toast.addEventListener("pointerleave", () => holdToast("pointer", false));
dom.toast.addEventListener("focusin", () => holdToast("focus", true));
dom.toast.addEventListener("focusout", () => holdToast("focus", false));
document.addEventListener("keydown", (event) => {
  if (!trash || event.key.toLowerCase() !== "z" || !(event.ctrlKey || event.metaKey) || event.shiftKey || event.altKey) return;
  // In a text field the shortcut belongs to the field's own undo.
  const target = event.target;
  if (target instanceof HTMLElement && (target.isContentEditable || target.matches("textarea, select, input:not([type=radio], [type=checkbox], [type=file])"))) return;
  event.preventDefault();
  undoRemove();
});
touchOnly.addEventListener("change", updateChrome);
dom.serverRetry.addEventListener("click", async () => {
  dom.serverRetry.disabled = true;
  const ok = await checkHealth();
  dom.serverRetry.disabled = false;
  if (!ok) announce("The local server is still not reachable.");
});

document.addEventListener("click", (event) => {
  const btn = event.target instanceof Element ? event.target.closest(".btn-copy") : null;
  if (btn) copyCommand(btn);
});

window.addEventListener("beforeunload", (event) => {
  const pending = rows.some(
    (r) => r.status === "queued" || r.status === "converting" || (r.status === "done" && !r.result.downloaded),
  );
  if (pending) event.preventDefault();
});

updateChrome();
checkHealth();
