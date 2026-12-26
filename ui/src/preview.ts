// The preview: a frame with scripts off (`sandbox="allow-same-origin"`, no
// `allow-scripts`) whose document's own policy allows no script and nothing
// from another host (public/preview.html; DESIGN, decision 7). This page,
// which is trusted, fills the frame's body; the frame's document parses the
// HTML, so nothing in it ever belongs to this page.
//
// Updates are in place: the body's top-level nodes are blocks, each keyed
// by the HTML the core sent for it, and only the run of blocks between the
// first and the last that changed is replaced. Formulas are typeset by
// this page (typesetter.ts) into the frame's document, so a typeset block
// is kept as long as its HTML is.
//
// Links: WebKit runs none of this page's event listeners on a document
// whose scripts are off (Chromium and Firefox do), so a click cannot be
// caught there. Instead each link loses its address, which stays here, and
// its content goes into a `<details>`, whose opening by a click or a key
// is a change of the DOM that a `MutationObserver` of this page sees in
// every engine. The frame is never navigated: it has nothing to follow.
//
// Code blocks are coloured by this page too (codepreview.ts), a block
// when it is new.
//
// A notebook's HTML output (DESIGN, "Notebooks in the editor") comes as
// an attribute of an empty `div` (`data-panda-html`), never as markup: it
// is parsed here on its own, in a template of the frame's document (inert),
// and put into a shadow root of that `div`, so that its markup cannot
// reach the rest of the preview and its styles stay inside it. In it,
// links lose their address (not followed), `<base>`, `<meta>`, `<link>`,
// `<script>` and frames (`<iframe>`, `<object>`, `<embed>`: a live
// output's, never the preview's) are taken out, and images are the
// library's, as the preview's are; the frame's policy and sandbox hold for it as for the
// rest (no script, nothing from another host, no form sent).
//
// A notebook's plotly figure (DESIGN, "Plotly figures as pictures") comes
// as an empty `div` with its JSON's address (`data-panda-figure`): this
// page draws it (figures.ts, in a sealed frame of its own, never this
// one) and puts its picture there, an `<img>` of a `blob:` SVG, or a
// sentence saying why not.
//
// What can be opened live (live.ts; DESIGN, "Live outputs"): a figure's
// picture and a cell's place for its outputs' own scripts
// (`div.nb-live`, which says what the library's trust allows) are put in a
// `<details>`, as links are, whose opening the page sees and answers by
// opening the live panel; nothing runs here.
//
// Where each block came from (blocks.ts): the HTML is filled with a comment
// before each piece the core named, and `map()` finds them.

import { serverAddress } from "./address";
import { BlockMap, type Inner, isMark, type Lines, markPieces, probedPieces, probedWhole, startsInBody, unprobed } from "./blocks";
import { CodeColourer } from "./codepreview";
import { showFigure } from "./figureload";
import { FIGURE_TITLE, type LiveTarget, SCRIPTS_RESTRICTED, SCRIPTS_TRUSTED } from "./live";
import { blockOf, blockWith, type Block, type Formula, Typesetter } from "./typesetter";
import { onMathFont } from "./mathload";

export interface LinkClick {
  /** The address as the document wrote it. */
  href: string;
  /** pandoc's wikilink (`class="wikilink"`): `href` is a page's name. */
  wikilink: boolean;
}

const XLINK = "http://www.w3.org/1999/xlink";

/** The elements `prepare` changes. */
const PREPARED = "img[src], [*|href], base, input, table, div[data-panda-html], div[data-panda-figure], div[data-panda-live]";

/** The blocks whose children are made again one by one (`Preview.morph`). */
const CONTAINERS = new Set(["ul", "ol", "dl", "div", "blockquote"]);

/** Whether both style sheets of the frame's page have loaded: each sets a
 * property that says so. (A sheet that failed to load still has a
 * `sheet`, empty, in the three engines, and is not asked for again by
 * itself; and a failed load of the page can leave a document at its
 * address without them, which the page took for its own.) */
function styled(doc: Document): boolean {
  const root = doc.defaultView?.getComputedStyle(doc.documentElement);
  return root?.getPropertyValue("--grounds-loaded").trim() === "1" && root.getPropertyValue("--preview-loaded").trim() === "1";
}

