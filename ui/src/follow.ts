// The editor and the preview kept together (DESIGN, "The panes kept
// together"), through where each of the preview's blocks came from
// (blocks.ts).
//
// - One pane leads, the one the person last used: the editor after a key,
//   a click, a wheel or a touch in it; the preview when the pointer enters
//   its frame or the focus does. Only the leader's scrolling moves the
//   other, so neither ever answers its own echo, and typing (which makes
//   the editor lead) never moves the editor.
// - The editor's top line is the preview's top, interpolated within a
//   block by the line's place in it. When the cursor has moved (a key, a
//   click) and its line, on screen in the editor, is out of the preview's
//   view, the preview puts it at the height it has in the editor.
// - After the preview's content changed (a render, a formula typeset), it
//   is placed again from the editor, whose place a change does not move:
//   so its place survives an edit above it, in every engine.
// - WebKit runs none of this page's listeners on the frame (it runs no
//   script), so nothing is heard from inside it: while the preview has the
//   focus or the pointer, this page looks at it once a frame (its scroll
//   position, its selection) and does nothing otherwise. A selection that
//   a render collapsed (its node replaced) is not a click.
// - A click in the preview that is not on a link leaves a collapsed
//   selection where it landed, in the three engines: once the button is up
//   (the frame's `:active` is gone) and no second click came for a moment,
//   the editor's cursor goes to the first line of that block (the
//   innermost the map knows: a list's item), at the height the block has in
//   the preview, and the editor takes the focus. The preview does not move
//   (a click in a pane never scrolls it) until the person acts in the
//   editor: so the second click of a slow double click (later than that
//   moment) lands on the word the first did. A double click selects a word: the editor
//   selects that word (wordpick.ts, wordplace.ts) once no third click came.
//   It is told from a drag by its event where the frame's events reach
//   this page (Chromium, Firefox), and in WebKit by the selection: one
//   whole word, all at once. Any other selection that is not collapsed (a
//   drag, a triple click) is the person selecting text: left alone.
// - A pane that is hidden (one pane at a time on a narrow screen) is never
//   moved; switching panes lands on the place that matches the other's, or
//   on the word double-tapped in the preview.
// - Following can be switched off (remembered: memory.ts); the cursor's
//   block is marked in the preview and clicks place the cursor either way.

import { Transaction } from "@codemirror/state";
import { EditorView, type ViewUpdate } from "@codemirror/view";

import { recall, remember, watch } from "./memory";
import type { Pane } from "./layout";
import type { Preview } from "./preview";
import { isOneWord, wordPlace } from "./wordpick";

/** The fractional line at the top of the editor's visible area (12.5: half
 * of line 12 is above it). The first line's share begins at the very top,
 * above the content's padding, so that the top of both panes is line 1. */
export function editorTop(view: EditorView): number {
  const s = view.scrollDOM;
  const pad = view.documentTop - s.getBoundingClientRect().top + s.scrollTop;
  const first = view.lineBlockAt(0);
  if (s.scrollTop < pad + first.bottom) return 1 + s.scrollTop / Math.max(1, pad + first.bottom);
  const block = view.lineBlockAtHeight(s.scrollTop - pad);
  const line = view.state.doc.lineAt(block.from).number;
  return line + Math.min(1, Math.max(0, (s.scrollTop - pad - block.top) / Math.max(1, block.height)));
}

/** The preview placed in less than this many milliseconds is placed again
 * at the next frame that asks for it. */
const REST_ABOVE = 30;

/** How many frames an editor scrolled to a place is looked at again. */
const LOOKS = 10;
/** The last placing asked for: a newer one ends the looks of the older. */
let placing = 0;

/** Scrolls the editor so that `line` (fractional; null: the text's end) is
 * at its top, and again in the frames after, until it stays there, while
 * `still()`: CodeMirror knows the height of lines it has not drawn only
 * roughly, and draws (measures) them once scrolled there, which moves the
 * place, and the text's end, away. */
