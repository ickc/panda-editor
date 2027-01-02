// The editor's commands, each with a name (DESIGN, "Commands and keys"):
// a key is bound to a name, never to code, so that the keys are a table
// (keymap.ts) a person can change. Moving, selecting and deleting are
// CodeMirror's commands under our names; what Markdown adds is here: the
// next item of a list, an item moved in or out, strong, emphasis, a link,
// a selection wrapped by the character typed over it, Tab that never
// leaves the text, brackets that close themselves.
//
// What a line is (an item, a quote, code) is the reader's to say: the
// commands ask the spans wherever those are current, and read the text
// only for what was typed since (lists.ts).

import { closeBrackets, deleteBracketPair } from "@codemirror/autocomplete";
import * as cm from "@codemirror/commands";
import { indentUnit } from "@codemirror/language";
import { closeSearchPanel, findNext, findPrevious, gotoLine, openSearchPanel, selectNextOccurrence } from "@codemirror/search";
import { type ChangeSpec, countColumn, EditorSelection, EditorState, type Extension, Facet, type Line, type SelectionRange } from "@codemirror/state";
import { EditorView, type MouseSelectionStyle } from "@codemirror/view";

import { allOccurrences, type Column, columnOf, columnSelection, fenceLanguage, lineCommentOf, lineEnds, lineSelection, MAX_CURSORS } from "./cursors";
import {
  codeTicks,
  DEFAULT_INDENT,
  entered,
  fenceFor,
  headingAt,
  type Indent,
  type Lead,
  leadOf,
  levelColumns,
  markerColumn,
  pastedAddress,
  reindent,
  relist,
  renumber,
  setHeading,
  shift,
  blankLine,
  textColumn,
  tickTasks,
  underMoved,
  toggleQuote,
} from "./lists";
import { closeFilter, filterByTag, newLine as outlineNewLine, openFilter, outlineOp } from "./outline";
import type { Kind } from "./protocol";
import { lineInCell, newTable, tableCommand, toGrid } from "./tables";
import { spansIn } from "./spans";
import { stepIntoDrawing, type Syntax, syntaxOf } from "./styling";

/** A command of the editor. */
export interface EditorCommand {
  run: (view: EditorView) => boolean;
  /** The key does nothing else even when the command has nothing to do
   * (an arrow at the text's end must not scroll the page). */
  prevent?: boolean;
  /** Also for keys pressed in the find panel. */
  inFind?: boolean;
}

/** The blocks whose lines are not prose: a `-` there begins no item. */
const OPAQUE = ["code-block", "raw-block", "html-block", "metadata", "display-math", "table"];

function named(syn: Syntax, i: number): string {
  return syn.names[syn.table.style[i]!] ?? "";
}

/** The spans that reach into `from`..`to` of the editor's text. */
function reaching(syn: Syntax, from: number, to: number): number[] {
  return spansIn(syn.table, syn.back.mapPos(from, -1), syn.back.mapPos(to, 1));
}

/** The beginning of `line`, if it begins a list item or a quote's line:
 * as the reader saw it where the line is as it was read; as its text says
 * where something was typed in it since (not in code, a table and the
 * like). */
function leadOfLine(state: EditorState, line: Line): Lead | null {
  const lead = leadOf(line.text);
  const syn = syntaxOf(state);
  if (lead === null || syn === null) return lead;
  const spans = reaching(syn, line.from, line.to);
  if (!syn.current(line.from, line.to)) {
    return spans.some((i) => OPAQUE.includes(named(syn, i)) && syn.startOf(syn.table.start[i]!) <= line.from) ? null : lead;
  }
  const marker = lead.marker === "" ? "quote-marker" : "list-marker";
  const at = line.from + (lead.marker === "" ? line.text.indexOf(">") : lead.markerAt);
  return spans.some((i) => named(syn, i) === marker && syn.startOf(syn.table.start[i]!) === at) ? lead : null;
}

/** The lines above line `number`, nearest first. */
function* above(state: EditorState, number: number): Generator<string> {
  for (let n = number - 1; n >= 1; n--) yield state.doc.line(n).text;
}

/** Enter: in a list item or a quote, the next item's (or the quote's)
 * beginning; in an empty one, its beginning goes (an item of a list in a
 * list goes a level out first); elsewhere a line break, at the line's
 * indentation. */
function newLine(view: EditorView): boolean {
  const { state } = view;
  const ranges = state.selection.ranges;
  if (ranges.length === 1) {
    const e = enterAt(state, ranges[0]!);
    if (e === null) return cm.insertNewlineAndIndent(view);
    view.dispatch({ changes: e.changes, selection: e.range, scrollIntoView: true, userEvent: e.ends ? "delete" : "input" });
    return true;
  }
  // Several cursors: each one's Enter, a list's where it is in one (none
  // in a list: CodeMirror's line break at every cursor, as before)
  if (ranges.every((r) => enterAt(state, r) === null)) return cm.insertNewlineAndIndent(view);
  view.dispatch(
    state.update(
      state.changeByRange((r) => {
        const e = enterAt(state, r);
        if (e !== null) return { changes: e.changes, range: e.range };
        // a line break at the line's indentation, as CodeMirror's
        const line = state.doc.lineAt(r.from);
        const insert = "\n" + /^[ \t]*/.exec(line.text)![0].slice(0, r.from - line.from);
        return { changes: { from: r.from, to: r.to, insert }, range: EditorSelection.cursor(r.from + insert.length) };
      }),
      { scrollIntoView: true, userEvent: "input" },
    ),
  );
  return true;
}

/** What Enter does at one cursor in a list item or a quote: the next
 * item's beginning, or an empty item's beginning taken away (`ends`);
 * null where it is a plain line break. */
function enterAt(state: EditorState, r: SelectionRange): { changes: ChangeSpec; range: SelectionRange; ends: boolean } | null {
  if (!r.empty) return null;
  const line = state.doc.lineAt(r.head);
  const lead = leadOfLine(state, line);
  const e = lead === null ? null : entered(line.text, r.head - line.from);
  if (lead === null || e === null || e.kind === "plain") return null;
  if (e.kind === "continue") {
    return { changes: { from: r.head, insert: e.insert }, range: EditorSelection.cursor(r.head + e.insert.length), ends: false };
  }
  const indent = state.facet(indentSetting);
  const out = lead.marker === "" ? 0 : shift(lead, above(state, line.number), false, indent);
  const changes = out < 0 ? lineChange(line.from, line.text, reindent(line.text, out, indent)) : { from: line.from + e.from, to: line.to };
  return { changes, range: EditorSelection.cursor(state.changes(changes).mapPos(r.head, -1)), ends: true };
}

/** The person's level of indentation (their settings file's `indent`:
 * DESIGN, "The person's settings file"), for every command that indents
 * or outdents. */
export const indentSetting = Facet.define<Indent, Indent>({ combine: (values) => values[0] ?? DEFAULT_INDENT });

/** The level for an editor of `kind`: the commands', and a file of
 * text's own indentation (CodeMirror's `indentUnit`: what its language
 * indents a new line by). A note's and an outline's text view keep the
 * document's own; an outline indents by tabs (outline.ts). */
export function indentOf(indent: Indent, kind: Kind): Extension {
  const unit = indent === "tab" ? "\t" : " ".repeat(indent);
  return [indentSetting.of(indent), kind === "text" || kind === "csv" ? indentUnit.of(unit) : []];
}

/** The change that makes `old`, the line at `from`, `now`: only what
 * differs (so that the cursors in the line stay on their text). */
function lineChange(from: number, old: string, now: string): ChangeSpec {
  let a = 0;
  while (a < old.length && a < now.length && old[a] === now[a]) a++;
  let b = 0;
  while (b < old.length - a && b < now.length - a && old[old.length - 1 - b] === now[now.length - 1 - b]) b++;
  return { from: from + a, to: from + old.length - b, insert: now.slice(a, now.length - b) };
}

/** Tab and Shift-Tab in a list: the items the selection touches go a
 * level in (under the item before them, by the person's level) or out
 * (to their parent's level); the numbered lists they left and joined are
 * counted again (`renumber`). Where they cannot move, nothing happens,
 * and the key is the list's all the same. Not at a list: false. */
function shiftItems(inward: boolean): (view: EditorView) => boolean {
  return (view) => {
    const { state } = view;
    const indent = state.facet(indentSetting);
    // (at several cursors, each one's items, each line once; a cursor in
    // no list is left alone)
    let any = false;
    const moved = new Map<number, string>();
    /** Out: where each range's first item was and is (`underMoved`). */
    const outs: { last: number; at: number; line: number }[] = [];
    for (const sel of state.selection.ranges) {
      const first = state.doc.lineAt(sel.from).number;
      let last = state.doc.lineAt(sel.to).number;
      let delta: number | null = null;
      for (let n = first; n <= last && delta === null; n++) {
        const line = state.doc.line(n);
        const lead = leadOfLine(state, line);
        if (lead === null || lead.marker === "") continue;
        delta = shift(lead, above(state, n), inward, indent);
        // the items move with what is under them (their later lines and
        // their own lists: the lines after, indented past their marker),
        // as an outline's do
        const at = markerColumn(lead);
        while (last < state.doc.lines) {
          const t = state.doc.line(last + 1).text;
          if (!blankLine(t) && textColumn(t) <= at) break;
          last++;
        }
        if (delta < 0) outs.push({ last, at, line: n });
      }
      if (delta === null) continue;
      any = true;
      for (let n = first; n <= last && delta !== 0; n++) {
        const line = state.doc.line(n);
        if (blankLine(line.text) || moved.has(n)) continue;
        const now = reindent(line.text, delta, indent);
        if (now !== line.text) moved.set(n, now);
      }
    }
    if (!any) return false;
    // (nowhere to go: the key is the list's all the same)
    if (moved.size === 0) return true;
    // the lists around, counted again (as far as a list is looked for)
    const numbers = [...moved.keys()];
    const lo = Math.max(1, Math.min(...numbers) - 400);
    const hi = Math.min(state.doc.lines, Math.max(...numbers) + 400);
    const lines: Line[] = [];
    for (let n = lo; n <= hi; n++) lines.push(state.doc.line(n));
    const after = lines.map((l) => moved.get(l.number) ?? l.text);
    for (const o of outs) underMoved(after, o.line - lo, o.last + 1 - lo, o.at);
    const counted = renumber(
      lines.map((l) => l.text),
      after,
      lines.map((l) => beginsItem(state, l)),
    );
    const changes = lines.flatMap((l, i) => (counted[i] === l.text ? [] : [lineChange(l.from, l.text, counted[i]!)]));
    view.dispatch({ changes, scrollIntoView: true, userEvent: inward ? "input.indent" : "delete.dedent" });
    return true;
  };
}

