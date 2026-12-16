// A topic is also a bookmarkable page. Search matches the visible copy and examples.
import config from "./config.js";

const sync = config.supabaseUrl && config.supabaseKey;
const topics = [
  ["start", "Getting started", "Convert your first book",
    ["Use a file", "Open Converter and choose one or more books. You can also drop files onto the window or paste copied files with Ctrl+V or ⌘V."],
    ["Pick the output", "Choose an output from the list for EPUB or Kobo KEPUB. For a DRM-free Kindle book, choose EPUB or Markdown. Other inputs convert to EPUB."],
    ["Check and save", "Select Convert, then Preview to check the text. Download a copy before refreshing, or turn on Library before you convert."],
    ["Try it without a file", "Choose Try a sample on the converter. Add the story to the queue, then convert it to EPUB. Use the chapter picker to check both chapters.", "#/converter", "Open converter"]],
  ["formats", "Files and images", "Choose the right file",
    ["EPUB and Kobo KEPUB", "Both convert to Markdown, Word, Kindle AZW3, Kindle MOBI, HTMLZ or plain text. EPUB also converts to Kobo KEPUB."],
    ["Markdown files", "Text downloads as an .md file. Books with images or fonts download as a ZIP."],
    ["Extracting a ZIP", "Extract the entire archive into one folder. Keep the Markdown file beside its images folder. Moving only the text file can break relative image links."],
    ["Markdown to EPUB", "Use an .md or .markdown file. For safety the browser converter cannot collect images from other files on your computer. Use the command line to include local images.", "#/formats", "See all supported formats"]],
  ["manuscripts", "Writing an EPUB", "Turn a manuscript into an EPUB",
    ["Start a draft", "Select Paste text in Quick actions. Enter a book title, then type or paste your manuscript. You can try a sample while the text area is empty."],
    ["Create chapters", "Put a space after the # sign. Leave blank lines between paragraphs. Use ## for a section inside a chapter.", "code", "# Arrival\n\nThe boat reached the pier.\n\n## The letter\n\nAn envelope waited on the steps."],
    ["Add metadata", "Set the title, author and language for Markdown, plain text, Word, FictionBook, HTML, HTMLZ or Comic CBZ inputs. Use a language code such as en, hi or pt-BR."],
    ["Revise", "Use Edit text on a pasted draft. Saving changes clears its previous result and keeps the author and language. Download the previous version first if you need both."]],
  ["kindle", "Kindle books", "Convert DRM-free Kindle books",
    ["Supported inputs", "Choose a MOBI, AZW, AZW3 or PRC file. The extension identifies the container. A book protected by DRM cannot be converted."],
    ["EPUB or Markdown", "Choose EPUB for reading apps. Choose Markdown to edit the chapter text. To create Kindle files, start with EPUB or Kobo KEPUB."],
    ["Use one target for a batch", "Add two or more Kindle books. Use “Convert all to” above the list to choose a shared output. You can still change individual books."]],
  ["batches", "Folders and batches", "Process a collection",
    ["Select a folder", "Choose folder includes supported books in subfolders. Browsers without folder selection can still add multiple files. Unsupported files and duplicates appear as notes."],
    ["Limits", "Add up to 500 books at a time. For larger libraries, work in smaller batches."],
    ["Batch output", "“Convert all to” shows the outputs shared by books with a choice. It leaves completed books unchanged."],
    ["Convert and download", "Convert all starts ready books, with up to three conversions at once. The bar tracks completed books. With two or more results, Download all packages the completed files in an archive."],
    ["Undo a removal", "Select Undo after removing a book or clearing the list. You can also press Ctrl+Z or ⌘Z outside an input while Undo is available."]],
  ["reader", "Preview and downloads", "Check your results",
    ["Read text", "Choose Preview on a converted book. In an EPUB, move between chapters with the arrows or jump directly with the chapter picker. Copy chapter copies the current chapter."],
    ["Preview limits", "The reader shows text only. Markdown and plain text previews include the first 4 MiB. EPUB chapters larger than 4 MiB require downloading the book."],
    ["What was kept", "Choose What was kept on a converted book to compare it with the original. The list counts words, headings, links, pictures, footnotes and more, with examples of anything lost."],
    ["Check a book", "Choose Check book on an EPUB to find missing or damaged pictures, missing files, broken links and invalid pages."],
    ["Find a result", "Downloads lists completed results from this queue. Search by name or extension. The filter changes the list only. Download all still includes all completed books."],
    ["Keep a copy", "Downloads does not read your computer’s Downloads folder. Refreshing, closing the tab or removing a book discards its in-memory result.", "#/downloads", "Open downloads"]],
  ["privacy", "Privacy and storage", "What stays on your device",
    ["Browser conversion", "Bookconv runs in your browser using WebAssembly. " + (sync
      ? "Conversion runs locally without an account. Signing in stores new Library books in your account."
      : "Books are never uploaded.")],
    ...(sync ? [["Sign-in checks", "To prevent abuse when you request an email code, your browser sends a hashed browser fingerprint and a random device ID saved in this browser. The server makes a keyed hash of your network address. We keep these records for 30 days and never use them for advertising. We collect none of this when you only convert books."]] : []),
    ["This tab", "Refreshing clears drafts, the queue and Downloads. Your theme and Library setting are saved in this browser."],
    ["Saved books", "Turn on Keep my books in this browser in Library to save new conversions. Turning it off leaves saved books in place.", "#/library", "Open Library"]],
  ["library", "Library", "Keep converted books",
    ["Save new results", "Saving is off by default. When enabled, Library keeps converted files in this browser across visits. Download a separate copy before clearing site data."],
    ["Find a book", "Search by title, author, file name or format. Select Preview to read the text or Download to save the file."],
    ["Remove books", "Delete removes one saved book. Delete all includes books hidden by your search." + (sync ? " When signed in, deleting synced books removes them across devices." : ""), "#/library", "Open Library"]],
  ["terminal", "Command examples", "Use the command line",
    ["Convert one book", "The output extension selects the target format. Quote paths that contain spaces.", "code", 'bookconv convert "A Journey.azw3" "A Journey.epub"'],
    ["Convert EPUB to Word", "Use .docx for Word.", "code", "bookconv convert book.epub book.docx"],
    ["Set EPUB details", "Set details when converting Markdown to EPUB.", "code", 'bookconv convert notes.md notes.epub --title "Field notes" --author "A. Writer" --lang en'],
    ["Convert a directory", "Choose md or epub as the target. Use --out to write to a separate folder. The --force flag overwrites existing results, so leave it off to keep them.", "code", "bookconv batch ./books --to md --out ./converted"],
    ["Check a book", "List missing pictures, broken links and other faults in an EPUB.", "code", "bookconv check book.epub"],
    ["See what was kept", "Add --report to compare the result with the original.", "code", "bookconv convert book.epub book.docx --report"],
    ["Inspect a book", "Read metadata before converting an EPUB or Kindle file.", "#/cli", "Open copyable commands"]],
  ["help", "Troubleshooting", "Fix common problems",
    ["The file cannot be read", "Open the original in a reading app. Confirm it is a supported DRM-free file. If it is damaged, export a fresh copy. Renaming the extension does not convert the content."],
    ["Conversion fails", "Correct a flagged language code or title. If a large batch times out, convert one book at a time. For details run bookconv convert in a terminal."],
    ["Missing images", "Extract all files in the ZIP and keep their folder structure. For Markdown manuscripts with local images, convert the original file from the command line.", "#/cli", "View commands"]],
];