function scrollEditorTo(view: EditorView, line: number | null, still: () => boolean): void {
  const s = view.scrollDOM;
  const mine = ++placing;
  s.scrollTop = placeOf(view, line);
  let looks = 0;
  let stayed = 0;
  const look = () => {
    if (mine !== placing || !still()) return;
    // (never past what it can scroll to; positions are whole pixels in
    // some engines)
    const want = Math.min(placeOf(view, line), s.scrollHeight - s.clientHeight);
    if (Math.abs(s.scrollTop - want) > 1) {
      s.scrollTop = want;
      stayed = 0;
    } else stayed++;
    if (stayed < 2 && ++looks < LOOKS) requestAnimationFrame(look);
  };
  requestAnimationFrame(look);
}

/** Where the editor is scrolled to with `line` at its top (null: the
 * text's end), as far as the heights are known. */
function placeOf(view: EditorView, line: number | null): number {
  const s = view.scrollDOM;
  if (line === null) return s.scrollHeight;
  const doc = view.state.doc;
  const pad = view.documentTop - s.getBoundingClientRect().top + s.scrollTop;
  const n = Math.min(doc.lines, Math.max(1, Math.floor(line)));
  const block = view.lineBlockAt(doc.line(n).from);
  const frac = Math.min(1, Math.max(0, line - n));
  return n === 1 ? frac * (pad + block.bottom) : pad + block.top + frac * block.height;
}

/** The cursor's line and its top, from the top of the editor's visible
 * area; null when it is out of view. */
function cursorPlace(view: EditorView): { line: number; y: number } | null {
  const head = view.state.selection.main.head;
  const s = view.scrollDOM;
  const block = view.lineBlockAt(head);
  const y = view.documentTop + block.top - s.getBoundingClientRect().top;
  if (y < 0 || y + block.height > s.clientHeight) return null;
  return { line: view.state.doc.lineAt(head).number, y };
}

/** Whether a scrolled element (or a document's root) is scrolled to its
 * end, and could scroll at all. */
export function atEnd(e: Element): boolean {
  return e.scrollHeight > e.clientHeight && e.scrollTop + e.clientHeight >= e.scrollHeight - 1;
}

function visible(e: Element): boolean {
  return e.getClientRects().length > 0;
}

/** How long, after a click's button is up, a second click is waited for
 * (a double click), and after a double click's, a third (a triple click
 * selects a paragraph, and moves nothing). */
const CLICKS_MS = 300;

/** A selection: its anchor and focus. */
type Seen = [Node | null, number, Node | null, number];

interface Gesture {
  /** A double click on a word (else a click). */
  word: boolean;
  /** A link was followed meanwhile: the click was the link's. */
  link: boolean;
  /** When its button was up. */
  up: number | null;
}

export class Follow {
  private view: EditorView | null = null;
  /** Stops listening to the editor followed. */
  private unlisten: () => void = () => {};
  private on = true;
  private leader: "editor" | "preview" = "editor";
  /** The cursor has moved since the editor was last scrolled by itself:
   * its line is kept in the preview's view. */
  private cursorMoved = false;
  /** The preview's scroll position as last set or seen here. */
  private previewTop = 0;
  /** The preview's content changed: place it again at the next frame. */
  private dirty = false;
  private ticking = false;
  /** Until when the preview is not placed again, and the timer for it. */
  private rest = 0;
  private resting: ReturnType<typeof setTimeout> | null = null;
  private pointerIn = false;
  /** The selection last seen in the frame (a click moves it), and
   * whether it was collapsed ("none": not looked at since the frame had
   * the focus). */
  private lastSeen: Seen = [null, -1, null, -1];
  private seen: "none" | "collapsed" | "range" = "none";
  /** A click or a double click waiting for its button, then for no other
   * click to come. */
  private gesture: Gesture | null = null;
  /** The frame's documents whose events this page listens to. */
  private readonly listened = new WeakSet<Document>();
  /** The frame's events reach this page (not in WebKit). */
  private events = false;
  /** A double click's event came since the last single click's. */
  private doubled = false;
  /** On a narrow screen: where a double tap in the preview put the hidden
   * editor's selection, to be shown when the editor is. */
  private landing: number | null = null;
  /** The preview's count of links followed, when last looked at. */
  private lastLinks = 0;
  /** On a narrow screen: the line the pane being left showed. */
  private leftAt: number | null = null;
  /** A click in the preview placed the editor: the preview stays where
   * it is until the person acts in the editor (a key, a click, a wheel),
   * the preview leads, or anything else moves the cursor or changes the
   * text (a heading chosen in Contents, a command). */
  private still = false;
  /** `select` is dispatching (its own update is not "anything else"). */
  private selecting = false;