/** The lines the selection's ranges touch, in order, each once (a range
 * that ends at a line's very beginning does not touch that line). */
function touchedLines(state: EditorState): Line[] {
  const numbers = new Set<number>();
  for (const r of state.selection.ranges) {
    const first = state.doc.lineAt(r.from).number;
    let last = state.doc.lineAt(r.to).number;
    if (last > first && state.doc.line(last).from === r.to) last--;
    for (let n = first; n <= last; n++) numbers.add(n);
  }
  return [...numbers].sort((a, b) => a - b).map((n) => state.doc.line(n));
}

/** The touched lines a level in (blank lines are left alone). */
function indentLines(view: EditorView): boolean {
  const { state } = view;
  if (state.readOnly) return true;
  const indent = state.facet(indentSetting);
  const level = indent === "tab" ? "\t" : " ".repeat(indent);
  const changes = touchedLines(state)
    .filter((l) => l.text.trim() !== "")
    .map((l) => ({ from: l.from, insert: level }));
  if (changes.length > 0) view.dispatch({ changes, scrollIntoView: true, userEvent: "input.indent" });
  return true;
}

/** The touched lines a level out: up to a level of spaces, or one tab,
 * from each one's beginning; nothing to take, nothing happens. */
function outdentLines(view: EditorView): boolean {
  const { state } = view;
  if (state.readOnly) return true;
  const columns = levelColumns(state.facet(indentSetting));
  const changes = [];
  for (const l of touchedLines(state)) {
    const take = l.text.startsWith("\t") ? 1 : Math.min(columns, /^ */.exec(l.text)![0].length);
    if (take > 0) changes.push({ from: l.from, to: l.from + take });
  }
  if (changes.length > 0) view.dispatch({ changes, scrollIntoView: true, userEvent: "delete.dedent" });
  return true;
}

/** Spaces from each cursor to the next stop of a level (a tab, where
 * the level is the tab); a selection's lines go a level in instead. */
function insertIndent(view: EditorView): boolean {
  const { state } = view;
  if (state.readOnly) return true;
  if (state.selection.ranges.some((r) => !r.empty)) return indentLines(view);
  const indent = state.facet(indentSetting);
  view.dispatch(
    state.update(
      state.changeByRange((r) => {
        const line = state.doc.lineAt(r.head);
        const column = countColumn(line.text, state.tabSize, r.head - line.from);
        const insert = indent === "tab" ? "\t" : " ".repeat(indent - (column % indent));
        return { changes: { from: r.head, insert }, range: EditorSelection.cursor(r.head + insert.length) };
      }),
      { scrollIntoView: true, userEvent: "input.indent" },
    ),
  );
  return true;
}

/** Backspace in a line's leading spaces: back to the stop before, by
 * the person's level, as Tab put them (VS Code's convention:
 * CodeMirror's own goes by `indentUnit`, two spaces in a note, so a Tab
 * of four took two Backspaces). Anything else, or a level of tabs: not
 * taken. */
export function deleteIndentStop(view: EditorView): boolean {
  const { state } = view;
  const indent = state.facet(indentSetting);
  if (state.readOnly || indent === "tab") return false;
  const ranges = state.selection.ranges;
  if (ranges.some((r) => !r.empty)) return false;
  const spans: { from: number; to: number }[] = [];
  for (const r of ranges) {
    const line = state.doc.lineAt(r.head);
    const before = line.text.slice(0, r.head - line.from);
    if (before.length === 0 || !/^ +$/.test(before)) return false;
    const take = ((before.length - 1) % indent) + 1;
    spans.push({ from: r.head - take, to: r.head });
  }
  view.dispatch(
    state.update(
      state.changeByRange((r) => {
        const s = spans.find((x) => x.to === r.head)!;
        return { changes: s, range: EditorSelection.cursor(s.from) };
      }),
      { scrollIntoView: true, userEvent: "delete.backward" },
    ),
  );
  return true;
}

/** Tab and Shift-Tab, which never leave the text: in a list, its items move (`shiftItems`); elsewhere
 * spaces to the next tab stop, or the lines a level in or out. The key is
 * always taken: CodeMirror's Escape-then-Tab, or `editor.toggle_tab_focus`,
 * moves the focus out. */
function tabKey(inward: boolean): (view: EditorView) => boolean {
  const items = shiftItems(inward);
  const cell = tableCommand({ do: inward ? "next" : "previous" });
  return (view) => {
    // in a grid table: the next cell, or the one before (DESIGN, "Tables
    // in the text")
    if (cell(view)) return true;
    if (items(view)) return true;
    return inward ? insertIndent(view) : outdentLines(view);
  };
}

/** The brackets that close themselves as they are typed (DESIGN, "Commands
 * and keys"): only these. Quotes, backticks, `*`, `_` and `$` are not: an
 * unclosed one is harmless in Markdown, and closing them misfires
 * (apostrophes, bullets, snake_case, prices, fences). The one place to
 * change them. */
export const PAIRS: readonly string[] = ["(", "[", "{"];

/** CodeMirror's closing of brackets, for `PAIRS`: the closer is added at
 * a line's end, before white space or before a closer or punctuation
 * (CodeMirror's own `before`), and typed over only where the editor put
 * it; Backspace between an empty pair takes both (`delete.left`). */
export const closePairs: Extension = [
  EditorState.languageData.of(() => [{ closeBrackets: { brackets: [...PAIRS] } }]),
  closeBrackets(),
];

/** How many of `char` are just before `pos`, or just after it. */
function count(state: EditorState, pos: number, char: string, forward: boolean): number {
  let n = 0;
  while (n < 4 && state.sliceDoc(forward ? pos + n : pos - n - 1, forward ? pos + n + 1 : pos - n) === char) n++;
  return n;
}

/** Strong (`**`), emphasis (`*`) or strikeout (`~~`), on and off: around the selection; with
 * nothing selected, the pair with the cursor between. At the end of one
 * already there the cursor leaves it (so the key, the words, the key
 * again writes strong words and goes on plain); inside one, or with its
 * text selected, its markers go. */
function toggleMark(kind: "strong" | "emphasis" | "strikeout"): (view: EditorView) => boolean {
  const mark = kind === "strong" ? "**" : kind === "strikeout" ? "~~" : "*";
  const char = mark[0]!;
  const width = mark.length;
  return (view) => {
    const { state } = view;
    if (state.selection.ranges.length > 1) {
      // at several cursors the plain rule at each: markers right around
      // it go, else it is wrapped (no span of the reader's is looked at)
      view.dispatch(state.update(state.changeByRange((r) => markAt(state, r, mark)), { scrollIntoView: true, userEvent: "input" }));
      return true;
    }
    const sel = state.selection.main;
    // spaces at the selection's ends stay outside
    let { from, to } = sel;
    if (!sel.empty) {
      while (from < to && /\s/.test(state.sliceDoc(from, from + 1))) from++;
      while (to > from && /\s/.test(state.sliceDoc(to - 1, to))) to--;
      if (from === to) return true;
      // over more than one line: each block's text on its own
      if (state.doc.lineAt(from).number !== state.doc.lineAt(to).number) return markLines(view, from, to, mark);
    }
    // (the selection stays on its text: CodeMirror moves it with the change)
    const remove = (a: number, b: number) => {
      view.dispatch({
        changes: [
          { from: a, to: a + width },
          { from: b, to: b + width },
        ],
        userEvent: "delete",
      });
      return true;
    };
    // The stars right around it: two or more are strong's, an odd number
    // has emphasis's one.
    const stars = Math.min(count(state, from, char, false), count(state, to, char, true));
    if (width === 2 ? stars >= 2 : stars % 2 === 1) return remove(from - width, to);
    // what the reader says it is in
    const syn = syntaxOf(state);
    const line = [state.doc.lineAt(from).from, state.doc.lineAt(to).to] as const;
    if (syn !== null && syn.current(line[0], line[1])) {
      for (const i of reaching(syn, from, to).reverse()) {
        if (named(syn, i) !== kind) continue;
        const [a, b] = [syn.startOf(syn.table.start[i]!), syn.endOf(syn.table.end[i]!)];
        if (a > from || b < to || b - a < 2 * width) continue;
        // (written with stars or with underscores)
        const open = state.sliceDoc(a, a + width);
        if ((open !== mark && open !== mark.replace(/\*/g, "_")) || state.sliceDoc(b - width, b) !== open) break;
        if (sel.empty && sel.head === b - width) {
          view.dispatch({ selection: { anchor: b }, scrollIntoView: true, userEvent: "select" });
          return true;
        }
        return remove(a, b - width);
      }
    } else if (sel.empty && state.sliceDoc(to, to + width) === mark && state.sliceDoc(line[0], from).includes(mark)) {
      // typed since the reader last saw the line: at the closing marker
      const after = count(state, to, char, true);
      if (width === 2 ? after >= 2 : after % 2 === 1) {
        view.dispatch({ selection: { anchor: to + width }, scrollIntoView: true, userEvent: "select" });
        return true;
      }
    }
    view.dispatch({
      changes: [
        { from, insert: mark },
        { from: to, insert: mark },
      ],
      selection: sel.empty
        ? EditorSelection.cursor(from + width)
        : sel.anchor <= sel.head
          ? EditorSelection.range(from + width, to + width)
          : EditorSelection.range(to + width, from + width),
      scrollIntoView: true,
      userEvent: "input",
    });
    return true;
  };
}

/** A line that is no prose to mark: blank, a fence (code's or a div's),
 * a table's row, a rule, HTML, a line of `$$`. */
