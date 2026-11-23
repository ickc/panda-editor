// Where the text's syntax is, as the core sends it (DESIGN, protocol 0,
// `styled`): pandadown's source spans, so the editor styles its text with
// the reader that makes the preview. The spans nest or are apart, so they
// come as tokens in the text's order, two numbers each: how far the token
// is past the one before (UTF-16 code units; the first, from the start),
// and what it is: 0 ends the span opened last, and `n + 1` opens a span of
// style `n` (an index into the list of styles the core's `hello` gives).
// Typing changes the tokens near it and the distance of the first one
// after, so, after a document's first tokens, the core sends a patch: the
// tokens between those kept at the start and at the end.
//
// Only erasable TypeScript, so that Node can run the tests on this file as
// it is.

/** A `styled` event's fields that matter here. */
export interface StyledEvent {
  path: string;
  version: number;
  tokens: number[];
  base?: number;
  keep?: [number, number];
}

/** The spans of a text, in its order (an outer one before those in it). */
export interface SpanTable {
  /** Where each span starts and ends, in UTF-16 code units. */
  start: number[];
  end: number[];
  /** Its style: an index into the core's list. */
  style: number[];
  /** The span it is in (-1: none). */
  parent: number[];
}

export class Stylings {
  private last: { path: string; version: number; tokens: number[] } | null = null;

  /** All the tokens after `e`; or null when `e` is a patch of tokens this
   * page does not have (the page then asks for them whole: the `style`
   * request), or does not fit them. */
  take(e: StyledEvent): number[] | null {
    const tokens = e.keep === undefined ? e.tokens : this.patched(e);
    if (tokens === null || tokens.length % 2 !== 0) return null;
    this.last = { path: e.path, version: e.version, tokens };
    return tokens;
  }

  /** Forgets the tokens (another document is opened). */
  clear(): void {
    this.last = null;
  }

  private patched(e: StyledEvent): number[] | null {
    const old = this.last;
    if (old === null || old.path !== e.path || old.version !== e.base || e.keep === undefined) return null;
    const [head, tail] = e.keep;
    const n = old.tokens.length / 2;
    if (!Number.isInteger(head) || !Number.isInteger(tail) || head < 0 || tail < 0 || head + tail > n) return null;
    return [...old.tokens.slice(0, 2 * head), ...e.tokens, ...old.tokens.slice(2 * (n - tail))];
  }
}

/** The spans the tokens say. (Tokens that do not pair, which the core
 * never sends, are read as far as they make sense: an end with nothing
 * open is skipped, and what is left open ends at the last token.) */
export function tableOf(tokens: number[]): SpanTable {
  const t: SpanTable = { start: [], end: [], style: [], parent: [] };
  const open: number[] = [];
  let at = 0;
  for (let i = 0; i + 1 < tokens.length; i += 2) {
    at += tokens[i]!;
    const what = tokens[i + 1]!;
    if (what === 0) {
      const span = open.pop();
      if (span !== undefined) t.end[span] = at;
    } else {
      t.parent.push(open.length > 0 ? open[open.length - 1]! : -1);
      open.push(t.start.length);
      t.start.push(at);
      t.end.push(at);
      t.style.push(what - 1);
    }
  }
  for (const span of open) t.end[span] = at;
  return t;
}

/** The spans that reach into `from`..`to`, in the text's order: those
 * that start before `from` and end after it, then those that start in it
 * (at either end too). */
export function spansIn(t: SpanTable, from: number, to: number): number[] {
  // the first span that starts at `from` or after
  let lo = 0;
  let hi = t.start.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (t.start[mid]! < from) lo = mid + 1;
    else hi = mid;
  }
  // A span that starts before `from` and ends after it is the one before
  // that, or one that one is in: spans nest or are apart.
  const out: number[] = [];
  for (let i = lo - 1; i >= 0; i = t.parent[i]!) if (t.end[i]! > from) out.push(i);
  out.reverse();
  for (let i = lo; i < t.start.length && t.start[i]! <= to; i++) out.push(i);
  return out;
}

/** A stretch of the text that is not shown; with `spaces`, nor are the
 * spaces after it (a heading's `# `). */
export interface Hidden {
  from: number;
  to: number;
  spaces: boolean;
}

/** The elements whose delimiters are hidden with them. */
const DELIMITED: Record<string, readonly string[]> = {
  "emphasis-marker": ["emphasis", "strong", "strikeout", "superscript", "subscript", "highlight"],
  "code-marker": ["code"],
  "link-marker": ["autolink", "wikilink"],
};

/** Markup hidden in place (DESIGN, "Markup hidden in place"): of the spans
 * `shown` (those of the lines on screen), what is not shown, away from
 * the cursor. `names` are the styles' names (the core's list); `near`
 * says whether the cursor or a selection touches a stretch of the text.
 *
 * - the delimiters of emphasis, strong, strikeout, superscript, subscript
 *   and highlight, a code span's backticks, an autolink's `<` `>` and a
 *   wikilink's brackets, unless the cursor is at the element;
 * - of a link, everything but its text (brackets, destination, title,
 *   label), unless the cursor is at the link;
 * - a heading's opening `#`s and the spaces after them, unless the cursor
 *   is at the heading;
 * - an escape's backslash, unless the cursor is at it or at the character
 *   it escapes.
 *
 * An image, math, a code block's fences, a list item's bullet, a quote's
 * `>`, attributes and a note's markers stay as typed. */
export function hiddenIn(
  t: SpanTable,
  names: readonly string[],
  shown: readonly number[],
  near: (from: number, to: number) => boolean,
): Hidden[] {
  const name = (i: number) => names[t.style[i]!] ?? "";
  const at = (i: number) => near(t.start[i]!, t.end[i]!);
  const out: Hidden[] = [];
  for (const i of shown) {
    const kind = name(i);
    const parent = t.parent[i]!;
    const within = parent >= 0 ? name(parent) : "";
    if (DELIMITED[kind]?.includes(within)) {
      if (!at(parent)) out.push({ from: t.start[i]!, to: t.end[i]!, spaces: false });
    } else if (kind === "heading-marker") {
      // the opening one (a closing one, or a setext heading's line, stays)
      if (within.startsWith("heading-") && t.start[i] === t.start[parent] && !at(parent)) {
        out.push({ from: t.start[i]!, to: t.end[i]!, spaces: true });
      }
    } else if (kind === "link") {
      if (at(i)) continue;
      for (let j = i + 1; j < t.start.length && t.start[j]! < t.end[i]!; j++) {
        if (t.parent[j] !== i || name(j) !== "link-text") continue;
        out.push({ from: t.start[i]!, to: t.start[j]!, spaces: false });
        out.push({ from: t.end[j]!, to: t.end[i]!, spaces: false });
        break;
      }
    } else if (kind === "escape") {
      if (!near(t.start[i]!, t.end[i]! + 1)) out.push({ from: t.start[i]!, to: t.end[i]!, spaces: false });
    }
  }
  // in the text's order, and none inside another (an escape in a link's
  // hidden destination is hidden with it)
  out.sort((a, b) => a.from - b.from || b.to - a.to);
  let end = -1;
  return out.filter((h) => {
    if (h.from < end) return false;
    end = h.to;
    return true;
  });
}
