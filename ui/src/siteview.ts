// The Site view's page (DESIGN, "The Site view's page"):
// a note of a para site shown as para builds it, in the preview's
// place, in a sealed frame (`sandbox="allow-scripts"`, no origin: the
// site's own scripts run in it, and nothing it says is believed).
//
// - The server's view (`site`) is on while the Site view shows: its pages
//   come as `site-page` events, the first loaded from the capability's
//   address (`frame` + `url`), each after it handed to the frame (`page`)
//   to be put in by its blocks (ui/frame/site.js), unless its head
//   differs, its address changed or the frame cannot (then a load, the
//   scroll kept).
// - The preview's frame stays in the page, not displayed, and is not
//   filled while the Site view shows (main.ts): a key costs what it costs
//   with the preview hidden.
// - States are the tab's notices (notices.ts), as `unshown` is: the Site
//   view prepared (once, a restricted library's), the site opening, a
//   render slow or failed (the last page kept under), para's
//   warnings, and what a restricted library leaves out.
// - Kept together by headings: the editor's headings' ids (written, or
//   pandoc's for their words) against those the frame reports. The rules
//   are follow.ts's (who leads, typing never moves the editor, a pane
//   hidden is never moved, following off stops it), by heading only.

import { Transaction } from "@codemirror/state";
import { EditorView, type ViewUpdate } from "@codemirror/view";

import { atEnd } from "./follow";
import type { Pane } from "./layout";
import type { ServerEvent } from "./protocol";
import { frameMessage, headingIds, headOf, linkTarget } from "./sitemsg";
import { headingsIn } from "./spans";
import { syntaxOf } from "./styling";

export type SitePage = Extract<ServerEvent, { t: "site-page" }>;

/** What the Site view asks of the page (main.ts gives it). */
export interface SiteHooks {
  /** Starts the server's view of the note (`site`); rejects with the
   * server's words. */
  start(path: string): Promise<void>;
  /** Ends it (`site` with `on` false). */
  stop(path: string): void;
  /** The note a page of the site is (`site-link`), or "". */
  link(url: string): Promise<string>;
  /** Opens a note of the library, at a place of it. */
  openNote(path: string, fragment: string): void;
  /** Opens an address as the preview's external links are. */
  openTab(url: string): void;
  /** The answer to the person's act (the status line's). */
  say(text: string): void;
  /** A notice of the note `path` (notices.ts); "" clears it. */
  notice(path: string, key: string, text: string): void;
  /** Whether reading follows writing (the person's switch). */
  following(): boolean;
  /** Whether the library is trusted on this device. */
  trusted(): boolean;
}

/** The notices the Site view raises. */
export const SITE_NOTICES = ["site", "site-warnings", "site-restricted"] as const;

/** What a restricted library's Site view leaves out (DESIGN, "The Site
 * view", the policies). */
export const RESTRICTED =
  "Restricted library: the Site view loads nothing from other hosts (web fonts, MathJax from a CDN), runs none of the site’s own scripts (the theme’s do run), and of its filters only the wasm ones. Trusting this library (the shield in the bar) shows the page as the site has it.";

/** Said while a restricted library's Site view is prepared (DESIGN, "The
 * Site view", "Preparing"): pandoc's wasm compiled for this computer, once,
 * 12 to 55 s as measured. */
export const PREPARING = "Preparing the Site view for restricted libraries: pandoc is compiled for this computer, once (it can take a minute)…";

interface Loaded {
  frame: string;
  url: string;
  html: string;
  version: number;
}

/** A heading of the editor's: where its span starts (the spans' place)
 * and its id. */
interface EditorHeading {
  from: number;
  id: string;
}

function visible(e: Element): boolean {
  return e.getClientRects().length > 0;
}

