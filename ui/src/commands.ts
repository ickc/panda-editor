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
import { closeSearchPanel, findNext, findPrevious, openSearchPanel } from "@codemirror/search";
import { countColumn, EditorSelection, EditorState, type Extension, type Line } from "@codemirror/state";
import { EditorView } from "@codemirror/view";

import { entered, type Lead, leadOf, shift } from "./lists";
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
  const sel = state.selection.main;
  if (!sel.empty || state.selection.ranges.length > 1) return cm.insertNewlineAndIndent(view);
  const line = state.doc.lineAt(sel.head);
  const lead = leadOfLine(state, line);
  const e = lead === null ? null : entered(line.text, sel.head - line.from);
  if (lead === null || e === null || e.kind === "plain") return cm.insertNewlineAndIndent(view);
  if (e.kind === "continue") {
    view.dispatch({
      changes: { from: sel.head, insert: e.insert },
      selection: { anchor: sel.head + e.insert.length },
      scrollIntoView: true,
      userEvent: "input",
    });
    return true;
  }
  const out = lead.marker === "" ? 0 : shift(lead, above(state, line.number), false);
  const at = line.from + lead.markerAt;
  view.dispatch({
    changes: out < 0 ? { from: at + out, to: at } : { from: line.from + e.from, to: line.to },
    scrollIntoView: true,
    userEvent: "delete",
  });
  return true;
}

/** Tab and Shift-Tab in a list: the items the selection touches go a
 * level in (under the item before them) or out; where they cannot move,
 * nothing happens, and the key is the list's all the same. Not at a list:
 * false. */
function shiftItems(inward: boolean): (view: EditorView) => boolean {
  return (view) => {
    const { state } = view;
    const sel = state.selection.main;
    const first = state.doc.lineAt(sel.from).number;
    const last = state.doc.lineAt(sel.to).number;
    let delta: number | null = null;
    for (let n = first; n <= last && delta === null; n++) {
      const line = state.doc.line(n);
      const lead = leadOfLine(state, line);
      if (lead !== null && lead.marker !== "") delta = shift(lead, above(state, n), inward);
    }
    if (delta === null) return false;
    const changes = [];
    for (let n = first; n <= last && delta !== 0; n++) {
      const line = state.doc.line(n);
      if (line.text.trim() === "") continue;
      const at = line.from + (leadOf(line.text)?.quote ?? 0);
      if (delta > 0) changes.push({ from: at, insert: " ".repeat(delta) });
      else {
        const have = /^ */.exec(state.sliceDoc(at, line.to))![0].length;
        if (have > 0) changes.push({ from: at, to: at + Math.min(-delta, have) });
      }
    }
    // (nowhere to go: the key is the list's all the same)
    if (changes.length > 0) view.dispatch({ changes, scrollIntoView: true, userEvent: inward ? "input.indent" : "delete.dedent" });
    return true;
  };
}

/** The width of a level of indentation, in spaces. */
const INDENT = 4;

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
  const changes = touchedLines(state)
    .filter((l) => l.text.trim() !== "")
    .map((l) => ({ from: l.from, insert: " ".repeat(INDENT) }));
  if (changes.length > 0) view.dispatch({ changes, scrollIntoView: true, userEvent: "input.indent" });
  return true;
}

/** The touched lines a level out: up to a level of spaces, or one tab,
 * from each one's beginning; nothing to take, nothing happens. */
function outdentLines(view: EditorView): boolean {
  const { state } = view;
  if (state.readOnly) return true;
  const changes = [];
  for (const l of touchedLines(state)) {
    const take = l.text.startsWith("\t") ? 1 : Math.min(INDENT, /^ */.exec(l.text)![0].length);
    if (take > 0) changes.push({ from: l.from, to: l.from + take });
  }
  if (changes.length > 0) view.dispatch({ changes, scrollIntoView: true, userEvent: "delete.dedent" });
  return true;
}

/** Spaces from each cursor to the next tab stop (every `INDENT` columns);
 * a selection's lines go a level in instead. */
