// The live panel (DESIGN, "Live outputs"): one output at a time, live,
// over the preview's pane (shown for it if hidden, and hidden again after;
// on a phone, the Read pane), the right sidebar untouched,
// opened by the person's act (a click or Enter on an output that can be
// live, or the command at the cursor), closed by Escape, its close control,
// or by opening another. The preview under it is untouched: when the panel
// closes, it is as it was. Never more than one live frame exists, and none
// while the panel is closed; nothing is remembered of it (a reload opens
// nothing by itself).
//
// Two frames, both with no origin (`sandbox="allow-scripts"`):
//
// - A plotly figure (any library, restricted too: no code of the notebook
//   runs) is drawn live by Panda's own plotly.js, in the same sealed page
//   that draws the pictures (figures.ts: its three scripts run by their
//   hashes, nothing in or out), handed the figure's JSON, which only it
//   parses.
// - A cell whose outputs bring their own scripts (JavaScript, or HTML with
//   scripts), only in a trusted library: the live frame's page
//   (frame/live.js, under the server's LIVE_CSP: inline scripts and the
//   library hosts, nothing of this server, no connection) is handed the
//   text the core gave for the cell (`GET /live/`, which the core refuses
//   in a restricted library), which only it parses and runs.
//
// The page believes of a live frame, from its window only, three shapes:
// `{ready: true}`, `{shown: true}`, `{escape: true}` (and, from the
// figure's, `{failed: reason}` with a reason of its own list). Nothing
// else is read; what they do is the panel's own (show the frame, close
// it): an output can say the same, and can do no more by it.

import figureFrame from "virtual:figure-frame";
import liveFrame from "virtual:live-frame";

import { serverAddress } from "./address";
import { icon } from "./icons";

/** What can be opened live. */
export type LiveTarget =
  /** A plotly figure: its JSON's address (the `output/` route) and its
   * output's hash. */
  | { kind: "figure"; address: string; hash: string }
  /** A cell whose outputs bring their own scripts: the notebook's path,
   * the cell, and the hash of an output of it that brings scripts. */
  | { kind: "scripts"; path: string; cell: number; hash: string };

export interface LiveHost {
  /** The right side's preview pane, shown (opened if it was closed; on a
   * phone, the Read pane): the panel goes over it. Null: there is none
   * (a file without a preview). */
  place(): HTMLElement | null;
  /** The panel closed (not for another): what `place` showed for it is
   * hidden again. */
  closed(): void;
  /** Whether this library is trusted (trust.ts), as the core said last. */
  trusted(): boolean;
  /** The way to trust: the choice (trust.ts), or why it cannot be. */
  askTrust(): void;
  /** An answer to the person's act (status.ts). */
  say(text: string): void;
}

/** How long a live frame's page may take to load (the figures' page is
 * 1.7 MB compressed, fetched once). */
const LOAD_TIME = 60_000;
/** How long a live frame may take to show what it was handed before the
 * panel says so and offers to close it (measured: DESIGN, "Live
 * outputs": the slowest within the bounds took 7.2 s, a figure of WebGL
 * in Chromium; real outputs with the network at most 2 s). The frame is
 * not closed: what it waits for may still come. */
export const LIVE_TIME = 15_000;

/** The sentences of a figure that cannot be drawn live (the frame's
 * reasons: frame/figure.js). */
const FAILED: Readonly<Record<string, string>> = {
  tiles: "This plotly map is on map tiles, which come from the network: it is not drawn live (Panda does not open the network for a figure).",
  outlines: "This plotly map asks for the detailed outlines, which do not come with Panda: it is not drawn live.",
  unknown: "This plotly figure has a trace type this plotly.js does not know: it is not drawn live.",
  invalid: "This plotly figure is not one plotly.js can read: it is not drawn live.",
  threw: "plotly.js could not draw this figure live.",
};

/** What a cell's place says, by the library's trust. */
export const SCRIPTS_TRUSTED = "Interactive: this output runs scripts of its own. Open it live.";
export const SCRIPTS_RESTRICTED = "This output’s own scripts are not run: this library is restricted.";
/** What a figure's picture says when pointed at. */
export const FIGURE_TITLE = "Open this figure live (hover, zoom, pan)";

