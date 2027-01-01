// Contents' folded headings (contents.ts): a tab's, kept while its
// document is open and across a reload (DESIGN, "What the page
// remembers"). A heading is known by the path of headings' words to it,
// with a count for those alike, so a fold stays through edits elsewhere;
// the fold of a heading gone or renamed is forgotten, and a new heading
// starts unfolded.
//
// Only erasable TypeScript and no imports, so that Node can run the tests
// on this file as it is.

/** What a heading says of itself here (spans.ts's `Heading`). */
export interface Titled {
  readonly level: number;
  readonly text: string;
}

/** Each heading's key: how many before it have the same path, and the
 * path, the words of the headings it is under and its own. */
export function headingKeys(hs: readonly Titled[]): string[] {
  const seen = new Map<string, number>();
  const above: Titled[] = [];
  return hs.map((h) => {
    while (above.length > 0 && above[above.length - 1]!.level >= h.level) above.pop();
    above.push(h);
    const path = JSON.stringify(above.map((a) => a.text));
    const n = seen.get(path) ?? 0;
    seen.set(path, n + 1);
    return `${n} ${path}`;
  });
}

/** The keys of the headings folded, in one document. */
export class Folds {
  private readonly keys = new Set<string>();
  private changed: (keys: string[]) => void = () => {};

  /** Folded as `keys` say; `changed` is told every change after. */
  load(keys: readonly string[], changed: (keys: string[]) => void): void {
    for (const k of keys) this.keys.add(k);
    this.changed = changed;
  }

  has(key: string): boolean {
    return this.keys.has(key);
  }

  /** Folds (or unfolds) the heading `key`. */
  set(key: string, folded: boolean): void {
    if (folded === this.keys.has(key)) return;
    if (folded) this.keys.add(key);
    else this.keys.delete(key);
    this.tell();
  }

  /** Every heading unfolded. */
  clear(): void {
    if (this.keys.size === 0) return;
    this.keys.clear();
    this.tell();
  }

  /** The headings there are now: the folds of those gone are forgotten. */
  keep(keys: readonly string[]): void {
    if (this.keys.size === 0) return;
    const now = new Set(keys);
    const before = this.keys.size;
    for (const k of this.keys) if (!now.has(k)) this.keys.delete(k);
    if (this.keys.size !== before) this.tell();
  }

  get size(): number {
    return this.keys.size;
  }

  private tell(): void {
    this.changed([...this.keys]);
  }
}

// ---- what is remembered of them (memory.ts, `folds`): one value for the
// library, `{"note's path": [its folded headings' keys]}`, the note
// changed last at the end

/** The most notes and the most bytes kept, as the core checks them
 * (memory.rs: `TABS_MAX`, `FOLDS_BYTES`). Past them the notes folded
 * longest ago are left out. */
export const FOLDS_NOTES = 100;
export const FOLDS_BYTES = 32 << 10;

function read(stored: string | null): Map<string, string[]> {
  const out = new Map<string, string[]>();
  try {
    const v = JSON.parse(stored ?? "{}") as unknown;
    if (typeof v !== "object" || v === null || Array.isArray(v)) return out;
    for (const [path, keys] of Object.entries(v)) {
      if (Array.isArray(keys) && keys.every((k) => typeof k === "string")) out.set(path, keys as string[]);
    }
  } catch {
    // (not a value of ours: nothing is folded)
  }
  return out;
}

function write(notes: Map<string, string[]>): string {
  const bytes = new TextEncoder();
  const json = () => JSON.stringify(Object.fromEntries(notes));
  let out = json();
  while (notes.size > FOLDS_NOTES || bytes.encode(out).length > FOLDS_BYTES) {
    const [path, keys] = notes.entries().next().value!;
    // (one note's alone too many: its last go)
    if (notes.size > 1) notes.delete(path);
    else notes.set(path, keys.slice(0, keys.length >> 1));
    out = json();
  }
  return out;
}

/** The folded headings of the note at `path`. */
export function foldsOf(stored: string | null, path: string): string[] {
  return read(stored).get(path) ?? [];
}

/** `stored` with `keys` as the folded headings of `path`. */
export function withFolds(stored: string | null, path: string, keys: string[]): string {
  const notes = read(stored);
  notes.delete(path);
  if (keys.length > 0) notes.set(path, keys);
  return write(notes);
}

/** `stored` after the note `from` was renamed `to`; null: no change. */
export function movedFolds(stored: string | null, from: string, to: string): string | null {
  const notes = read(stored);
  const keys = notes.get(from);
  if (keys === undefined) return null;
  notes.delete(from);
  notes.set(to, keys);
  return write(notes);
}

/** `stored` with only the notes in `open` (a note closed is forgotten);
 * null: no change. */
export function openFolds(stored: string | null, open: readonly string[]): string | null {
  const notes = read(stored);
  const still = new Set(open);
  const before = notes.size;
  for (const path of notes.keys()) if (!still.has(path)) notes.delete(path);
  return notes.size === before ? null : write(notes);
}
