// Plotly figures drawn as pictures (DESIGN, "Plotly figures as pictures"),
// fetched by figureload.ts when the first figure is met.
//
// The sealed frame: plotly.js (MIT, its strict bundle: no `eval`) runs only
// in one hidden frame of this page, `sandbox="allow-scripts"` (no origin:
// it can reach neither this page nor the server's cookies or routes), whose
// page (assets/figure-frame-….html, made by the build) runs its three
// scripts only, by their hashes, and whose policy lets nothing in or out
// (`default-src 'none'`: no request of any kind; images only `data:` and
// `blob:`). This page fetches a figure's JSON from the server (`output/`,
// by its output's hash, with an image's checks) and hands the frame its
// text by `postMessage`; the frame draws it and hands back an SVG's text.
// Nothing else the frame says is believed: a message counts only from that
// frame's window, of the one shape, for the figure being drawn, with an
// SVG within SVG_MAX and a size within bounds; the SVG, its drawing only
// kept (svgclean.ts: opened as a page of its own, its `blob:` address is
// this page's origin), becomes a `blob:` address shown only as an `<img>`
// (in which no script runs and nothing is fetched), never put into this
// page's documents as markup.
//
// One frame for all of the page's figures, made when the first is drawn,
// one figure at a time (a pause between two, for the page's own work), the
// nearest the screen first: on it in either pane, then near it, then the
// rest one by one when the page is idle (no key, click or wheel for
// QUIET), or as they come near. A
// figure that gets no answer within FIGURE_TIME says so, and the frame is
// thrown away and made again for the next.

import frameName from "virtual:figure-frame";

import { serverAddress } from "./address";
import type { Drawn } from "./figureload";
import { cleanSvg } from "./svgclean";

/** The longest a figure may take to be drawn, in milliseconds (measured:
 * DESIGN, "Plotly figures as pictures"): a figure within the core's bound
 * (16 MB) took at most 4.5 s here, so three times that, for a slower
 * machine (a phone), before the frame is taken for stuck. */
export const FIGURE_TIME = 15_000;
/** The longest the frame may take to load (its page is 1.6 MB compressed:
 * a slow connection may need a while). */
export const LOAD_TIME = 60_000;
/** The largest SVG taken from the frame, in characters. */
export const SVG_MAX = 64 << 20;
/** How long the page must have had no key, click or wheel before a figure
 * far from the screen is drawn (the page is then idle: the same rule in
 * every engine; WebKit has no idle callback). */
const QUIET = 300;

/** The pause before each figure drawn while idle: room for the page's
 * own work between two (Firefox's notice that a figure came on the
 * screen waited behind a run of them). */
const IDLE_GAP = 30;

let lastInput = 0;
for (const type of ["keydown", "pointerdown", "wheel"]) {
  addEventListener(type, () => (lastInput = performance.now()), { capture: true, passive: true });
}
/** The sizes a picture may have (the frame's bounds). */
const SIDE_MIN = 10;
const SIDE_MAX = 4000;

/** Why a figure was not drawn, as the frame may say it, and in words. */
const REASONS: Readonly<Record<string, string>> = {
  tiles: "A plotly map on map tiles: not drawn (its tiles come from the network, which Panda does not open).",
  outlines: "A plotly map with detailed outlines: not drawn (only plotly’s coarse outlines come with Panda).",
  unknown: "A plotly figure with a trace type this plotly.js does not know: not drawn.",
  invalid: "A plotly figure that is not a figure plotly.js can read: not drawn.",
  threw: "A plotly figure that plotly.js could not draw: not drawn.",
};
const TOO_LONG = `A plotly figure that took longer than ${FIGURE_TIME / 1000} s to draw: not drawn.`;
const NOT_FETCHED = "A plotly figure that could not be fetched: not drawn.";
const NOT_LOADED = "A plotly figure: not drawn (the code that draws it did not load).";
const TOO_LARGE = "A plotly figure whose picture is too large: not shown.";
const UNREADABLE = "A plotly figure whose picture could not be read: not shown.";

/** How near the screen a figure is: on it (in either pane), near it
 * (within a screen), or not (drawn when the page is idle). */
export type Nearness = 0 | 1 | 2;

interface Job {
  id: number;
  address: string;
  hash: string;
  near: Nearness;
  resolve: (d: Drawn) => void;
}

/** Each figure asked for, by its output's hash: drawn, or being drawn. */
const asked = new Map<string, Promise<Drawn>>();
/** Each figure drawn (or not), by hash, for the page's life. */
const kept = new Map<string, Drawn>();

/** The figures waiting, each once (by hash). */
const waiting = new Map<string, Job>();
let current: Job | null = null;
let timer: ReturnType<typeof setTimeout> | undefined;
let idle = false;
let nextId = 1;

let frame: HTMLIFrameElement | null = null;
let ready: Promise<boolean> | null = null;
let readyNow: (ok: boolean) => void = () => {};

/** What is known of the figure `hash` now. */
export function known(hash: string): Drawn | undefined {
  return kept.get(hash);
}

/** The figure at `address` (its output's `hash`), drawn once, the nearer
 * the screen the sooner: asked for again nearer, it is drawn sooner. */
