// Tabs inside one page (DESIGN, "Tabs inside one page"): the open
// documents, once each, and the group that shows them, apart from what
// a tab is (tab.ts) and from where a group is drawn (main.ts). Stage (a)
// has one group, of as many tabs as the person opens: a
// plain click opens a note in the temporary tab, other ways in a new
// ordinary tab beside the current one (main.ts; since 2026-12-01).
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
  private readonly listeners: (() => void)[] = [];

  /** Calls `f` after each change of the order or of the current tab
   * (where the group is drawn follows it: the strip, strip.ts). */
  listen(f: () => void): void {
    this.listeners.push(f);
  }

  private changed(): void {
    for (const f of this.listeners) f();
  }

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
   * shows it; `show` false: it is added behind the current one (which
   * stays; none when there was none). */
  add(tab: T, at?: number, show = true): void {
    if (this.has(tab)) throw new Error("a tab is in a group once");
    const after = this.shown === null ? this.order.length : this.order.indexOf(this.shown) + 1;
    const i = at === undefined ? after : Math.max(0, Math.min(at, this.order.length));
    this.order.splice(i, 0, tab);
    if (show) this.shown = tab;
    this.changed();
  }

  /** The tab `by` places from the current one in the group's order,
   * wrapping (`tab.next`, `tab.previous`); null with fewer than two. */
  beside(by: number): T | null {
    const n = this.order.length;
    if (n < 2 || this.shown === null) return null;
    const i = this.order.indexOf(this.shown);
    return this.order[(((i + by) % n) + n) % n] ?? null;
  }

  /** Moves `tab` `by` places in the order (`tab.move_left`, `move_right`),
   * not past either end; whether it moved. */
  move(tab: T, by: number): boolean {
    const i = this.order.indexOf(tab);
    if (i < 0) return false;
    const to = Math.max(0, Math.min(this.order.length - 1, i + by));
    if (to === i) return false;
    this.order.splice(i, 1);
    this.order.splice(to, 0, tab);
    this.changed();
    return true;
  }

  /** Shows none (an opening in the place of the tab closed waits for its
   * answer). */
  showNone(): void {
    this.shown = null;
    this.changed();
  }

  /** Shows `tab`, one of this group's. */
  show(tab: T): void {
    if (!this.has(tab)) throw new Error("not a tab of this group");
    if (this.shown === tab) return;
    this.shown = tab;
    this.changed();
  }

  /** Takes `tab` out, and returns where it was (-1: not here). When it
   * was the current tab, the one on its right shows, else the one on its
   * left (VS Code's way), else none. */
  remove(tab: T): number {
    const i = this.order.indexOf(tab);
    if (i < 0) return -1;
    this.order.splice(i, 1);
    if (this.shown === tab) this.shown = this.order[i] ?? this.order[i - 1] ?? null;
    this.changed();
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
   * `TabGroup.add`; `show` false: behind the current one). A document
   * already open under its path is refused: the caller shows that one
   * instead. */
  open(tab: T, at?: number, show = true): void {
    if (this.find(tab.path) !== null) throw new Error(`${tab.path} is open already`);
    this.focused.add(tab, at, show);
  }

  /** How many documents are open. */
  get size(): number {
    return this.group.tabs.length;
  }

  /** Forgets `tab` (it is the caller's to close); where it was in its
   * group, or -1. */
  close(tab: T): number {
    return this.group.remove(tab);
  }
}

/** The ordinal words of the tabs of a number (main.ts's `tab.show_1` to
 * `tab.show_9`: VS Code's `openEditorAtIndex1` to `9`, Ctrl-1 to Ctrl-9 on
 * a Mac; 9 is the ninth tab, not the last, which is `tab.show_last`, Cmd-9
 * in the applications as in a browser). */
export const NUMBERS = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth"] as const;

/** The tabs a browser tab kept for a reload (main.ts): its library, the
 * paths in their order, the one shown, the temporary one ("" for none),
 * and the notes and outlines shown as text (a reload's only: the core's
 * list has none). An empty list is the person's: they closed every tab,
 * and a reload leaves the window empty. */
export interface SavedTabs {
  library: string;
  paths: string[];
  current: string;
  temporary: string;
  text: string[];
}

/** The longest path kept, in UTF-8 bytes: the core's for a path it
 * remembers (`memory.rs`, `last`). */
const PATH_MAX = 4096;

/** What the tab's storage held, checked as everything read from storage
 * is: an object of a library's id, a list of paths (each a string of 1 to
 * 4,096 bytes with no control character, as the core keeps `last`; a path
 * twice is once), the one shown and the temporary one (each one of them,
 * or ""; the temporary one may be missing: a page kept before it was
 * known), those shown as text (a list, maybe missing; only paths of the
 * list kept); anything else is nothing. The paths are only names: the page opens them through `open`,
 * which the core confines as every path. */
export function savedTabsOf(v: unknown): SavedTabs | null {
  if (typeof v !== "object" || v === null) return null;
  const o = v as Record<string, unknown>;
  const { library, paths, current, temporary = "", text = [] } = o;
  if (typeof library !== "string" || typeof current !== "string" || typeof temporary !== "string" || !Array.isArray(paths) || !Array.isArray(text)) return null;
  const out: string[] = [];
  for (const p of paths) {
    if (typeof p !== "string" || p === "" || /[\u0000-\u001f\u007f]/.test(p) || new TextEncoder().encode(p).length > PATH_MAX) return null;
    if (!out.includes(p)) out.push(p);
  }
  // (shown as text: of those paths, anything else left out)
  const asText = out.filter((p) => text.includes(p));
  return { library, paths: out, current: out.includes(current) ? current : "", temporary: out.includes(temporary) ? temporary : "", text: asText };
}

/** The most tabs the core remembers for a fresh page, and the longest
 * list in bytes of its JSON (`memory.rs`, `TABS_MAX` and `TABS_BYTES`: a
 * list over them is refused there). */
export const REMEMBERED_MAX = 100;
export const REMEMBERED_BYTES = 32 << 10;

/** The library's tabs as the core keeps them (`tabs`, memory.ts): the
 * list's JSON without its library (the core's is per library). Over the
 * bounds, the tabs after the first ones are left out, the one shown always
 * kept (in its place among them). */
export function rememberedTabs(paths: readonly string[], current: string, temporary: string): string {
  const bytes = (s: string) => new TextEncoder().encode(s).length;
  const json = (ps: readonly string[]) =>
    JSON.stringify({ paths: ps, current: ps.includes(current) ? current : "", temporary: ps.includes(temporary) ? temporary : "" });
  let kept = paths.slice(0, REMEMBERED_MAX);
  if (current !== "" && paths.includes(current) && !kept.includes(current)) kept = [...kept.slice(0, REMEMBERED_MAX - 1), current];
  let out = json(kept);
  while (bytes(out) > REMEMBERED_BYTES && kept.length > 0) {
    // (the last one that is not the one shown)
    let i = kept.length - 1;
    if (kept[i] === current && i > 0) i--;
    kept = kept.filter((_, j) => j !== i);
    out = json(kept);
  }
  return out;
}

/** What the core remembered of `library`'s tabs (`rememberedTabs`),
 * checked as the browser tab's own list is (`savedTabsOf`); null when none
 * or not a list. */
export function rememberedTabsOf(value: string | null, library: string): SavedTabs | null {
  if (value === null) return null;
  try {
    const v = JSON.parse(value) as unknown;
    return typeof v === "object" && v !== null && !Array.isArray(v) ? savedTabsOf({ ...v, library }) : null;
  } catch {
    return null;
  }
}
