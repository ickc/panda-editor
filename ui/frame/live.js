// The live frame's own script (DESIGN, "Live outputs"): it runs in a frame
// with no origin (`sandbox="allow-scripts"`, and the server's LIVE_CSP:
// inline scripts, the library hosts, nothing of the server, no connection,
// no form, no popup, no storage), opened only in a trusted library, at the
// person's act, one at a time. The page hands it, once, the text of what
// the core gave for a cell (`{"before": [...], "outputs": [...]}`): the
// earlier cells' loaders, run first, unseen, in order; then the cell's
// outputs, in order, as a page would run them: an HTML output's scripts in
// document order, each external one waited for before the next (as the
// parser does), JavaScript with `element` its output's element (as
// JupyterLab gives it). Between two outputs, the scripts they started
// loading are waited for (bokeh's loader adds its library's, which its
// plots wait for).
//
// What it tells its parent: `{ready: true}` (it can be handed the cell),
// `{shown: true}` (all of it ran), `{escape: true}` (Escape, the frame
// having the keys). The page believes nothing else of it, and nothing of
// it beyond closing its own panel: the outputs run here too and can say
// the same.
//
// Plain JavaScript, put into the frame's page by the build (vite.config.ts)
// as it is.
"use strict";
(() => {
  /** The longest the frame waits for the scripts an output started
   * loading, before it runs the next output all the same. */
  const SETTLE_MAX = 20000;
  /** How long nothing must be loading for an output to be taken as
   * settled (a loader adds its next script when the last one loaded). */
  const QUIET = 60;
  const say = (m) => parent.postMessage(m, "*");
  let started = false;

  // (first of every listener: an output's cannot come before it)
  addEventListener(
    "keydown",
    (e) => {
      if (e.key === "Escape") say({ escape: true });
    },
    true,
  );

  /** The external scripts being loaded, as they are added (by the outputs
   * or by this script). */
  const pending = new Set();
  /** The scripts parsed inertly from an output's HTML (they never load:
   * a fresh one runs in each one's place). */
  const inert = new WeakSet();
  const follow = (s) => {
    if (!s.hasAttribute("src") || pending.has(s) || inert.has(s)) return;
    pending.add(s);
    const done = () => pending.delete(s);
    s.addEventListener("load", done, { once: true });
    s.addEventListener("error", done, { once: true });
  };
  new MutationObserver((records) => {
    for (const r of records) {
      for (const n of r.addedNodes) {
        if (n.nodeType !== 1) continue;
        if (n.localName === "script") follow(n);
        for (const s of n.querySelectorAll("script[src]")) follow(s);
      }
    }
  }).observe(document, { childList: true, subtree: true });

  const pause = (ms) => new Promise((r) => setTimeout(r, ms));

  /** Until nothing has been loading for QUIET (at most SETTLE_MAX). */
  async function settle() {
    const until = performance.now() + SETTLE_MAX;
    for (;;) {
      await pause(QUIET);
      if (pending.size === 0 || performance.now() > until) return;
      while (pending.size > 0 && performance.now() < until) await pause(20);
    }
  }

  /** A script element that runs, made from one parsed inertly. */
  function fresh(old) {
    const s = document.createElementNS(old.namespaceURI, "script");
    for (const a of old.attributes) s.setAttributeNS(a.namespaceURI, a.name, a.value);
    s.textContent = old.textContent;
    return s;
  }

  /** The scripts of `box` run in document order, an external classic one
   * waited for before the next (as a page's parser does). */
  async function runScripts(box) {
    for (const old of Array.from(box.querySelectorAll("script"))) {
      if (!old.isConnected) continue;
      const s = fresh(old);
      const blocking = s.hasAttribute("src") && !s.hasAttribute("async") && !s.hasAttribute("defer") && s.getAttribute("type") !== "module";
      const ran = blocking
        ? new Promise((r) => {
            s.addEventListener("load", r, { once: true });
            s.addEventListener("error", r, { once: true });
          })
        : null;
      old.replaceWith(s);
      if (ran !== null) await ran;
    }
  }

  const IMAGES = new Set(["image/png", "image/jpeg", "image/gif", "image/webp"]);

  /** One output, into `into`. */
  async function show(part, into) {
    const box = document.createElement("div");
    box.className = "output";
    into.append(box);
    const { mime, text } = part;
    if (mime === "application/javascript") {
      const s = document.createElement("script");
      s.textContent = `(function (element) {\n${text}\n}).call(document.currentScript.parentNode, document.currentScript.parentNode);`;
      box.append(s);
    } else if (mime === "text/html") {
      const t = document.createElement("template");
      t.innerHTML = text;
      for (const s of t.content.querySelectorAll("script")) inert.add(s);
      box.append(t.content);
      await runScripts(box);
    } else if (IMAGES.has(mime) || mime === "image/svg+xml") {
      const img = document.createElement("img");
      img.alt = "";
      img.src = mime === "image/svg+xml" ? `data:image/svg+xml;charset=utf-8,${encodeURIComponent(text)}` : `data:${mime};base64,${text}`;
      box.append(img);
    } else {
      const pre = document.createElement("pre");
      pre.textContent = text;
      box.append(pre);
    }
  }

  const isPart = (p) => p !== null && typeof p === "object" && typeof p.mime === "string" && typeof p.text === "string";

  async function run(cell) {
    const before = document.getElementById("before");
    const out = document.getElementById("out");
    for (const p of cell.before) {
      await show(p, before);
      await settle();
    }
    for (const p of cell.outputs) {
      await show(p, out);
      await settle();
    }
    say({ shown: true });
  }

  addEventListener("message", (e) => {
    if (e.source !== parent || started) return;
    const m = e.data;
    if (m === null || typeof m !== "object" || typeof m.live !== "string") return;
    let cell;
    try {
      cell = JSON.parse(m.live);
    } catch {
      return;
    }
    if (cell === null || typeof cell !== "object" || !Array.isArray(cell.before) || !Array.isArray(cell.outputs)) return;
    if (!cell.before.every(isPart) || !cell.outputs.every(isPart)) return;
    started = true;
    void run(cell);
  });
  say({ ready: true });
})();
