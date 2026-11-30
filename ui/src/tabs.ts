// Tabs inside one page (DESIGN, "Tabs inside one page"): the open
// documents, once each, and the group that shows them, apart from what
// a tab is (tab.ts) and from where a group is drawn (main.ts). Stage (a)
// has one group; since 2026-11-30 (its first step) it holds one tab, and
// opening a note replaces that tab's note, as before tabs.
//
// - A group is an ordered list of tabs and the current one: what its
//   place shows. It knows nothing of the page.
// - `Tabs` is the page's registry of open documents (one per path: a note
//   is open once in a page) and the group commands act on, the focused
//   one; `current()` is the one way to the note commands act on. Stage
//   (b) gives it a second group, and a document shown in both.
//
// Only erasable TypeScript and no imports, so that Node can run the tests
// on this file as it is.

/** What a tab says of itself here: the document it holds. A rename
 * changes it, so tabs are found by their path when asked, never kept by
 * it. */
export interface Held {
  readonly path: string;
}

/** Tabs in their order, and the current one (none only when there is no
 * tab). */
export class TabGroup<T> {
  private readonly order: T[] = [];
  private shown: T | null = null;

  /** The tab this group shows. */
  get current(): T | null {
    return this.shown;
  }

  /** Its tabs, in their order. */
  get tabs(): readonly T[] {
    return this.order;
  }

  has(tab: T): boolean {
    return this.order.includes(tab);
  }

  /** Adds `tab` at `at` (by default after the current tab, or last), and
   * shows it. */
  add(tab: T, at?: number): void {
    if (this.has(tab)) throw new Error("a tab is in a group once");
    const after = this.shown === null ? this.order.length : this.order.indexOf(this.shown) + 1;
    const i = at === undefined ? after : Math.max(0, Math.min(at, this.order.length));
    this.order.splice(i, 0, tab);
    this.shown = tab;
  }

  /** Shows `tab`, one of this group's. */
  show(tab: T): void {
    if (!this.has(tab)) throw new Error("not a tab of this group");
    this.shown = tab;
  }

  /** Takes `tab` out, and returns where it was (-1: not here). When it
   * was the current tab, the one on its right shows, else the one on its
   * left (VS Code's way), else none. */
  remove(tab: T): number {
    const i = this.order.indexOf(tab);
    if (i < 0) return -1;
    this.order.splice(i, 1);
    if (this.shown === tab) this.shown = this.order[i] ?? this.order[i - 1] ?? null;
    return i;
  }
}

/** Every document open in the page, each once, and the groups that show
 * them (one, in stage (a)). */
export class Tabs<T extends Held> {
  private readonly group = new TabGroup<T>();

  /** The group commands act on: the focused one. */
  get focused(): TabGroup<T> {
    return this.group;
  }

  /** The note commands act on: the focused group's current tab. */
  current(): T | null {
    return this.focused.current;
  }

  /** The open document under `path`, if any. */
  find(path: string): T | null {
    return this.group.tabs.find((t) => t.path === path) ?? null;
  }

  has(tab: T): boolean {
    return this.group.has(tab);
  }

  /** Every open document: the current one first, then the others in their
   * order (the order a reconnection resumes them in). */
  all(): T[] {
    const now = this.current();
    return now === null ? [...this.group.tabs] : [now, ...this.group.tabs.filter((t) => t !== now)];
  }

  get isEmpty(): boolean {
    return this.group.tabs.length === 0;
  }

  /** Registers `tab` and shows it in the focused group, at `at` (as
   * `TabGroup.add`). A document already open under its path is refused:
   * the caller shows that one instead. */
  open(tab: T, at?: number): void {
    if (this.find(tab.path) !== null) throw new Error(`${tab.path} is open already`);
    this.focused.add(tab, at);
  }

  /** Forgets `tab` (it is the caller's to close); where it was in its
   * group, or -1. */
  close(tab: T): number {
    return this.group.remove(tab);
  }
}