const UNMARKABLE = /^\s*$|^[ \t]*(?:`{3,}|~{3,}|:{3,}|\||<|\$\$|([-*_])(?:[ \t]*\1){2,}[ \t]*$)/;

/** The pieces of `from`..`to` that a mark goes around when the selection
 * crosses lines: on each line its text after a quote's, an item's or a
 * heading's marker, inside its spaces; a paragraph's lines one piece,
 * since emphasis may cross a line ending inside one. Lines that are no
 * prose (`UNMARKABLE`, and in code, a table and the like by the reader)
 * are passed over and end a piece. One mark around the whole would cross
 * blocks: pandoc would read it as stars. Exported for the tests. */
export function markPieces(state: EditorState, from: number, to: number): [number, number][] {
  const syn = syntaxOf(state);
  const opaque = (line: Line): boolean => {
    if (syn === null || !syn.current(line.from, line.to)) return false;
    return reaching(syn, line.from, line.to).some((i) => OPAQUE.includes(named(syn, i)));
  };
  const out: [number, number][] = [];
  let joinable = false;
  for (let n = state.doc.lineAt(from).number; n <= state.doc.lineAt(to).number; n++) {
    const line = state.doc.line(n);
    const lead = leadOf(line.text);
    let rest = lead === null ? 0 : lead.end;
    const heading = /^ {0,3}#{1,6}(?:[ \t]+|$)/.exec(line.text.slice(rest));
    if (heading !== null) rest += heading[0].length;
    if (UNMARKABLE.test(line.text.slice(rest)) || opaque(line)) {
      joinable = false;
      continue;
    }
    let a = Math.max(from, line.from + rest);
    let b = Math.min(to, heading === null ? line.to : line.from + rest + line.text.slice(rest).replace(/[ \t]+#+[ \t]*$/, "").length);
    while (a < b && /\s/.test(state.sliceDoc(a, a + 1))) a++;
    while (b > a && /\s/.test(state.sliceDoc(b - 1, b))) b--;
    if (a >= b) {
      joinable = false;
      continue;
    }
    // a paragraph's next line: no marker of its own, after a line of prose
    // that ran to its end
    const last = out[out.length - 1];
    if (joinable && lead === null && heading === null && last !== undefined && a === line.from + rest) last[1] = b;
    else out.push([a, b]);
    joinable = heading === null && b === line.to;
  }
  return out;
}

/** `mark` around each piece of a selection over lines (`markPieces`); off
 * each instead when every piece has it right around. */
function markLines(view: EditorView, from: number, to: number, mark: string): boolean {
  const { state } = view;
  const width = mark.length;
  const pieces = markPieces(state, from, to);
  if (pieces.length === 0) return true;
  // where a piece's marks are: right around it, or (its markers selected
  // too) its own first and last characters; null for none
  const marks = ([a, b]: [number, number]): [number, number] | null => {
    const n = Math.min(count(state, a, mark[0]!, false), count(state, b, mark[0]!, true));
    if (width === 2 ? n >= 2 : n % 2 === 1) return [a - width, b];
    const inner = Math.min(count(state, a, mark[0]!, true), count(state, b, mark[0]!, false));
    if (b - a > 2 * width && (width === 2 ? inner >= 2 : inner % 2 === 1)) return [a, b - width];
    return null;
  };
  const found = pieces.map(marks);
  const off = found.every((m) => m !== null);
  const changes = pieces.flatMap(([a, b], i): ChangeSpec[] => {
    const m = found[i];
    return off && m
      ? [
          { from: m[0], to: m[0] + width },
          { from: m[1], to: m[1] + width },
        ]
      : [
          { from: a, insert: mark },
          { from: b, insert: mark },
        ];
  });
  view.dispatch({ changes, scrollIntoView: true, userEvent: off ? "delete" : "input" });
  return true;
}

/** Strong's, emphasis's or strikeout's `mark` at one of several cursors: taken off
 * where the stars right around the selection hold it, else put around it
 * (inside its spaces), the selection staying on its text. */
function markAt(state: EditorState, r: SelectionRange, mark: string): { changes?: ChangeSpec; range: SelectionRange } {
  const width = mark.length;
  let { from, to } = r;
  if (!r.empty) {
    while (from < to && /\s/.test(state.sliceDoc(from, from + 1))) from++;
    while (to > from && /\s/.test(state.sliceDoc(to - 1, to))) to--;
    if (from === to) return { range: r };
  }
  const forward = r.anchor <= r.head;
  const range = (a: number, b: number) => (a === b ? EditorSelection.cursor(a) : forward ? EditorSelection.range(a, b) : EditorSelection.range(b, a));
  const stars = Math.min(count(state, from, mark[0]!, false), count(state, to, mark[0]!, true));
  if (width === 2 ? stars >= 2 : stars % 2 === 1) {
    return {
      changes: [
        { from: from - width, to: from },
        { from: to, to: to + width },
      ],
      range: range(from - width, to - width),
    };
  }
  return {
    changes: [
      { from, insert: mark },
      { from: to, insert: mark },
    ],
    range: range(from + width, to + width),
  };
}

/** A link: around the selection, the cursor where its address goes; a
 * selected address goes where the address goes, the cursor where the
 * text does; with nothing selected, `[]()` with the cursor in the
 * brackets. At several cursors, at each. */
function link(view: EditorView): boolean {
  const { state } = view;
  view.dispatch(
    state.update(
      state.changeByRange((sel) => {
        const text = state.sliceDoc(sel.from, sel.to);
        const address = /^(?:https?:\/\/|mailto:)\S+$/.test(text);
        const insert = sel.empty ? "[]()" : address ? `[](${text})` : `[${text}]()`;
        return {
          changes: { from: sel.from, to: sel.to, insert },
          range: EditorSelection.cursor(sel.from + (sel.empty || address ? 1 : text.length + 3)),
        };
      }),
      { scrollIntoView: true, userEvent: "input" },
    ),
  );
  return true;
}

/** What a character typed over a selection puts around it instead. */
const AROUND: Readonly<Record<string, string>> = {
  "*": "*",
  _: "_",
  "`": "`",
  $: "$",
  "~": "~",
  "[": "]",
  "(": ")",
  "{": "}",
  '"': '"',
};

/** A selection is wrapped by an emphasis marker, a backtick, a dollar, a
 * bracket or a quote typed over it (typed twice, `**`), and stays
 * selected. It comes before `closePairs` in the editor (editor.ts), so
 * that a bracket typed over a selection is this one's. */
export const wrapSelection: Extension = EditorView.inputHandler.of((view, from, to, text) => {
  const close = AROUND[text];
  const sel = view.state.selection.main;
  if (close === undefined || from === to || view.composing || view.state.readOnly) return false;
  // (at several selections, each is wrapped; with a cursor among them
  // the character is typed as any other)
  const { state } = view;
  if (sel.from !== from || sel.to !== to || state.selection.ranges.some((r) => r.empty)) return false;
  view.dispatch(
    state.update(
      state.changeByRange((r) => ({
        changes: [
          { from: r.from, insert: text },
          { from: r.to, insert: close },
        ],
        range: r.anchor <= r.head ? EditorSelection.range(r.from + 1, r.to + 1) : EditorSelection.range(r.to + 1, r.from + 1),
      })),
      { userEvent: "input.type" },
    ),
  );
  return true;
});

/** The kill buffer of macOS's text keys: Ctrl-K, and a word or to the
 * line's edge deleted, are kills; Ctrl-Y (`edit.yank`) puts back the
 * last. The system keeps one for every text box, but the editor does
 * these deletions itself, so the system's never sees them: the editor
 * keeps its own, as the system does (kills one after another, with
 * nothing between, make one; a kill backwards goes in front). At several
 * cursors a kill keeps what each one deleted, and a yank at as many
 * cursors puts each back at its own, as a paste of as many lines does;
 * at another number of cursors, all of it, a line each, at every one. */
let killed: string[] = [];
/** While a kill runs: what it has deleted so far, a piece each change. */
let killing: string[] | null = null;
/** The state a kill left: a kill from its text and cursor adds to the last. */
let afterKill: EditorState | null = null;

/** `del` as a kill: what it deletes goes in the kill buffer. */
function kill(del: (view: EditorView) => boolean, backward: boolean): (view: EditorView) => boolean {
  return (view) => {
    const before = view.state;
    killing = [];
    let pieces: string[] = [];
    let done = false;
    try {
      done = del(view);
    } finally {
      pieces = killing;
      killing = null;
    }
    if (pieces.join("") === "") return done;
    // (one cursor's kill is one piece, however CodeMirror made it)
    if (before.selection.ranges.length === 1) pieces = [pieces.join("")];
    // (other transactions come between, the reader's among them: what
    // counts is that the text and the cursor were left alone)
    const onFromLast = afterKill !== null && before.doc === afterKill.doc && before.selection.eq(afterKill.selection) && killed.length === pieces.length;
    killed = onFromLast ? pieces.map((p, i) => (backward ? p + killed[i]! : killed[i]! + p)) : pieces;
    afterKill = view.state;
    return done;
  };
}

/** What a kill deletes (CodeMirror's command dispatches it: read here). */
export const killBuffer: Extension = EditorView.updateListener.of((update) => {
  if (killing === null || !update.docChanged) return;
  for (const tr of update.transactions) {
    tr.changes.iterChanges((fromA, toA) => {
      if (toA > fromA) killing!.push(tr.startState.doc.sliceString(fromA, toA));
    });
  }
});

/** Ctrl-Y: the last kill typed at the cursor. With nothing killed in the
 * editor, the key is the system's (its buffer has what other text boxes
 * of the page killed). */
function yank(view: EditorView): boolean {
  const { state } = view;
  if (killed.length === 0 || state.readOnly) return false;
  const each = killed.length > 1 && killed.length === state.selection.ranges.length;
  const all = killed.join("\n");
  let i = 0;
  view.dispatch(
    state.update(
      state.changeByRange((r) => {
        const insert = each ? killed[i++]! : all;
        return { changes: { from: r.from, to: r.to, insert }, range: EditorSelection.cursor(r.from + insert.length) };
      }),
      { scrollIntoView: true, userEvent: "input.paste" },
    ),
  );
  return true;
}

/** A command of the table's in a grid table, else `other` (a key's
 * meaning that would break the table there gives way to the table's). */
function orTable(op: Parameters<typeof tableCommand>[0], other: (view: EditorView) => boolean): (view: EditorView) => boolean {
  const table = tableCommand(op);
  return (view) => table(view) || other(view);
}

// ---- the formatting commands (DESIGN, "Commands and keys", "The
// formatting commands"): a block quote, headings, inline code, strikeout,
// a code block, lists, a task's box, an address pasted over words. Which
// line is an item, a heading or code is the reader's to say (the spans,
// where they are current: `leadOfLine`, `headingOf`, `opaque`); where a
// line was typed in since, its text is read as `lists.ts` reads it, only
// to know what to write.

/** Whether `line` is in code, a table, a formula, metadata or HTML (the
 * reader's spans; a line typed in since they were read is as it was): the
 * line commands leave such lines alone. */
function opaque(state: EditorState, line: Line): boolean {
  const syn = syntaxOf(state);
  if (syn === null) return false;
  return reaching(syn, line.from, line.to).some((i) => OPAQUE.includes(named(syn, i)) && syn.startOf(syn.table.start[i]!) <= line.from && syn.endOf(syn.table.end[i]!) >= line.from);
}

/** Whether a line begins a list item, as the reader says. */
function beginsItem(state: EditorState, line: Line): boolean {
  const lead = leadOfLine(state, line);
  return lead !== null && lead.marker !== "";
}

/** The lines a command for blocks acts on, of one range: those a
 * selection touches; at a cursor, its paragraph (the lines around it up
 * to a blank one, a heading, or an item's beginning, which begins its
 * own). */
function blockOf(state: EditorState, r: SelectionRange): [number, number] {
  const doc = state.doc;
  if (!r.empty) {
    const first = doc.lineAt(r.from).number;
    let last = doc.lineAt(r.to).number;
    if (last > first && doc.line(last).from === r.to) last--;
    return [first, last];
  }
  const here = doc.lineAt(r.head);
  if (here.text.trim() === "") return [here.number, here.number];
  const stops = (l: Line) => l.text.trim() === "" || headingAt(l.text, /^ {0,3}/.exec(l.text)![0].length) > 0;
  let first = here.number;
  while (first > 1 && !beginsItem(state, doc.line(first)) && !stops(doc.line(first - 1)) && headingAt(here.text, 0) === 0) first--;
  let last = here.number;
  while (last < doc.lines && !stops(doc.line(last + 1)) && !beginsItem(state, doc.line(last + 1)) && headingAt(here.text, 0) === 0) last++;
  return [first, last];
}

/** The changes that turn `lines` (the editor's) into `texts`, each line
 * changed only where it differs, so that the cursors stay on their text. */
function lineChanges(lines: readonly Line[], texts: readonly string[]): ChangeSpec[] {
  const out: ChangeSpec[] = [];
  lines.forEach((line, i) => {
    const a = line.text;
    const b = texts[i]!;
    if (a === b) return;
    let start = 0;
    while (start < a.length && start < b.length && a[start] === b[start]) start++;
    let end = 0;
    while (end < a.length - start && end < b.length - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
    out.push({ from: line.from + start, to: line.to - end, insert: b.slice(start, b.length - end) });
  });
  return out;
}

/** A command on the beginnings of lines: `rewrite` is given each run of
 * lines the cursors' blocks hold (code and the like left out: a run ends
 * there), with which of them begin an item, and gives their new texts, or
 * null for no change. At several cursors, each one's block, each line
 * once; one change: one undo. */
function linesCommand(rewrite: (texts: string[], items: boolean[]) => string[] | null, how: { say?: string; together?: boolean } = {}): (view: EditorView) => boolean {
  return (view) => {
    const { state } = view;
    if (state.readOnly) return true;
    const numbers = new Set<number>();
    for (const r of state.selection.ranges) {
      const [a, b] = blockOf(state, r);
      for (let n = a; n <= b; n++) numbers.add(n);
    }
    const runs: Line[][] = [];
    let run: Line[] = [];
    for (const n of [...numbers].sort((x, y) => x - y)) {
      const line = state.doc.line(n);
      const skip = opaque(state, line);
      // (`together`: every cursor's lines at once, as one decision: every
      // task ticked when one is not)
      if (!how.together && run.length > 0 && (skip || run[run.length - 1]!.number !== n - 1)) {
        runs.push(run);
        run = [];
      }
      if (!skip) run.push(line);
    }
    if (run.length > 0) runs.push(run);
    const changes: ChangeSpec[] = [];
    for (const lines of runs) {
      const texts = rewrite(
        lines.map((l) => l.text),
        lines.map((l) => beginsItem(state, l)),
      );
      if (texts !== null) changes.push(...lineChanges(lines, texts));
    }
    if (changes.length === 0) {
      if (how.say !== undefined) state.facet(sayFacet)?.(how.say);
      return true;
    }
    view.dispatch({ changes, scrollIntoView: true, userEvent: "input.format" });
    return true;
  };
}

/** Where a heading's `#`s go on a line: after a list's or a quote's
 * beginning, else after up to three spaces. */
function headingColumn(state: EditorState, line: Line): number {
  const lead = leadOfLine(state, line);
  if (lead !== null) return lead.end;
  return /^ {0,3}/.exec(line.text)![0].length;
}

/** The heading a line is in, as the reader says (`heading-1` to
 * `heading-6`): its level, its first line, and a setext heading's
 * underline; where the line was typed in since, its `#`s. Level 0: none. */
function headingOf(state: EditorState, line: Line): { level: number; first: Line; underline: Line | null } {
  const syn = syntaxOf(state);
  if (syn !== null && syn.current(line.from, line.to)) {
    for (const i of reaching(syn, line.from, line.to)) {
      const m = /^heading-([1-6])$/.exec(named(syn, i));
      if (m === null) continue;
      const a = syn.startOf(syn.table.start[i]!);
      const b = syn.endOf(syn.table.end[i]!);
      if (a > line.to || b < line.from) continue;
      const first = state.doc.lineAt(a);
      let last = state.doc.lineAt(b);
      if (b > a && b === last.from) last = state.doc.lineAt(b - 1);
      const setext = last.number > first.number && /^ {0,3}(=+|-+)[ \t]*$/.test(last.text);
      return { level: Number(m[1]), first, underline: setext ? last : null };
    }
    return { level: 0, first: line, underline: null };
  }
  return { level: headingAt(line.text, headingColumn(state, line)), first: line, underline: null };
}

/** A heading of `level` (1 to 6), or plain text (0), on each line the
 * selection touches (at a cursor, its line): the level asked again is
 * plain text. A setext heading becomes an ATX one (its underline goes, its
 * lines joined into one). Not in code. */
function heading(level: number): (view: EditorView) => boolean {
  return (view) => {
    const { state } = view;
    if (state.readOnly) return true;
    const seen = new Set<number>();
    const changes: ChangeSpec[] = [];
    for (const r of state.selection.ranges) {
      const a = state.doc.lineAt(r.from).number;
      let b = state.doc.lineAt(r.to).number;
      if (b > a && state.doc.line(b).from === r.to) b--;
      for (let n = a; n <= b; n++) {
        const line = state.doc.line(n);
        if (seen.has(n) || opaque(state, line)) continue;
        const h = headingOf(state, line);
        if (seen.has(h.first.number)) continue;
        const to = h.level === level ? 0 : level;
        const at = headingColumn(state, h.first);
        if (h.underline === null) {
          seen.add(n);
          if (line.text.trim() === "" && to === 0) continue;
          changes.push(...lineChanges([line], [setHeading(line.text, at, to)]));
          continue;
        }
        for (let k = h.first.number; k <= h.underline.number; k++) seen.add(k);
        const words: string[] = [];
        for (let k = h.first.number; k < h.underline.number; k++) words.push(state.doc.line(k).text.slice(k === h.first.number ? at : 0).trim());
        const text = h.first.text.slice(0, at) + (to === 0 ? "" : "#".repeat(to) + " ") + words.join(" ");
        changes.push({ from: h.first.from, to: h.underline.to, insert: text });
      }
    }
    if (changes.length > 0) view.dispatch({ changes, scrollIntoView: true, userEvent: "input.format" });
    return true;
  };
}

/** Inline code, on and off: around the selection, with backticks enough
 * for those in it; with nothing selected, a pair with the cursor between.
 * In code already (the reader's span, or backticks right around the
 * selection), its backticks go; at the end of one, the cursor leaves it.
 * At several cursors, the plain rule at each (no span asked). */
function inlineCode(view: EditorView): boolean {
  const { state } = view;
  if (state.readOnly) return true;
  const several = state.selection.ranges.length > 1;
  const syn = several ? null : syntaxOf(state);
  const main = state.selection.main;
  if (syn !== null && syn.current(state.doc.lineAt(main.from).from, state.doc.lineAt(main.to).to)) {
    for (const i of reaching(syn, main.from, main.to).reverse()) {
      if (named(syn, i) !== "code") continue;
      const a = syn.startOf(syn.table.start[i]!);
      const b = syn.endOf(syn.table.end[i]!);
      if (a > main.from || b < main.to) continue;
      const open = /^`+/.exec(state.sliceDoc(a, b))![0].length;
      if (main.empty && main.head === b - open) {
        view.dispatch({ selection: { anchor: b }, scrollIntoView: true, userEvent: "select" });
        return true;
      }
      // (a space inside each backtick run, put there for a backtick at
      // the text's edge, goes with it)
      const inner = state.sliceDoc(a + open, b - open);
      const pad = inner.length > 2 && inner.startsWith(" ") && inner.endsWith(" ") && inner.trim().length > 0 ? 1 : 0;
      view.dispatch({
        changes: [
          { from: a, to: a + open + pad },
          { from: b - open - pad, to: b },
        ],
        scrollIntoView: true,
        userEvent: "delete.format",
      });
      return true;
    }
  }
  view.dispatch(
    state.update(
      state.changeByRange((r) => {
        const text = state.sliceDoc(r.from, r.to);
        const forward = r.anchor <= r.head;
        const range = (a: number, b: number) => (a === b ? EditorSelection.cursor(a) : forward ? EditorSelection.range(a, b) : EditorSelection.range(b, a));
        // backticks right around it, as many on each side: taken off
        const before = /`+ ?$/.exec(state.sliceDoc(Math.max(0, r.from - 20), r.from))?.[0] ?? "";
        const after = /^ ?`+/.exec(state.sliceDoc(r.to, r.to + 20))?.[0] ?? "";
        if (!r.empty && before !== "" && before.replace(/ /g, "") === after.replace(/ /g, "")) {
          return {
            changes: [
              { from: r.from - before.length, to: r.from },
              { from: r.to, to: r.to + after.length },
            ],
            range: range(r.from - before.length, r.to - before.length),
          };
        }
        const { open, close } = codeTicks(text);
        return {
          changes: [
            { from: r.from, insert: open },
            { from: r.to, insert: close },
          ],
          range: range(r.from + open.length, r.to + open.length),
        };
      }),
      { scrollIntoView: true, userEvent: "input.format" },
    ),
  );
  return true;
}

/** A fenced code block around the lines of each cursor's block (at a
 * blank line, an empty block with the cursor in it); in a fenced block
 * already (the reader's `code-block`), its fences go. */
function codeBlock(view: EditorView): boolean {
  const { state } = view;
  if (state.readOnly) return true;
  const syn = syntaxOf(state);
  const changes: ChangeSpec[] = [];
  const done = new Set<number>();
  let cursorAt: number | null = null;
  for (const r of state.selection.ranges) {
    // in a fenced block: its fences go
    const block = syn === null ? undefined : reaching(syn, r.from, r.to).find((i) => named(syn, i) === "code-block");
    if (syn !== null && block !== undefined) {
      const first = state.doc.lineAt(syn.startOf(syn.table.start[block]!));
      const end = syn.endOf(syn.table.end[block]!);
      const last = state.doc.lineAt(end > first.from && state.doc.lineAt(end).from === end ? end - 1 : end);
      const fence = /^[ \t>]*(`{3,}|~{3,})/.exec(first.text);
      if (fence === null || done.has(first.number)) continue;
      done.add(first.number);
      changes.push({ from: first.from, to: Math.min(first.to + 1, state.doc.length) });
      if (last.number > first.number && /^[ \t>]*(`{3,}|~{3,})[ \t]*$/.test(last.text)) {
        changes.push({ from: Math.max(last.from - 1, first.to + 1), to: last.to });
      }
      continue;
    }
    const [a, b] = blockOf(state, r);
    if (done.has(a)) continue;
    for (let n = a; n <= b; n++) done.add(n);
    const first = state.doc.line(a);
    const last = state.doc.line(b);
    const texts: string[] = [];
    for (let n = a; n <= b; n++) texts.push(state.doc.line(n).text);
    const fence = fenceFor(texts);
    const prefix = /^(?:[ \t]{0,3}>[ ]?)*[ \t]*/.exec(first.text)![0];
    if (a === b && first.text.trim() === "") {
      changes.push({ from: first.from, to: first.to, insert: `${prefix}${fence}\n${prefix}\n${prefix}${fence}` });
      if (state.selection.ranges.length === 1) cursorAt = first.from + prefix.length * 2 + fence.length + 1;
      continue;
    }
    changes.push({ from: first.from, insert: `${prefix}${fence}\n` }, { from: last.to, insert: `\n${prefix}${fence}` });
  }
  if (changes.length === 0) return true;
  const set = state.changes(changes);
  view.dispatch({ changes: set, ...(cursorAt === null ? {} : { selection: { anchor: cursorAt } }), scrollIntoView: true, userEvent: "input.format" });
  return true;
}

/** The kinds of text an address pasted over is left alone in: its words
 * are code, a formula, an address, markup. */
const NOT_WORDS = [...OPAQUE, "code", "inline-math", "link-destination", "autolink", "wikilink", "raw-html", "html-comment", "raw-tex", "raw-inline", "attributes", "citation-key", "info-string"];

/** An address pasted over selected words makes them a link to it (VS
 * Code's paste as a link; DESIGN, "The formatting commands"): when the
 * clipboard holds one address of the web or of mail (`pastedAddress`), and
 * every selection is words on one line, not an address itself, and not in
 * code, a formula or a link's address. Two steps, so that undo once
 * leaves the address pasted plainly. */
export const linkOnPaste: Extension = EditorView.domEventHandlers({
  paste(event, view) {
    const { state } = view;
    if (plainPastes.has(event)) return false;
    const address = pastedAddress(event.clipboardData?.getData("text/plain") ?? "");
    if (address === null || state.readOnly) return false;
    const ranges = state.selection.ranges;
    const syn = syntaxOf(state);
    const words = (r: SelectionRange) => {
      if (r.empty || state.doc.lineAt(r.from).number !== state.doc.lineAt(r.to).number) return false;
      const text = state.sliceDoc(r.from, r.to);
      if (text.trim() === "" || pastedAddress(text) !== null || /^[a-z][a-z0-9+.-]*:\S/i.test(text.trim())) return false;
      if (syn === null) return true;
      return !reaching(syn, r.from, r.to).some((i) => NOT_WORDS.includes(named(syn, i)) && syn.startOf(syn.table.start[i]!) <= r.from && syn.endOf(syn.table.end[i]!) >= r.to);
    };
    if (!ranges.every(words)) return false;
    event.preventDefault();
    // the paste as it would be: the address in the words' place
    view.dispatch(
      state.update(
        state.changeByRange((r) => ({ changes: { from: r.from, to: r.to, insert: address }, range: EditorSelection.cursor(r.from + address.length) })),
        { scrollIntoView: true, userEvent: "input.paste" },
      ),
    );
    // then the link, a step of its own
    const texts = ranges.map((r) => state.sliceDoc(r.from, r.to));
    let i = 0;
    const now = view.state;
    view.dispatch(
      now.update(
        now.changeByRange((r) => {
          const text = texts[i++]!;
          const at = r.head - address.length;
          const insert = `[${text}](${address})`;
          return { changes: { from: at, to: r.head, insert }, range: EditorSelection.cursor(at + insert.length) };
        }),
        { scrollIntoView: true, userEvent: "input.paste.link", annotations: cm.isolateHistory.of("full") },
      ),
    );
    return true;
  },
});

// ---- a paste of formatted text, and Paste and Match Style (DESIGN, "HTML
// pasted as Markdown")

/** Whether a paste of HTML writes Markdown in a note (the person's
 * settings file's `paste`: on unless it is "plain"). */
export const pasteSetting = Facet.define<boolean, boolean>({ combine: (values) => values[0] ?? true });

/** The largest clipboard of HTML parsed, in characters (UTF-16 units): a
 * larger one is pasted plain, and said. Most of a large one is styles,
 * which cost little; what is converted is bounded by its elements and its
 * text (pastehtml.ts, `PASTE_ELEMENTS_MAX`). */
export const PASTE_HTML_MAX = 50_000_000;

/** Until when (`performance.now()`) the next paste is a plain one: Paste
 * and Match Style's key was pressed and the system's own paste follows. */
let plainUntil = 0;
/** The paste events that are plain ones (none of ours acts on them). */
const plainPastes = new WeakSet<Event>();

/** The conversion (pastehtml.ts: Turndown, fetched at the first paste of
 * HTML, never with the page). */
let converter: typeof import("./pastehtml") | null = null;
let converterLoading: Promise<void> | null = null;

/** The kinds of text a paste of HTML is plain in (as an address pasted
 * over words: code, a formula, an address, markup, front matter). */
function inCode(state: EditorState, r: SelectionRange): boolean {
  const syn = syntaxOf(state);
  if (syn === null) return false;
  return reaching(syn, r.from, r.to).some((i) => {
    if (!NOT_WORDS.includes(named(syn, i))) return false;
    const start = syn.startOf(syn.table.start[i]!);
    const end = syn.endOf(syn.table.end[i]!);
    // (a cursor at code's edge is outside it)
    return r.empty ? start < r.from && end > r.to : start <= r.from && end >= r.to;
  });
}

/** Marks a paste of Paste and Match Style as plain: the first of the
 * paste handlers. */
export const plainPaste: Extension = EditorView.domEventHandlers({
  paste(event) {
    if (performance.now() <= plainUntil) {
      plainUntil = 0;
      plainPastes.add(event);
    }
    return false;
  },
});

/** A paste of HTML (a web page's selection, a document's) in a note's
 * text: its plain text pasted, then, a step of its own, replaced by the
 * HTML as Markdown (pastehtml.ts), so that undo once leaves the plain
 * text. Not over several selections (CodeMirror's paste spreads lines
 * over them), not in code and the like (`inCode`), not when the
 * clipboard has no plain text (an image's paste, images.ts) or its HTML
 * is no more than that text (`htmlToMarkdown` says null, or the same). */
export const htmlPaste: Extension = EditorView.domEventHandlers({
  paste(event, view) {
    const data = event.clipboardData;
    const { state } = view;
    if (data === null || plainPastes.has(event) || state.readOnly || !state.facet(pasteSetting) || state.selection.ranges.length > 1) return false;
    const html = data.getData("text/html");
    const plain = data.getData("text/plain");
    if (html === "" || plain === "" || inCode(state, state.selection.main)) return false;
    event.preventDefault();
    const from = state.selection.main.from;
    view.dispatch(state.update(state.replaceSelection(plain), { scrollIntoView: true, userEvent: "input.paste" }));
    if (html.length > PASTE_HTML_MAX) {
      state.facet(sayFacet)?.(`Pasted as plain text: its formatting is ${(html.length / 1e6).toFixed(1)} million characters, more than the ${PASTE_HTML_MAX / 1e6} million Panda turns into Markdown.`);
      return true;
    }
    const pasted = view.state.doc;
    const to = view.state.selection.main.head;
    const convert = (m: typeof import("./pastehtml")) => {
      // (typed into or changed meanwhile: the plain text stays)
      if (view.state.doc !== pasted) return;
      let md: string | null;
      try {
        md = m.htmlToMarkdown(html, (h) => new DOMParser().parseFromString(h, "text/html"), view.state.facet(indentSetting));
      } catch (e) {
        if (!(e instanceof m.TooLarge)) throw e;
        state.facet(sayFacet)?.(`Pasted as plain text: it has ${e.what} Panda turns into Markdown.`);
        return;
      }
      if (md === null || md === view.state.sliceDoc(from, to)) return;
      view.dispatch(
        view.state.update({
          changes: { from, to, insert: md },
          selection: EditorSelection.cursor(from + md.length),
          scrollIntoView: true,
          userEvent: "input.paste.markdown",
          annotations: cm.isolateHistory.of("full"),
        }),
      );
    };
    if (converter !== null) {
      convert(converter);
    } else {
      converterLoading ??= import("./pastehtml").then(
        (m) => {
          converter = m;
        },
        () => {
          converterLoading = null;
          state.facet(sayFacet)?.("Pasted as plain text: the part of Panda that turns formatting into Markdown could not be fetched.");
        },
      );
      void converterLoading.then(() => {
        if (converter !== null) convert(converter);
      });
    }
    return true;
  },
});

/** Paste and Match Style (`edit.paste_plain`): the clipboard's plain
 * text. Its key on a Mac, Option-Shift-Cmd-V, is the system's own Paste
 * and Match Style (Safari's, Chrome's and Firefox's Edit menu, the Mac
 * application's): the key is left to it and only marks the paste that
 * follows as plain. Anywhere else (another key, the command list) there
 * is no paste to follow: the clipboard is read (`readText`), which the
 * browser may ask the person to allow. */
function pastePlain(view: EditorView): boolean {
  const e = window.event;
  if (e instanceof KeyboardEvent && e.type === "keydown" && e.metaKey && e.altKey && e.shiftKey && !e.ctrlKey && e.code === "KeyV") {
    plainUntil = performance.now() + 1000;
    return false;
  }
  if (view.state.readOnly) return true;
  const say = view.state.facet(sayFacet);
  const refused = "Paste and Match Style: this browser did not let Panda read the clipboard. Paste as usual and undo once: the plain text stays.";
  if (navigator.clipboard?.readText === undefined) {
    say?.(refused);
    return true;
  }
  navigator.clipboard.readText().then(
    (text) => {
      if (text !== "" && !view.state.readOnly) view.dispatch(view.state.update(view.state.replaceSelection(text), { scrollIntoView: true, userEvent: "input.paste" }));
    },
    () => say?.(refused),
  );
  return true;
}

// ---- several cursors and the line keys (DESIGN, "Several cursors")

/** Where a command's answer to the person goes (editor.ts gives the
 * page's notice). */
export const sayFacet = Facet.define<(text: string) => void, ((text: string) => void) | null>({ combine: (v) => v[0] ?? null });

/** A selection made by a command, dispatched (the main one in view); one
 * of more than `MAX_CURSORS` cursors is refused, and said. */
function select(view: EditorView, selection: EditorSelection | null): boolean {
  if (selection === null) return false;
  if (selection.ranges.length > MAX_CURSORS) {
    const n = selection.ranges.length.toLocaleString("en");
    view.state.facet(sayFacet)?.(`That would be ${n} cursors: at more than ${MAX_CURSORS.toLocaleString("en")} each key takes a second or more, so nothing was selected.`);
    return true;
  }
  view.dispatch({ selection, scrollIntoView: true, userEvent: "select" });
  return true;
}

/** Cmd-Option-F: the find panel with its replacement field in use (it is
 * always shown, but where the text cannot be changed). */
function findReplace(view: EditorView): boolean {
  openSearchPanel(view);
  const field = view.dom.querySelector<HTMLInputElement>(".cm-search input[name=replace]");
  if (field !== null) {
    field.focus();
    field.select();
  }
  return true;
}

/** The comment of a note's text, for Cmd-/ (`edit.toggle_comment`, which
 * is CodeMirror's and asks the language's data for it): in a fenced code
 * block of a language known (cursors.ts), its line comment; on a fence's
 * own line nothing (a comment there would end the block); elsewhere
 * HTML's `<!-- -->` around the lines, which Markdown readers keep out of
 * what they show. A getter, so that only a comment's question pays for
 * the spans' look (the language's data is asked of every word's edge). */
export const noteComments: Extension = EditorState.languageData.of((state, pos) => [
  {
    get commentTokens() {
      const html = { block: { open: "<!--", close: "-->" } };
      const syn = syntaxOf(state);
      if (syn === null) return html;
      for (const i of reaching(syn, pos, pos)) {
        if (named(syn, i) !== "code-block") continue;
        const first = state.doc.lineAt(syn.startOf(syn.table.start[i]!));
        const language = fenceLanguage(first.text);
        // (an indented block has no fence: no language)
        if (language === null && !/^[ \t>]*(`{3,}|~{3,})/.test(first.text)) return {};
        const line = state.doc.lineAt(pos);
        const last = state.doc.lineAt(Math.max(first.from, syn.endOf(syn.table.end[i]!) - 1));
        if (line.number === first.number || (line.number === last.number && /^[ \t>]*(`{3,}|~{3,})[ \t]*$/.test(line.text))) return {};
        const token = language === null ? null : lineCommentOf(language);
        return token === null ? {} : { line: token };
      }
      return html;
    },
  },
]);

/** The Shift-Option drag and click (VS Code's column selection): from
 * the main cursor's place, as VS Code's goes from the cursor, to the
 * pointer, a selection on every line between. */
function columnStyle(view: EditorView): MouseSelectionStyle {
  // (a column made just before, still selected, goes on from its corner)
  const last = columns.get(view);
  let start: Column = last !== undefined && last.made.eq(view.state.selection) ? last.start : columnOf(view.state, view.state.selection.main.anchor);
  const at = (e: MouseEvent): Column => {
    const pos = view.posAtCoords({ x: e.clientX, y: e.clientY }, false);
    const c = columnOf(view.state, pos);
    // (beyond the line's end: the column the pointer is at)
    const line = view.state.doc.lineAt(pos);
    const edge = view.coordsAtPos(line.to);
    if (pos === line.to && edge !== null && e.clientX > edge.right) {
      c.col += Math.round((e.clientX - edge.right) / view.defaultCharacterWidth);
    }
    return c;
  };
  return {
    get: (e) => {
      const b = at(e);
      // (no more lines than cursors may be: the column stops growing)
      if (Math.abs(b.line - start.line) >= MAX_CURSORS) return columns.get(view)?.made ?? view.state.selection;
      const made = columnSelection(view.state, start, b);
      columns.set(view, { start, made });
      return made;
    },
    update: (u) => {
      if (u.docChanged) start = { line: u.state.doc.lineAt(u.changes.mapPos(u.startState.doc.line(start.line).from)).number, col: start.col };
    },
  };
}

/** The corner of the column last made with the mouse, and what it made. */
const columns = new WeakMap<EditorView, { start: Column; made: EditorSelection }>();

/** What the mouse does with several cursors, as VS Code (Option on an
 * Apple keyboard, Alt elsewhere): a click with it adds a cursor (on one,
 * takes it away; a drag with it adds a selection), and with Shift too,
 * selects a column from the cursor. Command-click (Ctrl-click) stays
 * the link's (editorlinks.ts). */
export const severalCursors: Extension = [
  EditorState.allowMultipleSelections.of(true),
  EditorView.clickAddsSelectionRange.of((e) => e.altKey && !e.shiftKey && !e.metaKey && !e.ctrlKey),
  EditorView.mouseSelectionStyle.of((view, e) => (e.button === 0 && e.altKey && e.shiftKey && !e.metaKey && !e.ctrlKey ? columnStyle(view) : null)),
];

/** The editor's commands by name. */
export const EDITOR_COMMANDS: Readonly<Record<string, EditorCommand>> = {
  // the cursor
  "cursor.left": { run: cm.cursorCharLeft, prevent: true },
  "cursor.right": { run: cm.cursorCharRight, prevent: true },
  "cursor.up": { run: (v) => stepIntoDrawing(v, false) || cm.cursorLineUp(v), prevent: true },
  "cursor.down": { run: (v) => stepIntoDrawing(v, true) || cm.cursorLineDown(v), prevent: true },
  "cursor.word_left": { run: cm.cursorGroupLeft, prevent: true },
  "cursor.word_right": { run: cm.cursorGroupRight, prevent: true },
  "cursor.line_start": { run: cm.cursorLineBoundaryBackward, prevent: true },
  "cursor.line_end": { run: cm.cursorLineBoundaryForward, prevent: true },
  "cursor.line_left": { run: cm.cursorLineBoundaryLeft, prevent: true },
  "cursor.line_right": { run: cm.cursorLineBoundaryRight, prevent: true },
  "cursor.logical_line_start": { run: cm.cursorLineStart },
  "cursor.logical_line_end": { run: cm.cursorLineEnd },
  "cursor.page_up": { run: cm.cursorPageUp },
  "cursor.page_down": { run: cm.cursorPageDown },
  "cursor.document_start": { run: cm.cursorDocStart },
  "cursor.document_end": { run: cm.cursorDocEnd },
  // the selection
  "select.left": { run: cm.selectCharLeft, prevent: true },
  "select.right": { run: cm.selectCharRight, prevent: true },
  "select.up": { run: cm.selectLineUp, prevent: true },
  "select.down": { run: cm.selectLineDown, prevent: true },
  "select.word_left": { run: cm.selectGroupLeft, prevent: true },
  "select.word_right": { run: cm.selectGroupRight, prevent: true },
  "select.line_start": { run: cm.selectLineBoundaryBackward, prevent: true },
  "select.line_end": { run: cm.selectLineBoundaryForward, prevent: true },
  "select.line_left": { run: cm.selectLineBoundaryLeft, prevent: true },
  "select.line_right": { run: cm.selectLineBoundaryRight, prevent: true },
  "select.logical_line_start": { run: cm.selectLineStart },
  "select.logical_line_end": { run: cm.selectLineEnd },
  "select.page_up": { run: cm.selectPageUp },
  "select.page_down": { run: cm.selectPageDown },
  "select.document_start": { run: cm.selectDocStart },
  "select.document_end": { run: cm.selectDocEnd },
  "select.all": { run: cm.selectAll },
  "select.line": { run: (v) => select(v, lineSelection(v.state)), prevent: true },
  // several cursors (VS Code's keys)
  "cursor.add_above": { run: cm.addCursorAbove, prevent: true },
  "cursor.add_below": { run: cm.addCursorBelow, prevent: true },
  "cursor.line_ends": { run: (v) => select(v, lineEnds(v.state)), prevent: true },
  "select.next_occurrence": { run: selectNextOccurrence, prevent: true },
  "select.all_occurrences": { run: (v) => select(v, allOccurrences(v.state)), prevent: true },
  // deleting
  "delete.left": { run: (v) => deleteBracketPair(v) || deleteIndentStop(v) || cm.deleteCharBackward(v), prevent: true },
  "delete.right": { run: cm.deleteCharForward, prevent: true },
  "delete.word_left": { run: kill(cm.deleteGroupBackward, true), prevent: true },
  "delete.word_right": { run: kill(cm.deleteGroupForward, false), prevent: true },
  "delete.to_line_start": { run: kill(cm.deleteLineBoundaryBackward, true), prevent: true },
  "delete.to_line_end": { run: kill(cm.deleteLineBoundaryForward, false), prevent: true },
  "delete.to_logical_line_end": { run: kill(cm.deleteToLineEnd, false) },
  "delete.line": { run: orTable({ do: "delete-row" }, cm.deleteLine) },
  // changes
  "edit.undo": { run: cm.undo, prevent: true },
  "edit.paste_plain": { run: pastePlain },
  "edit.redo": { run: cm.redo, prevent: true },
  "edit.undo_selection": { run: cm.undoSelection, prevent: true },
  "edit.redo_selection": { run: cm.redoSelection, prevent: true },
  "edit.split_line": { run: cm.splitLine },
  "edit.transpose": { run: cm.transposeChars },
  "edit.yank": { run: yank },
  "edit.toggle_comment": { run: cm.toggleComment, prevent: true },
  // lines
  "line.new": { run: (v) => lineInCell(v) || newLine(v) },
  "line.new_plain": { run: (v) => lineInCell(v) || cm.insertNewlineAndIndent(v) },
  "line.new_below": { run: orTable({ do: "insert-row", below: true }, cm.insertBlankLine) },
  "line.move_up": { run: orTable({ do: "move-row", down: false }, cm.moveLineUp) },
  "line.move_down": { run: orTable({ do: "move-row", down: true }, cm.moveLineDown) },
  "line.copy_up": { run: cm.copyLineUp },
  "line.copy_down": { run: cm.copyLineDown },
  "line.go_to": { run: gotoLine, prevent: true },
  "line.indent": { run: orTable({ do: "move-column", right: true }, indentLines) },
  "line.outdent": { run: orTable({ do: "move-column", right: false }, outdentLines) },
  // Tab and Shift-Tab: never out of the text
  "edit.indent": { run: tabKey(true), prevent: true },
  "edit.outdent": { run: tabKey(false), prevent: true },
  // lists only (false elsewhere: for a person's keymap)
  "list.indent": { run: shiftItems(true) },
  "list.outdent": { run: shiftItems(false) },
  // Markdown
  "format.strong": { run: toggleMark("strong"), prevent: true },
  "format.emphasis": { run: toggleMark("emphasis"), prevent: true },
  "format.link": { run: link, prevent: true },
  "format.strikeout": { run: toggleMark("strikeout"), prevent: true },
  "format.code": { run: inlineCode, prevent: true },
  "format.code_block": { run: codeBlock, prevent: true },
  "format.quote": { run: linesCommand(toggleQuote), prevent: true },
  "format.heading_1": { run: heading(1), prevent: true },
  "format.heading_2": { run: heading(2), prevent: true },
  "format.heading_3": { run: heading(3), prevent: true },
  "format.heading_4": { run: heading(4), prevent: true },
  "format.heading_5": { run: heading(5), prevent: true },
  "format.heading_6": { run: heading(6), prevent: true },
  "format.plain": { run: heading(0), prevent: true },
  "list.bullets": { run: linesCommand((t, i) => relist(t, i, "bullet")), prevent: true },
  "list.numbers": { run: linesCommand((t, i) => relist(t, i, "numbered")), prevent: true },
  "list.tasks": { run: linesCommand((t, i) => relist(t, i, "task")), prevent: true },
  "list.toggle_task": { run: linesCommand(tickTasks, { say: "No task here: “List: make the lines a task list” makes one.", together: true }), prevent: true },
  // grid tables (DESIGN, "Tables in the text"): false outside one, but
  // the conversion of a pipe table and a new table
  "table.next_cell": { run: tableCommand({ do: "next" }) },
  "table.previous_cell": { run: tableCommand({ do: "previous" }) },
  "table.realign": { run: tableCommand({ do: "realign" }) },
  "table.insert_row_above": { run: tableCommand({ do: "insert-row", below: false }) },
  "table.insert_row_below": { run: tableCommand({ do: "insert-row", below: true }) },
  "table.delete_row": { run: tableCommand({ do: "delete-row" }) },
  "table.move_row_up": { run: tableCommand({ do: "move-row", down: false }) },
  "table.move_row_down": { run: tableCommand({ do: "move-row", down: true }) },
  "table.insert_column_left": { run: tableCommand({ do: "insert-column", right: false }) },
  "table.insert_column_right": { run: tableCommand({ do: "insert-column", right: true }) },
  "table.delete_column": { run: tableCommand({ do: "delete-column" }) },
  "table.move_column_left": { run: tableCommand({ do: "move-column", right: false }) },
  "table.move_column_right": { run: tableCommand({ do: "move-column", right: true }) },
  "table.align_default": { run: tableCommand({ do: "align", align: "default" }) },
  "table.align_left": { run: tableCommand({ do: "align", align: "left" }) },
  "table.align_center": { run: tableCommand({ do: "align", align: "center" }) },
  "table.align_right": { run: tableCommand({ do: "align", align: "right" }) },
  "table.to_grid": { run: toGrid, prevent: true },
  "table.insert": { run: newTable, prevent: true },
  // finding in the note
  "find.open": { run: openSearchPanel, prevent: true, inFind: true },
  "find.next": { run: findNext, prevent: true, inFind: true },
  "find.previous": { run: findPrevious, prevent: true, inFind: true },
  "find.replace": { run: findReplace, prevent: true, inFind: true },
  // Escape: the find panel closes; else several cursors become one
  "editor.escape": { run: (v) => closeSearchPanel(v) || cm.simplifySelection(v), inFind: true },
  // Tab moves the focus instead of what it is bound to, and back
  "editor.toggle_tab_focus": { run: cm.toggleTabFocusMode },
};

/** Whether the command `name` is one only a note has (Markdown's: a
 * list's, a format's, a table's, a link followed): absent for a file of
 * code or plain text, from its command list and its keys (DESIGN, "Kinds,
 * and files of text"). */
export function markdownOnly(name: string): boolean {
  return /^(list|format|table)\./.test(name) || name === "link.follow" || name === "link.follow_new_tab";
}

/** The commands of a file of text: a note's, but for Markdown's, and
 * plain where a note's would look for a list, a table or a drawing (Enter
 * keeps the line's indentation, Tab and Shift-Tab indent and outdent). */
const TEXT_COMMANDS: Readonly<Record<string, EditorCommand>> = (() => {
  const plain: Record<string, EditorCommand> = {
    "cursor.up": { run: cm.cursorLineUp, prevent: true },
    "cursor.down": { run: cm.cursorLineDown, prevent: true },
    "delete.line": { run: cm.deleteLine },
    "line.new": { run: cm.insertNewlineAndIndent },
    "line.new_plain": { run: cm.insertNewlineAndIndent },
    "line.new_below": { run: cm.insertBlankLine },
    "line.move_up": { run: cm.moveLineUp },
    "line.move_down": { run: cm.moveLineDown },
    "line.indent": { run: indentLines },
    "line.outdent": { run: outdentLines },
    "edit.indent": { run: insertIndent, prevent: true },
    "edit.outdent": { run: outdentLines, prevent: true },
  };
  return Object.fromEntries(
    Object.entries(EDITOR_COMMANDS)
      .filter(([name]) => !markdownOnly(name))
      .map(([name, c]) => [name, plain[name] ?? c]),
  );
})();

/** Whether the command `name` is one only a TaskPaper outline has. */
export function outlineOnly(name: string): boolean {
  return name.startsWith("outline.");
}

/** Whether the command `name` is there for a document of `kind`: a
 * note's Markdown commands for a note, the outliner's for an outline
 * (and following what is at the cursor for both: a link, a tag). */
export function availableIn(name: string, kind: Kind): boolean {
  if (outlineOnly(name)) return kind === "taskpaper";
  // (TaskPaper has no comment: a `<!--` there would be a note's text)
  if (name === "edit.toggle_comment") return kind !== "taskpaper";
  // a CSV file's: its two views, and the table editor's row and column
  // commands (DESIGN, "CSV files in the table editor")
  if (name.startsWith("csv.")) return kind === "csv";
  // a note's and an outline's two views (DESIGN, "Kinds and views")
  if (name === "view.show_text" || name === "view.show_document") return kind === "markdown" || kind === "taskpaper";
  if (kind === "csv" && CSV_TABLE.test(name)) return true;
  if (notebookOnly(name)) return kind === "notebook";
  // (a note made a notebook: "Save a copy as a notebook")
  if (name === "note.copy_notebook") return kind === "markdown";
  if (name === "link.follow" || name === "view.preview" || name === "view.refresh" || name === "view.contents") return kind !== "text" && kind !== "csv";
  // (a notebook's Markdown cells are Markdown: lists, formats, tables)
  return kind === "markdown" || kind === "notebook" || !markdownOnly(name);
}

/** The table editor's commands a CSV file has: rows and columns
 * inserted, moved and deleted, the editor opened, its menu. */
const CSV_TABLE = /^table\.(insert|move|delete)_(row|column)(_above|_below|_left|_right|_up|_down)?$|^table\.(open_editor|menu)$/;

/** Whether the command `name` is a notebook's own (DESIGN, "Notebooks in
 * the editor"). */
export function notebookOnly(name: string): boolean {
  return name.startsWith("notebook.");
}

/** The commands of a TaskPaper outline (DESIGN, "TaskPaper"): a file of
 * text's, with an outliner's Enter, Tab and Shift-Tab and moves (an item
 * with everything under it), and its own: done, cancelled, a task made a
 * note, sorting by `@due`, archiving, formatting, the filter. */
const OUTLINE_COMMANDS: Readonly<Record<string, EditorCommand>> = {
  ...TEXT_COMMANDS,
  "line.new": { run: outlineNewLine },
  "line.move_up": { run: outlineOp("up") },
  "line.move_down": { run: outlineOp("down") },
  "line.indent": { run: outlineOp("indent", "input.indent") },
  "line.outdent": { run: outlineOp("outdent", "delete.dedent") },
  "edit.indent": { run: outlineOp("indent", "input.indent"), prevent: true },
  "edit.outdent": { run: outlineOp("outdent", "delete.dedent"), prevent: true },
  "editor.escape": { run: (v) => closeSearchPanel(v) || closeFilter(v) || cm.simplifySelection(v), inFind: true },
  "link.follow": { run: (v) => filterByTag(v) },
  "outline.toggle_done": { run: outlineOp("done"), prevent: true },
  "outline.toggle_cancelled": { run: outlineOp("cancelled"), prevent: true },
  "outline.toggle_note": { run: outlineOp("note"), prevent: true },
  "outline.sort_by_due": { run: outlineOp("sort-due"), prevent: true },
  "outline.archive": { run: outlineOp("archive"), prevent: true },
  "outline.format": { run: outlineOp("format"), prevent: true },
  "outline.filter": { run: (v) => openFilter(v), prevent: true },
  "outline.filter_tag": { run: (v) => filterByTag(v) },
};

/** Every command of the text, of every kind: what a keymap may name. */
export const ALL_EDITOR_COMMANDS: Readonly<Record<string, EditorCommand>> = { ...OUTLINE_COMMANDS, ...EDITOR_COMMANDS };

/** The editor's commands for a document of `kind`. */
export function commandsOf(kind: Kind): Readonly<Record<string, EditorCommand>> {
  return kind === "markdown" || kind === "notebook" ? EDITOR_COMMANDS : kind === "taskpaper" ? OUTLINE_COMMANDS : TEXT_COMMANDS;
}

/** Every command's name for people, as the command list shows it (DESIGN,
 * "The command list"): the text's commands above and the page's (main.ts),
 * a command without one is listed by its name. */
export const TITLES: Readonly<Record<string, string>> = {
  "cursor.left": "Cursor: a character left",
  "cursor.right": "Cursor: a character right",
  "cursor.up": "Cursor: a line up",
  "cursor.down": "Cursor: a line down",
  "cursor.word_left": "Cursor: a word left",
  "cursor.word_right": "Cursor: a word right",
  "cursor.line_start": "Cursor: to the line’s start",
  "cursor.line_end": "Cursor: to the line’s end",
  "cursor.line_left": "Cursor: to the line’s left edge",
  "cursor.line_right": "Cursor: to the line’s right edge",
  "cursor.logical_line_start": "Cursor: to the paragraph line’s start",
  "cursor.logical_line_end": "Cursor: to the paragraph line’s end",
  "cursor.page_up": "Cursor: a page up",
  "cursor.page_down": "Cursor: a page down",
  "cursor.document_start": "Cursor: to the note’s start",
  "cursor.document_end": "Cursor: to the note’s end",
  "select.left": "Select: a character left",
  "select.right": "Select: a character right",
  "select.up": "Select: a line up",
  "select.down": "Select: a line down",
  "select.word_left": "Select: a word left",
  "select.word_right": "Select: a word right",
  "select.line_start": "Select: to the line’s start",
  "select.line_end": "Select: to the line’s end",
  "select.line_left": "Select: to the line’s left edge",
  "select.line_right": "Select: to the line’s right edge",
  "select.logical_line_start": "Select: to the paragraph line’s start",
  "select.logical_line_end": "Select: to the paragraph line’s end",
  "select.page_up": "Select: a page up",
  "select.page_down": "Select: a page down",
  "select.document_start": "Select: to the note’s start",
  "select.document_end": "Select: to the note’s end",
  "select.all": "Select: all",
  "select.line": "Select: the line (again: the next line too)",
  "cursor.add_above": "Cursors: add a cursor above",
  "cursor.add_below": "Cursors: add a cursor below",
  "cursor.line_ends": "Cursors: a cursor at the end of each selected line",
  "select.next_occurrence": "Cursors: select the word, or add the next occurrence",
  "select.all_occurrences": "Cursors: select every occurrence",
  "delete.left": "Delete: the character before",
  "delete.right": "Delete: the character after",
  "delete.word_left": "Delete: the word before",
  "delete.word_right": "Delete: the word after",
  "delete.to_line_start": "Delete: to the line’s start",
  "delete.to_line_end": "Delete: to the line’s end",
  "delete.to_logical_line_end": "Delete: to the paragraph line’s end",
  "delete.line": "Delete: the line (in a grid table, the row)",
  "edit.undo": "Undo",
  "edit.redo": "Redo",
  "edit.paste_plain": "Paste and Match Style",
  "edit.undo_selection": "Undo the selection’s change (the last cursor added)",
  "edit.redo_selection": "Redo the selection’s change",
  "edit.split_line": "Split the line at the cursor",
  "edit.transpose": "Swap the characters around the cursor",
  "edit.yank": "Put back what was deleted last",
  "edit.toggle_comment": "Comment the lines out, or in",
  "line.new": "A new line (a list or a quote goes on)",
  "line.new_plain": "A new line",
  "line.new_below": "A new line below (in a grid table, a row)",
  "line.move_up": "Move the line up (in a grid table, the row)",
  "line.move_down": "Move the line down (in a grid table, the row)",
  "line.copy_up": "Copy the line up",
  "line.copy_down": "Copy the line down",
  "line.go_to": "Go to a line by its number…",
  "line.indent": "Indent the lines (in a grid table, move the column right)",
  "line.outdent": "Outdent the lines (in a grid table, move the column left)",
  "edit.indent": "Tab: indent (in a grid table, the next cell)",
  "edit.outdent": "Shift-Tab: outdent (in a grid table, the cell before)",
  "list.indent": "List: move the items in",
  "list.outdent": "List: move the items out",
  "format.strong": "Format: strong",
  "format.emphasis": "Format: emphasis",
  "format.link": "Format: a link",
  "format.strikeout": "Format: strikeout",
  "format.code": "Format: inline code",
  "format.code_block": "Format: a code block (again: the fences off)",
  "format.quote": "Format: toggle block quote",
  "format.heading_1": "Format: heading 1 (again: plain text)",
  "format.heading_2": "Format: heading 2 (again: plain text)",
  "format.heading_3": "Format: heading 3 (again: plain text)",
  "format.heading_4": "Format: heading 4 (again: plain text)",
  "format.heading_5": "Format: heading 5 (again: plain text)",
  "format.heading_6": "Format: heading 6 (again: plain text)",
  "format.plain": "Format: plain text, no heading",
  "list.bullets": "List: make the lines a bullet list (again: plain)",
  "list.numbers": "List: make the lines a numbered list (again: plain)",
  "list.tasks": "List: make the lines a task list (again: plain)",
  "list.toggle_task": "List: tick the task, or untick it",
  "table.next_cell": "Table: the next cell",
  "table.previous_cell": "Table: the cell before",
  "table.realign": "Table: realign",
  "table.insert_row_above": "Table: insert a row above",
  "table.insert_row_below": "Table: insert a row below",
  "table.delete_row": "Table: delete the row",
  "table.move_row_up": "Table: move the row up",
  "table.move_row_down": "Table: move the row down",
  "table.insert_column_left": "Table: insert a column left",
  "table.insert_column_right": "Table: insert a column right",
  "table.delete_column": "Table: delete the column",
  "table.move_column_left": "Table: move the column left",
  "table.move_column_right": "Table: move the column right",
  "table.align_default": "Table: align the column by default",
  "table.align_left": "Table: align the column left",
  "table.align_center": "Table: centre the column",
  "table.align_right": "Table: align the column right",
  "table.to_grid": "Table: make the pipe table a grid table",
  "table.insert": "Table: insert a new table",
  "table.open_editor": "Table: open the table editor",
  "csv.show_text": "Show as text",
  "csv.show_table": "Show as table",
  "view.show_text": "Show as text",
  "view.show_document": "Show as document",
  "view.whitespace": "View: show whitespace (on or off)",
  "table.merge": "Table: merge the selected cells",
  "table.split": "Table: split the merged cell",
  "table.row_head": "Table: make the row a head row",
  "table.row_body": "Table: make the row a body row",
  "table.row_foot": "Table: make the row a foot row",
  "table.menu": "Table: the menu of the selected cells",
  "find.open": "Find in the note",
  "find.next": "Find the next",
  "find.previous": "Find the one before",
  "find.replace": "Replace in the note",
  "editor.escape": "Escape: close the find panel, or one cursor",
  "editor.toggle_tab_focus": "Tab moves the focus (on or off)",
  "note.quick_open": "Open a file by name",
  "note.search": "Search the text of every note",
  "note.save": "Save (typing is saved as it is typed; formats the note when format_on_save is on)",
  "note.format": "Format Document",
  "link.follow": "Follow the link at the cursor (in an outline: filter by the tag)",
  "link.follow_new_tab": "Follow the link at the cursor in a new tab",
  "outline.toggle_done": "Outline: mark done, or not done",
  "outline.toggle_cancelled": "Outline: mark cancelled, or not",
  "outline.toggle_note": "Outline: a task made a note, or a note a task",
  "outline.sort_by_due": "Outline: sort the project’s items by @due",
  "outline.archive": "Outline: archive what is done or cancelled",
  "outline.format": "Outline: format the file",
  "outline.filter": "Outline: filter by a query…",
  "outline.filter_tag": "Outline: filter by the tag at the cursor",
  "outline.copy_markdown": "Outline: save a copy as Markdown",
  "notebook.new_cell": "Notebook: a new code cell below this cell",
  "notebook.copy_markdown": "Notebook: save a copy as Markdown",
  "notebook.live": "Notebook: open this cell’s output live",
  "notebook.connect": "Notebook: connect to a Jupyter server…",
  "notebook.run_next": "Notebook: run this cell and go to the next",
  "notebook.run": "Notebook: run this cell",
  "notebook.run_all": "Notebook: run all cells",
  "notebook.run_above": "Notebook: run above",
  "notebook.run_below": "Notebook: run below",
  "notebook.run_from_here": "Notebook: run from here",
  "notebook.interrupt": "Notebook: interrupt the kernel",
  "notebook.restart": "Notebook: restart the kernel",
  "notebook.disconnect": "Notebook: disconnect from the kernel",
  "notebook.shutdown": "Notebook: shut the kernel down",
  "note.copy_notebook": "Save a copy as a notebook",
  "git.commit": "Git: commit…",
  "git.discard": "Git: discard this note’s changes…",
  "git.sync": "Git: sync now",
  "git.stop": "Git: stop syncing",
  "git.key": "Git: Panda’s SSH key…",
  "library.trust": "Trust this library",
  "library.restrict": "Restrict this library",
  "library.plugins": "Plugins of this library…",
  "library.switch": "Switch library…",
  "library.manual": "Open Panda’s manual (Panda Help)",
  "commands.show": "Show every command",
  "settings.show": "Settings: the text’s size, light or dark, and the file",
  "tab.new": "Tab: open a file in a new tab…",
  "tab.close": "Tab: close this tab",
  "tab.keep": "Tab: keep this tab open",
  "tab.next": "Tab: the next tab",
  "tab.previous": "Tab: the tab before",
  "tab.move_left": "Tab: move this tab left",
  "tab.move_right": "Tab: move this tab right",
  "tab.reopen": "Tab: reopen the tab closed last",
  "tab.show_1": "Tab: the first tab",
  "tab.show_2": "Tab: the second tab",
  "tab.show_3": "Tab: the third tab",
  "tab.show_4": "Tab: the fourth tab",
  "tab.show_5": "Tab: the fifth tab",
  "tab.show_6": "Tab: the sixth tab",
  "tab.show_7": "Tab: the seventh tab",
  "tab.show_8": "Tab: the eighth tab",
  "tab.show_9": "Tab: the ninth tab",
  "tab.show_last": "Tab: the last tab",
  "debug.record": "Turn the event record on or off",
  "debug.report": "Save a report (for an issue)",
  "view.right": "View: show or close the right sidebar",
  "view.preview": "View: show or hide the preview",
  "view.refresh": "View: refresh the preview, and the files it includes",
  "view.site": "View: Site view or preview (a note or notebook of a para site)",
  "view.contents": "View: this note’s contents in the right sidebar (again: closed)",
  "view.history": "View: this note’s history in the right sidebar (again: closed)",
  "view.files": "View: show or hide the files",
  "view.hide_markup": "View: hide markup away from the cursor (on or off)",
  "view.follow": "View: reading follows writing (on or off)",
  "view.spelling": "Check spelling (on or off)",
  "files.new_note": "Files: a new note beside the chosen one",
  "files.new_folder": "Files: a new folder beside the chosen note",
  "files.rename": "Files: rename the chosen note or folder",
  "files.move": "Files: move the chosen note or folder",
  "files.duplicate": "Files: duplicate the chosen file",
  "files.remove": "Files: remove the chosen note or folder",
  "files.removed": "Files: the notes removed, and the renames",
  // (in an application, the words of its own system: places.ts)
  "files.reveal": "Files: reveal the chosen note or folder in Finder, File Explorer or the file manager",
  "files.copy_path": "Files: copy the path of the chosen note or folder",
  "files.copy_relative_path": "Files: copy the relative path of the chosen note or folder",
};
