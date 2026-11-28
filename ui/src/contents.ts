// The open document's contents (DESIGN, "The sides by purpose"):
// a panel of
// the right sidebar (panels.ts) listing its headings as a tree: a note's,
// a notebook's Markdown cells', a TaskPaper outline's projects.
//
// - The headings are the spans the editor is styled with (spans.ts's
//   `headingsIn`), with their places in the editor's text, whether the
//   preview is shown or not; their words are the core's reader's
//   `stringify` of each (sent with the spans), a formula as its TeX between `$`. One line an
//   entry, cut with an ellipsis, the whole words its tooltip.
// - A tree, expanded at first: one button folds or unfolds all, an
//   entry's arrow folds it without going to it, its words go there. What is folded is
//   kept while the document stays open, by each heading's level, words
//   and how many alike come before it, so through edits; a new heading
//   starts unfolded.
// - Navigation only: a click on an entry's words, Enter or Space puts the
//   editor's cursor at that heading and brings it into view, and the
//   preview follows as for any move of the cursor (main.ts's `go`); the
//   arrow folds and moves nothing. It never changes the text.
// - The entry of the section the cursor is in is marked (`aria-current`),
//   or, folded away, the nearest one shown above it; it follows the cursor
//   and typing.
// - The tree's keys, as the files' tree: Up and Down, Home and End, Right
//   unfolds or goes to the first under it, Left folds or goes to the one
//   it is under, a letter to the next entry that starts with it; Enter
//   goes there with the focus in the text, Space and a click keep it in
//   the list (a place one works in, as the tree: focus.ts), Escape back
//   to the text.
// - A long note must not slow typing: nothing is done while the panel is
//   hidden; the cursor's mark is a binary search; the list is made again
//   only when the core's spans change, at the next frame, and only the
//   entries that changed are written (e2e "the contents of 2,000
//   headings", behind CONTENTS_MEASURE).

import type { EditorView, ViewUpdate } from "@codemirror/view";

import { icon } from "./icons";
import type { Kind } from "./protocol";
import { depthsOf, type Heading, headingAt, headingsIn } from "./spans";
import { spansOf, syntaxOf } from "./styling";

/** What is said when there are no headings, by kind. */
const NONE: Partial<Record<Kind, string>> = {
  markdown: "No headings in this note.",
  notebook: "No headings in this notebook’s Markdown cells.",
  taskpaper: "No projects in this outline.",
};

export class Contents {
  private view: EditorView | null = null;
  private kind: Kind = "markdown";
  /** The headings, in the spans' places; each one's depth, whether it has
   * entries under it, and its key for what is folded. */
  private headings: Heading[] = [];
  private depths: number[] = [];
  private parents: boolean[] = [];
  private keys: string[] = [];
  /** What each entry shows, as last written. */
  private shown: string[] = [];
  private readonly items: HTMLElement[] = [];
  /** The keys of the headings folded (this document's). */
  private folded = new Set<string>();
  /** The entry marked: the cursor's section, or the nearest shown. */
  private marked = -1;
  private active = false;
  private frame = 0;

  private readonly list: HTMLElement;
  private readonly summary: HTMLElement;

  constructor(
    private readonly root: HTMLElement,
    /** The button that folds all, or unfolds all (in the sidebar's
     * header: main.ts shows it with the panel). */
    private readonly all: HTMLButtonElement,
    /** Goes to a place of the editor's text; `focus`: the text takes the
     * focus. */
    private readonly go: (pos: number, focus: boolean) => void,
    /** Gives the focus back to the text (Escape). */
    private readonly back: () => void,
  ) {
    this.list = root.querySelector<HTMLElement>('[role="tree"]')!;
    this.summary = root.querySelector<HTMLElement>(".summary")!;
    this.list.addEventListener("click", (e) => {
      const item = this.itemOf(e.target);
      if (item === null) return;
      this.focusItem(item);
      // the arrow folds, and moves nothing; the words go there
      if ((e.target as Element).closest(".arrow") !== null) this.fold(item, !this.isFolded(item));
      else this.choose(item, false);
    });
    this.list.addEventListener("keydown", (e) => this.key(e));
    all.addEventListener("click", () => {
      if (this.anyOpen()) for (let i = 0; i < this.keys.length; i++) this.parents[i] && this.folded.add(this.keys[i]!);
      else this.folded.clear();
      this.showFolds();
    });
    this.showAll();
  }

  /** A document was opened in `view` (null: none): nothing folded. */
  attach(view: EditorView | null, kind: Kind): void {
    this.view = view;
    this.kind = kind;
    this.headings = [];
    this.folded = new Set();
    this.marked = -1;
    if (this.active) this.refresh();
  }

