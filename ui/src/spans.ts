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
