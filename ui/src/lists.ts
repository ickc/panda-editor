// What Enter and Tab do at a list item or a quote (DESIGN, "Commands and
// keys"): the next item's beginning, an empty item ended, an item moved a
// level in or out. This reads the beginning of one line of text; whether
// that line is an item at all is the reader's to say (the spans), and the
// editor asks it wherever the spans are current (commands.ts): this is no
// second grammar, only what to type for the person.
//
// Only erasable TypeScript, so that Node can run the tests on this file as
// it is.

/** The beginning of a line that makes it a quote's or a list item's. */
export interface Lead {
  /** Everything before the list marker (or, with none, before the text):
   * the quote's `>`s and the indentation, as typed. */
  before: string;
  /** How much of `before` is the quote's (its `>`s, with one space after
   * the last): a column. 0 for no quote. */
  quote: number;
  /** The list marker (`-`, `12.`, `(3)`), or "" for none, and its column. */
  marker: string;
  markerAt: number;
  /** The spaces after the marker. */
  gap: string;
  /** A task's box with the spaces after it (`[ ] `), or "". */
  task: string;
  /** The column where the item's (or the quote's) text starts. */
  end: number;
}

const QUOTE = /^(?:[ \t]{0,3}>)+ ?/;
const MARKER = /^([ \t]*)([-+*]|\d{1,9}[.)]|\(\d{1,9}\)|#\.)([ \t]+|$)(\[[ xX]\](?:[ \t]+|$))?/;
/** A line that is a rule (`* * *`, `- - -`), which begins like an item. */
const RULE = /^[ \t]*([-*_])(?:[ \t]*\1){2,}[ \t]*$/;

/** The beginning of `text` (one line), if it begins a quote's line or a
 * list item; else null. */
export function leadOf(text: string): Lead | null {
  const quote = QUOTE.exec(text)?.[0].length ?? 0;
  const rest = text.slice(quote);
  const m = RULE.test(rest) ? null : MARKER.exec(rest);
  if (m === null) {
    if (quote === 0) return null;
    const spaces = /^[ \t]*/.exec(rest)![0].length;
    return { before: text.slice(0, quote + spaces), quote, marker: "", markerAt: quote + spaces, gap: "", task: "", end: quote + spaces };
  }
  const [all, indent, marker, gap, task] = m;
  return {
    before: text.slice(0, quote + indent!.length),
    quote,
    marker: marker!,
    markerAt: quote + indent!.length,
    gap: gap!,
    task: task ?? "",
    end: quote + all.length,
  };
}

/** The marker of the item after one with `marker`: the next number, in
 * the same dress; a bullet again. */
export function nextMarker(marker: string): string {
  const m = /^(\(?)(\d{1,9})([.)])$/.exec(marker);
  if (m === null) return marker;
  return `${m[1]}${Number(m[2]) + 1}${m[3]}`;
}

/** What Enter does with the cursor at column `col` of the line `text`. */
export type Entered =
  /** nothing of a list's or a quote's: a line break as anywhere */
  | { kind: "plain" }
  /** a line break and the next item's beginning (or the quote's) */
  | { kind: "continue"; insert: string }
  /** the item (or the quote's line) is empty: its beginning goes, from
   * column `from` to the line's end */
  | { kind: "end"; from: number };

export function entered(text: string, col: number): Entered {
  const lead = leadOf(text);
  // (in the line's beginning, Enter pushes the line down as it is)
  if (lead === null || col < lead.end) return { kind: "plain" };
  if (text.slice(lead.end).trim() === "") {
    return { kind: "end", from: lead.marker === "" ? 0 : lead.markerAt };
  }
  if (lead.marker === "") return { kind: "continue", insert: `\n${lead.before}` };
  const gap = lead.gap === "" ? " " : lead.gap;
  return { kind: "continue", insert: `\n${lead.before}${nextMarker(lead.marker)}${gap}${lead.task === "" ? "" : "[ ] "}` };
}

/** How far an item moves in (`delta` > 0) or out (< 0) with Tab, among
 * the lines above it, nearest first: in, under the item before it at its
 * own level, by that item's marker and the spaces after it; out, to its
 * parent's level. 0 when there is no such item (the first item of a list
 * has nothing to go under; an item of the outermost list is out already). */
export function shift(item: Lead, above: Iterable<string>, inward: boolean): number {
  let seen = 0;
  for (const text of above) {
    // (a list is not looked for far above, nor past a line at the margin
    // that is no item: the list began after it)
    if (++seen > 400) break;
    if (text.trim() === "") continue;
    const lead = leadOf(text);
    if (lead === null || lead.marker === "") {
      const indent = /^[ \t]*/.exec(text.slice(lead?.quote ?? 0))![0].length;
      if (indent === 0 && (lead?.quote ?? 0) <= item.quote) break;
      continue;
    }
    if (lead.quote !== item.quote) {
      if (lead.quote < item.quote) break;
      continue;
    }
    if (lead.markerAt === item.markerAt) {
      if (inward) return lead.marker.length + Math.min(Math.max(lead.gap.length, 1), 4);
    } else if (lead.markerAt < item.markerAt) {
      return inward ? 0 : lead.markerAt - item.markerAt;
    }
  }
  return 0;
}
