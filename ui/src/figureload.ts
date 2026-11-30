// Plotly figures as pictures (DESIGN, "Plotly figures as pictures"): what
// the editor and the preview call, small, in the page's first load. The
// drawing itself (figures.ts, which makes the sealed frame that runs
// plotly.js) is fetched when the first figure is met, never before.
// Every picture is an `<img>` of an SVG the frame made; every failure a
// sentence in its place, as text.
//
// The nearest the screen first: the editor draws only what is near its
// view (CodeMirror makes a widget only there), so its figures are asked
// for as on the screen; the preview holds every block, so each of its
// figures is watched, and asked for as on the screen when it is, as near
// when it is within a screen of it, and as far (drawn when the page is
// idle) until then: their places are looked at five times a second while
// any is not drawn.

import type * as Figures from "./figures";
import type { Nearness } from "./figures";

/** A figure drawn: its picture's address (`blob:`) and size; or why not,
 * in words. */
export type Drawn = { url: string; width: number; height: number } | { failed: string };

let module: Promise<typeof Figures> | null = null;
let loaded: typeof Figures | null = null;

/** The figure whose JSON is at `address` (the server's `output/` route),
 * by its output's `hash`: drawn once, then kept. */
export function drawFigure(address: string, hash: string, near: Nearness): Promise<Drawn> {
  module ??= import("./figures").then((m) => (loaded = m));
  return module.then(
    (m) => m.draw(address, hash, near),
    () => {
      // (the code did not arrive: asked for again by the next figure)
      module = null;
      return { failed: "A plotly figure: not drawn (the code that draws it could not be fetched)." };
    },
  );
}

/** The preview's figures not drawn yet, and what each is. */
const watched = new Map<Element, { address: string; hash: string; near: Nearness }>();
let watching: ReturnType<typeof setInterval> | undefined;

/** How often the watched figures' places are looked at, in milliseconds.
 * (Looked at, not observed: WebKit does not tell an intersection
 * observer of a scroll in a document whose scripts are off, the
 * preview's.) */
const LOOK = 200;

/** Each watched figure asked for again, nearer, when it is on the screen
 * or within a screen of it. */
function look(): void {
  for (const [box, w] of watched) {
    if (!box.isConnected) {
      watched.delete(box);
      continue;
    }
    const view = box.ownerDocument.defaultView;
    const r = box.getBoundingClientRect();
    if (view === null || r.height === 0) continue; // (the pane is hidden)
    const h = view.innerHeight;
    const near: Nearness = r.bottom > 0 && r.top < h ? 0 : r.bottom > -h && r.top < 2 * h ? 1 : 2;
    if (near < w.near) {
      w.near = near;
      void drawFigure(w.address, w.hash, near);
    }
  }
  if (watched.size === 0) {
    clearInterval(watching);
    watching = undefined;
  }
}

function watch(box: Element, address: string, hash: string): void {
  watched.set(box, { address, hash, near: 2 });
  look();
  watching ??= setInterval(look, LOOK);
}

function unwatch(box: Element): void {
  watched.delete(box);
}

/** Fills `box` (of the editor's document or the preview's) with the
 * figure's picture once drawn, or a sentence saying why not; meanwhile a
 * sentence saying it is being drawn, in a box of the picture's size where
 * the box has one (the preview's: no jump when it arrives). `className`
 * is a sentence's class; `watched`: the box's nearness to the screen is
 * watched (the preview), else it is taken as on the screen (the editor);
 * `live` puts the picture in what opens it live. */
export function showFigure(
  box: HTMLElement,
  address: string,
  hash: string,
  className: string,
  watched: boolean,
  changed: () => void = () => {},
  /** What the picture is put in: the way to open it live (live.ts). */
  live: (img: HTMLImageElement) => Node = (img) => img,
): void {
  const put = (d: Drawn): void => {
    const doc = box.ownerDocument;
    unwatch(box);
    if (!("url" in d)) {
      const p = doc.createElement("p");
      p.className = className;
      p.textContent = d.failed;
      // (a sentence needs no picture's room)
      box.removeAttribute("style");
      box.replaceChildren(p);
    } else {
      const img = doc.createElement("img");
      img.alt = "A plotly figure";
      img.width = d.width;
      img.height = d.height;
      img.decoding = "async";
      img.draggable = false;
      img.src = d.url;
      box.replaceChildren(live(img));
    }
    changed();
  };
  const now = loaded?.known(hash);
  if (now !== undefined) return put(now);
  const p = box.ownerDocument.createElement("p");
  p.className = className;
  p.textContent = "A plotly figure: being drawn.";
  box.replaceChildren(p);
  // (watched once in its document: the preview prepares a block before it
  // puts it in the frame's document)
  if (watched) setTimeout(() => box.isConnected && loaded?.known(hash) === undefined && watch(box, address, hash), 0);
  void drawFigure(address, hash, watched ? 2 : 0).then(put);
}