function insertIndent(view: EditorView): boolean {
  const { state } = view;
  if (state.readOnly) return true;
  if (state.selection.ranges.some((r) => !r.empty)) return indentLines(view);
  view.dispatch(
    state.update(
      state.changeByRange((r) => {
        const line = state.doc.lineAt(r.head);
        const column = countColumn(line.text, state.tabSize, r.head - line.from);
        const insert = " ".repeat(INDENT - (column % INDENT));
        return { changes: { from: r.head, insert }, range: EditorSelection.cursor(r.head + insert.length) };
      }),
      { scrollIntoView: true, userEvent: "input.indent" },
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
    if (view.state.selection.ranges.length === 1 && items(view)) return true;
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

/** Strong (`**`) or emphasis (`*`), on and off: around the selection; with
 * nothing selected, the pair with the cursor between. At the end of one
 * already there the cursor leaves it (so the key, the words, the key
 * again writes strong words and goes on plain); inside one, or with its
 * text selected, its markers go. */
function toggleMark(kind: "strong" | "emphasis"): (view: EditorView) => boolean {
  const mark = kind === "strong" ? "**" : "*";
  const width = mark.length;
  return (view) => {
    const { state } = view;
    if (state.selection.ranges.length > 1) return true;
    const sel = state.selection.main;
    // spaces at the selection's ends stay outside
    let { from, to } = sel;
    if (!sel.empty) {
      while (from < to && /\s/.test(state.sliceDoc(from, from + 1))) from++;
      while (to > from && /\s/.test(state.sliceDoc(to - 1, to))) to--;
      if (from === to) return true;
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
    const stars = Math.min(count(state, from, "*", false), count(state, to, "*", true));
    if (kind === "strong" ? stars >= 2 : stars % 2 === 1) return remove(from - width, to);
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
      const after = count(state, to, "*", true);
      if (kind === "strong" ? after >= 2 : after % 2 === 1) {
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

/** A link: around the selection, the cursor where its address goes; a
 * selected address goes where the address goes, the cursor where the
 * text does; with nothing selected, `[]()` with the cursor in the
 * brackets. */
function link(view: EditorView): boolean {
  const { state } = view;
  if (state.selection.ranges.length > 1) return true;
  const sel = state.selection.main;
  const text = state.sliceDoc(sel.from, sel.to);
  const address = /^(?:https?:\/\/|mailto:)\S+$/.test(text);
  const insert = sel.empty ? "[]()" : address ? `[](${text})` : `[${text}]()`;
  view.dispatch({
    changes: { from: sel.from, to: sel.to, insert },
    selection: { anchor: sel.from + (sel.empty || address ? 1 : text.length + 3) },
    scrollIntoView: true,
    userEvent: "input",
  });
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
  if (view.state.selection.ranges.length > 1 || sel.from !== from || sel.to !== to) return false;
  view.dispatch({
    changes: [
      { from, insert: text },
      { from: to, insert: close },
    ],
    selection: sel.anchor <= sel.head ? EditorSelection.range(from + 1, to + 1) : EditorSelection.range(to + 1, from + 1),
    userEvent: "input.type",
  });
  return true;
});

/** The kill buffer of macOS's text keys: Ctrl-K, and a word or to the
 * line's edge deleted, are kills; Ctrl-Y (`edit.yank`) puts back the
 * last. The system keeps one for every text box, but the editor does
 * these deletions itself, so the system's never sees them: the editor
 * keeps its own, as the system does (kills one after another, with
 * nothing between, make one; a kill backwards goes in front). */
let killed = "";
/** While a kill runs: what it has deleted so far. */
let killing: string | null = null;
/** The state a kill left: a kill from its text and cursor adds to the last. */
let afterKill: EditorState | null = null;

/** `del` as a kill: what it deletes goes in the kill buffer. */
function kill(del: (view: EditorView) => boolean, backward: boolean): (view: EditorView) => boolean {
  return (view) => {
    const before = view.state;
    killing = "";
    let text = "";
    let done = false;
    try {
      done = del(view);
    } finally {
      text = killing;
      killing = null;
    }
    if (text === "") return done;
    // (other transactions come between, the reader's among them: what
    // counts is that the text and the cursor were left alone)
    const onFromLast = afterKill !== null && before.doc === afterKill.doc && before.selection.eq(afterKill.selection);
    killed = onFromLast ? (backward ? text + killed : killed + text) : text;
    afterKill = view.state;
    return done;
  };
}

/** What a kill deletes (CodeMirror's command dispatches it: read here). */
export const killBuffer: Extension = EditorView.updateListener.of((update) => {
  if (killing === null || !update.docChanged) return;
  for (const tr of update.transactions) {
    tr.changes.iterChanges((fromA, toA) => {
      killing += tr.startState.doc.sliceString(fromA, toA);
    });
  }
});

/** Ctrl-Y: the last kill typed at the cursor. With nothing killed in the
 * editor, the key is the system's (its buffer has what other text boxes
 * of the page killed). */
function yank(view: EditorView): boolean {
  if (killed === "" || view.state.readOnly) return false;
  view.dispatch(view.state.replaceSelection(killed), { scrollIntoView: true, userEvent: "input.paste" });
  return true;
}

/** A command of the table's in a grid table, else `other` (a key's
 * meaning that would break the table there gives way to the table's). */
function orTable(op: Parameters<typeof tableCommand>[0], other: (view: EditorView) => boolean): (view: EditorView) => boolean {
  const table = tableCommand(op);
  return (view) => table(view) || other(view);
}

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
  // deleting
  "delete.left": { run: (v) => deleteBracketPair(v) || cm.deleteCharBackward(v), prevent: true },
  "delete.right": { run: cm.deleteCharForward, prevent: true },
  "delete.word_left": { run: kill(cm.deleteGroupBackward, true), prevent: true },
  "delete.word_right": { run: kill(cm.deleteGroupForward, false), prevent: true },
  "delete.to_line_start": { run: kill(cm.deleteLineBoundaryBackward, true), prevent: true },
  "delete.to_line_end": { run: kill(cm.deleteLineBoundaryForward, false), prevent: true },
  "delete.to_logical_line_end": { run: kill(cm.deleteToLineEnd, false) },
  "delete.line": { run: orTable({ do: "delete-row" }, cm.deleteLine) },
  // changes
  "edit.undo": { run: cm.undo, prevent: true },
  "edit.redo": { run: cm.redo, prevent: true },
  "edit.undo_selection": { run: cm.undoSelection, prevent: true },
  "edit.redo_selection": { run: cm.redoSelection, prevent: true },
  "edit.split_line": { run: cm.splitLine },
  "edit.transpose": { run: cm.transposeChars },
  "edit.yank": { run: yank },
  // lines
  "line.new": { run: (v) => lineInCell(v) || newLine(v) },
  "line.new_plain": { run: (v) => lineInCell(v) || cm.insertNewlineAndIndent(v) },
  "line.new_below": { run: orTable({ do: "insert-row", below: true }, cm.insertBlankLine) },
  "line.move_up": { run: orTable({ do: "move-row", down: false }, cm.moveLineUp) },
  "line.move_down": { run: orTable({ do: "move-row", down: true }, cm.moveLineDown) },
  "line.copy_up": { run: cm.copyLineUp },
  "line.copy_down": { run: cm.copyLineDown },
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
  // a CSV file's: its two views, and the table editor's row and column
  // commands (DESIGN, "CSV files in the table editor")
  if (name.startsWith("csv.")) return kind === "csv";
  if (kind === "csv" && CSV_TABLE.test(name)) return true;
  if (notebookOnly(name)) return kind === "notebook";
  // (a note made a notebook: "Save a copy as a notebook")
  if (name === "note.copy_notebook") return kind === "markdown";
  if (name === "link.follow" || name === "view.preview" || name === "view.contents") return kind !== "text" && kind !== "csv";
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
  "cursor.line_start": "Cursor: to the line's start",
  "cursor.line_end": "Cursor: to the line's end",
  "cursor.line_left": "Cursor: to the line's left edge",
  "cursor.line_right": "Cursor: to the line's right edge",
  "cursor.logical_line_start": "Cursor: to the paragraph line's start",
  "cursor.logical_line_end": "Cursor: to the paragraph line's end",
  "cursor.page_up": "Cursor: a page up",
  "cursor.page_down": "Cursor: a page down",
  "cursor.document_start": "Cursor: to the note's start",
  "cursor.document_end": "Cursor: to the note's end",
  "select.left": "Select: a character left",
  "select.right": "Select: a character right",
  "select.up": "Select: a line up",
  "select.down": "Select: a line down",
  "select.word_left": "Select: a word left",
  "select.word_right": "Select: a word right",
  "select.line_start": "Select: to the line's start",
  "select.line_end": "Select: to the line's end",
  "select.line_left": "Select: to the line's left edge",
  "select.line_right": "Select: to the line's right edge",
  "select.logical_line_start": "Select: to the paragraph line's start",
  "select.logical_line_end": "Select: to the paragraph line's end",
  "select.page_up": "Select: a page up",
  "select.page_down": "Select: a page down",
  "select.document_start": "Select: to the note's start",
  "select.document_end": "Select: to the note's end",
  "select.all": "Select: all",
  "delete.left": "Delete: the character before",
  "delete.right": "Delete: the character after",
  "delete.word_left": "Delete: the word before",
  "delete.word_right": "Delete: the word after",
  "delete.to_line_start": "Delete: to the line's start",
  "delete.to_line_end": "Delete: to the line's end",
  "delete.to_logical_line_end": "Delete: to the paragraph line's end",
  "delete.line": "Delete: the line (in a grid table, the row)",
  "edit.undo": "Undo",
  "edit.redo": "Redo",
  "edit.undo_selection": "Undo the selection's change",
  "edit.redo_selection": "Redo the selection's change",
  "edit.split_line": "Split the line at the cursor",
  "edit.transpose": "Swap the characters around the cursor",
  "edit.yank": "Put back what was deleted last",
  "line.new": "A new line (a list or a quote goes on)",
  "line.new_plain": "A new line",
  "line.new_below": "A new line below (in a grid table, a row)",
  "line.move_up": "Move the line up (in a grid table, the row)",
  "line.move_down": "Move the line down (in a grid table, the row)",
  "line.copy_up": "Copy the line up",
  "line.copy_down": "Copy the line down",
  "line.indent": "Indent the lines (in a grid table, move the column right)",
  "line.outdent": "Outdent the lines (in a grid table, move the column left)",
  "edit.indent": "Tab: indent (in a grid table, the next cell)",
  "edit.outdent": "Shift-Tab: outdent (in a grid table, the cell before)",
  "list.indent": "List: move the items in",
  "list.outdent": "List: move the items out",
  "format.strong": "Format: strong",
  "format.emphasis": "Format: emphasis",
  "format.link": "Format: a link",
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
  "table.merge": "Table: merge the selected cells",
  "table.split": "Table: split the merged cell",
  "table.row_head": "Table: make the row a head row",
  "table.row_body": "Table: make the row a body row",
  "table.row_foot": "Table: make the row a foot row",
  "table.menu": "Table: the menu of the selected cells",
  "find.open": "Find in the note",
  "find.next": "Find the next",
  "find.previous": "Find the one before",
  "editor.escape": "Escape: close the find panel, or one cursor",
  "editor.toggle_tab_focus": "Tab moves the focus (on or off)",
  "note.quick_open": "Open a file by name",
  "note.search": "Search the text of every note",
  "note.save": "Save (typing is saved as it is typed)",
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
  "notebook.interrupt": "Notebook: interrupt the kernel",
  "notebook.restart": "Notebook: restart the kernel",
  "notebook.disconnect": "Notebook: disconnect from the kernel",
  "notebook.shutdown": "Notebook: shut the kernel down",
  "note.copy_notebook": "Save a copy as a notebook",
  "library.trust": "Trust this library",
  "library.restrict": "Restrict this library",
  "commands.show": "Show every command",
  "tab.new": "Tab: open a file in a new tab…",
  "tab.close": "Tab: close this tab",
  "tab.keep": "Tab: keep this tab open",
  "tab.next": "Tab: the next tab",
  "tab.previous": "Tab: the tab before",
  "tab.move_left": "Tab: move this tab left",
  "tab.move_right": "Tab: move this tab right",
  "debug.record": "Turn the event record on or off",
  "debug.report": "Save a report (for an issue)",
  "view.right": "View: show or close the right sidebar",
  "view.preview": "View: show or hide the preview",
  "view.contents": "View: this note’s contents in the right sidebar (again: closed)",
  "view.history": "View: this note’s history in the right sidebar (again: closed)",
  "view.files": "View: show or hide the files",
  "view.hide_markup": "View: hide markup away from the cursor (on or off)",
  "view.follow": "View: reading follows writing (on or off)",
  "files.new_note": "Files: a new note beside the chosen one",
  "files.new_folder": "Files: a new folder beside the chosen note",
  "files.rename": "Files: rename the chosen note or folder",
  "files.move": "Files: move the chosen note or folder",
  "files.remove": "Files: remove the chosen note or folder",
  "files.removed": "Files: the notes removed, and the renames",
};
