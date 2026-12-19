const encoder = new TextEncoder();
const decoder = new TextDecoder();
const BADF = 8, EXIST = 20, INVAL = 28, ISDIR = 31, NOENT = 44, NOTDIR = 54, NOTEMPTY = 55;
const DIR = 3, FILE = 4;
const parent = path => path.slice(0, path.lastIndexOf('/')) || '/';

export function run(module, args, input, data) {
  const argv = ['pagemink', ...args].map(s => encoder.encode(s + '\0'));
  const env = [encoder.encode('TMPDIR=/tmp\0')];
  const nodes = new Map(['/', '/in', '/out', '/tmp'].map(path => [path, { type: DIR, path }]));
  nodes.set(input, { type: FILE, bytes: data, size: data.length });
  const fds = new Map([[3, { node: nodes.get('/') }]]);
  let next = 4, memory, stdout = '', stderr = '';
  const view = () => new DataView(memory.buffer);
  const bytes = (p, n) => new Uint8Array(memory.buffer, p, n);
  const put = (p, n) => view().setUint32(p, n, true);
  const wide = (p, n) => view().setBigUint64(p, BigInt(n), true);

  function sizes(list, count, length) {
    put(count, list.length);
    put(length, list.reduce((n, item) => n + item.length, 0));
    return 0;
  }
  function strings(list, pointers, p) {
    for (const item of list) {
      put(pointers, p);
      pointers += 4;
      bytes(p, item.length).set(item);
      p += item.length;
    }
    return 0;
  }
  function pathAt(fd, p, n) {
    const root = fds.get(fd)?.node.path;
    if (!root) return null;
    let path = root;
    for (const part of decoder.decode(bytes(p, n)).split('/')) {
      if (!part || part === '.') continue;
      if (part === '..') {
        if (path === root) return null;
        path = parent(path);
      } else path = (path === '/' ? '' : path) + '/' + part;
    }
    return path;
  }
  function stat(node, p) {
    if (!node) return NOENT;
    bytes(p, 64).fill(0);
    view().setUint8(p + 16, node.type);
    wide(p + 24, 1);
    wide(p + 32, node.size ?? 0);
    return 0;
  }
  function io(write, fd, p, count, result) {
    const handle = fds.get(fd);
    const stream = write && (fd === 1 || fd === 2);
    if (!handle && !stream) return BADF;
    if (handle?.node.type === DIR) return ISDIR;
    let total = 0;
    for (let i = 0; i < count; i++, p += 8) {
      const buffer = bytes(view().getUint32(p, true), view().getUint32(p + 4, true));
      let n = buffer.length;
      if (stream) {
        if (fd === 1) stdout += decoder.decode(buffer);
        else stderr += decoder.decode(buffer);
      } else {
        const { node, pos } = handle;
        if (write) {
          const end = pos + n;
          if (end > node.bytes.length) {
            const larger = new Uint8Array(Math.max(end, node.bytes.length * 2, 4096));
            larger.set(node.bytes);
            node.bytes = larger;
          }
          node.bytes.set(buffer, pos);
          node.size = Math.max(node.size, end);
        } else {
          n = Math.max(0, Math.min(n, node.size - pos));
          buffer.set(node.bytes.subarray(pos, pos + n));
        }
        handle.pos += n;
      }
      total += n;
      if (n < buffer.length) break;
    }
    put(result, total);
    return 0;
  }

  const wasi = {
    args_sizes_get: (a, b) => sizes(argv, a, b),
    args_get: (a, b) => strings(argv, a, b),
    environ_sizes_get: (a, b) => sizes(env, a, b),
    environ_get: (a, b) => strings(env, a, b),
    proc_exit(code) { throw code; },
    clock_time_get(id, precision, p) {
      wide(p, Math.floor(id ? performance.now() * 1e6 : Date.now() * 1e6));
      return 0;
    },
    random_get(p, n) {
      crypto.getRandomValues(bytes(p, n));
      return 0;
    },
    fd_prestat_get(fd, p) {
      if (fd !== 3) return BADF;
      put(p, 0);
      put(p + 4, 1);
      return 0;
    },
    fd_prestat_dir_name(fd, p) {
      if (fd !== 3) return BADF;
      view().setUint8(p, 47);
      return 0;
    },
    fd_fdstat_get(fd, p) {
      if (fd > 2 && !fds.has(fd)) return BADF;
      bytes(p, 24).fill(0);
      view().setUint8(p, fds.get(fd)?.node.type ?? 2);
      wide(p + 8, 0x3fffffff);
      wide(p + 16, 0x3fffffff);
      return 0;
    },
    fd_filestat_get: (fd, p) => fds.has(fd) ? stat(fds.get(fd).node, p) : BADF,
    path_filestat_get: (fd, flags, p, n, out) => stat(nodes.get(pathAt(fd, p, n)), out),
    path_open(fd, lookup, p, n, flags, rights, inherit, mode, out) {
      const path = pathAt(fd, p, n);
      if (!path) return BADF;
      let node = nodes.get(path);
      if (!node) {
        if (!(flags & 1) || !nodes.has(parent(path))) return NOENT;
        if (nodes.get(parent(path)).type !== DIR) return NOTDIR;
        node = { type: FILE, bytes: new Uint8Array(), size: 0 };
        nodes.set(path, node);
      } else if ((flags & 5) === 5) return EXIST;
      if ((flags & 2) && node.type !== DIR) return NOTDIR;
      if (flags & 8) {
        if (node.type === DIR) return ISDIR;
        node.size = 0;
        node.bytes = new Uint8Array();
      }
      put(out, next);
      fds.set(next++, { node, pos: 0 });
      return 0;
    },
    fd_close: fd => fds.delete(fd) ? 0 : BADF,
    fd_read: (...args) => io(false, ...args),
    fd_write: (...args) => io(true, ...args),
    fd_seek(fd, delta, whence, p) {
      const h = fds.get(fd);
      if (!h) return BADF;
      const pos = [0, h.pos, h.node.size][whence] + Number(delta);
      if (pos < 0 || !Number.isSafeInteger(pos)) return INVAL;
      h.pos = pos;
      wide(p, pos);
      return 0;
    },
    path_create_directory(fd, p, n) {
      const path = pathAt(fd, p, n);
      if (!path) return BADF;
      if (nodes.has(path)) return EXIST;
      if (!nodes.has(parent(path))) return NOENT;
      if (nodes.get(parent(path)).type !== DIR) return NOTDIR;
      nodes.set(path, { type: DIR, path });
      return 0;
    },
    path_rename(fd, p, n, dest, q, len) {
      const from = pathAt(fd, p, n), to = pathAt(dest, q, len);
      if (!to || !nodes.has(from) || !nodes.has(parent(to))) return NOENT;
      nodes.set(to, nodes.get(from));
      nodes.delete(from);
      return 0;
    },
    path_unlink_file(fd, p, n) {
      const path = pathAt(fd, p, n);
      if (nodes.get(path)?.type === DIR) return ISDIR;
      return nodes.delete(path) ? 0 : NOENT;
    },
    path_remove_directory(fd, p, n) {
      const path = pathAt(fd, p, n);
      if (!nodes.has(path)) return NOENT;
      if (nodes.get(path).type !== DIR) return NOTDIR;
      for (const key of nodes.keys()) if (parent(key) === path) return NOTEMPTY;
      nodes.delete(path);
      return 0;
    },
    path_readlink: (fd, p, n) => nodes.has(pathAt(fd, p, n)) ? INVAL : NOENT,
    sched_yield: () => 0,
    fd_readdir(fd, p, length, cookie, out) {
      const dir = fds.get(fd)?.node;
      if (!dir) return BADF;
      if (dir.type !== DIR) return NOTDIR;
      let i = 0, used = 0;
      for (const [path, node] of nodes) {
        if (path === '/' || parent(path) !== dir.path || ++i <= cookie) continue;
        const name = encoder.encode(path.slice(path.lastIndexOf('/') + 1));
        const record = new DataView(new ArrayBuffer(24 + name.length));
        record.setBigUint64(0, BigInt(i), true);
        record.setUint32(16, name.length, true);
        record.setUint8(20, node.type);
        new Uint8Array(record.buffer, 24).set(name);
        const n = Math.min(length - used, record.byteLength);
        bytes(p + used, n).set(new Uint8Array(record.buffer, 0, n));
        used += n;
        if (used === length) break;
      }
      put(out, used);
      return 0;
    },
  };

  const instance = new WebAssembly.Instance(module, { wasi_snapshot_preview1: wasi });
  memory = instance.exports.memory;
  try {
    instance.exports._start();
  } catch (code) {
    if (code !== 0) {
      if (code !== 1) throw code;
      return { error: stderr.includes('is DRM-protected') ? 'drm' : 'damaged', stdout };
    }
  }
  const files = new Map();
  for (const [path, node] of nodes) {
    if (path.startsWith('/out/') && node.type === FILE) files.set(path, node.bytes.subarray(0, node.size));
  }
  return { stdout, files };
}
