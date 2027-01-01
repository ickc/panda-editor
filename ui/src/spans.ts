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

import type { CellShown } from "./protocol";

/** A `styled` event's fields that matter here. */
export interface StyledEvent {
  path: string;
  version: number;
  tokens: number[];
  base?: number;
  keep?: [number, number];
  /** The language of each code block, in order (DESIGN, "Code coloured";
   * in a patch, only when they changed). */
  languages?: string[];
  /** A notebook's: what is shown under each code cell, in order (in a
   * patch, only when they changed). */
  cells?: (CellShown | null)[];
  /** Each heading's words (in a patch, only when they changed: with
   * `headings-keep`, those between the first and the last of the base's
   * kept). */
  headings?: string[];
  "headings-keep"?: [number, number];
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
  /** The language of each `code-block` span, in order (`""`: none; those
   * past the end, none). */
  languages?: readonly string[];
  /** A notebook's: what is shown under each `cell-code` span, in order
   * (null: nothing; those past the end, nothing). */
  cells?: readonly (CellShown | null)[];
  /** Each heading span's words, as the core's reader stringifies them, in
   * order (absent: none sent; the page then reads them from the text). */
  headings?: readonly string[];
}

/** The largest patch spliced into the tokens in place (`Stylings`): its
 * tokens are a call's arguments, which engines bound (tens of thousands
 * are safe in each). */
const PATCH_IN_PLACE = 10_000;

export class Stylings {
  private last: { path: string; version: number; tokens: number[]; languages: string[]; cells: (CellShown | null)[]; headings: string[] } | null =
    null;

  /** All the tokens after `e`; or null when `e` is a patch of tokens this
   * page does not have (the page then asks for them whole: the `style`
   * request), or does not fit them. */
  take(e: StyledEvent): number[] | null {
    // (a copy of whole tokens: a patch changes the page's own in place)
    const tokens = e.keep === undefined ? e.tokens.slice() : this.patched(e);
    if (tokens === null || tokens.length % 2 !== 0) return null;
    // (a patch without them keeps those of its base)
    const languages = e.languages ?? (e.keep === undefined ? [] : (this.last?.languages ?? []));
    const cells = e.cells ?? (e.keep === undefined ? [] : (this.last?.cells ?? []));
    const before = this.last?.headings ?? [];
    const keep = e["headings-keep"];
    const headings =
      e.headings === undefined
        ? e.keep === undefined
          ? []
          : before
        : keep === undefined
          ? e.headings
          : [...before.slice(0, keep[0]), ...e.headings, ...before.slice(before.length - keep[1])];
    this.last = { path: e.path, version: e.version, tokens, languages, cells, headings };
    return tokens;
  }

  /** The headings' words of the tokens `take` gave last. */
  get headings(): string[] {
    return this.last?.headings ?? [];
  }

  /** A notebook's code cells of the tokens `take` gave last. */
  get cells(): (CellShown | null)[] {
    return this.last?.cells ?? [];
  }

  /** The code blocks' languages of the tokens `take` gave last. */
  get languages(): string[] {
    return this.last?.languages ?? [];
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
    if (e.tokens.length % 2 !== 0) return null;
    // In place: the tokens between those kept are replaced, the rest moved
    // up or down by the engine at once, where copying them all into a new
    // array cost 10 to 15 ms a key at 1.4 MB of a dense list (DESIGN, "A
    // key's time in a large document"). Nothing else holds the old array
    // (`take` copied the whole tokens; `tableOf` reads them and keeps nothing). A large patch (a paste) is
    // put together anew: an engine's arguments are bounded.
    if (e.tokens.length > PATCH_IN_PLACE) {
      return [...old.tokens.slice(0, 2 * head), ...e.tokens, ...old.tokens.slice(2 * (n - tail))];
    }
    old.tokens.splice(2 * head, 2 * (n - head - tail), ...e.tokens);
    return old.tokens;
  }
}

/** The spans the tokens say. (Tokens that do not pair, which the core
 * never sends, are read as far as they make sense: an end with nothing
 * open is skipped, and what is left open ends at the last token.) */
