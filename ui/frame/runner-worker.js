// Runs a pandoc filter built as WebAssembly, in the Worker of the sealed
// frame (frame/runner.js; DESIGN, "Filters in a sealed frame").
//
// A filter is a program: a document's JSON comes on its input, the changed
// one goes to its output. What it is given of WASI is here, whole: its
// arguments and environment, input, output, messages, an end. No file, no
// clock (always 0) and no chance (always 0: the same note gives the same
// page). Anything else it calls answers that there is no such thing.
"use strict";

const EBADF = 8;
const ENOSYS = 52;
const WASI = "wasi_snapshot_preview1";

const encoder = new TextEncoder();
const decoder = new TextDecoder();
const modules = new Map();

class Exit extends Error {
  constructor(code) {
    super("exit");
    this.code = code;
  }
}
/** More written than is taken. */
class TooMuch extends Error {}

/** What a filter writes, up to a bound. */
class Sink {
  constructor(most) {
    this.most = most;
    this.parts = [];
    this.length = 0;
  }
  bytes() {
    const all = new Uint8Array(this.length);
    let at = 0;
    for (const p of this.parts) {
      all.set(p, at);
      at += p.length;
    }
    return all;
  }
}

function run(module, args, env, input, limits) {
  const out = new Sink(limits.output);
  const said = new Sink(limits.said);
  let memory = null;
  let read = 0;
  const view = () => new DataView(memory.buffer);
  const bytes = () => new Uint8Array(memory.buffer);
  const zeroed = (list) => list.map((s) => encoder.encode(s + "\0"));
  const given = zeroed(args);
  const around = zeroed(Object.entries(env).map(([k, v]) => `${k}=${v}`));
  const sizes = (list) => (count, size) => {
    view().setUint32(count, list.length, true);
    view().setUint32(size, list.reduce((n, b) => n + b.length, 0), true);
    return 0;
  };
  const strings = (list) => (pointers, at) => {
    for (const s of list) {
      view().setUint32(pointers, at, true);
      pointers += 4;
      bytes().set(s, at);
      at += s.length;
    }
    return 0;
  };
  // (the addresses of a wasm program are signed when they come here)
  const pieces = (at, n) => {
    const list = [];
    const v = view();
    for (let i = 0; i < n >>> 0; i++) {
      const p = (at >>> 0) + 8 * i;
      list.push([v.getUint32(p, true), v.getUint32(p + 4, true)]);
    }
    return list;
  };
  const host = {
    args_sizes_get: sizes(given),
    args_get: strings(given),
    environ_sizes_get: sizes(around),
    environ_get: strings(around),
    clock_time_get(_id, _precision, at) {
      view().setBigUint64(at >>> 0, 0n, true);
      return 0;
    },
    random_get(at, n) {
      bytes().fill(0, at >>> 0, (at >>> 0) + (n >>> 0));
      return 0;
    },
    fd_read(fd, at, n, count) {
      if (fd !== 0) return EBADF;
      let total = 0;
      for (const [p, length] of pieces(at, n)) {
        const part = input.subarray(read, read + length);
        bytes().set(part, p);
        read += part.length;
        total += part.length;
        if (part.length < length) break;
      }
      view().setUint32(count >>> 0, total, true);
      return 0;
    },
    fd_write(fd, at, n, count) {
      const sink = fd === 1 ? out : fd === 2 ? said : null;
      if (sink === null) return EBADF;
      let total = 0;
      for (const [p, length] of pieces(at, n)) {
        const room = sink.most - sink.length;
        if (length > room && sink === out) throw new TooMuch();
        // (of messages the beginning is kept, the rest dropped)
        const part = bytes().slice(p, p + Math.min(length, room));
        if (part.length > 0) sink.parts.push(part);
        sink.length += part.length;
        total += length;
      }
      view().setUint32(count >>> 0, total, true);
      return 0;
    },
    proc_exit(code) {
      throw new Exit(code);
    },
    // no file is open but the three, and there is no folder
    fd_close: () => EBADF,
    fd_fdstat_get: () => EBADF,
    fd_filestat_get: () => EBADF,
    fd_prestat_get: () => EBADF,
    fd_prestat_dir_name: () => EBADF,
    fd_seek: () => EBADF,
    path_open: () => EBADF,
  };
  const wasi = {};
  for (const i of WebAssembly.Module.imports(module)) wasi[i.name] = host[i.name] ?? (() => ENOSYS);
  const end = (why, code = 0) => ({ why, code, out: out.bytes(), said: decoder.decode(said.bytes()) });
  try {
    const program = new WebAssembly.Instance(module, { [WASI]: wasi });
    memory = program.exports.memory;
    program.exports._start();
  } catch (e) {
    if (e instanceof Exit) return end(e.code === 0 ? null : "failed", e.code);
    if (e instanceof TooMuch) return end("too much");
    return end("broke");
  }
  return end(null);
}

/** Whether it is a program that can be run here: its imports are WASI's
 * functions, and it has a memory and a start. */
function runnable(module) {
  const has = (name, kind) => WebAssembly.Module.exports(module).some((e) => e.name === name && e.kind === kind);
  return (
    WebAssembly.Module.imports(module).every((i) => i.module === WASI && i.kind === "function") &&
    has("memory", "memory") &&
    has("_start", "function")
  );
}

/** The page's end of the port that the frame gives first. */
let page = null;
self.onmessage = (e) => {
  page = e.ports[0];
  page.onmessage = heard;
};

function heard(e) {
  const m = e.data;
  if (m.load !== undefined) {
    let why = null;
    try {
      const module = new WebAssembly.Module(m.bytes);
      if (runnable(module)) modules.set(m.load, module);
      else why = "not a filter";
    } catch {
      why = "not wasm";
    }
    page.postMessage({ id: m.id, why });
    return;
  }
  if (m.note !== undefined) {
    noteMessage(m, (answer) => page.postMessage({ id: m.id, ...answer }));
    return;
  }
  // each filter's output is the next one's input
  let input = m.input;
  const said = [];
  for (const [at, step] of m.steps.entries()) {
    const r = run(modules.get(step.key), step.args, step.env, input, m.limits);
    said.push(r.said);
    if (r.why !== null) {
      page.postMessage({ id: m.id, why: r.why, at, code: r.code, said });
      return;
    }
    input = r.out;
  }
  page.postMessage({ id: m.id, why: null, out: input, said }, [input.buffer]);
}
