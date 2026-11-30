// Contents' folded headings (contents.ts), as a tab keeps them while its
// document is open (DESIGN, "Tabs inside one page"). A heading is known by
// its level, its words and how many alike come before it, so a fold
// stays through edits elsewhere; the fold of a heading gone is forgotten,
// and a new heading starts unfolded.
//
// Only erasable TypeScript and no imports, so that Node can run the tests
// on this file as it is.

/** What a heading says of itself here (spans.ts's `Heading`). */
export interface Titled {
  readonly level: number;
  readonly text: string;
}

/** Each heading's key: its level, its words, how many alike before it. */
export function headingKeys(hs: readonly Titled[]): string[] {
  const seen = new Map<string, number>();
  return hs.map((h) => {
    const k = `${h.level}\u0000${h.text}`;
    const n = seen.get(k) ?? 0;
    seen.set(k, n + 1);
    return `${k}\u0000${n}`;
  });
}

/** The keys of the headings folded, in one document. */
export class Folds {
  private readonly keys = new Set<string>();

  has(key: string): boolean {
    return this.keys.has(key);
  }

  /** Folds (or unfolds) the heading `key`. */
  set(key: string, folded: boolean): void {
    if (folded) this.keys.add(key);
    else this.keys.delete(key);
  }

  /** Every heading unfolded. */
  clear(): void {
    this.keys.clear();
  }

  /** The headings there are now: the folds of those gone are forgotten. */
  keep(keys: readonly string[]): void {
    const now = new Set(keys);
    for (const k of this.keys) if (!now.has(k)) this.keys.delete(k);
  }

  get size(): number {
    return this.keys.size;
  }
}
