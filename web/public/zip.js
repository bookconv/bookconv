const ZIP_MAX_BYTES = 0x7fffffff; // no zip64: past 2 GB the books download one by one
const ZIP_MAX_ENTRIES = 60_000;
const CRC_CHUNK = 8 * 1024 * 1024;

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
export function archiveNames(names) {
  const used = new Set();
  return names.map((raw) => {
    let clean = String(raw).replace(/[\\/\u0000-\u001f\u007f]/g, "_");
    if (/^\.*$/.test(clean)) clean = "book";
    const dot = clean.toLowerCase().endsWith(".kepub.epub") ? clean.length - 11 : clean.lastIndexOf(".");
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
export async function zipStore(entries) {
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