  constructor(
    private readonly preview: Preview,
    private readonly frame: HTMLIFrameElement,
  ) {
    this.set(recall("follow") !== "off");
    // (the core's value, once it answers)
    watch("follow", (v) => this.set(v !== "off"));
    frame.addEventListener("pointerenter", () => {
      this.pointerIn = true;
      this.lead("preview");
      this.kick();
    });
    frame.addEventListener("pointerleave", () => (this.pointerIn = false));
    // the focus went into the frame (a click, Tab): this page's window
    // loses it (Firefox says where it went only afterwards)
    window.addEventListener("blur", () =>
      requestAnimationFrame(() => {
        if (document.activeElement === this.frame) this.lead("preview");
      }),
    );
  }

  /** Whether following is on (Panda's menu shows it). */
  get isOn(): boolean {
    return this.on;
  }

  /** Turns following on or off (`view.follow`, Panda's menu). */
  switch(): void {
    this.still = false;
    this.set(!this.on);
    remember("follow", this.on ? "on" : "off");
    if (this.on) this.toPreview(false);
  }

  private set(on: boolean): void {
    this.on = on;
    // (on the page, as the sides are)
    document.body.dataset["follow"] = on ? "on" : "off";
  }

  /** Follows this editor (its tab is shown: groupview.ts). */
  attach(view: EditorView): void {
    this.unlisten();
    this.view = view;
    this.leader = "editor";
    this.cursorMoved = false;
    this.still = false;
    const editorLeads = () => this.lead("editor");
    // the person acts in the editor (the focus given to it does not)
    const acts = () => {
      this.still = false;
      editorLeads();
    };
    // a wheel or the scroll bar scrolls the editor by itself; a key or a
    // click moves the cursor too (the update says so)
    const scrolledByHand = () => {
      this.still = false;
      this.lead("editor");
      this.cursorMoved = false;
    };
    const down = (e: PointerEvent) => (e.target === view.scrollDOM ? scrolledByHand() : acts());
    const scrolled = () => {
      if (this.leader === "editor" && !this.still) this.toPreview(this.cursorMoved);
    };
    view.dom.addEventListener("keydown", acts);
    view.dom.addEventListener("focusin", editorLeads);
    view.dom.addEventListener("pointerdown", down);
    view.dom.addEventListener("wheel", scrolledByHand, { passive: true });
    view.dom.addEventListener("touchstart", scrolledByHand, { passive: true });
    view.scrollDOM.addEventListener("scroll", scrolled);
    this.unlisten = () => {
      view.dom.removeEventListener("keydown", acts);
      view.dom.removeEventListener("focusin", editorLeads);
      view.dom.removeEventListener("pointerdown", down);
      view.dom.removeEventListener("wheel", scrolledByHand);
      view.dom.removeEventListener("touchstart", scrolledByHand);
      view.scrollDOM.removeEventListener("scroll", scrolled);
      this.view = null;
    };
  }

  /** Follows no editor (its tab is hidden). */
  detach(): void {
    this.unlisten();
    this.unlisten = () => {};
  }

  /** Where the preview is: the line of the followed editor's text at its
   * top; null when it is not shown or has no map. */
  previewLine(): number | null {
    const doc = this.preview.shown();
    const map = this.preview.map();
    if (doc === null || map === null || this.view === null) return null;
    return map.lineAt(doc.defaultView?.scrollY ?? 0, this.view.state.doc.lines);
  }

  /** Puts `line` at the preview's top, whichever pane leads (a tab shown
   * again with following off: where its preview was). */
  restorePreview(line: number): void {
    this.placePreview(line);
  }

