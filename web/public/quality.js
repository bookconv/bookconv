// What a book contains, what a conversion kept, and what is wrong with it.
const $ = id => document.getElementById(id);
const dialog = $("quality");
const body = $("quality-body");
const number = new Intl.NumberFormat("en");
let job;

function el(tag, text, className) {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  if (className) node.className = className;
  return node;
}

async function show(title, waiting, work, render) {
  job?.abort();
  job = new AbortController();
  const { signal } = job;
  $("quality-title").textContent = title;
  $("quality-status").textContent = waiting;
  body.replaceChildren();
  dialog.hidden = false;
  if (!dialog.open) dialog.showModal();
  try {
    const result = await work(signal);
    if (!signal.aborted) render(result);
  } catch (error) {
    if (!signal.aborted) $("quality-status").textContent = error.message;
  }
}

/** Counts in the original beside counts in the result, with the first things that were lost. */
export function showReport(file, name, options, engine) {
  show("What was kept", "Comparing the original with the result…",
    signal => engine.report(file, { ...options, signal }),
    items => {
      const lost = items.filter(item => item.original !== null && item.kept < item.original);
      const unknown = items.some(item => item.original === null);
      $("quality-status").textContent = unknown
        ? `This is what ${name} contains.`
        : lost.length ? `${lost.length} of ${items.length} kinds of content lost something in ${name}.`
          : `Everything that was counted is also in ${name}.`;
      const table = el("table", undefined, "quality-table");
      const head = el("tr");
      for (const label of unknown ? ["Content", "Found"] : ["Content", "Original", "Kept"]) {
        const cell = el("th", label);
        cell.scope = "col";
        head.append(cell);
      }
      table.createTHead().append(head);
      const rows = table.createTBody();
      for (const item of [...lost, ...items.filter(item => !lost.includes(item))]) {
        const row = rows.insertRow();
        const label = el("th", item.kind);
        label.scope = "row";
        if (lost.includes(item)) {
          row.className = "is-lost";
          const examples = item.lost_examples.filter(Boolean).slice(0, 3);
          if (examples.length) {
            const list = el("small", "Lost, for example: ");
            examples.forEach((example, i) => {
              const text = el("bdi", example);
              list.append(i ? ", " : "", text);
            });
            label.append(list);
          }
        }
        row.append(label);
        if (!unknown) row.append(el("td", number.format(item.original)));
        row.append(el("td", number.format(item.kept)));
      }
      body.append(table, el("p", "The result is read back to count it, so a loss can also come from reading it.", "note"));
    });
}

/** Problems in an EPUB, errors first. */
export function showCheck(file, engine) {
  show("Check book", "Checking " + file.name + "…",
    signal => engine.check(file, { signal }),
    problems => {
      const errors = problems.filter(problem => problem.severity === "error").length;
      const warnings = problems.length - errors;
      const count = (n, word) => `${number.format(n)} ${word}${n === 1 ? "" : "s"}`;
      $("quality-status").textContent = problems.length
        ? `${count(errors, "error")} and ${count(warnings, "warning")} in ${file.name}.`
        : `No problems found in ${file.name}.`;
      const list = el("ul", undefined, "problems");
      for (const problem of problems.slice(0, 200)) {
        const item = el("li");
        item.append(el("b", problem.severity === "error" ? "Error" : "Warning", problem.severity),
          el("span", problem.message), el("small", problem.file));
        list.append(item);
      }
      if (problems.length) body.append(list);
      if (problems.length > 200) body.append(el("p", `${number.format(problems.length - 200)} more are not shown.`, "note"));
      body.append(el("p", "This covers common problems. Stores may also run EPUBCheck, which tests the full standard.", "note"));
    });
}

$("quality-close").onclick = () => dialog.close();
dialog.onclick = event => { if (event.target === dialog) dialog.close(); };
dialog.onclose = () => {
  job?.abort();
  dialog.hidden = true;
};
