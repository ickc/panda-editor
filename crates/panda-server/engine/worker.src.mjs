// The engine page's worker (DESIGN, "The Site view in the App Store
// build"): libpandoc.wasm, run by the web view's own engine, answering
// para's calls. Bundled into worker.js by build.sh (with libpandoc's
// browser host, wasm/browser.mjs and wasm/wasm-filter.mjs, and
// @bjorn3/browser_wasi_shim); a classic worker, so that no engine needs
// module workers.
//
// Messages from the page: {type: "init", module} (the compiled
// libpandoc.wasm), then {type: "call", bytes} (a call's frame, as the
// server's broker made it). To the page: {type: "ready", ms}, {type:
// "answer", id, bytes, stopped}.
//
// What pandoc reads comes from the server, synchronously (a worker may):
// the WASI directory "/" here asks `fs/ID` for each path, ID the call's,
// and the server answers within what that call may read (the site and its
// theme in a restricted library). Nothing is written but /tmp, in memory.

import { ConsoleStdout, Fd, File, OpenFile, PreopenDirectory, WASI, wasi } from "@bjorn3/browser_wasi_shim";

// pandoc's temporary files: in memory, at a name no library's path takes
// (a library under /tmp is read from the server like any other)
const TMP = "/.pandoc-tmp";
const tmpDir = () => new PreopenDirectory(TMP, new Map());
import { start } from "LIBPANDOC/core.mjs";
import { wasmFilter } from "LIBPANDOC/wasm-filter.mjs";

const utf8 = new TextEncoder();
const fromUtf8 = new TextDecoder();

// one synchronous request to the server; the answer's status, bytes and kind
function ask(method, url, body = null) {
  const x = new XMLHttpRequest();
  x.open(method, url, false);
  x.responseType = "arraybuffer";
  x.send(body);
  return { status: x.status, bytes: new Uint8Array(x.response ?? new ArrayBuffer(0)), kind: x.getResponseHeader("x-kind") };
}

let ino = 1n;
function filestat(dir, size) {
  return new wasi.Filestat(ino++, dir ? wasi.FILETYPE_DIRECTORY : wasi.FILETYPE_REGULAR_FILE, BigInt(size));
}
const json = (bytes) => JSON.parse(fromUtf8.decode(bytes));
const errno = (status) => (status === 403 ? wasi.ERRNO_PERM : status === 404 ? wasi.ERRNO_NOENT : wasi.ERRNO_IO);

// A directory of the server's, for the call now running (`current.id`).
const current = { id: 0 };
class HostDirectory extends Fd {
  constructor(path, preopenName = null) {
    super();
    this.path = path;
    this.preopenName = preopenName;
    this.entries = null;
  }
  #join(rel) {
    return (this.path.endsWith("/") ? this.path : this.path + "/") + rel;
  }
  #fs(op, path) {
    return ask("GET", `fs/${current.id}?op=${op}&path=${encodeURIComponent(path)}`);
  }
  fd_prestat_get() {
    if (this.preopenName === null) return { ret: wasi.ERRNO_BADF, prestat: null };
    return { ret: 0, prestat: wasi.Prestat.dir(this.preopenName) };
  }
  fd_fdstat_get() {
    return { ret: 0, fdstat: new wasi.Fdstat(wasi.FILETYPE_DIRECTORY, 0) };
  }
  fd_filestat_get() {
    return { ret: 0, filestat: filestat(true, 0) };
  }
  fd_readdir_single(cookie) {
    if (this.entries === null) {
      const r = this.#fs("list", this.path);
      if (r.status !== 200) return { ret: errno(r.status), dirent: null };
      this.entries = [[".", true], ["..", true], ...json(r.bytes)];
    }
    if (cookie >= BigInt(this.entries.length)) return { ret: 0, dirent: null };
    const [name, dir] = this.entries[Number(cookie)];
    return { ret: 0, dirent: new wasi.Dirent(cookie + 1n, ino++, name, dir ? wasi.FILETYPE_DIRECTORY : wasi.FILETYPE_REGULAR_FILE) };
  }
  path_filestat_get(_flags, rel) {
    const r = this.#fs("stat", this.#join(rel));
    if (r.status !== 200) return { ret: errno(r.status), filestat: null };
    const s = json(r.bytes);
    return { ret: 0, filestat: filestat(s.dir, s.size) };
  }
  // (read-only: "exists" for what is there, as pandoc's creating of its
  // output's folder, `/` for /stdout, takes it; refused otherwise)
  path_create_directory(rel) {
    if (rel === "" || rel === "." || this.path_filestat_get(0, rel).ret === 0) return wasi.ERRNO_EXIST;
    return wasi.ERRNO_ROFS;
  }
  path_open(_dirflags, rel, oflags, rightsBase, _rightsInheriting, fdflags) {
    if (oflags & (wasi.OFLAGS_CREAT | wasi.OFLAGS_TRUNC | wasi.OFLAGS_EXCL)
        || (rightsBase & BigInt(wasi.RIGHTS_FD_WRITE)) !== 0n || (fdflags & wasi.FDFLAGS_APPEND))
      return { ret: wasi.ERRNO_ROFS, fd_obj: null };
    const path = this.#join(rel);
    const r = this.#fs("open", path);
    if (r.status !== 200) return { ret: errno(r.status), fd_obj: null };
    if (r.kind === "dir") return { ret: 0, fd_obj: new HostDirectory(path) };
    if (oflags & wasi.OFLAGS_DIRECTORY) return { ret: wasi.ERRNO_NOTDIR, fd_obj: null };
    return { ret: 0, fd_obj: new OpenFile(new File(r.bytes, { readonly: true })) };
  }
}