  /** The editor's update: the cursor moved, or the text changed. */
  editorUpdated(u: ViewUpdate): void {
    if (!u.selectionSet && !u.docChanged) return;
    if (!this.selecting) this.still = false;
    this.preview.mark(this.cursorLine());
    // (a change of the text waits for its preview: placing the old one
    // by the new lines would move it twice)
    // (the person's: a remote change, or the cursor placed here, has no
    // user event)
    const byHand = u.transactions.some((t) => t.annotation(Transaction.userEvent) !== undefined);
    if (u.selectionSet && this.leader === "editor" && byHand) {
      this.cursorMoved = true;
      if (!u.docChanged) this.toPreview(true);
    }
  }

  /** The cursor is about to be placed from outside the text (an entry of
   * the contents): the editor leads, and the preview follows its cursor
   * as after a key. */
  cursorPlaced(): void {
    this.lead("editor");
    this.cursorMoved = true;
  }

  /** Puts `line` at the preview's top, the editor hidden (a heading chosen
   * on a narrow screen while reading). */
  showLine(line: number): void {
    this.leader = "preview";
    this.placePreview(line);
  }

  /** The preview's content changed. */
  previewChanged(): void {
    this.dirty = true;
    const wait = this.rest - performance.now();
    if (wait <= 0) this.kick();
    else
      this.resting ??= setTimeout(() => {
        this.resting = null;
        this.kick();
        // (a timer's wait is in whole milliseconds, rounded down: the frame
        // must not find the rest still on, or nothing would ask again)
      }, Math.ceil(wait) + 1);
  }

  /** The preview moved by itself (a link to a place in it): the editor
   * follows. */
  previewMoved(): void {
    this.lead("preview");
    // (its place is the one to keep, not the editor's)
    this.dirty = false;
    this.previewTop = -1;
    this.kick();
  }

  /** On a narrow screen, before `from` is hidden and `to` shown. */
  leaving(from: Pane): void {
    this.leftAt = null;
    if (from === "editor") this.landing = null;
    if (!this.on || this.view === null) return;
    if (from === "editor" && visible(this.view.scrollDOM)) this.leftAt = editorTop(this.view);
    const doc = this.preview.shown();
    const map = this.preview.map();
    if (from === "preview" && doc !== null && map !== null) {
      this.leftAt = map.lineAt(doc.defaultView?.scrollY ?? 0, this.view.state.doc.lines);
    }
  }

  /** On a narrow screen, `to` was just shown: it lands where the other
   * pane was. */
  shown(to: Pane): void {
    const line = this.leftAt;
    this.leftAt = null;
    // a word double-tapped in the preview: the editor lands on it
    const word = this.landing;
    this.landing = null;
    if (to === "editor" && word !== null && this.view !== null) {
      const view = this.view;
      this.leader = "editor";
      requestAnimationFrame(() => {
        if (this.view === view) view.dispatch({ effects: EditorView.scrollIntoView(Math.min(word, view.state.doc.length), { y: "center" }) });
      });
      return;
    }
    if (line === null || this.view === null) return;
    const view = this.view;
    if (to === "preview") {
      this.leader = "preview";
      this.placePreview(line);
    } else if (to === "editor") {
      this.leader = "editor";
      // (CodeMirror measures itself once shown)
      requestAnimationFrame(() => scrollEditorTo(view, line, () => this.leader === "editor" && this.view === view));
    }
  }

  private lead(pane: "editor" | "preview"): void {
    this.leader = pane;
    if (pane === "preview") {
      this.still = false;
      this.kick();
    }
  }

  private cursorLine(): number | null {
    const view = this.view;
    return view === null ? null : view.state.doc.lineAt(view.state.selection.main.head).number;
  }

