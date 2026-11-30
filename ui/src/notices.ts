// The notices about one note (DESIGN, "Tabs inside one page"): states of
// the status line (status.ts) that are true of a note while it is open:
// its file removed on disk (`removed-on-disk`), too large to preview or
// colour (`unshown`), a code block too long to colour in its preview
// (`code-plain`). Its tab keeps them; the status line shows those of the
// tab shown (groupview.ts raises them when it shows, and clears them from
// the line when it is hidden).
//
// Only erasable TypeScript and no imports, so that Node can run the tests
// on this file as it is.

/** Where the notices of the tab shown are said: the status line's states. */
export interface NoticeLine {
  raise(key: string, text: string): void;
  clear(key: string): void;
}

export class Notices {
  /** Each notice's words, by its key, in the order raised. */
  private readonly held = new Map<string, string>();

  /** The notice `key` says `text` (raised again, its words replaced); ""
   * clears it. */
  raise(key: string, text: string): void {
    if (text === "") this.held.delete(key);
    else this.held.set(key, text);
  }

  /** The notice `key` is no longer true. */
  clear(key: string): void {
    this.held.delete(key);
  }

  has(key: string): boolean {
    return this.held.has(key);
  }

  /** Raises every notice on `line` (the tab is shown). */
  raiseOn(line: NoticeLine): void {
    for (const [key, text] of this.held) line.raise(key, text);
  }

  /** Clears every notice from `line` (the tab is hidden): kept here. */
  clearFrom(line: NoticeLine): void {
    for (const key of this.held.keys()) line.clear(key);
  }
}
