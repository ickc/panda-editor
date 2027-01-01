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
// - A notebook's page is the one the site's build made of its file: it
//   comes after a build, never for typing (`saved`).
// - The preview's frame stays in the page, not displayed, and is not
//   filled while the Site view shows (main.ts): a key costs what it costs
//   with the preview hidden.
// - States are the tab's notices (notices.ts), as `unshown` is: the Site
//   view prepared (once, a restricted library's), the site opening, a
//   render slow or failed (the last page kept under), para's
//   warnings, and what a restricted library leaves out.
// - The whole site: a link to a page only the site's build makes (a list
//   of posts, a tag's, search) is followed in the frame, a strip above it
//   saying which and leading back; the note's new pages are kept for the
//   way back meanwhile, and the page shown is loaded again when a build
//   wrote anything.
// - Kept together by headings: the editor's headings' ids (written, or
//   pandoc's for their words) against those the frame reports. The rules
//   are follow.ts's (who leads, typing never moves the editor, a pane
//   hidden is never moved, following off stops it), by heading only.

import { Transaction } from "@codemirror/state";
import { EditorView, type ViewUpdate } from "@codemirror/view";

import { atEnd } from "./follow";
import type { Pane } from "./layout";
import type { NoticeAction } from "./notices";
import type { ServerEvent } from "./protocol";
import { frameMessage, headingIds, headOf, isSiteFrame, linkTarget } from "./sitemsg";
import { headingsIn } from "./spans";
import { syntaxOf } from "./styling";

export type SitePage = Extract<ServerEvent, { t: "site-page" }>;
export type SiteBuilt = Extract<ServerEvent, { t: "site-built" }>;

/** The strip over the frame while a page the site makes is shown. */
export interface Walk {
  bar: HTMLElement;
  back: HTMLButtonElement;
  address: HTMLElement;
}

/** What the Site view asks of the page (main.ts gives it). */
export interface SiteHooks {
  /** Starts the server's view of the note (`site`); rejects with the
   * server's words. */
  start(path: string): Promise<void>;
  /** Ends it (`site` with `on` false). */
  stop(path: string): void;
  /** Where an address of the site leads (`site-link`): a note, or a page
   * only its build makes, or not known until it is built. */
  link(url: string): Promise<{ note: string; page?: boolean; building?: boolean }>;
  /** Opens a note of the library, at a place of it. */
  openNote(path: string, fragment: string): void;
  /** Opens an address as the preview's external links are. */
  openTab(url: string): void;
  /** The answer to the person's act (the status line's). */
  say(text: string): void;
  /** A notice of the note `path` (notices.ts), with its button if it has
   * one; "" clears it. */
  notice(path: string, key: string, text: string, action?: NoticeAction): void;
  /** Whether reading follows writing (the person's switch). */
  following(): boolean;
  /** Whether the library is trusted on this device. */
  trusted(): boolean;
}

/** The notices the Site view raises. */
export const SITE_NOTICES = ["site", "site-warnings", "site-restricted", "site-build"] as const;

/** What a restricted library's Site view leaves out (DESIGN, "The Site
 * view", the policies). */
export const RESTRICTED =
  "Restricted library: the page is shown without files from other hosts (web fonts, MathJax), the site’s own scripts, its search and filters that are programs. Trust the library (the shield in the bar) to see it whole.";

/** Said while a restricted library's Site view is prepared (DESIGN, "The
 * Site view", "Preparing"): pandoc's wasm compiled for this computer, once,
 * 12 s to 4.5 minutes as measured. */
export const PREPARING = "Preparing the Site view for restricted libraries: pandoc is compiled for this computer, once (it can take some minutes)…";

/** Said while pandoc is fetched, a download of `bytes` (DESIGN, "The Site
 * view in the App Store build"). */
const fetchingWords = (bytes: number): string =>
  `Fetching pandoc, which makes the Site view’s pages: a download of ${Math.ceil(bytes / 1e6)} MB, once for this computer…`;

/** Said of a page only the site's build makes, asked for before it. */
const BUILDING = "The site is being built: the page opens when it is there.";

/** How long an address of the frame's is waited for before the next one is
 * set all the same, in ms (a page's own files may take longer). */