const RESTRICTED_ANSWER =
  "This output’s own scripts are not run in a restricted library. To run them here, trust the library (“Trust this library”), if you trust where its files came from.";

export class LivePanel {
  private panel: HTMLElement | null = null;
  private frame: HTMLIFrameElement | null = null;
  private target: LiveTarget | null = null;
  private line: HTMLElement | null = null;
  private timers: ReturnType<typeof setTimeout>[] = [];
  /** Where the focus was when the panel opened. */
  private before: Element | null = null;
  /** The frame said it is ready, and its resolver. */
  private readyNow: (ok: boolean) => void = () => {};

  constructor(private readonly host: LiveHost) {
    addEventListener("message", (e) => this.heard(e));
    document.addEventListener("keydown", (e) => {
      if (e.key !== "Escape" || this.panel === null || e.defaultPrevented) return;
      if (document.querySelector("dialog[open]") !== null) return;
      e.preventDefault();
      this.close();
    });
  }

  isOpen(): boolean {
    return this.panel !== null;
  }

  /** What is open, if anything. */
  get open(): LiveTarget | null {
    return this.target;
  }

  /** Opens `t` live, closing what was open. In a restricted library a
   * cell's scripts are not run: the answer is the way to trust. */
  show(t: LiveTarget): void {
    if (t.kind === "scripts" && !this.host.trusted()) {
      this.host.say(RESTRICTED_ANSWER);
      this.host.askTrust();
      return;
    }
    const focus = document.activeElement;
    // (another in its place: what was shown for the first stays)
    this.close(false);
    const place = this.host.place();
    if (place === null) {
      this.host.closed();
      this.host.say("This output can be opened live where its preview is: this file has none.");
      return;
    }
    this.before = focus;
    this.target = t;
    const panel = document.createElement("section");
    panel.id = "live";
    panel.className = "pd-live";
    panel.tabIndex = -1;
    panel.setAttribute("aria-label", t.kind === "figure" ? "A plotly figure, live" : "An output, live");
    const head = document.createElement("div");
    head.className = "pd-live-head";
    const title = document.createElement("span");
    title.className = "pd-live-title";
    title.textContent = t.kind === "figure" ? "A plotly figure, live" : `Cell ${t.cell + 1}’s output, live: its own scripts run here`;
    const close = document.createElement("button");
    close.type = "button";
    close.className = "pd-live-close icon-only";
    close.append(icon("x"));
    close.setAttribute("aria-label", "Close the live output (Escape)");
    close.title = "Close (Escape)";
    close.addEventListener("click", () => this.close());
    head.append(title, close);
    const line = document.createElement("p");
    line.className = "pd-live-line";
    line.setAttribute("role", "status");
    line.textContent = "Opening…";
    const frame = document.createElement("iframe");
    frame.className = "pd-live-frame";
    frame.setAttribute("sandbox", "allow-scripts");
    frame.setAttribute("allow", "");
    frame.title = t.kind === "figure" ? "A plotly figure, live" : "An output, live";
    frame.src = serverAddress(t.kind === "figure" ? figureFrame : liveFrame).href;
    panel.append(head, line, frame);
    place.append(panel);
    this.panel = panel;
    this.frame = frame;
    this.line = line;
    panel.focus();
    void this.start(t, frame);
  }

  /** Closes the panel: its frame is gone; the focus goes back to where it
   * was; what was shown for it is hidden again (`restore`, unless another
   * takes its place). */
  close(restore = true): void {
    for (const t of this.timers) clearTimeout(t);
    this.timers = [];
    this.readyNow(false);
    if (this.panel === null) {
      if (restore) this.host.closed();
      return;
    }
    const had = this.panel.contains(document.activeElement);
    this.panel.remove();
    this.panel = null;
    this.frame = null;
    this.line = null;
    this.target = null;
    const back = this.before;
    this.before = null;
    if (restore) this.host.closed();
    if (had && back instanceof HTMLElement && back.isConnected) back.focus({ preventScroll: true });
  }