export function tableOf(
  tokens: number[],
  languages: readonly string[] = [],
  cells: readonly (CellShown | null)[] = [],
  headings: readonly string[] = [],
): SpanTable {
  const t: SpanTable = { start: [], end: [], style: [], parent: [] };
  if (languages.length > 0) t.languages = languages;
  if (cells.length > 0) t.cells = cells;
  if (headings.length > 0) t.headings = headings;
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

/** Whether a line under a paragraph is a half-typed marker rather than a
 * heading's underline (DESIGN, "The text styled", the one exception to
 * "the editor shows what the preview shows"): a lone `-` or `=`, spaces
 * around it and nothing else. That is what Enter and Tab leave after
 * `- testing` (`  - `: an empty item cannot interrupt a paragraph, so the
 * reader takes the `-` as a setext heading's underline). Two or more
 * (`--`, `===`) are a heading's underline typed on purpose. */
export function halfTypedUnderline(line: string): boolean {
  return /^[ \t]*[-=][ \t]*$/.test(line);
}

/** The setext headings of `shown` (of the style `heading-1` or
 * `heading-2`) whose underline is a half-typed marker on a line the
 * cursor is on (`cursorAt`, a line's number): they and their markers are
 * not drawn as a heading while it is there. `lineOf` gives a place's line
 * in the editor's text (its number and text); `startOf` and `endOf` move
 * a span's places into it. */
export function heldHeadings(
  t: SpanTable,
  names: readonly string[],
  shown: readonly number[],
  cursorAt: (line: number) => boolean,
  lineOf: (pos: number) => { number: number; from: number; text: string },
  startOf: (pos: number) => number,
  endOf: (pos: number) => number,
): Set<number> {
  const held = new Set<number>();
  for (const i of shown) {
    const name = names[t.style[i]!];
    if (name !== "heading-1" && name !== "heading-2") continue;
    const start = startOf(t.start[i]!);
    let end = endOf(t.end[i]!);
    const first = lineOf(start);
    let last = lineOf(end);
    // (a span that ends where a line starts has none of that line)
    if (end > start && end === last.from) {
      end--;
      last = lineOf(end);
    }
    if (last.number > first.number && cursorAt(last.number) && halfTypedUnderline(last.text)) held.add(i);
  }
  if (held.size === 0) return held;
  for (const i of shown) {
    for (let p = t.parent[i]!; p >= 0; p = t.parent[p]!) {
      if (held.has(p)) {
        held.add(i);
        break;
      }
    }
  }
  return held;
}

/** A stretch of the text that is not shown; with `spaces`, nor are the
 * spaces after it (a heading's `# `). */
export interface Hidden {
  from: number;
  to: number;
  spaces: boolean;
}

/** Whether the span `i` is in a span of the style `name`. */
function inside(t: SpanTable, names: readonly string[], i: number, name: string): boolean {
  for (let p = t.parent[i]!; p >= 0; p = t.parent[p]!) if (names[t.style[p]!] === name) return true;
  return false;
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
 *   label), unless the cursor is at the link; of a wikilink with a text
 *   (`[[text|page]]`), the same;
 * - a heading's opening `#`s and the spaces after them, unless the cursor
 *   is at the heading;
 * - an escape's backslash, unless the cursor is at it or at the character
 *   it escapes.
 *
 * A code block's fences, attributes and a note's markers stay as typed;
 * and a table, all of it: what is hidden in a cell would move its pipes,
 * which a table aligned in its source is read by. */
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
    if (inside(t, names, i, "table")) continue;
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
    } else if (kind === "link" || kind === "wikilink") {
      // (a wikilink has a text of its own only with a `|`: `[[text|page]]`)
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

/** Something drawn as what it means, in the place of its markup (DESIGN,
 * "Drawn in place"): `from`..`to` is what the drawing stands for. */
export type Drawn =
  /** a list item's bullet (`-`, `*`, `+`); `blank` when a task's box
   * follows it, which stands for both */
  | { kind: "bullet"; from: number; to: number; blank: boolean }
  /** a task's box (`[ ]`, `[x]`) */
  | { kind: "task"; from: number; to: number }
  /** a TaskPaper task's `- ` (DESIGN, "TaskPaper"): a box, ticked when the
   * task carries its own `@done` */
  | { kind: "outline-box"; from: number; to: number; done: boolean }
  /** a thematic break */
  | { kind: "rule"; from: number; to: number }
  /** a block quote's `>`: not drawn, its room kept */
  | { kind: "quote"; from: number; to: number }
  /** a formula; `tex` is what is between its delimiters */
  | { kind: "math"; from: number; to: number; display: boolean; tex: readonly [number, number] }
  /** an image; `text` its description. Its destination is its own, or,
   * by reference (`![alt][label]`, `![label][]`, `![label]`), that of the
   * definition of the label at `label` */
  | {
      kind: "image";
      from: number;
      to: number;
      destination: readonly [number, number] | null;
      label: readonly [number, number] | null;
      text: readonly [number, number] | null;
    };

/** A span's children of one style, in the text's order. */
function childrenOf(t: SpanTable, names: readonly string[], i: number, name: string): number[] {
  const out: number[] = [];
  for (let j = i + 1; j < t.start.length && t.start[j]! < t.end[i]!; j++) {
    if (t.parent[j] === i && names[t.style[j]!] === name) out.push(j);
  }
  return out;
}

/** What the span `i` is drawn as, if anything: by its place among the
 * spans alone (the text decides the rest: which bullet, which box). */
export function drawnOf(t: SpanTable, names: readonly string[], i: number): Drawn | null {
  const name = (j: number) => names[t.style[j]!] ?? "";
  const from = t.start[i]!;
  const to = t.end[i]!;
  switch (name(i)) {
    case "list-marker": {
      const next = i + 1;
      const blank = next < t.start.length && t.parent[next] === t.parent[i] && name(next) === "task-marker";
      return { kind: "bullet", from, to, blank };
    }
    case "task-marker":
      return { kind: "task", from, to };
    case "tp-task-marker":
    case "tp-task-marker-done":
      return { kind: "outline-box", from, to, done: name(i) === "tp-task-marker-done" };
    case "thematic-break":
      return { kind: "rule", from, to };
    case "quote-marker":
      return { kind: "quote", from, to };
    case "inline-math":
    case "display-math": {
      // its two delimiters, at its ends
      const marks = childrenOf(t, names, i, "math-marker");
      const [a, b] = [marks[0], marks[marks.length - 1]];
      if (marks.length !== 2 || t.start[a!] !== from || t.end[b!] !== to) return null;
      return { kind: "math", from, to, display: name(i) === "display-math", tex: [t.end[a!]!, t.start[b!]!] };
    }
    case "image": {
      const place = (n: string) => {
        const j = childrenOf(t, names, i, n)[0];
        return j === undefined ? null : ([t.start[j]!, t.end[j]!] as const);
      };
      const destination = place("link-destination");
      const text = place("link-text");
      // (`[label]`, or for `[label][]` and `[label]` the description)
      const label = destination === null ? (place("link-label") ?? text) : null;
      if (destination === null && label === null) return null;
      return { kind: "image", from, to, destination, label, text };
    }
    default:
      return null;
  }
}

/** Of the spans `shown`, what is drawn in place, away from the cursor
 * (`near`, as for `hiddenIn`: the cursor at a drawing shows its markup),
 * in the text's order. Nothing in a table, which stays as typed. */
export function drawnIn(
  t: SpanTable,
  names: readonly string[],
  shown: readonly number[],
  near: (from: number, to: number) => boolean,
): Drawn[] {
  const out: Drawn[] = [];
  for (const i of shown) {
    const d = drawnOf(t, names, i);
    if (d !== null && !near(d.from, d.to) && !inside(t, names, i, "table")) out.push(d);
  }
  return out;
}

/** The spans of some styles, all of them, in the text's order (kept for a
 * table: the formulas of a document are asked for at every change). */
const listed = new WeakMap<SpanTable, Map<string, number[]>>();
export function spansNamed(t: SpanTable, names: readonly string[], wanted: readonly string[]): number[] {
  const key = wanted.join(" ");
  let lists = listed.get(t);
  if (lists === undefined) listed.set(t, (lists = new Map()));
  let list = lists.get(key);
  if (list === undefined) {
    const styles = new Set(wanted.map((w) => names.indexOf(w)).filter((s) => s >= 0));
    list = [];
    for (let i = 0; i < t.style.length; i++) if (styles.has(t.style[i]!)) list.push(i);
    lists.set(key, list);
  }
  return list;
}

/** A link the reader found, and where what it points to is written. */
export interface LinkAt {
  /** the whole link */
  from: number;
  to: number;
  /** - `destination`: an inline link's destination, as written (`<…>`
   *   and escapes too);
   * - `autolink`: an autolink's address, between its `<` and `>`;
   * - `wikilink`: a wikilink's page (`Page#section`);
   * - `reference`: a link by reference, its label (the text, for
   *   `[label][]` and `[label]`, and for `[text]()`, which has no
   *   address): its definition says where it goes (`definitionOf`). */
  kind: "destination" | "autolink" | "wikilink" | "reference";
  at: readonly [number, number];
}

/** The link at `pos` (touching counts, as for the markup it shows): an
 * inline link, a link by reference, an autolink or a wikilink; not an
 * image. */
export function linkAt(t: SpanTable, names: readonly string[], pos: number): LinkAt | null {
  const name = (j: number) => names[t.style[j]!] ?? "";
  const spans = spansIn(t, Math.max(0, pos - 1), pos);
  for (let k = spans.length - 1; k >= 0; k--) {
    const i = spans[k]!;
    const kind = name(i);
    const [from, to] = [t.start[i]!, t.end[i]!];
    if (from > pos || to < pos) continue;
    if (kind !== "link" && kind !== "wikilink" && kind !== "autolink") continue;
    const child = (n: string) => childrenOf(t, names, i, n)[0];
    const place = (j: number) => [t.start[j]!, t.end[j]!] as const;
    const destination = child("link-destination");
    if (kind === "link") {
      if (destination !== undefined) return { from, to, kind: "destination", at: place(destination) };
      const label = child("link-label") ?? child("link-text");
      return { from, to, kind: "reference", at: label === undefined ? [from + 1, from + 1] : place(label) };
    }
    if (destination !== undefined) return { from, to, kind: "wikilink", at: place(destination) };
    // between the first marker and the last: `[[`…`]]`, `<`…`>`
    const marks = childrenOf(t, names, i, "link-marker");
    const a = marks.length > 0 ? t.end[marks[0]!]! : from;
    const b = marks.length > 1 ? t.start[marks[marks.length - 1]!]! : to;
    return { from, to, kind: kind === "wikilink" ? "wikilink" : "autolink", at: [a, Math.max(a, b)] };
  }
  return null;
}

/** The definitions of links by reference (`[label]: destination`): each
 * label's place and its destination's, in the text's order. */
export function definitionsIn(t: SpanTable, names: readonly string[]): { label: readonly [number, number]; destination: readonly [number, number] }[] {
  const name = (j: number) => names[t.style[j]!] ?? "";
  const out: { label: readonly [number, number]; destination: readonly [number, number] }[] = [];
  for (const i of spansNamed(t, names, ["link-label"])) {
    if (name(i - 1) !== "link-definition-marker" || name(i + 1) !== "link-definition-marker") continue;
    if (name(i + 2) !== "link-destination" || t.parent[i + 2] !== t.parent[i]) continue;
    out.push({ label: [t.start[i]!, t.end[i]!], destination: [t.start[i + 2]!, t.end[i + 2]!] });
  }
  return out;
}

/** Each label's destination's place, of the definitions in a table: the
 * first definition of a label is the one that counts. `read` gives a
 * label's text. */
export function definitionsByLabel(
  t: SpanTable,
  names: readonly string[],
  read: (from: number, to: number) => string,
): Map<string, readonly [number, number]> {
  const out = new Map<string, readonly [number, number]>();
  for (const d of definitionsIn(t, names)) {
    const label = normalLabel(read(d.label[0], d.label[1]));
    if (!out.has(label)) out.set(label, d.destination);
  }
  return out;
}

/** A label as links by reference match it: case and runs of white space
 * do not count. */
export function normalLabel(label: string): string {
  return label.trim().replace(/\s+/g, " ").toLowerCase().toUpperCase();
}

/** The lines of a text, as CodeMirror's `Text` gives them. */
export interface TextLines {
  readonly length: number;
  readonly lines: number;
  lineAt(pos: number): { from: number; to: number; number: number; text: string };
  line(n: number): { from: number; to: number; number: number; text: string };
}

/** A code block with a language (DESIGN, "Code coloured"). */
export interface CodeBlock {
  /** Its span, and its language as the core named it (the block's first
   * class: `python`, `{python}`). */
  span: number;
  language: string;
  /** Its code's lines in the editor's text: where each starts and ends,
   * without what belongs to the blocks it is in (a quote's `>`, a list
   * item's indentation) and the fence's own indentation. */
  lines: [number, number][];
}

/** Each `code-block` span's language (`t.languages` are in the order of
 * those spans), made once for a table. */
const languagesOf = new WeakMap<SpanTable, Map<number, string>>();

function codeLanguages(t: SpanTable, names: readonly string[]): Map<number, string> {
  let m = languagesOf.get(t);
  if (m === undefined) {
    m = new Map();
    const languages = t.languages ?? [];
    if (languages.length > 0) {
      const code = names.indexOf("code-block");
      let n = 0;
      for (let i = 0; i < t.style.length && n < languages.length; i++) {
        if (t.style[i] !== code) continue;
        if (languages[n] !== "") m.set(i, languages[n]!);
        n++;
      }
    }
    languagesOf.set(t, m);
  }
  return m;
}

/** The code blocks with a language that reach into `shown` (spans of the
 * lines on screen, `spansIn`'s), and their code's lines in `doc`, the
 * editor's text (`startOf` and `endOf` move the spans' places into it).
 * A block is fenced (an indented one has no language): its code is the
 * lines between its fences, or to its end when it is not closed. Each
 * line loses what is before its block (a quote's markers, by their
 * spans) and as many spaces as the opening fence had there, as the
 * reader does. A block whose fence is not in the editor's text where the
 * spans say (they are a moment older) is left out. */
export function codeBlocksIn(
  t: SpanTable,
  names: readonly string[],
  shown: readonly number[],
  doc: TextLines & { sliceString(from: number, to: number): string },
  startOf: (pos: number) => number,
  endOf: (pos: number) => number,
): CodeBlock[] {
  const languages = codeLanguages(t, names);
  if (languages.size === 0) return [];
  const [fenceStyle, quoteStyle] = [names.indexOf("code-marker"), names.indexOf("quote-marker")];
  const out: CodeBlock[] = [];
  for (const i of shown) {
    const language = languages.get(i);
    if (language === undefined) continue;
    let open = -1;
    let close = -1;
    const quotes: number[] = [];
    for (let j = i + 1; j < t.start.length && t.start[j]! < t.end[i]!; j++) {
      if (t.style[j] === quoteStyle) quotes.push(endOf(t.end[j]!));
      else if (t.style[j] === fenceStyle && t.parent[j] === i) {
        if (open < 0) open = j;
        else close = j;
      }
    }
    if (open < 0) continue;
    const fenceFrom = startOf(t.start[open]!);
    const fenceTo = endOf(t.end[open]!);
    if (fenceTo - fenceFrom < 3 || !/^(`+|~+)$/.test(doc.sliceString(fenceFrom, fenceTo))) continue;
    const fenceLine = doc.lineAt(fenceFrom);
    // the quotes' markers before the block on its fence's line
    for (let j = i - 1; j >= 0 && startOf(t.start[j]!) >= fenceLine.from; j--) {
      if (t.style[j] === quoteStyle) quotes.unshift(endOf(t.end[j]!));
    }
    // where a line's own text begins: after the quotes' markers on it and
    // the space that may follow the last
    let q = 0;
    const contentStart = (line: { from: number; to: number; text: string }) => {
      while (q < quotes.length && quotes[q]! < line.from) q++;
      let at = line.from;
      while (q < quotes.length && quotes[q]! <= line.to) at = Math.max(at, quotes[q++]!);
      if (at > line.from && line.text.charCodeAt(at - line.from) === 32) at++;
      return at;
    };
    const indent = fenceFrom - contentStart(fenceLine);
    let last: number;
    if (close >= 0) last = doc.lineAt(startOf(t.start[close]!)).number - 1;
    else {
      const end = Math.min(endOf(t.end[i]!), doc.length);
      const line = doc.lineAt(end);
      last = end === line.from ? line.number - 1 : line.number;
    }
    const lines: [number, number][] = [];
    for (let n = fenceLine.number + 1; n <= last && n <= doc.lines; n++) {
      const line = doc.line(n);
      let from = contentStart(line);
      for (let k = 0; k < indent && from < line.to && line.text.charCodeAt(from - line.from) === 32; k++) from++;
      lines.push([from, line.to]);
    }
    out.push({ span: i, language, lines });
  }
  return out;
}

/** A heading of the text, for the contents (contents.ts; DESIGN, "The
 * sides by purpose"): its level (1 to 6; a TaskPaper project's, one more
 * than the tabs before it), where it starts and where its first line ends
 * (the spans' places), and its words as they are shown with markup
 * hidden. */
export interface Heading {
  level: number;
  from: number;
  to: number;
  text: string;
}

/** What is left out of a heading's words besides what markup hidden
 * hides: its `#`s (a closing run too, and a setext heading's line) and its
 * attributes; of a TaskPaper project, its colon and its tags. */
const NOT_WORDS = new Set(["heading-marker", "attributes", "tp-colon", "tp-tag"]);

/** The headings of the text, in its order: a note's (and a notebook's
 * Markdown cells'), but those in a block quote, which are no section of
 * it; a TaskPaper outline's projects. `read` gives the text between two
 * of the spans' places. One pass over the spans, and over the few inside
 * each heading. */
export function headingsIn(t: SpanTable, names: readonly string[], read: (from: number, to: number) => string): Heading[] {
  // each style's level: a heading's, -1 for a project, 0 for the rest
  const levels = names.map((n) => (/^heading-[1-6]$/.test(n) ? Number(n.slice(8)) : n === "tp-project" ? -1 : 0));
  const quote = names.indexOf("block-quote");
  const out: Heading[] = [];
  const n = t.start.length;
  // the k-th heading span's words, as the core's reader stringifies them
  let k = -1;
  for (let i = 0; i < n; i++) {
    let level = levels[t.style[i]!] ?? 0;
    if (level === 0) continue;
    if (level > 0) k++;
    let quoted = false;
    for (let p = t.parent[i]!; p >= 0 && !quoted; p = t.parent[p]!) quoted = t.style[p] === quote;
    if (quoted) continue;
    const from = t.start[i]!;
    const whole = read(from, t.end[i]!);
    const nl = whole.indexOf("\n");
    const to = nl < 0 ? t.end[i]! : from + nl;
    if (level < 0) {
      let tabs = 0;
      while (whole.charCodeAt(tabs) === 9) tabs++;
      level = tabs + 1;
    }
    const words = (levels[t.style[i]!] ?? 0) > 0 ? t.headings?.[k] : undefined;
    if (words !== undefined) {
      out.push({ level, from, to, text: words });
      continue;
    }
    // (no words from the core: read from the text) what is not its words: the spans in it named above, and what markup
    // hidden hides away from the cursor
    const inner: number[] = [];
    for (let j = i + 1; j < n && t.start[j]! < t.end[i]!; j++) inner.push(j);
    const cuts: [number, number][] = [];
    for (const j of inner) if (NOT_WORDS.has(names[t.style[j]!] ?? "")) cuts.push([t.start[j]!, t.end[j]!]);
    for (const h of hiddenIn(t, names, inner, () => false)) cuts.push([h.from, h.to]);
    cuts.sort((a, b) => a[0] - b[0]);
    let text = "";
    let at = from;
    for (const [a, b] of cuts) {
      if (a >= to) break;
      if (a > at) text += whole.slice(at - from, a - from);
      at = Math.max(at, b);
    }
    if (at < to) text += whole.slice(at - from, to - from);
    text = text.replace(/\s+/g, " ").trim();
    if (levels[t.style[i]!] === -1) text = text.replace(/:$/, "").trim();
    out.push({ level, from, to, text });
  }
  return out;
}

/** How deep each heading is drawn: under the nearest heading before it
 * of a lower level (`# A` then `### B`: B one step in, not two). */
export function depthsOf(headings: readonly Heading[]): number[] {
  const open: number[] = [];
  return headings.map((h) => {
    while (open.length > 0 && open[open.length - 1]! >= h.level) open.pop();
    open.push(h.level);
    return open.length - 1;
  });
}

/** The heading whose section `pos` is in: the last that starts at or
 * before it; -1 before the first. */
export function headingAt(headings: readonly Heading[], pos: number): number {
  let lo = 0;
  let hi = headings.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (headings[mid]!.from <= pos) lo = mid + 1;
    else hi = mid;
  }
  return lo - 1;
}