export class SiteView {
  /** The note whose view the server was asked for; null: off. */
  private path: string | null = null;
  /** What the frame was loaded with, and whether it said it is ready. */
  private loaded: Loaded | null = null;
  private ready = false;
  /** The newest page not yet handed to the frame. */
  private latest: { version: number; html: string } | null = null;
  /** The frame's scroll position, as it last said. */
  private top = 0;
  /** After a load of the same page: the scroll position to put back
   * (following off; on, the editor places it). */
  private restoreTop: number | null = null;
  /** The frame's headings with an id, and where each is (the first of
   * an id). */
  private siteAt = new Map<string, number>();
  /** When the last page came (for `data-refresh`), and how it went in. */
  private since = 0;
  private how: "load" | "blocks" = "load";
  /** The editor followed, and how to stop listening to it. */
  private view: EditorView | null = null;
  private unlisten: () => void = () => {};
  private leader: "editor" | "site" = "editor";
  /** A heading clicked in the Site view placed the editor: the Site view
   * stays until the person acts in the editor (follow.ts's `still`). */
  private still = false;
  /** A placing asked for at the next frame. */
  private placing: "top" | "cursor" | null = null;
  /** The editor's headings, by the styling they were read from. */
  private cache: { table: unknown; list: EditorHeading[] } | null = null;
  /** On a narrow screen: where the pane being left showed (a heading's id
   * and its height, or the top). */
  private leftAt: { id: string; y: number } | { top: number } | null = null;

  constructor(
    private readonly frame: HTMLIFrameElement,
    private readonly hooks: SiteHooks,
  ) {
    window.addEventListener("message", (e) => this.message(e));
    frame.addEventListener("pointerenter", () => this.lead("site"));
    window.addEventListener("blur", () =>
      requestAnimationFrame(() => {
        if (document.activeElement === this.frame) this.lead("site");
      }),
    );
  }

  /** The note the Site view shows, if it is on. */
  get showing(): string | null {
    return this.path;
  }

  /** Shows the Site view of `path` in the preview's place, or (null) the
   * preview again. */
  show(path: string | null): void {
    if (path === this.path) return;
    const was = this.path;
    if (was !== null) {
      this.hooks.stop(was);
      this.clearNotices(was);
    }
    this.path = path;
    document.body.dataset["site"] = path === null ? "off" : "on";
    this.blank();
    if (path === null) return;
    this.restricted();
    this.hooks.start(path).catch((e: unknown) => {
      if (this.path !== path) return;
      this.hooks.notice(path, "site", e instanceof Error ? e.message : String(e));
    });
  }

  /** The connection was lost: the server's view with it (the page asks
   * again once it is back: `show`). */
  lost(): void {
    if (this.path === null) return;
    this.clearNotices(this.path);
    this.path = null;
    document.body.dataset["site"] = "off";
  }

  /** The library's trust changed: what a restricted library leaves out is
   * said, or no longer (the server makes the page again under the other
   * policy, a new capability, which is a load). */
  trustChanged(): void {
    this.restricted();
  }

  private restricted(): void {
    if (this.path !== null) this.hooks.notice(this.path, "site-restricted", this.hooks.trusted() ? "" : RESTRICTED);
  }

  private clearNotices(path: string): void {
    for (const k of SITE_NOTICES) this.hooks.notice(path, k, "");
  }

  /** The frame emptied: the site's scripts stop. */
  private blank(): void {
    this.loaded = null;
    this.ready = false;
    this.latest = null;
    this.siteAt = new Map();
    this.top = 0;
    this.restoreTop = null;
    if (this.frame.getAttribute("src") !== "about:blank") this.frame.src = "about:blank";
  }

  /** A `site-page` event: the note's page, or its state. */
  event(e: SitePage): void {
    if (e.path !== this.path) return;
    const path = e.path;
    if (e.warnings !== undefined) {
      const w = e.warnings;
      const some = w.slice(0, 3).join("; ");
      this.hooks.notice(path, "site-warnings", w.length === 0 ? "" : `Para’s warnings for this site (${w.length}): ${some}${w.length > 3 ? `; and ${w.length - 3} more` : ""}.`);
    }
    if (e.preparing === true) {
      this.hooks.notice(path, "site", PREPARING);
      return;
    }
    if (e.opening === true) {
      this.hooks.notice(path, "site", "Opening the site (its settings, theme and pages)…");
      return;
    }
    if (e.failed !== undefined) {
      const kept = this.loaded !== null ? " The last page made stays below." : "";
      this.hooks.notice(path, "site", e.slow === true ? e.failed : `The Site view could not make this page: ${e.failed}${kept}`);
      return;
    }
    if (e.html === undefined) return;
    this.hooks.notice(path, "site", "");
    this.since = performance.now();
    const page: Loaded = { frame: e.frame, url: e.url ?? "", html: e.html, version: e.version };
    const l = this.loaded;
    // the same address and the same head: handed to the frame, which puts
    // in only the blocks that changed
    if (l !== null && l.frame === page.frame && l.url === page.url && headOf(l.html) !== null && headOf(l.html) === headOf(page.html)) {
      this.latest = { version: page.version, html: page.html };
      if (this.ready) this.post();
      return;
    }
    this.load(page, l !== null && l.frame === page.frame && l.url === page.url);
  }