let pandoc = null; // { kind, version, query(q), convert(options, input, fns), forFilters }
const filters = new Map(); // wasm filters compiled, by their blob's name

async function wasm(name) {
  if (!filters.has(name)) {
    const r = await fetch(`blob/${name}`);
    if (!r.ok) throw new Error(`no wasm filter ${name}`);
    const bytes = new Uint8Array(await r.arrayBuffer());
    filters.set(name, await wasmFilter(bytes, {
      name: `${name.slice(0, 12)}.wasm`, preopens: [], env: {},
      pandoc: pandoc.forFilters, pandocVersion: pandoc.version,
    }));
  }
  return filters.get(name);
}

/** libpandoc.wasm (libpandoc's ABI): filters inside one conversion. */
async function libpandocEngine(module) {
  // (libpandoc's browser.mjs, but for where the temporary files go)
  const fds = [
    new OpenFile(new File([])),
    ConsoleStdout.lineBuffered((line) => console.log(`[libpandoc] ${line}`)),
    ConsoleStdout.lineBuffered((line) => console.warn(`[libpandoc] ${line}`)),
    tmpDir(),
    new HostDirectory("/", "/"),
  ];
  const w = new WASI(["libpandoc"], [`TMPDIR=${TMP}`, "PATH="], fds, { debug: false });
  const p = await start(module, {
    imports: { wasi_snapshot_preview1: w.wasiImport },
    initialize: (instance) => w.initialize(instance),
  });
  return {
    kind: "libpandoc.wasm",
    version: p.query({ query: "version" }),
    forFilters: p,
    query: (q) => p.query(q),
    convert: (options, input, fns) => fns.length
      ? p.convertWithFilters(options, input, fns, { bytes: true })
      : p.convert(options, input, { bytes: true }),
  };
}

function frame(head, body = new Uint8Array(0)) {
  const h = utf8.encode(JSON.stringify(head));
  const out = new Uint8Array(4 + h.length + body.length);
  new DataView(out.buffer).setUint32(0, h.length, true);
  out.set(h, 4);
  out.set(body, 4 + h.length);
  return out;
}

async function call(bytes) {
  const n = new DataView(bytes.buffer, bytes.byteOffset).getUint32(0, true);
  const head = json(bytes.subarray(4, 4 + n));
  const input = bytes.subarray(4 + n);
  current.id = head.id;
  try {
    if (head.query) return frame({ ok: true }, utf8.encode(JSON.stringify(pandoc.query(head.query))));
    const options = { ...head.options };
    const fns = [];
    const entries = [];
    for (const f of options.filters ?? []) {
      if (f?.type === "wasm") {
        entries.push({ type: "callback", index: fns.length });
        fns.push(await wasm(f.blob));
      } else if (f?.type === "host") {
        const step = (doc) => {
          const r = ask("POST", `host/${head.id}/${f.index}`, doc);
          if (r.status !== 200) throw new Error(fromUtf8.decode(r.bytes) || `para's step ${f.index} failed`);
          return r.bytes;
        };
        step.bytes = true;
        entries.push({ type: "callback", index: fns.length });
        fns.push(step);
      } else {
        entries.push(f);
      }
    }
    if (entries.length) options.filters = entries;
    current.id = head.id; // (a wasm filter's fetch above awaited)
    const out = pandoc.convert(options, input, fns);
    return frame({ ok: true }, out);
  } catch (e) {
    const stopped = e?.name === "StoppedError";
    return frame({ error: { kind: e?.kind ?? e?.name ?? "Error", message: String(e?.message ?? e) }, stopped });
  }
}

self.onmessage = async (m) => {
  if (m.data.type === "init") {
    const t = performance.now();
    pandoc = await libpandocEngine(m.data.module);
    self.postMessage({ type: "ready", ms: performance.now() - t, kind: pandoc.kind, version: pandoc.version });
  } else if (m.data.type === "call") {
    const t = performance.now();
    const answer = await call(new Uint8Array(m.data.bytes));
    const n = new DataView(answer.buffer).getUint32(0, true);
    const head = json(answer.subarray(4, 4 + n));
    self.postMessage({ type: "answer", id: current.id, bytes: answer.buffer, stopped: !!head.stopped, ms: performance.now() - t }, [answer.buffer]);
  }
};
