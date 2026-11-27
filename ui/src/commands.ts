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