  /** The panel is shown: made from the spans the editor has now. */
  mount(focus: boolean): void {
    this.active = true;
    this.refresh();
    if (focus) {
      const item = this.items[Math.max(0, this.marked)];
      if (item !== undefined) this.focusItem(item);
      else this.list.focus();
    }
  }

  unmount(): void {
    this.active = false;
    cancelAnimationFrame(this.frame);
    this.frame = 0;
  }

  /** The editor's update: new spans make the list again (at the next
   * frame, once however many came); a move of the cursor or typing moves
   * the mark. */
  editorUpdated(u: ViewUpdate): void {
    if (!this.active || u.view !== this.view) return;
    if (spansOf(u.state) !== spansOf(u.startState)) {
      if (this.frame === 0) {
        this.frame = requestAnimationFrame(() => {
          this.frame = 0;
          if (this.active) this.refresh();
        });
      }
    } else if (u.selectionSet || u.docChanged) this.mark();
  }

  /** The entries made again from the spans; only those that changed are
   * written. */
  private refresh(): void {
    const view = this.view;
    const syntax = view === null ? null : syntaxOf(view.state);
    if (view === null || syntax === null) {
      this.headings = [];
      this.draw(null);
      return;
    }
    const doc = view.state.doc;
    const read = (from: number, to: number) => {
      const a = Math.min(syntax.startOf(from), doc.length);
      return doc.sliceString(a, Math.max(a, Math.min(syntax.endOf(to), doc.length)));
    };
    this.headings = headingsIn(syntax.table, syntax.names, read);
    this.draw(NONE[this.kind] ?? "");
  }

  private draw(none: string | null): void {
    const hs = this.headings;
    this.depths = depthsOf(hs);
    this.parents = hs.map((_, i) => (this.depths[i + 1] ?? -1) > this.depths[i]!);
    // a heading's key: its level, its words, how many alike before it
    const seen = new Map<string, number>();
    this.keys = hs.map((h) => {
      const k = `${h.level}\u0000${h.text}`;
      const n = seen.get(k) ?? 0;
      seen.set(k, n + 1);
      return `${k}\u0000${n}`;
    });
    // (folds of headings gone are forgotten)
    const keys = new Set(this.keys);
    for (const k of this.folded) if (!keys.has(k)) this.folded.delete(k);
    const next = hs.map((h, i) => `${this.depths[i]} ${this.parents[i] ? 1 : 0} ${h.text}`);
    for (let i = 0; i < next.length; i++) {
      if (this.shown[i] === next[i]) continue;
      let item = this.items[i];
      if (item === undefined) {
        item = document.createElement("li");
        item.setAttribute("role", "treeitem");
        item.tabIndex = -1;
        item.dataset["i"] = String(i);
        const arrow = icon("chevron-right");
        arrow.classList.add("arrow");
        const words = document.createElement("span");
        words.className = "words";
        item.append(arrow, words);
        this.items.push(item);
        this.list.append(item);
      }
      const h = hs[i]!;
      const words = item.querySelector<HTMLElement>(".words")!;
      words.textContent = h.text === "" ? "(no words)" : h.text;
      item.title = h.text;
      item.classList.toggle("untitled", h.text === "");
      item.setAttribute("aria-level", String(this.depths[i]! + 1));
      item.style.setProperty("--depth", String(this.depths[i]));
      if (!this.parents[i]) item.removeAttribute("aria-expanded");
    }
    while (this.items.length > next.length) this.items.pop()!.remove();
    this.shown = next;
    // one entry is the list's tab stop
    if (this.items.length > 0 && !this.items.some((i) => i.tabIndex === 0)) this.items[0]!.tabIndex = 0;
    const say = hs.length === 0 && none !== null ? none : "";
    if (this.summary.textContent !== say) this.summary.textContent = say;
    this.showFolds();
  }

  /** Each entry's arrow and whether it shows (none under a folded one),
   * the button's words, and the mark again. */
  private showFolds(): void {
    let hiddenBelow = Infinity;
    for (let i = 0; i < this.items.length; i++) {
      const item = this.items[i]!;
      const depth = this.depths[i]!;
      if (depth <= hiddenBelow) hiddenBelow = Infinity;
      const hidden = depth > hiddenBelow;
      if (item.hidden !== hidden) item.hidden = hidden;
      if (this.parents[i]) {
        const folded = this.folded.has(this.keys[i]!);
        item.setAttribute("aria-expanded", String(!folded));
        if (folded && !hidden) hiddenBelow = depth;
      }
    }
    // (a focused entry folded away: its shown ancestor takes the focus)
    const focused = this.items.find((i) => i === document.activeElement);
    if (focused?.hidden) this.focusItem(this.shownAbove(Number(focused.dataset["i"])));
    this.showAll();
    this.items[this.marked]?.removeAttribute("aria-current");
    this.marked = -1;
    this.mark();
  }