  /** Places the preview from the editor; with `cursor`, the cursor's line
   * kept in its view. */
  private toPreview(cursor: boolean): void {
    const view = this.view;
    const doc = this.preview.shown();
    const map = this.preview.map();
    if (!this.on || view === null || doc === null || map === null || !visible(view.scrollDOM)) return;
    const lines = view.state.doc.lines;
    // the end of one is the end of the other
    let top = atEnd(view.scrollDOM) ? doc.documentElement.scrollHeight : map.place(editorTop(view), lines);
    const c = cursor ? cursorPlace(view) : null;
    if (c !== null) {
      const from = map.place(c.line, lines);
      const to = map.place(c.line + 1, lines);
      const height = doc.documentElement.clientHeight;
      if (from < top || to > top + height) top = from - c.y;
    }
    this.placePreviewAt(doc, top);
  }

  private placePreview(line: number): void {
    const doc = this.preview.shown();
    const map = this.preview.map();
    if (doc === null || map === null || this.view === null) return;
    this.placePreviewAt(doc, map.place(line, this.view.state.doc.lines));
  }

  private placePreviewAt(doc: Document, top: number): void {
    const w = doc.defaultView;
    if (w === null) return;
    w.scrollTo(0, Math.max(0, top));
    this.previewTop = w.scrollY;
  }

  /** Places the editor from the preview. */
  private toEditor(doc: Document): void {
    const view = this.view;
    const map = this.preview.map();
    if (!this.on || view === null || map === null || !visible(view.scrollDOM)) return;
    // the end of one is the end of the other
    const line = atEnd(doc.documentElement) ? null : map.lineAt(doc.defaultView?.scrollY ?? 0, view.state.doc.lines);
    scrollEditorTo(view, line, () => this.leader === "preview" && this.view === view);
  }

  /** A look at the preview at the next frame, and at each frame after
   * while it leads (the pointer in it) or has the focus. */
  private kick(): void {
    if (this.ticking) return;
    this.ticking = true;
    requestAnimationFrame(() => this.tick());
  }

  private tick(): void {
    this.ticking = false;
    const doc = this.preview.shown();
    const start = performance.now();
    const changed = this.dirty && start >= this.rest;
    if (changed) {
      this.dirty = false;
      this.preview.mark(this.cursorLine());
      if (!this.still) this.toPreview(this.leader === "editor" && this.cursorMoved);
      // In a note of megabytes this measures every block (150 ms and more
      // at 5.5 MB), and while its formulas are being drawn each batch of
      // them asks for it: a quarter of the time at most goes to it
      const took = performance.now() - start;
      if (took > REST_ABOVE) this.rest = performance.now() + 3 * took;
    } else if (doc !== null && this.on && this.leader === "preview") {
      const y = doc.defaultView?.scrollY ?? 0;
      if (y !== this.previewTop) {
        this.previewTop = y;
        this.toEditor(doc);
      }
    }
    // (looked at while the pointer is on it too: WebKit can select a word
    // there without moving the focus, the second click of a double click
    // whose first gave the editor the focus)
    const looking = document.activeElement === this.frame || this.pointerIn;
    if (doc !== null && looking) this.clicked(doc, changed);
    else {
      this.seen = "none";
      this.gesture = null;
    }
    if (looking) this.kick();
  }

  /** The frame's events reach this page (Chromium, Firefox): a double
   * click is told by its event there. */
  private listen(doc: Document): void {
    if (this.listened.has(doc)) return;
    this.listened.add(doc);
    doc.addEventListener(
      "mousedown",
      (e) => {
        this.events = true;
        if (e.detail <= 1) this.doubled = false;
        // a third click (a paragraph): no word
        if (e.detail >= 3) this.gesture = null;
      },
      true,
    );
    doc.addEventListener("dblclick", () => (this.doubled = true), true);
  }