  /** Loads `page` into the frame; `again`: the same page's address, whose
   * scroll position is kept. */
  private load(page: Loaded, again: boolean): void {
    this.loaded = page;
    this.ready = false;
    this.latest = null;
    this.how = "load";
    this.restoreTop = again ? this.top : null;
    // (set again to the same address, it is loaded again: the server
    // serves the newest page there)
    this.frame.src = page.frame + page.url;
  }

  /** Hands the newest page to the frame. */
  private post(): void {
    const next = this.latest;
    const l = this.loaded;
    if (next === null || l === null) return;
    this.latest = null;
    this.how = "blocks";
    l.html = next.html;
    l.version = next.version;
    this.frame.contentWindow?.postMessage({ panda: "page", version: next.version, html: next.html }, "*");
  }

  private message(e: MessageEvent): void {
    const m = frameMessage(e, this.frame.contentWindow);
    if (m === null || this.path === null) return;
    switch (m.panda) {
      case "ready": {
        // (once a load: the site's scripts can post it too)
        const l = this.loaded;
        if (this.ready || l === null) return;
        this.ready = true;
        this.refreshed();
        // the page loaded, for the frame to compare the next ones with
        // (the server's newest at the load; one newer comes after it)
        this.frame.contentWindow?.postMessage({ panda: "page", version: l.version, html: l.html }, "*");
        if (this.restoreTop !== null && !this.hooks.following()) this.frame.contentWindow?.postMessage({ panda: "scroll", top: this.restoreTop }, "*");
        this.restoreTop = null;
        if (this.latest !== null) this.post();
        break;
      }
      case "shown":
        if (m.full) {
          // (the frame could not put it in by its blocks: loaded again)
          const l = this.loaded;
          if (l !== null) this.load(l, true);
          return;
        }
        this.refreshed();
        break;
      case "headings":
        this.siteAt = new Map();
        for (const [id, y] of m.at) if (!this.siteAt.has(id)) this.siteAt.set(id, y);
        // (the page's content changed: placed again from the editor)
        if (this.leader === "editor" && !this.still) this.schedule("top");
        break;
      case "scrolled":
        this.top = m.y;
        if (this.leader === "site" && this.hooks.following()) this.placeEditor();
        break;
      case "heading":
        this.toHeading(m.id, m.y);
        break;
      case "link":
        this.link(m.href);
        break;
    }
  }

  /** How long the last page took to be in place, on the frame for the
   * measurements (`data-refresh`: "blocks 12" or "load 85", ms). */
  private refreshed(): void {
    if (this.since === 0) return;
    this.frame.dataset["refresh"] = `${this.how} ${Math.round(performance.now() - this.since)}`;
    this.since = 0;
  }

  private link(href: string): void {
    // followed only at the person's click (the site's scripts can post a
    // link too), where the browser says so
    const ua = (navigator as Navigator & { userActivation?: { isActive: boolean } }).userActivation;
    if (ua !== undefined && !ua.isActive) return;
    const l = this.loaded;
    if (l === null) return;
    const target = linkTarget(href, new URL(l.frame, location.origin).href);
    if (target === null) {
      this.hooks.say("Not followed: the Site view follows links to pages and to web addresses only.");
      return;
    }
    if ("tab" in target) {
      this.hooks.openTab(target.tab);
      return;
    }
    const hash = target.site.indexOf("#");
    const fragment = hash < 0 ? "" : decodeURIComponent(target.site.slice(hash + 1));
    this.hooks.link(target.site).then(
      (note) => {
        if (note !== "") this.hooks.openNote(note, fragment);
        else this.hooks.say("Not followed: that page of the site is no note of this library.");
      },
      (e: unknown) => this.hooks.say(e instanceof Error ? e.message : String(e)),
    );
  }

  // ---- kept together by headings (follow.ts's rules) ----