export class Preview {
  private html = "";
  private path = "";
  private dir = "";
  /** The frame's document that `blocks` belong to. */
  private doc: Document | null = null;
  private blocks: Block[] = [];
  /** Each piece's comment's place in `blocks`, while every piece's start
   * is known to be parsed as alone (blocks.ts, the probes): a patch's
   * pieces are then parsed alone; null: the whole is parsed. */
  private pieceAt: number[] | null = null;
  /** Each link's activator (`<details>`), and where it goes. */
  private readonly links = new WeakMap<Element, LinkClick>();
  /** Each live activator (`<details>`), and what it opens. */
  private readonly lives = new WeakMap<Element, LiveTarget>();
  /** What opens an output live, and whether this library is trusted
   * (main.ts gives them). */
  onLive: (t: LiveTarget) => void = () => {};
  trusted: () => boolean = () => false;
  private mathStyles = "";
  /** A place to show once the document is shown. */
  private pending = "";
  /** The place the address named, just shown (`showPending`), and until
   * when it is shown again should the page be put back at its top. */
  private early: { doc: Document; id: string; until: number } | null = null;
  private readonly typesetter: Typesetter;
  /** The styles that the note's filters brought (`setHead`). */
  private filterStyles = "";
  /** Colours the code blocks (codepreview.ts). */
  private readonly colourer = new CodeColourer();
  /** Each piece's lines (null: no map for this HTML), and the map of the
   * frame's content, found when first asked for. */
  private lines: Lines[] | null = null;
  /** Each piece's blocks inside it (`rendered`'s `inner`). */
  private inner: Inner[][] = [];
  private blockMap: BlockMap | null = null;
  /** How many links were followed (a click on one is not a place). */
  linksFollowed = 0;
  /** A container block's shell (its tag and attributes) and its
   * children's keys, as the core sent them (`morph`). */
  private readonly parts = new WeakMap<ChildNode, { shell: string; keys: string[] }>();
  /** The elements marked as the cursor's block. */
  private marked: Element[] = [];
  /** Sets the frame's root's look (look.ts: its ground, fonts, size). */
  private root: (root: HTMLElement) => void = () => {};

  constructor(
    private readonly frame: HTMLIFrameElement,
    private readonly onLink: (link: LinkClick) => void,
    /** Called when the content changed (a document shown, a formula
     * typeset): what was where may have moved. */
    private readonly changed: () => void = () => {},
    /** Called when the preview went to a place by itself (a fragment). */
    private readonly jumped: () => void = () => {},
  ) {
    this.typesetter = new Typesetter(
      (css) => {
        this.mathStyles = css;
        if (this.doc !== null) this.addStyles(this.doc);
      },
      (f, ok) => {
        this.formulaShown(f, ok);
        this.blockMap?.stale();
        this.changed();
      },
    );
    // another formulas' font (the person's `math.font`): every formula
    // typeset again with it, its style sheet replaced
    onMathFont(() => {
      this.typesetter.reset();
      for (const b of this.blocks) if (b.context !== null) b.context.stale = true;
      if (this.doc !== null) void this.typesetter.run(this.blocks, this.doc);
    });
    // Whatever takes the frame elsewhere (nothing should), or a load that
    // failed (the network away: the browser's error page, the first empty
    // document left, or a style sheet missing), come back: after a pause
    // that grows, so that a network that stays away is not asked again
    // and again. A failed load does not always end in a `load` event
    // (WebKit, Firefox), and the first can end before this script runs:
    // so the frame is also looked at after each pause until its page is
    // there.
    frame.addEventListener("load", () => this.loaded());
    // (the keyboard on its way into the frame: the Tab key in this page,
    // or the focus gone there by a click; the frame's own events are not
    // heard in WebKit)
    window.addEventListener("keydown", (e) => {
      if (e.key === "Tab" && !e.defaultPrevented) this.reachScrollers();
    });
    window.addEventListener("blur", () => this.reachScrollers());
    this.watch();
  }

  /** The pause before the frame is looked at again, and its timer. */
  private retry = 0;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;

  /** The frame loaded, or is looked at: its page is filled, or it is
   * watched again. Whether its page is there, styled. */
  private loaded(): boolean {
    const doc = this.document();
    if (doc !== null) {
      this.root(doc.documentElement);
      this.fill();
      // (a place asked for while the frame's page was on its way, or
      // loaded again: shown in the page that came)
      this.showPending(doc);
    }
    if (doc === null || !styled(doc)) {
      this.watch();
      return false;
    }
    this.retry = 0;
    if (this.retryTimer !== null) clearTimeout(this.retryTimer);
    this.retryTimer = null;
    return true;
  }

  /** After a pause (longer each time, at most 5 s), the frame's page is
   * loaded again unless it is there by then. A hidden frame (a phone's
   * Write pane shown) is only looked at again: Firefox computes no style
   * for the document of a frame that is not displayed, so its page looked
   * unstyled and was loaded again and again while hidden, and a load
   * that came as the person turned to Read put the preview back at its
   * top (the end-to-end test "a narrow screen: switching panes", 6 runs
   * in 100 under load, 2026-12-01). */
  private watch(): void {
    if (this.retryTimer !== null) return;
    this.retry = Math.min(Math.max(this.retry * 2, 250), 5000);
    this.retryTimer = setTimeout(() => {
      this.retryTimer = null;
      if (!this.loaded() && this.frame.getClientRects().length > 0) this.frame.src = serverAddress("preview.html").href;
    }, this.retry);
  }

