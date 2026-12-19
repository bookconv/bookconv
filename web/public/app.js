import { showDocs } from "./docs.js";
import { preview } from "./preview.js";
import { archiveNames, zipStore } from "./zip.js";
import { showCheck, showReport } from "./quality.js";
import { setupAccount } from "./account-ui.js";
import * as library from "./library.js";
import { Engine, detect, formats } from "./engine.js";

const engine = new Engine();
window.addEventListener("pagehide", event => {
  if (!event.persisted) engine.dispose();
});

const labels = {
  epub: "EPUB", md: "Markdown", docx: "Word", azw3: "Kindle AZW3", mobi: "Kindle MOBI",
  "kepub.epub": "Kobo KEPUB", htmlz: "HTMLZ", txt: "Plain text", fb2: "FictionBook",
  html: "HTML", cbz: "Comic CBZ", azw: "Kindle AZW", prc: "Kindle PRC",
};
const aliases = { markdown: "md", kepub: "kepub.epub", "fb2.zip": "fb2", htm: "html", xhtml: "html" };
const canonical = ext => aliases[ext] ?? ext;
const editable = new Set(["md", "txt", "docx", "fb2", "html", "htmlz", "cbz"]);
const HIDDEN_FIELDS = new Set(["title", "author", "identifier", "size"]);
const MAX_CONVERTING = 3;
const MAX_READING = 4;
const SLOW_AFTER_MS = 15_000;
const UNDO_MS = 10_000;
const DOWNLOAD_ALL_GUARD_MS = 400;
const MAX_ADD = 500; // books taken from one drop or one choice
const MAX_WALK = 50_000; // folder entries looked at in one drop
const appleKeyboard = /Mac|iPhone|iPad/.test(navigator.platform ?? "");
const UNDO_KEYS = appleKeyboard ? "Command+Z" : "Ctrl+Z";
const touchOnly = matchMedia("(hover: none)");

const $ = (id) => document.getElementById(id);
$("paste-key").textContent = appleKeyboard ? "⌘" : "Ctrl";
const systemTheme = matchMedia("(prefers-color-scheme: dark)");
let theme;
try { theme = localStorage.getItem("pagemink-theme"); } catch { /* Storage may be disabled. */ }

function applyTheme() {
  const dark = theme ? theme === "dark" : systemTheme.matches;
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  document.querySelector('meta[name="theme-color"]').content = dark ? "#101114" : "#ffffff";
  $("theme").setAttribute("aria-pressed", String(dark));
  $("theme").title = dark ? "Switch to light mode" : "Switch to dark mode";
}
applyTheme();
systemTheme.addEventListener("change", applyTheme);
$("theme").addEventListener("click", () => {
  theme = document.documentElement.dataset.theme === "dark" ? "light" : "dark";
  applyTheme();
  try { localStorage.setItem("pagemink-theme", theme); } catch { /* Use the current tab only. */ }
});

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
};

/** @type {Array<object>} */
const rows = [];
let nextId = 1;
let reading = 0;
let converting = 0;
let trash = null; // { items: [{ row, index }], notes: [li], timer }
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
  const dot = name.lastIndexOf(".");
  return dot <= 0 ? "" : name.slice(dot + 1).toLowerCase();
}