  /** The library's trust changed: a cell's scripts close when it is no
   * longer trusted. */
  trustChanged(): void {
    if (this.target?.kind === "scripts" && !this.host.trusted()) this.close();
  }

  private says(text: string, offerClose = false): void {
    if (this.line === null) return;
    this.line.replaceChildren(text);
    this.line.hidden = false;
    if (offerClose) {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = "Close";
      b.addEventListener("click", () => this.close());
      this.line.append(" ", b);
    }
  }

  private later(ms: number, f: () => void): void {
    this.timers.push(setTimeout(f, ms));
  }

  private async start(t: LiveTarget, frame: HTMLIFrameElement): Promise<void> {
    const ready = new Promise<boolean>((resolve) => {
      this.readyNow = resolve;
      this.later(LOAD_TIME, () => resolve(false));
    });
    // what the frame is handed: fetched meanwhile, as text only
    let text: string;
    try {
      text = await this.fetchFor(t);
    } catch (e) {
      if (this.frame === frame) this.says(e instanceof Error ? e.message : String(e), true);
      return;
    }
    if (!(await ready) || this.frame !== frame || frame.contentWindow === null) {
      if (this.frame === frame) this.says("The live output could not be opened: its page did not load.", true);
      return;
    }
    frame.contentWindow.postMessage(t.kind === "figure" ? { live: true, figure: text } : { live: text }, "*");
    this.later(LIVE_TIME, () => {
      if (this.frame === frame && this.panel?.dataset["shown"] === undefined) {
        this.says(`Nothing shown after ${LIVE_TIME / 1000} s: it may still come.`, true);
      }
    });
  }

  /** The text the frame is handed: a figure's JSON, or the core's answer
   * for a cell. A refusal is an `Error` in words. */
  private async fetchFor(t: LiveTarget): Promise<string> {
    let address: string;
    if (t.kind === "figure") {
      const url = new URL(t.address, location.href);
      if (url.origin !== location.origin || !url.pathname.startsWith(serverAddress("output/").pathname) || !/^[0-9a-f]{64}$/.test(t.hash)) {
        throw new Error("This figure could not be fetched.");
      }
      address = url.href;
    } else {
      const parts = t.path.split("/").map(encodeURIComponent).join("/");
      address = serverAddress(`live/${parts}?cell=${t.cell}&hash=${t.hash}`).href;
    }
    let r: Response;
    try {
      r = await fetch(address, { credentials: "same-origin", cache: "no-store" });
    } catch {
      throw new Error("The live output could not be fetched: the server is not reachable.");
    }
    if (r.ok) return r.text();
    if (r.status === 403) {
      this.close();
      this.host.say(RESTRICTED_ANSWER);
      throw new Error(RESTRICTED_ANSWER);
    }
    if (r.status === 413) {
      const said = (await r.json().catch(() => ({}))) as { bytes?: unknown; max?: unknown };
      const mb = (n: unknown) => (typeof n === "number" ? `${(n / 1048576).toFixed(1)} MB` : "?");
      throw new Error(`This cell’s outputs, with the scripts before them that they need, are ${mb(said.bytes)}: more than the ${mb(said.max)} an output may be to open live.`);
    }
    throw new Error("This output is no longer in the notebook (it changed): it could not be opened live.");
  }

  /** A message: believed only from the open frame's window, of its
   * shapes. */
  private heard(e: MessageEvent): void {
    const frame = this.frame;
    if (frame === null || e.source !== frame.contentWindow) return;
    const m: unknown = e.data;
    if (typeof m !== "object" || m === null) return;
    const r = m as Record<string, unknown>;
    if (r["ready"] === true) this.readyNow(true);
    else if (r["escape"] === true) this.close();
    else if (r["shown"] === true && this.panel !== null) {
      this.panel.dataset["shown"] = "";
      if (this.line !== null) this.line.hidden = true;
    } else if (typeof r["failed"] === "string" && this.target?.kind === "figure") {
      this.says(Object.hasOwn(FAILED, r["failed"]) ? FAILED[r["failed"]]! : FAILED["threw"]!, true);
    }
  }
}