const FRAME_WAIT = 3000;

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
  /** It is a notebook: its page is the built one of the file as saved. */
  private saved = false;
  /** The note's page: what the frame was loaded with (or, on a walk,
   * will be again). */
  private loaded: Loaded | null = null;
  /** The pages of the site followed from the note's, the last one shown:
   * their addresses from the site's root, each with where it was scrolled
   * to when it was left. Empty: the note's page shows. */
  private walked: Array<{ url: string; top: number }> = [];
  /** Where the note's page was scrolled to when it was left. */
  private noteTop = 0;
  /** A link followed before the site was built: followed again then. */
  private waiting: string | null = null;
  /** The frame is on its way to an address (the timer that gives it up),
   * and the newest one asked for meanwhile (`go`). */
  private moving: number | null = null;
  private next: string | null = null;
  /** Whether the frame said it is ready. */
  private ready = false;
  /** A link with no click by the person was told of, for the page loaded:
   * said once a page, so that a script cannot fill the status line. */
  private unclicked = false;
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
    private readonly walk: Walk,
    private readonly hooks: SiteHooks,
  ) {
    walk.back.addEventListener("click", () => this.back());
    frame.addEventListener("load", () => this.arrived());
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

  /** Shows the Site view of `path` in the preview's place (`saved`: a
   * notebook's, as saved), or (null) the preview again. */
  show(path: string | null, saved = false): void {
    if (path === this.path) return;
    const was = this.path;
    if (was !== null) {
      this.hooks.stop(was);
      this.clearNotices(was);
    }
    this.path = path;
    this.saved = saved;
    document.body.dataset["site"] = path === null ? "off" : "on";
    this.blank();
    if (path === null) return;
    this.restricted();
    this.start(path);
  }

  /** Asks the server for the view of `path`, the note shown. */
  private start(path: string): void {
    if (this.path !== path) return;
    this.hooks.start(path).catch((e: unknown) => {
      if (this.path !== path) return;
      this.hooks.notice(path, "site", e instanceof Error ? e.message : String(e));
    });
  }

  /** The person asked for the page again (`view.refresh`): the view is
   * started again, so the site is built again too. */
  refresh(): void {
    if (this.path !== null) this.start(this.path);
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
    this.walked = [];
    this.waiting = null;
    this.strip();
    this.loaded = null;
    this.ready = false;
    this.latest = null;
    this.siteAt = new Map();
    this.top = 0;
    this.restoreTop = null;
    this.next = null;
    if (this.frame.getAttribute("src") !== "about:blank") this.go("about:blank");
  }

  /** Takes the frame to `url`, after the address it is on its way to:
   * WebKit loses one set before the last has arrived (DESIGN, "The Site
   * view's page"), and the frame would stay where it was. */
  private go(url: string): void {
    if (this.moving !== null) {
      this.next = url;
      return;
    }
    this.moving = window.setTimeout(() => this.arrived(), FRAME_WAIT);
    this.frame.src = url;
  }

  /** The frame's address arrived (its load, or its script's `ready`). */
  private arrived(): void {
    if (this.moving === null) return;
    window.clearTimeout(this.moving);
    this.moving = null;
    const url = this.next;
    this.next = null;
    if (url !== null) this.go(url);
  }

  /** A `site-page` event: the note's page, or its state. */
  event(e: SitePage): void {
    if (e.path !== this.path) return;
    const path = e.path;
    if (e.warnings !== undefined) {
      const w = e.warnings;
      const some = w.slice(0, 3).map((x) => x.replace(/\.$/, "")).join("; ");
      this.hooks.notice(path, "site-warnings", w.length === 0 ? "" : `Para’s warnings for this site (${w.length}): ${some}${w.length > 3 ? `; and ${w.length - 3} more` : ""}.`);
    }
    if (e.preparing === true) {
      this.hooks.notice(path, "site", e.fetching === undefined ? PREPARING : fetchingWords(e.fetching));
      return;
    }
    if (e.opening === true) {
      this.hooks.notice(path, "site", "Opening the site (its settings, theme and pages)…");
      return;
    }
    // (no page of the site is shown: said alone, in its place)
    if (e.failed !== undefined && e.alone === true) {
      for (const k of ["site-warnings", "site-build"]) this.hooks.notice(path, k, "");
      if (this.loaded !== null) this.blank();
      // (a view started again is the person's asking again)
      this.hooks.notice(path, "site", e.failed, e.retry === true ? { words: "Retry", run: () => this.start(path) } : undefined);
      return;
    }
    if (e.failed !== undefined) {
      const kept = this.loaded !== null ? " The last page made stays below." : "";
      this.hooks.notice(path, "site", e.slow === true ? e.failed : `The Site view could not make this page: ${e.failed}${kept}`);
      return;
    }
    if (e.html === undefined || !isSiteFrame(e.frame)) return;
    this.hooks.notice(path, "site", "");
    this.since = performance.now();
    const page: Loaded = { frame: e.frame, url: e.url ?? "", html: e.html, version: e.version };
    const l = this.loaded;
    if (this.walked.length > 0) {
      // another page of the site shows: kept for the way back (another
      // address of the frame's: the one shown is over)
      this.loaded = page;
      if (l !== null && l.frame !== page.frame) this.reload();
      return;
    }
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
    this.unclicked = false;
    this.latest = null;
    this.how = "load";
    this.restoreTop = again ? this.top : null;
    // (set again to the same address, it is loaded again: the server
    // serves the newest page there)
    this.go(page.frame + page.url);
  }

  /** The whole site was built, or is being: its first build is said while
   * it lasts, what failed stays said. */
  built(e: SiteBuilt): void {
    if (e.path !== this.path) return;
    if (e.building === true) {
      // (a notebook's own page is that build's too)
      if (this.saved) this.hooks.notice(e.path, "site", "");
      this.hooks.notice(e.path, "site-build", this.saved ? BUILDING : "Building the whole site, for its other pages…");
      return;
    }
    this.hooks.notice(e.path, "site-build", e.failed === undefined ? "" : `Not all of the site could be built: ${e.failed}`);
    if (this.waiting !== null) {
      const url = this.waiting;
      this.waiting = null;
      this.follow(url);
    } else if (e.changed === true && this.walked.length > 0) {
      this.walked[this.walked.length - 1]!.top = this.top;
      this.reload();
    }
  }

  /** Shows the page at `url`, which the site's build makes. */
  private visit(url: string): void {
    const last = this.walked[this.walked.length - 1];
    if (last === undefined) this.noteTop = this.top;
    else last.top = this.top;
    this.walked.push({ url, top: 0 });
    this.reload();
  }

  /** Back to the page before: the site's, or the note's. */
  private back(): void {
    this.walked.pop();
    if (this.walked.length > 0) return this.reload();
    this.strip();
    const l = this.loaded;
    if (l === null) return;
    this.top = this.noteTop;
    this.load(l, true);
  }

  /** Loads the last page walked to, where it was scrolled to. */
  private reload(): void {
    const at = this.walked[this.walked.length - 1];
    const l = this.loaded;
    if (at === undefined || l === null) return;
    this.ready = false;
    this.unclicked = false;
    this.latest = null;
    this.siteAt = new Map();
    this.restoreTop = at.top > 0 ? at.top : null;
    this.top = at.top;
    this.strip();
    this.go(l.frame + at.url);
  }

  /** The strip over the frame: on a walk only. */
  private strip(): void {
    const at = this.walked[this.walked.length - 1];
    this.walk.bar.hidden = at === undefined;
    this.walk.address.textContent = at === undefined ? "" : `/${decoded(at.url)}`;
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
    if (m === null) return;
    const old = this.next !== null;
    if (m.panda === "ready") this.arrived();
    // (what a page being left says is not the next one's)
    if (old || this.path === null) return;
    switch (m.panda) {
      case "ready": {
        // (once a load: the site's scripts can post it too)
        const l = this.loaded;
        if (this.ready || l === null) return;
        this.ready = true;
        if (this.walked.length > 0) {
          if (this.restoreTop !== null) this.frame.contentWindow?.postMessage({ panda: "scroll", top: this.restoreTop }, "*");
          this.restoreTop = null;
          return;
        }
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
        if (this.walked.length > 0) return;
        if (m.full) {
          // (the frame could not put it in by its blocks: loaded again)
          // (a script can say so too: not a new page for `unclicked`)
          const l = this.loaded;
          const unclicked = this.unclicked;
          if (l !== null) this.load(l, true);
          this.unclicked = unclicked;
          return;
        }
        this.refreshed();
        break;
      case "headings":
        // (another page's headings are not the editor's)
        if (this.walked.length > 0) return;
        this.siteAt = new Map();
        for (const [id, y] of m.at) if (!this.siteAt.has(id)) this.siteAt.set(id, y);
        // (the page's content changed: placed again from the editor)
        if (this.leader === "editor" && !this.still) this.schedule("top");
        break;
      case "scrolled":
        this.top = m.y;
        if (this.leader === "site" && this.walked.length === 0 && this.hooks.following()) this.placeEditor();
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
    if (ua !== undefined && !ua.isActive) {
      // (a click the browser did not count; or a script's link: once)
      if (!this.unclicked) this.hooks.say("Not followed: the browser did not tell of a click on the link. Click it again.");
      this.unclicked = true;
      return;
    }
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
    this.follow(target.site);
  }

  /** Follows an address of the site: its note opens in Panda, a page only
   * the build makes in the frame. */
  private follow(url: string): void {
    const path = this.path;
    const hash = url.indexOf("#");
    const fragment = hash < 0 ? "" : decoded(url.slice(hash + 1));
    this.hooks.link(url).then(
      (to) => {
        // (another note shown meanwhile)
        if (this.path !== path) return;
        const here = this.loaded;
        if (to.note !== "" && to.note === path && this.walked.length > 0 && here !== null) {
          // (the open note's own page, from another page of the site)
          this.walked = [];
          this.strip();
          this.top = 0;
          this.load(here, false);
        } else if (to.note !== "") this.hooks.openNote(to.note, fragment);
        else if (to.page === true) this.visit(url);
        else if (to.building === true) {
          this.waiting = url;
          this.hooks.say(BUILDING);
        } else this.hooks.say("Not followed: the site has no page there.");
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
    if (view === null || !this.ready || this.walked.length > 0 || !this.hooks.following() || !visible(this.frame) || !visible(view.scrollDOM)) return;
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
    // and draws them once scrolled there: placed again two frames later;
    // follow.ts's `scrollEditorTo` too looks again)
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

/** `text` percent-decoded, or as it is where it cannot be. */
function decoded(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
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