/** The binary prints "1 images"; fix the grammar without touching the numbers. */
function tidySummary(text) {
  return text.replace(/\b1 ([a-z]+)s\b/g, "1 $1");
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

function failure(phase, error) {
  return { phase, message: error.message, retryable: ["crashed", "aborted"].includes(error.code), edited: false };
}

// ---------------------------------------------------------------- adding files

const extensions = Object.keys(formats);
dom.input.accept = extensions.map(ext => "." + ext).join(",");
const SUPPORTED = "Supported: " + extensions.join(", ").toUpperCase() + ".";
const mono = (text) => el("span", { class: "mono", translate: "no", text });
/** Dot files (.DS_Store and the like) and archive leftovers are never books and are passed over silently. */
const isHiddenName = (name) => name.startsWith(".") || name === "__MACOSX";

/**
 * Add loose files and the contents of folders.
 * A folder is { name, files, unsupported, unreadable, cut }: its books, and counts of what was left out.
 * Loose files that cannot be added get a note each; a folder gets one note per reason.
 */
function addFiles(files, folders = []) {
  if (currentPage !== "converter") location.hash = "#/converter";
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
      targets: formats[kind],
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
    const kind = detect(file.name);
    if (!kind) {
      const ext = extensionOf(file.name);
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
      const outcome = take(file, detect(file.name));
      if (outcome === "twin") twins += 1;
      else if (outcome === "added") taken += 1;
    }
    const other = folder.unsupported;
    if (other) {
      notes.push(
        addNote(name, [
          `${plural(other, "file", "files")} in `,
          mono(name),
          other === 1 ? " has an unsupported format." : " have unsupported formats.",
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
  return added;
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
      if (!detect(entry.name)) {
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
    if (!detect(file.name)) {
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
  const ctrl = new AbortController();
  row.ctrl = ctrl;
  try {
    const info = await engine.inspect(row.file, { signal: ctrl.signal });
    if (ctrl.signal.aborted) return;
    row.info = info;
    row.target ??= row.targets[0];
    row.status = info.drm === true || /^yes\b/i.test(info.drm) ? "blocked" : "ready";
    row.error = null;
  } catch (err) {
    if (ctrl.signal.aborted) return;
    row.status = "failed";
    row.error = failure("info", err);
  } finally {
    reading -= 1;
    if (row.ctrl === ctrl) row.ctrl = null;
    if (!ctrl.signal.aborted) {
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

  const options = { to: row.target, signal: ctrl.signal };
  if (row.ui.details && row.target === "epub") {
    for (const [key, value] of Object.entries(row.opts)) {
      if (value.trim()) options[key] = value.trim();
    }
  }
  try {
    const { blob, name, summary, milliseconds, zipped } = await engine.convert(row.file, options);
    if (ctrl.signal.aborted) return;
    row.result = {
      url: URL.createObjectURL(blob), blob, filename: name, size: blob.size,
      summary: tidySummary(summary || ""), ms: milliseconds, isZip: zipped, downloaded: false, options,
    };
    row.status = "done";
    announce(`Converted ${row.file.name} to ${name} in ${formatMs(milliseconds)}.`);
    if (keepBooks.checked) saveBook(row, options);
  } catch (err) {
    if (ctrl.signal.aborted) return;
    row.status = "failed";
    row.error = failure("convert", err);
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
  root.prepend(fileMark(row.kind));
  row.ui = { root, id, target, action, opts, out, remove, targetKey: "", inputs: [], details: null };
  if (editable.has(canonical(row.kind))) buildOptions(row);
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
    const next = ui.action.querySelector("button:not(:disabled), a[href]") ?? ui.out.querySelector("button, a[href]");
    (next ?? ui.remove).focus();
  }
}

function renderIdentity(row) {
  const { id } = row.ui;
  const nodes = [];
  let lead = true;
  if (canonical(row.kind) !== "md") {
    if (row.status === "info") {
      nodes.push(el("span", { class: "skel skel-title", "aria-hidden": "true" }));
      lead = false;
    } else if (row.info) {
      const { title, author } = row.info;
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
  const waiting = row.status === "info" && "Reading details…";
  const fileLine = el(
    "p",
    { class: lead ? "row-file is-lead" : "row-file" },
    fileName(row.file.name),
    el("span", { class: "size", text: formatBytes(row.file.size) }),
    row.draft && !["info", "queued", "converting"].includes(row.status) &&
      button("Edit text", {
        cls: "preview-btn edit-draft", ariaLabel: "Edit text of " + row.file.name,
        onClick: () => openEditor(row),
      }),
    ["epub", "kepub.epub"].includes(canonical(row.kind)) && row.info && row.status !== "blocked" &&
      button("Check book", {
        cls: "preview-btn", ariaLabel: "Check " + row.file.name + " for problems",
        onClick: (event) => {
          event.currentTarget.focus({ preventScroll: true });
          showCheck(row.file, engine);
        },
      }),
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
    const shown = row.info.details.filter(([label, value]) => !HIDDEN_FIELDS.has(label.toLowerCase()) && value != null && value !== "");
    if (shown.length) {
      const dl = el("dl", { class: "meta" });
      for (const [label, value] of shown) {
        dl.append(el("div", null, el("dt", { text: label }), el("dd", { text: String(value) })));
      }
      nodes.push(dl);
    }
  }
  id.replaceChildren(...nodes);
}

function targetControl(targets, name, label, change) {
  if (targets.length === 1) {
    return button(labels[targets[0]], { onClick: () => change(targets[0]) });
  }
  if (targets.length > 2) {
    const select = el("select", { class: "output", "aria-label": label });
    if (name === "bulk") {
      const mixed = new Option("Mixed formats", "");
      mixed.disabled = true;
      select.add(mixed);
    }
    for (const t of targets) select.add(new Option(labels[t], t));
    select.onchange = () => change(select.value);
    return select;
  }
  const seg = el("div", { class: "seg" });
  for (const t of targets) {
    const id = name + "-" + t;
    const radio = el("input", { type: "radio", class: "sr-only", name, id, value: t });
    radio.onchange = () => change(t);
    seg.append(radio, el("label", { htmlFor: id, text: labels[t] }));
  }
  return seg;
}

function syncTarget(container, value) {
  const select = container.querySelector("select");
  if (select) select.value = value;
  for (const input of container.querySelectorAll("input")) input.checked = input.value === value;
}

function renderTarget(row, busy) {
  const { ui, targets } = row;
  if (targets.length < 2) return;
  const key = row.status === "info" ? "wait" : row.info ? "choice" : "";
  if (key !== ui.targetKey) {
    ui.targetKey = key;
    ui.target.replaceChildren();
    if (key === "wait") {
      ui.target.append(el("span", { class: "ctl-label", text: "Convert to" }),
        el("span", { class: "skel skel-seg", "aria-hidden": "true" }));
    } else if (key) {
      const control = targetControl(targets, "to-" + row.id, "Output format for " + row.file.name, t => {
        setTarget(row, t);
        updateChrome();
      });
      ui.target.append(el("fieldset", { class: "target-set" },
        el("legend", { class: "ctl-label", text: "Convert to" }), control));
      syncTarget(ui.target, row.target);
    }
  }
  for (const input of ui.target.querySelectorAll("input, select")) input.disabled = busy || row.status === "blocked";
}

function setTarget(row, t) {
  if (row.target === t) return;
  row.target = t;
  syncTarget(row.ui.target, t);
  if (row.status === "done" || (row.status === "failed" && row.error?.phase === "convert")) {
    dropResult(row);
    row.error = null;
    row.status = "ready";
    renderRow(row);
  } else if (row.status === "ready") {
    // The Convert button's accessible name includes the target.
    renderAction(row);
  }
}

function canRetarget(row) {
  return row.targets.length > 1 && (row.status === "info" || row.status === "ready" ||
    (row.status === "failed" && row.error.phase === "convert"));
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
      const single = row.targets.length === 1;
      nodes.push(
        button(single ? `Convert to ${labels[row.target]}` : "Convert", {
          cls: "btn btn-act",
          ariaLabel: `Convert to ${labels[row.target]}: ${row.file.name}`,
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
        button("Preview", {
          cls: "preview-btn", ariaLabel: "Preview " + r.filename,
          onClick: (event) => {
            // Some browsers don't focus a clicked button before opening a dialog.
            event.currentTarget.focus({ preventScroll: true });
            preview(r, row.target, engine);
          },
        }),
        button("What was kept", {
          cls: "preview-btn", ariaLabel: "See what was kept in " + r.filename,
          onClick: (event) => {
            event.currentTarget.focus({ preventScroll: true });
            showReport(row.file, r.filename, r.options, engine);
          },
        }),
        r.summary && el("span", { class: "out-summary", text: r.summary }),
        r.isZip && el("span", { text: "The ZIP includes the Markdown file and its images or fonts." }),
      ),
    );
  } else if (row.status === "failed") {
    const error = row.error;
    const name = row.file.name;
    const again = error.retryable || error.edited;
    const lead = error.phase === "info" ? "Could not read this book." : "The conversion failed.";
    const text = el("p", { class: "err-text" }, el("span", { class: "err-lead", text: lead }), " ", error.message);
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
    out.replaceChildren(
      el(
        "p",
        { class: "drm", id: `why-${row.id}` },
        icon("lock"),
        el("span", {
          text: "This book is protected by DRM, so it cannot be converted.",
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
  dom.queue.hidden = !any;
  dom.drop.classList.toggle("is-compact", any);
  $("more-text").hidden = !any;
  document.querySelector(".quick").hidden = any;
  dom.chooseLabel.classList.toggle("btn-primary", !any);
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
  $("download-count").textContent = done.length;
  if (currentPage === "downloads") renderResults();
  const progress = $("batch-progress");
  progress.hidden = rows.length < 2;
  progress.max = Math.max(rows.length, 1);
  progress.value = done.length;

  const active = document.activeElement;
  const showConvert = ready > 0;
  const showDownload = done.length >= 2;
  const losesFocus = (!showConvert && active === dom.convertAll) || (!showDownload && active === dom.downloadAll);
  if (showDownload && dom.downloadAll.hasAttribute("data-off")) downloadAllSince = performance.now();
  setOff(dom.convertAll, !showConvert);
  setOff(dom.downloadAll, !showDownload);
  dom.downloadAll.classList.toggle("btn-primary", showDownload && !showConvert);
  if (losesFocus) (showDownload ? dom.downloadAll : dom.queueTitle).focus();

  // Only offer outputs shared by every pending book with a choice.
  const open = rows.filter(canRetarget);
  const common = open.length < 2 ? [] : open[0].targets.filter(t => open.every(r => r.targets.includes(t)));
  const key = common.join(",");
  if (key !== dom.bulk.dataset.targets) {
    const focused = dom.bulk.contains(active);
    dom.bulk.dataset.targets = key;
    dom.bulk.hidden = !key;
    dom.bulk.replaceChildren();
    if (key) dom.bulk.append(el("span", { class: "bulk-label", text: "Convert all to" }),
      targetControl(common, "bulk", "Convert all to", retargetAll));
    if (focused) (dom.bulk.querySelector("select, input, button") ?? dom.queueTitle).focus();
  }
  const chosen = new Set(open.map(r => r.target ?? r.targets[0]));
  syncTarget(dom.bulk, chosen.size === 1 ? [...chosen][0] : "");
}

function retargetAll(t) {
  let count = 0;
  for (const row of rows.filter(canRetarget)) {
    if (!row.targets.includes(t)) continue;
    setTarget(row, t);
    count += 1;
  }
  updateChrome();
  if (count) announce(`${plural(count, "book", "books")} set to ${labels[t]}.`);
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
      const filename = `pagemink-${results.length}-books.zip`;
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

// Keep unfinished drafts in the dialog, never in persistent storage.
const editor = $("editor");
const manuscript = $("draft-text");
const draftTitle = $("draft-title");
let sampling = false;
let editing = null;
let scratch = { title: "", text: "" };

function updateDraft() {
  const text = manuscript.value.trim();
  const count = text.split(/\s+/).filter((word) => /[\p{L}\p{N}]/u.test(word)).length;
  $("words").textContent = plural(count, "word", "words");
  $("add-draft").disabled = !text;
  $("sample").hidden = !!editing || !!manuscript.value;
}
function openEditor(row = null) {
  editing = row;
  draftTitle.value = row ? row.opts.title : scratch.title;
  manuscript.value = row ? row.draft : scratch.text;
  manuscript.setSelectionRange(0, 0);
  $("editor-title").textContent = row ? "Edit manuscript" : "Text to EPUB";
  $("add-draft").textContent = row ? "Save changes" : "Add to queue";
  $("close-editor").setAttribute("aria-label", row ? "Cancel changes" : "Close editor");
  updateDraft();
  editor.hidden = false;
  editor.showModal();
  manuscript.scrollTop = 0;
}
$("write").addEventListener("click", () => openEditor());
$("close-editor").addEventListener("click", () => editor.close());
editor.addEventListener("close", () => {
  if (!editing && !sampling) scratch = { title: draftTitle.value, text: manuscript.value };
  sampling = false;
  editing = null;
  editor.hidden = true;
  $("draft").reset();
});
manuscript.addEventListener("input", updateDraft);
$("sample").addEventListener("click", () => {
  if (!draftTitle.value) draftTitle.value = "The Night Ferry";
  manuscript.value = `# The crossing

Every Friday the last ferry carried a single passenger and a sack of letters. This week the passenger was me.

# The island

A lantern swung over the landing. Beneath it, someone had painted a message on the boards.

> Leave the letters. Take the light.`;
  updateDraft();
  manuscript.focus();
  manuscript.setSelectionRange(0, 0);
  manuscript.scrollTop = 0;
});
$("draft").addEventListener("submit", (event) => {
  event.preventDefault();
  if (!manuscript.value.trim()) return;
  const title = draftTitle.value.trim() || "Untitled book";
  const stem = title.replace(/[^\p{L}\p{N} -]/gu, "").trim().slice(0, 80) || "book";
  const file = new File([manuscript.value], stem + ".md", { type: "text/markdown" });
  const row = editing ?? addFiles([file])[0];
  if (!row) return;
  if (editing) {
    if (row.draft === manuscript.value && row.opts.title === title) {
      editor.close();
      return;
    }
    dropResult(row);
    row.file = file;
    row.error = row.info = row.target = null;
    row.status = "info";
    row.started = false;
    row.ui.targetKey = "";
    announce("Manuscript updated. Convert again to download your changes.");
  }
  row.draft = manuscript.value;
  row.opts.title = title;
  $("opt-title-" + row.id).value = title;
  row.ui.details.open = true;
  renderRow(row);
  updateChrome();
  pump();
  if (!editing) $("draft").reset();
  editor.close();
  row.ui.details.querySelector("summary").focus();
});

document.addEventListener("paste", (event) => {
  if (editor.open) return;
  const files = Array.from(event.clipboardData?.files ?? []);
  if (!files.length) return; // ordinary text paste, for example into a Title field
  event.preventDefault();
  addFiles(files);
});

dom.convertAll.addEventListener("click", convertAll);
dom.downloadAll.addEventListener("click", downloadAll);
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
document.addEventListener("click", (event) => {
  const btn = event.target instanceof Element ? event.target.closest(".btn-copy") : null;
  if (btn) copyCommand(btn);
});

window.addEventListener("beforeunload", (event) => {
  const pending = rows.some(
    (r) => r.status === "queued" || r.status === "converting" || (r.status === "done" && !r.result.downloaded && !r.result.libraryId),
  );
  if (pending) event.preventDefault();
});

// Hash navigation keeps File objects and download URLs alive in the current tab.
const pages = new Map(Array.from(document.querySelectorAll("[data-page]"), page => [page.dataset.page, page]));
const mobile = matchMedia("(max-width: 760px), (max-height: 540px)");
let currentPage;
let focusSearch = false;

function rail(open) {
  $("rail").hidden = !open;
  document.body.classList.toggle("rail-open", open);
  $("menu").setAttribute("aria-expanded", String(open));
  $("tool").inert = mobile.matches && open;
}
$("menu").onclick = () => {
  rail($("rail").hidden);
  if (mobile.matches && !$("rail").hidden) $("rail").querySelector("a").focus();
};
mobile.onchange = () => rail(!mobile.matches);
rail(!mobile.matches);
document.addEventListener("keydown", event => {
  if (document.querySelector("dialog[open]")) return;
  if (event.key === "Escape" && mobile.matches && !$("rail").hidden) {
    rail(false);
    $("menu").focus();
  }
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
    event.preventDefault();
    $("search").click();
  }
});
document.addEventListener("click", event => {
  if (!mobile.matches || $("rail").hidden || event.target.closest("#menu")) return;
  if (event.target.closest("a") || !event.target.closest("#rail")) rail(false);
});

// The same format list drives the picker, the queue and the reference page.
function fileMark(ext) {
  const format = canonical(ext);
  const type = ["epub", "kepub.epub"].includes(format) ? "epub"
    : ["azw", "prc", "azw3", "mobi"].includes(format) ? "kindle" : "markdown";
  const mark = $("marks").content.querySelector("." + type).cloneNode(true);
  if (type === "markdown" && format !== "md") mark.replaceChildren(icon("docs"));
  return mark;
}

const routes = document.querySelector(".routes");
for (const ext of extensions.filter(key => canonical(key) === key)) {
  const inputs = extensions.filter(key => canonical(key) === ext);
  const outputs = formats[ext].map(key => labels[key]).join(", ");
  routes.append(el("div", null,
    el("dt", null, fileMark(ext), el("span", null, labels[ext],
      el("small", { text: inputs.map(key => "." + key).join(", ") }))),
    el("dd", null, el("span", { class: "sr-only", text: "Converts to " }), icon("out"), outputs)));
}

const account = setupAccount(() => {
  if (currentPage === "library") refreshLibrary();
}, formatBytes);
const keepBooks = $("keep-books");
const preference = "pagemink-keep-books";
try { keepBooks.checked = localStorage.getItem(preference) === "true"; } catch { keepBooks.checked = false; }
keepBooks.onchange = () => {
  try {
    localStorage.setItem(preference, String(keepBooks.checked));
    $("library-error").textContent = "";
  } catch {
    $("library-error").textContent = "This setting only applies to this tab.";
  }
};
window.addEventListener("storage", event => {
  if (event.key === preference || event.key === null) keepBooks.checked = event.newValue === "true";
});

async function saveBook(row, options) {
  const result = row.result;
  try {
    result.libraryId = await library.add({
      name: result.filename, blob: result.blob, format: row.target,
      title: options.title || row.info.title || row.file.name.slice(0, -row.kind.length - 1),
      author: options.author || row.info.author || "",
    }, account?.owner);
  } catch {
    const message = "Could not save " + result.filename + " in Library. Download a copy from Downloads.";
    addNote(result.filename, [message]);
    announce(message);
    updateChrome();
  }
}

let saved = [];
const searchBooks = $("library-search");
async function refreshLibrary() {
  try {
    saved = (await library.list()).filter(book => !account?.owner || !book.owner || book.owner === account.owner);
    $("usage").textContent = formatBytes(await library.usage(saved)) + " used";
    $("library-tools").hidden = !saved.length;
    if (!saved.length) searchBooks.value = "";
    renderLibrary();
  } catch {
    $("library-error").textContent = "Could not open Library. Check your browser’s storage settings.";
  }
}

async function deleteBooks(book) {
  const owner = account?.owner;
  const question = book ? `Delete “${book.title}” from Library?` : "Delete all saved books from Library?";
  if (!confirm(question + (owner ? " Synced books will be deleted on all devices." : ""))) return;
  try {
    if (book) await library.remove(book.id, owner);
    else await library.clear(owner);
    for (const row of rows) {
      if (row.result && (!book || row.result.libraryId === book.id)) delete row.result.libraryId;
    }
    announce(book ? "Book deleted." : "All saved books deleted.");
    if (currentPage === "library") (book && saved.length > 1 ? searchBooks : keepBooks).focus();
  } catch {
    $("library-error").textContent = "Could not delete saved books. Try again.";
  }
}

async function useBook(book, read) {
  try {
    const { blob } = await library.get(book.id);
    if (read) {
      preview({ blob, filename: book.name, isZip: book.name.endsWith(".zip") }, book.format, engine);
    } else saveBlob(blob, book.name);
  } catch {
    $("library-error").textContent = "Could not open this saved book.";
    refreshLibrary();
  }
}

function renderLibrary() {
  const query = searchBooks.value.trim().toLowerCase();
  const entries = saved.filter(book => [book.title, book.author, book.name, labels[book.format]]
    .some(value => value?.toLowerCase().includes(query)));
  $("library-empty").textContent = !saved.length ? "No saved books yet." : entries.length ? "" : "No matching books.";
  const focused = document.activeElement;
  const selected = focused?.closest?.("#saved li");
  const index = selected && Array.from(selected.querySelectorAll("button")).indexOf(focused);
  $("saved").replaceChildren(...entries.map(book => {
    const details = [book.author || "Unknown author", labels[book.format], formatBytes(book.size),
      new Date(book.date).toLocaleDateString()].join(" · ");
    return el("li", { id: "saved-" + book.id }, fileMark(book.format),
      el("div", { class: "result-file" }, el("b", { text: book.title }), el("small", { text: details })),
      el("div", { class: "actions" },
        button("Preview", { cls: "btn btn-quiet", ariaLabel: "Preview " + book.name,
          onClick: event => { event.currentTarget.focus(); useBook(book, true); } }),
        button("Download", { ariaLabel: "Download " + book.name, onClick: () => useBook(book, false) }),
        button("Delete", { cls: "btn btn-quiet delete", ariaLabel: "Delete " + book.name, onClick: () => deleteBooks(book) })));
  }));
  if (selected) $(selected.id)?.querySelectorAll("button")[index]?.focus({ preventScroll: true });
}
searchBooks.oninput = renderLibrary;
$("delete-all").onclick = () => deleteBooks();
library.events.addEventListener("change", () => {
  if (currentPage === "library") refreshLibrary();
});

function renderResults() {
  const results = rows.filter(row => row.status === "done");
  const query = $("filter").value.trim().toLowerCase();
  const entries = results.filter(row => row.result.filename.toLowerCase().includes(query));
  $("empty-downloads").hidden = results.length > 0;
  $("filter").parentElement.hidden = results.length === 0;
  $("save-all").hidden = results.length < 2;
  $("no-results").hidden = !results.length || entries.length > 0;
  const existing = new Map(Array.from($("results").children, li => [li.dataset.result, li]));
  for (const row of entries) {
    const result = row.result;
    const key = String(row.id);
    const item = existing.get(key);
    if (item && item.querySelector("a").href === result.url) {
      existing.delete(key);
      continue;
    }
    const link = el("a", { class: "btn", download: result.filename, href: result.url, "aria-label": "Download " + result.filename }, icon("download"), "Download");
    link.onclick = () => { result.downloaded = true; };
    const read = button("Preview", {
      cls: "btn btn-quiet", ariaLabel: "Preview " + result.filename,
      onClick: () => { read.focus(); preview(result, row.target, engine); },
    });
    const li = el("li", { "data-result": key },
      fileMark(row.target),
      el("div", {class:"result-file"}, fileName(result.filename), el("small",{text:formatBytes(result.size)})),
      read, link);
    $("results").append(li);
  }
  for (const item of existing.values()) item.remove();
}
$("filter").oninput = renderResults;
$("save-all").onclick = async () => {
  $("save-all").disabled = true;
  try { await downloadAll(); } finally { $("save-all").disabled = false; }
};

function route(initial = false) {
  const [, key, slug] = location.hash.split("/");
  currentPage = pages.has(key) ? key : "converter";
  for (const [id, page] of pages) page.hidden = id !== currentPage;
  for (const link of $("rail").querySelectorAll("nav a")) {
    if (link.hash === "#/" + currentPage) {
      link.setAttribute("aria-current","page");
      const name = link.childNodes[1].textContent.trim();
      $("current-page").textContent = name;
      document.title = name + " · pagemink";
    } else link.removeAttribute("aria-current");
  }
  if (currentPage === "docs") showDocs(slug);
  if (currentPage === "library") {
    refreshLibrary();
    if (!initial) account?.sync();
  }
  pages.get(currentPage).scrollTop = 0;
  if (currentPage === "downloads") renderResults();
  else $("results").replaceChildren();
  if (mobile.matches) rail(false);
  $("tool").scrollTop = 0;
  // The browser moves focus for the native skip link before hashchange fires.
  if (!initial && location.hash !== "#tool") $("tool").focus({ preventScroll: true });
  if (focusSearch) {
    $("doc-search").focus();
    focusSearch = false;
  }
}
$("search").onclick = () => {
  focusSearch = true;
  if (location.hash === "#/docs") route();
  else location.hash = "#/docs";
};
$("more-text").onclick = () => openEditor();
$("try-book").onclick = () => {
  openEditor();
  sampling = true;
  manuscript.value = draftTitle.value = "";
  updateDraft();
  $("sample").click();
};
window.addEventListener("hashchange", () => route());
route(true);

updateChrome();

// reference/overview.csv: route, matched books, total seconds, ratio, median peak MiB.
const benchmarks = [
  ["EPUB to legacy MOBI", 300, 3.920, 230.243, 58.74, 7.88, 169.61],
  ["EPUB to AZW3", 300, 2.844, 166.561, 58.56, 6.42, 151.73],
  ["EPUB to TXT", 300, 3.086, 129.880, 42.08, 6.93, 104.20],
  ["Markdown to EPUB", 300, 5.833, 239.571, 41.07, 7.24, 175.33],
  ["EPUB to DOCX", 300, 6.354, 250.474, 39.42, 8.40, 131.12],
  ["EPUB to HTMLZ", 300, 4.956, 154.647, 31.20, 4.91, 160.46],
  ["AZW3 to EPUB", 300, 6.664, 180.711, 27.12, 10.52, 131.66],
  ["EPUB to Markdown", 300, 5.328, 140.184, 26.31, 9.79, 103.03],
  ["EPUB to Kobo KEPUB", 300, 5.017, 122.953, 24.50, 5.84, 97.78],
  ["MOBI to EPUB", 299, 8.300, 190.854, 23.00, 11.56, 148.06],
];
const benchmark = $("benchmark");
for (const [route] of benchmarks) benchmark.add(new Option(route));
function compare() {
  const [route, count, first, second, ratio, memoryA, memoryB] = benchmarks[benchmark.selectedIndex];
  const body = document.querySelector(".tbl-num tbody");
  body.replaceChildren(el("tr", { class: "grp" },
    el("th", { colSpan: 4, scope: "rowgroup" }, route + ", " + count + " books ",
      el("strong", { text: ratio.toFixed(2) + "× as fast" }))));
  document.querySelectorAll(".timing").forEach((line, i) => {
    const seconds = i ? second : first;
    const total = seconds.toFixed(3) + NBSP + "s";
    const bar = line.querySelector("progress");
    bar.max = Math.max(first, second);
    bar.value = seconds;
    line.querySelector("span").textContent = total;
    body.append(el("tr", null,
      el("th", { scope: "row" }, line.querySelector("b").textContent + " ",
        el("span", { class: "ver", text: i ? "9.20.0" : "0.2.0" })),
      el("td", { text: total }),
      el("td", { text: (seconds * 1000 / count).toFixed(1) + NBSP + "ms" }),
      el("td", { text: (i ? memoryB : memoryA).toFixed(2) + NBSP + "MiB" })));
  });
}
benchmark.onchange = compare;
compare();