export function draw(address: string, hash: string, near: Nearness): Promise<Drawn> {
  // only this server's `output/` route (a note's raw HTML can write the
  // preview's attribute too), and a hash as the core writes them
  const url = new URL(address, location.href);
  if (url.origin !== location.origin || !url.pathname.startsWith(serverAddress("output/").pathname) || !/^[0-9a-f]{64}$/.test(hash)) {
    return Promise.resolve({ failed: NOT_FETCHED });
  }
  const job = waiting.get(hash);
  if (job !== undefined && near < job.near) job.near = near;
  let p = asked.get(hash);
  if (p === undefined) {
    p = new Promise<Drawn>((resolve) => waiting.set(hash, { id: nextId++, address, hash, near, resolve }));
    asked.set(hash, p);
  }
  setTimeout(pump, 0);
  return p;
}

/** The next figure to draw: the nearest the screen, then the first asked
 * for. */
function next(): Job | undefined {
  let best: Job | undefined;
  for (const j of waiting.values()) if (best === undefined || j.near < best.near) best = j;
  return best;
}

function finish(job: Job, drawn: Drawn): void {
  clearTimeout(timer);
  if (current === job) current = null;
  // (a failure for want of the frame or the network is not kept: asked
  // again, it is tried again)
  const lasting = "url" in drawn || Object.values(REASONS).includes(drawn.failed) || drawn.failed === TOO_LONG || drawn.failed === TOO_LARGE || drawn.failed === UNREADABLE;
  if (lasting) kept.set(job.hash, drawn);
  else asked.delete(job.hash);
  job.resolve(drawn);
  setTimeout(pump, 0);
}

/** The frame thrown away (it did not answer in time, or is gone). */
function discard(): void {
  frame?.remove();
  frame = null;
  ready = null;
}

function makeFrame(): Promise<boolean> {
  const f = document.createElement("iframe");
  f.setAttribute("sandbox", "allow-scripts");
  f.setAttribute("aria-hidden", "true");
  f.tabIndex = -1;
  f.title = "Plotly figures are drawn here";
  f.className = "pd-figure-frame";
  // out of sight, but laid out (plotly.js measures what it draws)
  f.style.cssText = "position:fixed;left:-10000px;top:0;width:720px;height:460px;border:0;pointer-events:none";
  const p = new Promise<boolean>((resolve) => {
    readyNow = resolve;
    setTimeout(() => resolve(false), LOAD_TIME);
  });
  f.src = serverAddress(frameName).href;
  document.body.append(f);
  frame = f;
  return p;
}

async function pump(): Promise<void> {
  if (current !== null) return;
  const job = next();
  if (job === undefined) return;
  if (job.near === 2) {
    // far from the screen: when the page has nothing else to do
    if (idle) return;
    idle = true;
    const go = (): void => {
      const wait = lastInput + QUIET - performance.now();
      if (wait > 0) {
        setTimeout(go, wait);
        return;
      }
      idle = false;
      // (the nearest by now: one may have come near meanwhile)
      const j = current === null ? next() : undefined;
      if (j !== undefined) void run(j);
    };
    setTimeout(go, IDLE_GAP);
    return;
  }
  void run(job);
}

/** Draws `job` now. */
async function run(job: Job): Promise<void> {
  waiting.delete(job.hash);
  current = job;
  let text: string;
  try {
    const r = await fetch(job.address, { credentials: "same-origin" });
    if (!r.ok) throw new Error(String(r.status));
    text = await r.text();
  } catch {
    finish(job, { failed: NOT_FETCHED });
    return;
  }
  if (frame !== null && (!frame.isConnected || frame.contentWindow === null)) discard();
  if (frame === null) ready = makeFrame();
  if (!(await ready) || frame === null || frame.contentWindow === null) {
    discard();
    finish(job, { failed: NOT_LOADED });
    return;
  }
  timer = setTimeout(() => {
    discard();
    finish(job, { failed: TOO_LONG });
  }, FIGURE_TIME);
  frame.contentWindow.postMessage({ id: job.id, figure: text }, "*");
}

const side = (v: unknown): v is number => typeof v === "number" && Number.isInteger(v) && v >= SIDE_MIN && v <= SIDE_MAX;

addEventListener("message", (e: MessageEvent) => {
  if (frame === null || e.source !== frame.contentWindow) return;
  const m: unknown = e.data;
  if (typeof m !== "object" || m === null) return;
  const r = m as Record<string, unknown>;
  if (r["ready"] === true) {
    readyNow(true);
    return;
  }
  const job = current;
  if (job === null || r["id"] !== job.id) return;
  if (r["ok"] === true) {
    const svg = r["svg"];
    const [width, height] = [r["width"], r["height"]];
    if (typeof svg !== "string" || !side(width) || !side(height)) return;
    if (svg.length > SVG_MAX) {
      finish(job, { failed: TOO_LARGE });
      return;
    }
    // only drawing kept: opened as a page, its address is of this page's
    // origin (svgclean.ts)
    const clean = cleanSvg(svg);
    if (clean === null) {
      finish(job, { failed: UNREADABLE });
      return;
    }
    const url = URL.createObjectURL(new Blob([clean], { type: "image/svg+xml" }));
    finish(job, { url, width, height });
  } else if (r["ok"] === false) {
    const reason = r["reason"];
    finish(job, { failed: (typeof reason === "string" && Object.hasOwn(REASONS, reason) ? REASONS[reason] : undefined) ?? REASONS["threw"]! });
  }
});