  /** How the frame's root element is to look, now and after every load. */
  setRoot(apply: (root: HTMLElement) => void): void {
    this.root = apply;
    const doc = this.document();
    if (doc !== null) apply(doc.documentElement);
  }

  /** The frame's document, if it is the preview's and has loaded. */
  private document(): Document | null {
    const doc = this.frame.contentDocument;
    if (doc === null || doc.readyState !== "complete") return null;
    return new URL(doc.URL).pathname === serverAddress("preview.html").pathname ? doc : null;
  }

  /** Shows pandoc's HTML for the file at `path` (relative to the library),
   * with where its pieces came from (`rendered`'s `blocks`); `keep`: the
   * pieces kept at the start and at the end of the rendering shown before
   * (a patch's: rendering.ts), whose HTML is the same; `inner`: each
   * piece's blocks inside it (rendering.ts); `changed`: which of the
   * pieces kept have other HTML all the same, by their place now
   * (filtering.ts: a number that a figure above it moved). */
  show(
    path: string,
    html: string,
    blocks?: readonly number[],
    keep?: readonly [number, number],
    inner?: readonly (readonly number[])[],
    changed: readonly number[] = [],
  ): void {
    if (path !== this.path) {
      this.path = path;
      this.dir = path.split("/").slice(0, -1).map(encodeURIComponent).join("/");
      this.clear();
    }
    const marked = markPieces(html, blocks, inner);
    this.html = marked?.html ?? html;
    this.lines = marked?.lines ?? null;
    this.inner = marked?.inner ?? [];
    // (the same HTML with other lines inside: a map made again)
    this.blockMap = null;
    const doc = this.document();
    // (only the pieces between those kept, when each piece's start was
    // found to be parsed as alone: `pieceAt`)
    if (!(marked !== null && keep !== undefined && doc !== null && this.fillPieces(doc, html, marked.starts, keep, changed))) this.fill();
    if (doc !== null) this.showPending(doc);
  }