const $ = id => document.getElementById(id);
const search = $("doc-search");
const list = $("topics");
const picker = $("topic-select");
const article = $("article");
const path = topic => "#/docs/" + topic[0];
function node(tag, text, href) {
  const item = document.createElement(tag);
  item.textContent = text;
  if (href) item.href = href;
  return item;
}

let displayed;
let part = 0;
function render(topic, matches) {
  list.replaceChildren();
  picker.replaceChildren();
  picker.hidden = !matches.length;
  for (const item of matches) {
    const link = node("a", item[1], path(item));
    if (item === topic) link.setAttribute("aria-current", "page");
    list.append(link);
    picker.add(new Option(item[1], path(item), false, item === topic));
  }
  displayed = topic;
  part = 0;
  layout();
}

// Pack complete sections into the available reading area. Reflow when the
// sidebar toggles, the font loads, or a phone changes orientation.
function layout() {
  if (!article.clientHeight) return;
  article.replaceChildren();
  if (!displayed) {
    article.append(node("h3", "No topics found"), node("p", "Try a format like EPUB or a task like download."));
    return;
  }
  const topic = displayed;
  const title = node("h3", topic[2]);
  const body = node("div", "");
  body.className = "sections";
  const pager = node("nav", "");
  pager.setAttribute("aria-label", "Article pages");
  article.append(title, body, pager);
  const groups = [[]];
  for (const [heading, text, type, value] of topic.slice(3)) {
    const section = node("section", "");
    section.append(node("h4", heading), node("p", text));
    if (type === "code") section.append(node("pre", value));
    else if (type) section.append(node("a", value, type));
    body.append(section);
    if (body.scrollHeight > body.clientHeight + 1 && groups.at(-1).length) {
      groups.push([]);
      body.replaceChildren(section);
    }
    groups.at(-1).push(section);
  }
  part = Math.min(part, groups.length - 1);
  const index = topics.indexOf(topic);
  const previous = node("button", "‹ Previous");
  const next = node("button", "Next ›");
  const number = node("span", "");
  number.setAttribute("role","status");
  pager.append(previous, number, next);
  function show() {
    body.replaceChildren(...groups[part]);
    body.scrollTop = 0;
    previous.disabled = !part && !index;
    next.disabled = part === groups.length - 1 && index === topics.length - 1;
    number.textContent = groups.length > 1 ? `Page ${part+1} of ${groups.length}` : `Topic ${index+1} of ${topics.length}`;
  }
  previous.onclick = () => {
    if (!part) location.hash = path(topics[index-1]);
    else { part--; show(); }
  };
  next.onclick = () => {
    if (part === groups.length - 1) location.hash = path(topics[index+1]);
    else { part++; show(); }
  };
  show();
}
new ResizeObserver(layout).observe(article);
document.fonts.ready.then(layout);
export function showDocs(slug) {
  search.value = "";
  render(topics.find(item => item[0] === slug) || topics[0], topics);
}
picker.onchange = () => { location.hash = picker.value; };
search.oninput = () => {
  const query = search.value.toLowerCase().trim();
  const matches = topics.filter(item => item.flat().join(" ").toLowerCase().includes(query));
  render(matches[0], matches);
};
search.onkeydown = event => {
  if (event.key === "Enter" && picker.value) location.hash = picker.value;
};