  /** Follows this editor (its tab is shown). */
  attach(view: EditorView): void {
    this.unlisten();
    this.view = view;
    this.leader = "editor";
    this.still = false;
    this.cache = null;
    const acts = () => {
      this.still = false;
      this.lead("editor");
    };
    const scrolled = () => {
      if (this.leader === "editor" && !this.still) this.schedule("top");
    };
    view.dom.addEventListener("keydown", acts);
    view.dom.addEventListener("pointerdown", acts);
    view.dom.addEventListener("wheel", acts, { passive: true });
    view.dom.addEventListener("touchstart", acts, { passive: true });
    view.scrollDOM.addEventListener("scroll", scrolled);
    this.unlisten = () => {
      view.dom.removeEventListener("keydown", acts);
      view.dom.removeEventListener("pointerdown", acts);
      view.dom.removeEventListener("wheel", acts);
      view.dom.removeEventListener("touchstart", acts);
      view.scrollDOM.removeEventListener("scroll", scrolled);
      this.view = null;
    };
  }

  /** Follows no editor. */
  detach(): void {
    this.unlisten();
    this.unlisten = () => {};
  }

  /** The editor's update: the cursor moved by the person (not typing:
   * typing never moves either pane). */
  editorUpdated(u: ViewUpdate): void {
    if (this.path === null || !u.selectionSet || u.docChanged) return;
    if (u.transactions.some((t) => t.annotation(Transaction.userEvent) !== undefined)) {
      this.still = false;
      if (this.leader === "editor") this.schedule("cursor");
    }
  }

  private lead(pane: "editor" | "site"): void {
    this.leader = pane;
    if (pane === "site") this.still = false;
  }

  private schedule(how: "top" | "cursor"): void {
    if (this.path === null || this.placing === "cursor") return;
    const first = this.placing === null;
    this.placing = how;
    if (first)
      requestAnimationFrame(() => {
        const h = this.placing;
        this.placing = null;
        if (h !== null) this.placeSite(h);
      });
  }

  /** The editor's headings with their ids, read again when its styling
   * changed. */
  private headings(): EditorHeading[] {
    const view = this.view;
    const syntax = view === null ? null : syntaxOf(view.state);
    if (view === null || syntax === null) return [];
    if (this.cache !== null && this.cache.table === syntax.table) return this.cache.list;
    const doc = view.state.doc;
    const read = (from: number, to: number) => {
      const a = Math.min(syntax.startOf(from), doc.length);
      return doc.sliceString(a, Math.max(a, Math.min(syntax.endOf(to), doc.length)));
    };
    const hs = headingsIn(syntax.table, syntax.names, read);
    const ids = headingIds(
      hs.map((h) => read(h.from, h.to)),
      hs.map((h) => h.text),
    );
    const list = hs.map((h, i) => ({ from: h.from, id: ids[i]! }));
    this.cache = { table: syntax.table, list };
    return list;
  }

  /** Where each editor heading is in the text now, with its place in the
   * Site view (those the page has, in order). */
  private found(): Array<{ pos: number; id: string; y: number }> {
    const view = this.view;
    const syntax = view === null ? null : syntaxOf(view.state);
    if (view === null || syntax === null) return [];
    const len = view.state.doc.length;
    const out: Array<{ pos: number; id: string; y: number }> = [];
    for (const h of this.headings()) {
      const y = this.siteAt.get(h.id);
      // (a heading a filter renamed or took away: skipped)
      if (y !== undefined) out.push({ pos: Math.min(syntax.startOf(h.from), len), id: h.id, y });
    }
    return out;
  }

  /** A position's height in the editor's visible area, in pixels from its
   * top (negative: above it). */
  private heightOf(view: EditorView, pos: number): number {
    return docTop(view) + view.lineBlockAt(pos).top - view.scrollDOM.getBoundingClientRect().top;
  }