  /** Shows the place asked for (`scrollLater`), if `doc` has it. */
  private showPending(doc: Document): void {
    const id = this.pending;
    if (id === "" || !this.scrollTo(id)) return;
    this.pending = "";
    this.early = { doc, id, until: performance.now() + 1000 };
    // (put back at its top before a frame was drawn, the page has not
    // moved, and there is no `scroll` event: looked at in the frames after.
    // WebKit, with the machine busy, 4 to 5 times in 100 of the test named
    // below, 2026-12-23. The window's own frames: the preview's page is
    // sandboxed without scripts, and WebKit calls none of its frames)
    let looks = 0;
    const look = () => {
      if (this.early?.doc !== doc) return;
      if (doc.defaultView?.scrollY === 0) this.scrollTo(id);
      if (++looks < 10) requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
  }

  /** Firefox and WebKit can say the frame's page is complete
   * (`readyState`) a moment before its load ends, and as it ends puts the page back at its top:
   * a place the address named, shown in between (the note's rendering
   * came first), was lost. So the page put back at its top within a
   * second of that place being shown is sent there again, once. Found by
   * the end-to-end test "a reload opens the file and the place the
   * address names" (links.spec.ts), 2026-12-01: in Firefox with the
   * machine busy it failed 5 to 11 times in 200, the page at its top 20 to
   * 30 ms after the place was shown, with no `load` event between; the
   * page from before 2026-12-01 failed as often. */
  private keepEarly(doc: Document): void {
    const w = doc.defaultView;
    w?.addEventListener("scroll", () => {
      const e = this.early;
      if (e === null || e.doc !== doc || w.scrollY !== 0) return;
      this.early = null;
      if (performance.now() < e.until) this.scrollTo(e.id);
    });
  }

  /** What scrolls sideways (code, a wide table, a wide formula) is a stop
   * of the Tab key, so that the arrow keys scroll it (WCAG 2.1.1); what
   * fits is not. Measured only as the keyboard comes, never while typing:
   * it asks for a layout. */
  private reachScrollers(): void {
    const doc = this.shown();
    if (doc === null) return;
    for (const e of doc.querySelectorAll<HTMLElement>("pre, div.panda-scroll, span.math.display")) {
      if (e.scrollWidth > e.clientWidth) e.tabIndex = 0;
      else e.removeAttribute("tabindex");
    }
  }

  /** Empties the preview (another file is being opened). */
  clear(): void {
    this.typesetter.cancel();
    this.colourer.cancel();
    this.blocks = [];
    this.pieceAt = null;
    this.html = "";
    this.lines = null;
    this.blockMap = null;
    this.marked = [];
    this.doc?.body.replaceChildren();
  }

  /** The frame's document, when it is the preview's, has loaded, and is
   * shown (on a narrow screen the pane can be hidden). */
  shown(): Document | null {
    return this.frame.getClientRects().length > 0 ? this.document() : null;
  }

  /** Marks the block that has `line` (the editor's cursor), and unmarks
   * the one before; null: none. */
  mark(line: number | null): void {
    const now = line === null ? [] : (this.map()?.elementsAt(line) ?? []);
    for (const e of this.marked) if (!now.includes(e)) e.classList.remove("panda-here");
    for (const e of now) e.classList.add("panda-here");
    this.marked = now;
  }

  /** Where the content's pieces came from; null when there is no map
   * (no document, or HTML whose pieces could not be found). */
  map(): BlockMap | null {
    const doc = this.document();
    if (doc === null || this.lines === null || doc !== this.doc) return null;
    this.blockMap ??= BlockMap.of(
      doc,
      this.lines,
      this.pieceAt?.map((i) => this.blocks[i]!.node as Comment),
      this.inner,
    );
    return this.blockMap;
  }

  /** Shows the element `id` names (or a named anchor); false if none. */
  scrollTo(id: string): boolean {
    const doc = this.document();
    if (doc === null || id === "") return false;
    const target = doc.getElementById(id) ?? doc.getElementsByName(id)[0] ?? null;
    if (target === null) return false;
    target.scrollIntoView({ block: "start" });
    this.jumped();
    return true;
  }

  /** Shows `id` as soon as the next document shown has it. */
  scrollLater(id: string): void {
    this.pending = id;
  }

  private fill(): void {
    const doc = this.document();
    if (doc === null) return; // the load event fills it
    if (doc !== this.doc) {
      // a new frame document (the first, or after a reload): start again
      this.doc = doc;
      this.blocks = [];
      doc.body.replaceChildren();
      this.addStyles(doc);
      this.watchLinks(doc);
      this.keepEarly(doc);
    }
    // parsed by the frame's document, in a template: inert until inserted;
    // probed when it can be (blocks.ts), so that the pieces a key changes
    // can be parsed alone after
    const t = doc.createElement("template");
    const pieces = this.lines?.length ?? 0;
    let fresh: ChildNode[] | null = null;
    if (pieces > 0 && startsInBody(this.html)) {
      t.innerHTML = probedWhole(this.html);
      fresh = unprobed(Array.from(t.content.childNodes), pieces, false);
    }
    const clean = fresh !== null;
    if (fresh === null) {
      t.innerHTML = this.html;
      fresh = Array.from(t.content.childNodes);
    }
    this.replace(doc, [{ from: 0, to: this.blocks.length, fresh }]);
    this.pieceAt = clean ? this.findPieces(pieces) : null;
  }

  /** Each piece's comment's place among the top-level nodes (`blocks`);
   * null when they are not all there. */
  private findPieces(pieces: number): number[] | null {
    const at: number[] = [];
    this.blocks.forEach((b, i) => isMark(b.node) && at.push(i));
    return at.length === pieces ? at : null;
  }

  /** Shows a rendering that keeps the first `keep[0]` and the last
   * `keep[1]` pieces of the one shown, but for those `changed`, parsing
   * the others alone (`html` unmarked, `starts` its pieces'); false when it
   * cannot (the whole is then parsed). */
  private fillPieces(doc: Document, html: string, starts: readonly number[], keep: readonly [number, number], changed: readonly number[]): boolean {
    const at = this.pieceAt;
    if (at === null || doc !== this.doc) return false;
    const [head, tail] = keep;
    const pieces = starts.length - 1;
    const between = pieces - head - tail;
    if (head + tail > at.length || between < 0) return false;
    // the runs of pieces made again: [first, past the last), and how far
    // from there the pieces they replace are
    const past = at.length - pieces;
    const runs: { from: number; to: number; was: number; wasTo: number }[] = [];
    const add = (from: number, to: number, was: number, wasTo: number): void => {
      const last = runs.at(-1);
      if (last !== undefined && last.to === from && last.wasTo === was) [last.to, last.wasTo] = [to, wasTo];
      else runs.push({ from, to, was, wasTo });
    };
    for (const i of changed) if (i < head) add(i, i + 1, i, i + 1);
    if (between > 0 || head + tail < at.length) add(head, head + between, head, at.length - tail);
    for (const i of changed) if (i >= head) add(i, i + 1, i + past, i + past + 1);
    // (a run from the start: the start must still put the parser in the body)
    if (runs[0]?.from === 0 && !startsInBody(this.html)) return false;
    const put: Put[] = [];
    for (const r of runs) {
      const t = doc.createElement("template");
      const end = r.to < pieces;
      t.innerHTML = probedPieces(html, starts, r.from, r.to, end);
      const fresh = unprobed(Array.from(t.content.childNodes), r.to - r.from, end);
      if (fresh === null) return false;
      const place = (i: number): number => (i < at.length ? at[i]! : this.blocks.length);
      put.push({ from: place(r.was), to: place(r.wasTo), fresh });
    }
    this.replace(doc, put);
    this.pieceAt = this.findPieces(pieces);
    return true;
  }

  /** Puts each run of parsed nodes in the place of the top-level nodes it
   * names; the runs are in order. */
  private replace(doc: Document, runs: readonly Put[]): void {
    const old = this.blocks;
    const blocks: Block[] = [];
    const added: ChildNode[] = [];
    let at = 0;
    let typeset = false;
    for (const r of runs) {
      for (; at < r.from; at++) blocks.push(old[at]!);
      typeset = this.replaceRun(doc, r, blocks, added) || typeset;
      at = r.to;
    }
    for (; at < old.length; at++) blocks.push(old[at]!);
    this.blocks = blocks;
    this.blockMap = null;
    if (added.length > 0) this.colourer.run(added);
    if (typeset) void this.typesetter.run(this.blocks, doc);
    this.changed();
  }

  /** One run (`replace`): the nodes at either end whose HTML is the same
   * are kept, the rest replaced. The blocks there now go to `blocks`, the
   * nodes that are new to `added`. False: no formula can have changed. */
  private replaceRun(doc: Document, { from, to, fresh }: Put, blocks: Block[], added: ChildNode[]): boolean {
    const keys = fresh.map(keyOf);
    const old = this.blocks;
    // old[start..endOld] gives way to fresh[first..endNew]
    let start = from;
    let first = 0;
    while (start < to && first < fresh.length && old[start]!.key === keys[first]) {
      blocks.push(old[start]!);
      start++;
      first++;
    }
    let endOld = to;
    let endNew = fresh.length;
    while (endOld > start && endNew > first && old[endOld - 1]!.key === keys[endNew - 1]) {
      endOld--;
      endNew--;
    }
    const after = old.slice(endOld, to);
    if (endOld - start === 1 && endNew - first === 1) {
      // Typing in a coloured code block: its code changed in place (only
      // what the change reached is laid out again; codepreview.ts)
      if (this.colourer.patch(old[start]!.node, fresh[first]!)) {
        blocks.push(blockOf(keys[first]!, old[start]!.node), ...after);
        return false;
      }
      // Typing in an item of a long list (one block): that item made again
      const morphed = this.morph(old[start]!, fresh[first]!, keys[first]!, doc);
      if (morphed !== null) {
        blocks.push(morphed, ...after);
        return true;
      }
    }
    const made: Block[] = [];
    for (let i = first; i < endNew; i++) {
      const parts = partsOf(fresh[i]!);
      const node = this.prepare(fresh[i]!, doc);
      if (parts !== null && node === fresh[i]) this.parts.set(node, parts);
      made.push(blockOf(keys[i]!, node));
    }
    const gone = old.slice(start, endOld);
    keepFormulas(gone, made);
    const next = old[endOld]?.node ?? null;
    for (const b of gone) b.node.remove();
    for (const b of made) doc.body.insertBefore(b.node, next);
    blocks.push(...made, ...after);
    added.push(...made.map((b) => b.node));
    return true;
  }

  /** A container block (a list, a div, a quote: one block however long)
   * whose new HTML differs from its old in some children only: those
   * children replaced, the rest kept (and of one child of the same tag
   * and attributes, its children), so that a key in an item of a list of
   * thousands lays out and prepares that item, not the list (DESIGN, "A
   * key's time in a large document"). The result is the DOM that
   * replacing the whole block makes: the shell is the same, a kept child
   * has the same HTML as its new one, and each new child is prepared as
   * it would be in the block (`prepare` treats each element alike
   * wherever it is, but a `<base>`, which is not here). Its formulas are
   * the kept children's, as typeset, and the new children's; the block
   * is typeset again, as a new block would be. Null when it cannot. */
  private morph(o: Block, f: ChildNode, key: string, doc: Document): Block | null {
    const was = this.parts.get(o.node);
    const now = partsOf(f);
    if (was === undefined || now === null || was.shell !== now.shell) return null;
    const live = Array.from(o.node.childNodes);
    if (live.length !== was.keys.length) return null;
    const fresh = Array.from(f.childNodes);
    let s = 0;
    while (s < live.length && s < fresh.length && was.keys[s] === now.keys[s]) s++;
    let eo = live.length;
    let en = fresh.length;
    while (eo > s && en > s && was.keys[eo - 1] === now.keys[en - 1]) {
      eo--;
      en--;
    }
    // One child for one, of the same shell (an item of the list): its
    // children replaced, the child kept, so that the list's own children
    // do not change (WebKit then restyles its every item)
    const one = eo - s === 1 && en - s === 1 && sameShell(live[s]!, fresh[s]!);
    const box: Node = one ? live[s]! : o.node;
    const added = one ? Array.from(fresh[s]!.childNodes) : fresh.slice(s, en);
    const gone = one ? Array.from(live[s]!.childNodes) : live.slice(s, eo);
    if (added.some((c) => c.nodeType === Node.ELEMENT_NODE && (c as Element).localName === "base")) return null;
    // the formulas of the children kept: those before the change, those
    // after (by the place among the block's children of the child each is
    // in; those in the children changed go)
    const before: Formula[] = [];
    const after: Formula[] = [];
    if (o.formulas.length > 0) {
      const place = new Map<Node, number>(live.map((c, i) => [c, i]));
      const parent: Node = o.node;
      for (const x of o.formulas) {
        let n: Node = x.span;
        while (n.parentNode !== parent && n.parentNode !== null) n = n.parentNode;
        const i = place.get(n) ?? -1;
        if (i >= 0 && i < s) before.push(x);
        else if (i >= eo) after.push(x);
      }
    }
    const ref = one ? null : (live[eo] ?? null);
    for (const c of gone) c.remove();
    const nodes = added.map((c) => this.prepare(c, doc));
    const formulas: Formula[] = [];
    for (const n of nodes) {
      box.insertBefore(n, ref);
      formulas.push(...blockOf("", n).formulas);
    }
    this.parts.set(o.node, now);
    this.colourer.run(nodes);
    return blockWith(key, o.node, [...before, ...formulas, ...after]);
  }

  private addStyles(doc: Document): void {
    for (const [id, css] of [
      ["panda-math", this.mathStyles],
      ["panda-filters", this.filterStyles],
    ] as const) {
      const kept = doc.getElementById(id);
      if (kept !== null) {
        if (kept.textContent !== css) kept.textContent = css;
      } else if (css !== "") {
        const style = doc.createElement("style");
        style.id = id;
        style.textContent = css;
        doc.head.append(style);
      }
    }
  }

  /** The raw HTML that the note's filters put into a page's head: of it,
   * its `<style>`s, and nothing else. */
  setHead(head: readonly string[]): void {
    const t = document.createElement("template");
    t.innerHTML = head.join("\n");
    this.filterStyles = Array.from(t.content.querySelectorAll("style"), (s) => s.textContent).join("\n");
    if (this.doc !== null) this.addStyles(this.doc);
  }

  /** Makes a fresh node ready for the frame: images from the library, links
   * that this page follows, nothing that could navigate. Returns what to
   * insert in its place. */
  private prepare(node: ChildNode, doc: Document): ChildNode {
    if (node.nodeType !== Node.ELEMENT_NODE) return node;
    let top: ChildNode = node;
    const root = node as Element;
    const wanted = PREPARED;
    const all = [root, ...root.querySelectorAll(wanted)].filter((e, i) => i > 0 || e.matches(wanted));
    // relative images are the library's files, beside the document
    const base = serverAddress(`library/${this.dir ? this.dir + "/" : ""}`);
    for (const e of all) {
      const tag = e.localName;
      const html = e.namespaceURI === "http://www.w3.org/1999/xhtml";
      if (html && tag === "img" && e.hasAttribute("src")) {
        e.setAttribute("src", new URL(e.getAttribute("src") ?? "", base).href);
      } else if (html && tag === "a" && e.hasAttribute("href")) {
        this.arm(e, { href: e.getAttribute("href") ?? "", wikilink: e.classList.contains("wikilink") }, doc);
      } else if (html && tag === "base") {
        if (e === root) top = doc.createComment("base");
        e.remove();
      } else if (html && tag === "table") {
        // a wide table scrolls in its own box
        const box = doc.createElement("div");
        box.className = "panda-scroll";
        if (e === root) top = box;
        else e.replaceWith(box);
        box.append(e);
      } else if (html && tag === "div" && e.hasAttribute("data-panda-html")) {
        contain(e, doc, base);
      } else if (html && tag === "div" && e.hasAttribute("data-panda-figure")) {
        // a plotly figure: its picture, drawn by this page (figures.ts),
        // put in place of the words
        const address = new URL(e.getAttribute("data-panda-figure") ?? "", base).href;
        const hash = e.getAttribute("data-panda-hash") ?? "";
        showFigure(
          e as HTMLElement,
          address,
          hash,
          "nb-unshown",
          true,
          () => {
            this.blockMap?.stale();
            this.changed();
          },
          (img) => this.liveActivator({ kind: "figure", address, hash }, [img], doc, FIGURE_TITLE),
        );
      } else if (html && tag === "div" && e.hasAttribute("data-panda-live")) {
        // a cell's outputs that bring their own scripts: what the
        // library's trust allows, and the way to it
        this.fillLive(e as HTMLElement, doc);
      } else if (html && tag === "input" && e.getAttribute("type") === "checkbox") {
        // a task list's box: the preview shows the source, it does not
        // change it
        e.setAttribute("disabled", "");
      } else if (!(html && (tag === "link" || tag === "input")) && tag !== "use") {
        // any other link (SVG's `<a>`, an image map's `<area>`, MathML's
        // `href`): not followed
        e.removeAttribute("href");
        e.removeAttributeNS(XLINK, "href");
      }
    }
    return top;
  }

  /** Makes `a` a link this page follows: no address, its content in an
   * activator. */
  private arm(a: Element, link: LinkClick, doc: Document): void {
    a.removeAttribute("href");
    a.removeAttribute("target");
    a.removeAttribute("ping");
    a.append(this.activator(link, Array.from(a.childNodes), doc));
  }

  private activator(link: LinkClick, content: Node[], doc: Document): HTMLElement {
    const details = doc.createElement("details");
    details.className = "panda-link";
    const summary = doc.createElement("summary");
    summary.setAttribute("role", "link");
    summary.title = link.href;
    summary.append(...content);
    details.append(summary);
    this.links.set(details, link);
    return details;
  }

  /** An activator that opens `t` live, holding `content`. */
  private liveActivator(t: LiveTarget, content: Node[], doc: Document, title: string): HTMLElement {
    const details = doc.createElement("details");
    details.className = "panda-live";
    const summary = doc.createElement("summary");
    summary.setAttribute("role", "button");
    summary.title = title;
    summary.append(...content);
    details.append(summary);
    this.lives.set(details, t);
    return details;
  }

  /** A cell's live place (`div[data-panda-live]`), filled as the
   * library's trust says. */
  private fillLive(box: HTMLElement, doc: Document): void {
    const cell = Number(box.getAttribute("data-panda-live"));
    const hash = box.getAttribute("data-panda-hash") ?? "";
    if (!Number.isInteger(cell) || cell < 0 || !/^[0-9a-f]{64}$/.test(hash)) {
      box.replaceChildren();
      return;
    }
    const trusted = this.trusted();
    box.dataset["trusted"] = String(trusted);
    const words = trusted ? SCRIPTS_TRUSTED : SCRIPTS_RESTRICTED;
    box.replaceChildren(
      this.liveActivator({ kind: "scripts", path: this.path, cell, hash }, [doc.createTextNode(words)], doc, trusted ? "Open it live" : "How to run it: trust this library"),
    );
  }

  /** The library's trust changed: each cell's live place says so. */
  trustChanged(): void {
    const doc = this.document();
    if (doc === null) return;
    for (const box of doc.querySelectorAll<HTMLElement>("div[data-panda-live]")) this.fillLive(box, doc);
  }

  private watchLinks(doc: Document): void {
    new MutationObserver((records) => {
      for (const r of records) {
        const details = r.target as Element;
        if (!details.hasAttribute("open")) continue;
        const live = this.lives.get(details);
        if (live !== undefined) {
          details.removeAttribute("open");
          this.onLive(live);
          continue;
        }
        const link = this.links.get(details);
        if (link === undefined) continue;
        details.removeAttribute("open");
        this.linksFollowed++;
        this.onLink(link);
      }
    }).observe(doc.body, { subtree: true, attributes: true, attributeFilter: ["open"] });
  }

  /** A typeset formula's links (`\eqref`, `\href`): an inline formula
   * becomes a link to the first; a display formula's are not followed.
   * MathJax's SVG anchors become plain groups: a click inside one does
   * not open a `<details>` in Chromium and WebKit, even without its
   * address. */
  private formulaShown(f: Formula, ok: boolean): void {
    if (!ok) return;
    const anchors = Array.from(f.span.querySelectorAll("a"));
    if (anchors.length === 0) return;
    const href = anchors[0]!.getAttribute("href") ?? anchors[0]!.getAttributeNS(XLINK, "href");
    const doc = f.span.ownerDocument;
    for (const a of anchors) {
      const g = doc.createElementNS(a.namespaceURI ?? "http://www.w3.org/2000/svg", "g");
      for (const attr of Array.from(a.attributes)) {
        if (attr.localName !== "href") g.setAttributeNS(attr.namespaceURI, attr.name, attr.value);
      }
      g.append(...Array.from(a.childNodes));
      a.replaceWith(g);
    }
    if (f.display || href === null) return;
    f.span.replaceChildren(this.activator({ href, wikilink: false }, Array.from(f.span.childNodes), doc));
  }
}

/** Parsed nodes, and the top-level nodes `from` to `to` that they take the
 * place of. */
interface Put {
  from: number;
  to: number;
  fresh: ChildNode[];
}

/** A block made again has mostly the formulas it had (a paragraph whose
 * reference has another number): their drawings go over to the new block
 * with what they were made with, and are made again only if that changed
 * (typesetter.ts, `Formula.done`). */
function keepFormulas(gone: readonly Block[], made: readonly Block[]): void {
  if (!made.some((b) => b.formulas.length > 0)) return;
  const had = new Map<string, Formula[]>();
  for (const f of gone.flatMap((b) => b.formulas)) {
    if (f.done === undefined) continue;
    const key = `${f.display} ${f.source}`;
    const list = had.get(key);
    if (list === undefined) had.set(key, [f]);
    else list.push(f);
  }
  for (const b of made) {
    for (const f of b.formulas) {
      const was = f.span === b.node ? undefined : had.get(`${f.display} ${f.source}`)?.shift();
      if (was === undefined) continue;
      f.span.replaceWith(was.span);
      f.span = was.span;
      f.done = was.done!;
    }
  }
}

/** The look of an HTML output in its shadow root (the preview's style
 * sheets do not reach in): the text's colour and font, tables ruled. */
const OUTPUT_STYLE = `:host{display:block;overflow:auto;max-width:100%}
table{border-collapse:collapse;font-size:0.9em}
th,td{border:1px solid var(--line,#8884);padding:0.15em 0.5em;text-align:right}
img,svg{max-width:100%}`;

/** A notebook's HTML output (the attribute `data-panda-html` of `host`)
 * parsed on its own and put into a shadow root of `host`. */
function contain(host: Element, doc: Document, base: URL): void {
  const source = host.getAttribute("data-panda-html") ?? "";
  host.removeAttribute("data-panda-html");
  const t = doc.createElement("template");
  t.innerHTML = source;
  for (const e of t.content.querySelectorAll("script, base, meta, link, iframe, object, embed, [srcset], img[src], [*|href]")) {
    const tag = e.localName;
    // (a frame of an output, folium's map's `srcdoc` among them, is a
    // live output's: never one of the preview's)
    if (tag === "script" || tag === "base" || tag === "meta" || tag === "link" || tag === "iframe" || tag === "object" || tag === "embed") {
      e.remove();
      continue;
    }
    e.removeAttribute("srcset");
    if (tag === "img" && e.hasAttribute("src")) e.setAttribute("src", new URL(e.getAttribute("src") ?? "", base).href);
    e.removeAttribute("href");
    e.removeAttributeNS(XLINK, "href");
  }
  const root = host.attachShadow({ mode: "open" });
  const style = doc.createElement("style");
  style.textContent = OUTPUT_STYLE;
  root.append(style, t.content);
}

/** A container block's shell and its children's keys (`Preview.morph`),
 * of a node as parsed (made once for each); null for any other node, and
 * for one `prepare` changes itself. */
const partsMade = new WeakMap<Node, { shell: string; keys: string[] } | null>();
function partsOf(node: ChildNode): { shell: string; keys: string[] } | null {
  let parts = partsMade.get(node);
  if (parts !== undefined) return parts;
  parts = null;
  const e = node as Element;
  if (
    node.nodeType === Node.ELEMENT_NODE &&
    e.namespaceURI === "http://www.w3.org/1999/xhtml" &&
    CONTAINERS.has(e.localName) &&
    !e.matches(PREPARED)
  ) {
    parts = { shell: (e.cloneNode(false) as Element).outerHTML, keys: Array.from(e.childNodes, keyOf) };
  }
  partsMade.set(node, parts);
  return parts;
}

/** Whether two elements (one in the frame, one as parsed) have the same
 * tag and attributes, and are elements that `prepare` does not change
 * themselves. */
function sameShell(live: ChildNode, fresh: ChildNode): boolean {
  if (live.nodeType !== Node.ELEMENT_NODE || fresh.nodeType !== Node.ELEMENT_NODE) return false;
  const [a, b] = [live as Element, fresh as Element];
  if (b.namespaceURI !== "http://www.w3.org/1999/xhtml" || b.matches(PREPARED)) return false;
  return (a.cloneNode(false) as Element).outerHTML === (b.cloneNode(false) as Element).outerHTML;
}

/** A node's key: its HTML as the core sent it; a container's, its shell
 * and its children's keys (the same when the HTML is, without writing
 * the HTML of its children twice). */
function keyOf(node: ChildNode): string {
  const parts = partsOf(node);
  if (parts !== null) return parts.shell + parts.keys.map((k) => `${k.length}:${k}`).join("");
  if (node.nodeType === Node.ELEMENT_NODE) return (node as Element).outerHTML;
  return `${node.nodeType}:${node.textContent ?? ""}`;
}
