// The notices about one note (DESIGN, "Tabs inside one page"): states of
// the status line (status.ts) that are true of a note while it is open:
// its file removed on disk (`removed-on-disk`), too large to preview or
// colour (`unshown`), a code block too long to colour in its preview
// (`code-plain`). Its tab keeps them; the status line shows those of the
// tab shown (groupview.ts raises them when it shows, and clears them from
// the line when it is hidden).
//
// A notice that something else on the page still tells (DISMISSABLE) may
// be dismissed by the person (its ×, or Escape):
// for its tab, until it ends and is raised again.
//
// Only erasable TypeScript and no imports, so that Node can run the tests
// on this file as it is.

/** A notice's one button, in words. */
export interface NoticeAction {
  words: string;
  run: () => void;
}

/** Where the notices of the tab shown are said: the status line's states.
 * `dismiss`, when given, is what the notice's × (or Escape) calls, after
 * the line has taken it away. */
export interface NoticeLine {
  raise(key: string, text: string, dismiss?: () => void, action?: NoticeAction): void;
  clear(key: string): void;
}

/** The notices a person may dismiss, each told by something else on the
 * page for as long as it is true: the bar's name says "(removed on disk)",
 * and the preview shows the long code block plain. `unshown` is not one:
 * an empty preview and no colours say nothing of why. So do the filters' line (the preview shows no
 * number), and the Site view's warnings and its restricted library's line: the page shows what para made of them, the shield says the
 * library is restricted. */
export const DISMISSABLE: ReadonlySet<string> = new Set(["removed-on-disk", "code-plain", "site-warnings", "site-restricted", "site-build", "filters"]);

export class Notices {
  /** Each notice's words, by its key, in the order raised. */
  private readonly held = new Map<string, string>();
  /** The buttons of those that have one. */
  private readonly actions = new Map<string, NoticeAction>();
  /** The notices dismissed by the person: still true, not shown. */
  private readonly dismissed = new Set<string>();

  /** The notice `key` says `text` (raised again, its words and its button
   * replaced); "" clears it. Raised again with other words, a dismissed one shows
   * again: it says something new. */
  raise(key: string, text: string, action?: NoticeAction): void {
    if (text === "") return this.clear(key);
    if (this.held.get(key) !== text) this.dismissed.delete(key);
    this.held.set(key, text);
    if (action === undefined) this.actions.delete(key);
    else this.actions.set(key, action);
  }

  /** The notice `key` is no longer true: its dismissal goes with it. */
  clear(key: string): void {
    this.held.delete(key);
    this.actions.delete(key);
    this.dismissed.delete(key);
  }

  /** Whether the notice `key` is true (shown or dismissed). */
  has(key: string): boolean {
    return this.held.has(key);
  }

  /** The person dismissed the notice `key`: not shown again while true. */
  dismiss(key: string): void {
    if (this.held.has(key) && DISMISSABLE.has(key)) this.dismissed.add(key);
  }

  /** Whether the notice `key` is true and not dismissed. */
  shows(key: string): boolean {
    return this.held.has(key) && !this.dismissed.has(key);
  }

  /** Says the notice `key` on `line` as it is now: raised (with a × when
   * it may be dismissed), or cleared. */
  showOn(line: NoticeLine, key: string): void {
    const text = this.held.get(key);
    if (text === undefined || this.dismissed.has(key)) return line.clear(key);
    if (DISMISSABLE.has(key)) line.raise(key, text, () => this.dismiss(key), this.actions.get(key));
    else line.raise(key, text, undefined, this.actions.get(key));
  }

  /** Raises every notice on `line` (the tab is shown). */
  raiseOn(line: NoticeLine): void {
    for (const key of this.held.keys()) this.showOn(line, key);
  }

  /** Clears every notice from `line` (the tab is hidden): kept here. */
  clearFrom(line: NoticeLine): void {
    for (const key of this.held.keys()) line.clear(key);
  }
}