  /** The Site view placed from the editor: the heading at or above the
   * editor's top line (`top`), or above its cursor when the cursor's
   * section is out of the Site view (`cursor`), at the height it has in
   * the editor. */
  private placeSite(how: "top" | "cursor", again = false): void {
    const view = this.view;
    if (view === null || !this.ready || !this.hooks.following() || !visible(this.frame) || !visible(view.scrollDOM)) return;
    const post = (m: object) => this.frame.contentWindow?.postMessage({ panda: "scroll", ...m }, "*");
    const hs = this.found();
    let at: number;
    if (how === "cursor") at = view.state.selection.main.head;
    else {
      if (atEnd(view.scrollDOM)) return post({ top: 1e7 });
      at = topLine(view);
    }
    let i = -1;
    for (let k = 0; k < hs.length && hs[k]!.pos <= at; k++) i = k;
    const height = this.frame.clientHeight;
    if (how === "cursor") {
      // the cursor's section already in the Site view's view: nothing
      const from = i < 0 ? 0 : hs[i]!.y;
      const to = hs[i + 1]?.y ?? Infinity;
      if (from < this.top + height && to > this.top) return;
    }
    if (i < 0) return post({ top: 0 });
    const h = hs[i]!;
    const section = (hs[i + 1]?.y ?? Infinity) - h.y;
    const y = Math.min(height, Math.max(-section, this.heightOf(view, h.pos)));
    post({ id: h.id, y });
    // (CodeMirror knows the height of lines it has not drawn only roughly,
    // and draws them once scrolled there: placed again two frames later,
    // as follow.ts's `scrollEditorTo`)
    if (!again)
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          if (this.leader === "editor" && !this.still && this.view === view) this.placeSite(how, true);
        }),
      );
  }

  /** The editor placed from the Site view (it leads): the heading at or
   * above the Site view's top at the height it has there. */
  private placeEditor(again = false): void {
    const view = this.view;
    if (view === null || !visible(view.scrollDOM) || !visible(this.frame)) return;
    const hs = this.found();
    let i = -1;
    for (let k = 0; k < hs.length; k++) if (hs[k]!.y <= this.top + 1) i = k;
    const s = view.scrollDOM;
    if (i < 0) {
      s.scrollTop = 0;
      return;
    }
    const h = hs[i]!;
    const blockTop = view.lineBlockAt(h.pos).top;
    const next = hs[i + 1];
    const room = next === undefined ? Infinity : view.lineBlockAt(next.pos).top - blockTop;
    const pad = docTop(view) - s.getBoundingClientRect().top + s.scrollTop;
    s.scrollTop = pad + blockTop + Math.min(room, this.top - h.y);
    // (again once CodeMirror has drawn the lines there, as placeSite)
    if (!again)
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          if (this.leader === "site" && this.view === view) this.placeEditor(true);
        }),
      );
  }

  /** A heading clicked in the Site view: the editor's cursor at it, at
   * the height it has there, the focus in the editor; the Site view stays
   * where it is. */
  private toHeading(id: string, y: number): void {
    const view = this.view;
    const h = this.found().find((x) => x.id === id);
    if (view === null || h === undefined) return;
    this.leader = "editor";
    this.still = true;
    const height = view.scrollDOM.clientHeight;
    const scroll =
      y >= 0 && y < height - 2 * view.defaultLineHeight ? EditorView.scrollIntoView(h.pos, { y: "start", yMargin: y }) : EditorView.scrollIntoView(h.pos, { y: "start" });
    view.dispatch({ selection: { anchor: h.pos }, effects: scroll });
    if (visible(view.scrollDOM)) view.focus();
  }

  /** On a narrow screen, before `from` is hidden for the other pane. */
  leaving(from: Pane): void {
    this.leftAt = null;
    const view = this.view;
    if (this.path === null || view === null || !this.hooks.following()) return;
    if (from === "editor" && visible(view.scrollDOM)) {
      const at = topLine(view);
      const hs = this.found();
      let i = -1;
      for (let k = 0; k < hs.length && hs[k]!.pos <= at; k++) i = k;
      this.leftAt = i < 0 ? { top: 0 } : { id: hs[i]!.id, y: Math.min(0, this.heightOf(view, hs[i]!.pos)) };
    } else if (from === "preview") this.leftAt = { top: this.top };
  }

  /** On a narrow screen, `to` was just shown: it lands where the other
   * pane was. */
  shown(to: Pane): void {
    const left = this.leftAt;
    this.leftAt = null;
    if (left === null || this.path === null) return;
    if (to === "preview") {
      this.leader = "site";
      this.frame.contentWindow?.postMessage({ panda: "scroll", ...left }, "*");
    } else if (to === "editor") {
      this.leader = "site";
      // (CodeMirror measures itself once shown)
      requestAnimationFrame(() => {
        this.placeEditor();
        this.leader = "editor";
      });
    }
  }
}

/** Where the editor's document begins on the screen, read now: CodeMirror's
 * `documentTop` is its last measure's, before a scroll that has not been
 * measured yet (in Firefox and WebKit the scroll event comes first). */
function docTop(view: EditorView): number {
  const c = view.contentDOM;
  return c.getBoundingClientRect().top + (parseFloat(getComputedStyle(c).paddingTop) || 0);
}

/** Where the line at the editor's top begins, read now (see docTop); a
 * line a pixel under the top counts as at it. */
function topLine(view: EditorView): number {
  return view.lineBlockAtHeight(Math.max(0, view.scrollDOM.getBoundingClientRect().top - docTop(view) + 1)).from;
}