  private anyOpen(): boolean {
    return this.parents.some((p, i) => p && !this.folded.has(this.keys[i]!));
  }

  /** The button's words say what it will do. */
  private showAll(): void {
    const collapse = this.anyOpen() || !this.parents.some((p) => p);
    const words = collapse ? "Collapse all" : "Expand all";
    this.all.disabled = !this.parents.some((p) => p);
    if (this.all.getAttribute("aria-label") === words) return;
    this.all.replaceChildren(icon(collapse ? "fold" : "list-tree"));
    this.all.setAttribute("aria-label", words);
    this.all.title = words;
  }

  private isFolded(item: HTMLElement): boolean {
    return item.getAttribute("aria-expanded") === "false";
  }

  private fold(item: HTMLElement, folded: boolean): void {
    const i = Number(item.dataset["i"]);
    if (!this.parents[i]) return;
    if (folded) this.folded.add(this.keys[i]!);
    else this.folded.delete(this.keys[i]!);
    this.showFolds();
  }

  /** The entry `i`, or the nearest shown above it. */
  private shownAbove(i: number): HTMLElement | undefined {
    while (i >= 0 && this.items[i]?.hidden) i--;
    return this.items[i];
  }

  /** Marks the entry of the cursor's section (the nearest shown), and
   * keeps it in view. */
  private mark(): void {
    const view = this.view;
    const syntax = view === null ? null : syntaxOf(view.state);
    let at = -1;
    if (view !== null && syntax !== null) at = headingAt(this.headings, syntax.back.mapPos(view.state.selection.main.head, -1));
    if (at >= 0) at = Number(this.shownAbove(at)?.dataset["i"] ?? -1);
    if (at === this.marked) return;
    this.items[this.marked]?.removeAttribute("aria-current");
    this.marked = at;
    const item = this.items[at];
    if (item === undefined) return;
    item.setAttribute("aria-current", "location");
    // in the panel's view (not by scrollIntoView, which would move the
    // page's other boxes too)
    const box = this.root;
    const top = item.offsetTop - box.offsetTop;
    if (top < box.scrollTop) box.scrollTop = top;
    else if (top + item.offsetHeight > box.scrollTop + box.clientHeight) box.scrollTop = top + item.offsetHeight - box.clientHeight;
  }

  private itemOf(target: EventTarget | null): HTMLElement | null {
    return target instanceof Element ? target.closest<HTMLElement>('[role="treeitem"]') : null;
  }

  private focusItem(item: HTMLElement | undefined): void {
    if (item === undefined) return;
    for (const i of this.items) if (i.tabIndex === 0 && i !== item) i.tabIndex = -1;
    item.tabIndex = 0;
    item.focus();
  }

  /** Goes to the entry's heading. */
  private choose(item: HTMLElement, focus: boolean): void {
    const h = this.headings[Number(item.dataset["i"])];
    const syntax = this.view === null ? null : syntaxOf(this.view.state);
    if (h === undefined || syntax === null || this.view === null) return;
    this.go(Math.min(syntax.startOf(h.from), this.view.state.doc.length), focus);
  }

  private key(e: KeyboardEvent): void {
    const item = this.itemOf(e.target);
    if (item === null || e.altKey || e.ctrlKey || e.metaKey) return;
    const at = Number(item.dataset["i"]);
    const shown = this.items.filter((i) => !i.hidden);
    const here = shown.indexOf(item);
    switch (e.key) {
      case "ArrowDown":
        this.focusItem(shown[here + 1]);
        break;
      case "ArrowUp":
        this.focusItem(shown[here - 1]);
        break;
      case "Home":
        this.focusItem(shown[0]);
        break;
      case "End":
        this.focusItem(shown[shown.length - 1]);
        break;
      case "ArrowLeft": {
        if (this.parents[at] && !this.isFolded(item)) this.fold(item, true);
        else {
          // the heading it is under
          let i = at - 1;
          while (i >= 0 && this.depths[i]! >= this.depths[at]!) i--;
          this.focusItem(this.items[i]);
        }
        break;
      }
      case "ArrowRight":
        if (this.parents[at] && this.isFolded(item)) this.fold(item, false);
        else if (this.parents[at]) this.focusItem(this.items[at + 1]);
        break;
      case "Enter":
        this.choose(item, true);
        break;
      case " ":
        this.choose(item, false);
        break;
      case "Escape":
        this.back();
        break;
      default:
        // a letter: the next entry shown that starts with it
        if (e.key.length === 1 && e.key.trim() !== "") {
          const k = e.key.toLowerCase();
          const order = [...shown.slice(here + 1), ...shown.slice(0, here)];
          this.focusItem(order.find((i) => (i.textContent ?? "").toLowerCase().startsWith(k)));
          break;
        }
        return;
    }
    e.preventDefault();
  }
}
