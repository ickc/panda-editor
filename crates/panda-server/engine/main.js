// The engine page (DESIGN, "The Site view in the App Store build"): shown
// by no one (a hidden web view of the application's, or a test's page),
// it compiles pandoc's wasm (libpandoc.wasm, or upstream's pandoc.wasm) once, runs it in a worker, and takes para's
// calls from the server (`next`, a long poll), one at a time, answering
// each (`answer/ID`). A call the server gave up on (`{"cancel": ID}`) ends
// the worker if it runs it: a new one starts from the compiled module.
"use strict";

(async () => {
  const stats = { compileMs: 0, startMs: [], calls: 0, callMs: [] };
  window.engineStats = stats;
  // (not there yet: it is being fetched; asked again each second)
  let module = null;
  let t0 = 0;
  while (module === null) {
    const r = await fetch("pandoc.wasm", { cache: "no-store" }).catch(() => null);
    if (r?.ok) {
      t0 = performance.now();
      module = await WebAssembly.compileStreaming(r);
    } else await new Promise((ok) => setTimeout(ok, 1000));
  }
  stats.compileMs = performance.now() - t0;

  const head = (buf) => {
    const n = new DataView(buf).getUint32(0, true);
    return JSON.parse(new TextDecoder().decode(new Uint8Array(buf, 4, n)));
  };
  let worker = null;
  let running = null; // the id of the call the worker runs
  const waiting = []; // [id, frame]
  const answer = (id, bytes) => fetch(`answer/${id}`, { method: "POST", body: bytes }).catch(() => {});

  function start() {
    worker = new Worker("worker.js");
    const began = performance.now();
    let ready = false;
    worker.onmessage = (m) => {
      if (m.data.type === "ready") {
        ready = true;
        stats.startMs.push(performance.now() - began);
        fetch("ready", { method: "POST", body: JSON.stringify({ compile_ms: stats.compileMs, start_ms: performance.now() - began, kind: m.data.kind, version: m.data.version }) }).catch(() => {});
        running = null;
        next();
      } else if (m.data.type === "answer") {
        stats.calls += 1;
        stats.callMs.push(Math.round(m.data.ms));
        answer(m.data.id, m.data.bytes);
        running = null;
        if (m.data.stopped) restart();
        else next();
      }
    };
    worker.onerror = () => restart();
    running = ready ? null : "starting";
    worker.postMessage({ type: "init", module });
  }
  function restart() {
    worker.terminate();
    start();
  }
  function next() {
    if (running !== null || waiting.length === 0) return;
    const [id, buf] = waiting.shift();
    running = id;
    worker.postMessage({ type: "call", bytes: buf }, [buf]);
  }

  start();
  for (;;) {
    let r;
    try {
      r = await fetch("next", { cache: "no-store" });
    } catch {
      await new Promise((ok) => setTimeout(ok, 1000));
      continue;
    }
    if (r.status === 204) continue;
    if (!r.ok) {
      await new Promise((ok) => setTimeout(ok, 1000));
      continue;
    }
    const buf = await r.arrayBuffer();
    const h = head(buf);
    if (h.cancel !== undefined) {
      const i = waiting.findIndex(([id]) => id === h.cancel);
      if (i >= 0) waiting.splice(i, 1);
      if (running === h.cancel) restart();
      continue;
    }
    waiting.push([h.id, buf]);
    next();
  }
})();
