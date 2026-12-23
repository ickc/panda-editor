// What the outliner's keys type, and the filter's rules, as pure functions
// of text (DESIGN, "TaskPaper"; outline.ts puts them in the editor). What a
// line is (a project, a task, a note) is the core's reading (its spans);
// `lineKindOf` reads only a line typed since the core last answered, so
// that Enter right after typing does what the line says.
//
// Only erasable TypeScript, so that Node can run the tests on this file as
// it is.

/** What a line of an outline is. */
export type LineKind = "project" | "task" | "note" | "blank";

/** A task's beginning: its indentation, `-`, and a space or a tab (or the
 * line's end). */
const TASK = /^([\t ]*)-(?:[ \t]|$)/;
/** A tag at the end of a line, with the whitespace before it. */
const TRAILING_TAG = /(?:^|[ \t]+)@[A-Za-z0-9_.\-\u0080-￿]+(?:\([^()]*\))?[ \t]*$/;

/** A line read as pandadown's `taskpaper` reads it (a task begins with
 * `- `; a project ends with `:` once its tags are off; else a note). */
export function lineKindOf(text: string): LineKind {
  if (text.trim() === "") return "blank";
  if (TASK.test(text)) return "task";
  let rest = text.replace(/[ \t]+$/, "");
  for (let i = 0; i < 1000; i++) {
    const m = TRAILING_TAG.exec(rest);
    if (m === null || m[0] === "") break;
    rest = rest.slice(0, m.index);
  }
  return rest.replace(/[ \t]+$/, "").endsWith(":") ? "project" : "note";
}

/** What Enter does at column `col` of a line of kind `kind`:
 *
 * - after a task's marker: the next task, at the same level (what is after
 *   the cursor goes with it);
 * - on an empty task: its `- ` goes (the list ends; the line stays, at its
 *   level, for a note);
 * - at the end of a project: a task one level in;
 * - else a line break at the line's indentation. */
export type Entered =
  | { kind: "insert"; insert: string }
  | { kind: "end"; from: number; to: number };

export function entered(text: string, col: number, kind: LineKind): Entered {
  const indent = /^[\t ]*/.exec(text)![0];
  const plain: Entered = { kind: "insert", insert: `\n${indent.slice(0, col)}` };
  if (kind === "task") {
    const m = TASK.exec(text);
    if (m === null) return plain;
    const markerEnd = m[0].length;
    if (text.slice(markerEnd).trim() === "") return { kind: "end", from: indent.length, to: text.length };
    if (col < markerEnd) return plain;
    return { kind: "insert", insert: `\n${indent}- ` };
  }
  if (kind === "project" && text.slice(col).trim() === "") return { kind: "insert", insert: `\n${indent}\t- ` };
  return plain;
}

/** The runs of lines (from 1, first and last) a filter hides of a text of
 * `lines` lines when the lines `shown` are shown. */
export function hiddenRuns(lines: number, shown: ReadonlySet<number>): [number, number][] {
  const out: [number, number][] = [];
  let start = 0;
  for (let n = 1; n <= lines; n++) {
    if (!shown.has(n)) {
      if (start === 0) start = n;
    } else if (start !== 0) {
      out.push([start, n - 1]);
      start = 0;
    }
  }
  if (start !== 0) out.push([start, lines]);
  return out;
}

/** A run of hidden lines as a stretch of the text: from the start of its
 * first line to the end of its last, the line breaks around it left out,
 * so that the shown line before it ends where its own text does.
 * `starts[n]` is where line `n + 1` starts, `length` the text's length. */
export function hiddenStretch(first: number, last: number, starts: readonly number[], length: number): [number, number] {
  return [starts[first - 1]!, last < starts.length ? starts[last]! - 1 : length];
}

/** Whether a change of `from`..`to` (a deletion when `to > from`, else an
 * insertion) would change hidden lines, of a run hidden as `stretch`
 * (`hiddenStretch`). The rule (DESIGN, "TaskPaper", the filter): what is
 * typed at the end of a shown line, or at the start of the shown line after
 * a run, is typed in the shown line; a deletion that reaches a hidden line
 * or the line break that keeps it apart from a shown one is refused, so
 * that no hidden text is lost or joined to a shown line. */
export function reachesHidden(from: number, to: number, stretch: readonly [number, number], length: number): boolean {
  const [a, b] = stretch;
  if (to > from) return from < Math.min(length, b + 1) && to > Math.max(0, a - 1);
  return from >= a && from <= b;
}

/** Where a cursor that would stand in a hidden run stands: over it, the way
 * it was going (`forward`), or on the shown line before when none follows. */
export function besideHidden(pos: number, forward: boolean, stretch: readonly [number, number], length: number): number {
  const [a, b] = stretch;
  if (pos < a || pos > b) return pos;
  const before = a > 0 ? a - 1 : null;
  const after = b < length ? b + 1 : null;
  return (forward ? (after ?? before) : (before ?? after)) ?? pos;
}

/** Today's date where the person is, `YYYY-MM-DD`. */
export function localDate(d: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${String(d.getFullYear()).padStart(4, "0")}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** The moment where the person is, `YYYY-MM-DDTHH:MM`. */
export function localNow(d: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${localDate(d)}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** The names a copy as Markdown is tried under, beside the outline at
 * `path` (`todo.taskpaper`: `todo.md`, then `todo 2.md`, …). */
export function markdownNames(path: string, tries = 50): string[] {
  const stem = path.replace(/\.[^./]*$/, "");
  return Array.from({ length: tries }, (_, i) => (i === 0 ? `${stem}.md` : `${stem} ${i + 1}.md`));
}