  /** A click or a double click in the preview, seen by the selection it
   * left (and, where the engine tells this page, by its events): acted
   * on once the button is up and no other click came for `CLICKS_MS`.
   * `changed`: the preview's content changed since the last look (a
   * render): a selection then collapsed may be the render's doing, not a
   * click: where one was, and its node was taken out, which leaves it on
   * an element. */
  private clicked(doc: Document, changed: boolean): void {
    this.listen(doc);
    const sel = doc.getSelection();
    const node = sel?.anchorNode ?? null;
    // a link followed since last looked at (preview.ts): the click was the
    // link's, not a place (the selection may land beside it)
    const links = this.preview.linksFollowed;
    const linked = links !== this.lastLinks;
    this.lastLinks = links;
    if (this.gesture !== null && linked) this.gesture.link = true;
    if (sel === null || node === null || sel.rangeCount === 0) {
      this.gesture = null;
      return;
    }
    const before = this.seen;
    this.seen = sel.isCollapsed ? "collapsed" : "range";
    const key: Seen = [node, sel.anchorOffset, sel.focusNode, sel.focusOffset];
    if (key.some((v, i) => v !== this.lastSeen[i])) {
      const moved = changed && this.lastSeen[0] !== null && (node === this.lastSeen[0] || node.nodeType === Node.ELEMENT_NODE);
      this.lastSeen = key;
      if (sel.isCollapsed) this.gesture = moved ? null : { word: false, link: linked, up: null };
      else {
        // one word, all at once (a drag grows a letter at a time, and
        // starts collapsed: that selection is the person's, left alone);
        // where the events are heard, the double click's event says so
        const word = isOneWord(sel.getRangeAt(0)) && (this.events || before !== "range");
        this.gesture = word ? { word: true, link: linked, up: null } : null;
      }
    }
    const g = this.gesture;
    if (g === null) return;
    if (doc.body.matches(":active")) {
      g.up = null;
      return;
    }
    const now = performance.now();
    g.up ??= now;
    if (now - g.up < CLICKS_MS) return;
    this.gesture = null;
    if (g.link || (g.word && this.events && !this.doubled)) return;
    const el = node.nodeType === Node.ELEMENT_NODE ? (node as Element) : node.parentElement;
    if (el === null || el.closest("details.panda-link") !== null) return;
    if (g.word) this.toWord(sel.getRangeAt(0));
    else this.toBlock(node);
  }

  /** A click: the cursor at the first line of its block (the innermost
   * the map knows: a list's item, not the list), at the block's height. */
  private toBlock(node: Node): void {
    const piece = this.preview.map()?.pieceOf(node) ?? null;
    const view = this.view;
    if (piece === null || view === null) return;
    const first = piece.nodes.find((n) => n.nodeType === Node.ELEMENT_NODE) as Element | undefined;
    this.select(view, view.state.doc.line(Math.min(piece.lines[0], view.state.doc.lines)).from, undefined, first?.getBoundingClientRect().top);
  }

  /** A double click on a word: that word selected, or the first line of
   * its block when it is not found in the text; at the word's height. */
  private toWord(range: Range): void {
    const piece = this.preview.map()?.pieceOf(range.startContainer) ?? null;
    const view = this.view;
    if (piece === null || view === null) return;
    const text = view.state.doc;
    const first = text.line(Math.min(piece.lines[0], text.lines));
    const last = text.line(Math.min(piece.lines[1], text.lines));
    const place = wordPlace(range, piece.nodes, text.sliceString(first.from, last.to));
    const y = range.getBoundingClientRect().top;
    if (place === null) this.select(view, first.from, undefined, y);
    else this.select(view, first.from + place[0], first.from + place[1], y);
  }

  /** Puts the editor's selection at `anchor`..`head` and gives it the
   * focus, its head at `y` from the editor's top (the height of what was
   * clicked in the preview, from the preview's top) when it is in the
   * editor's view; the preview stays where it is (`still`). A hidden
   * editor (one pane at a time) lands there when shown. */
  private select(view: EditorView, anchor: number, head = anchor, y?: number): void {
    this.leader = "editor";
    this.cursorMoved = false;
    this.still = true;
    const height = view.scrollDOM.clientHeight;
    const scroll =
      y !== undefined && y >= 0 && y < height - 2 * view.defaultLineHeight
        ? EditorView.scrollIntoView(head, { y: "start", yMargin: y })
        : EditorView.scrollIntoView(head, { y: "nearest" });
    this.selecting = true;
    try {
      view.dispatch({ selection: { anchor, head }, effects: scroll });
    } finally {
      this.selecting = false;
    }
    if (visible(view.scrollDOM)) view.focus();
    else this.landing = head;
  }
}
