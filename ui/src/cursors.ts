// Several cursors, as VS Code has them (DESIGN, "Several cursors"): the
// selections its keys and its mouse make, worked out from the editor's
// state alone, so that Node can test them (ui/tests/cursors.test.mjs).
// The commands that dispatch them are in commands.ts.

import { CharCategory, countColumn, EditorSelection, type EditorState, findColumn, type SelectionRange } from "@codemirror/state";

/** The most cursors a command makes at once (Cmd-Shift-L, Shift-Option-I,
 * a column). Measured (DESIGN, "Several cursors", "How many"): a key at
 * every cursor costs CodeMirror time that grows as the square of their
 * number (its `changeByRange` maps every range through every other's
 * change); at 3,000 a key took 0.41 to 0.51 s in WebKit and Chromium
 * (1 s in Firefox), at 5,000 1.1 to 3.4 s, at 20,000 20 to 28 s. So
 * 3,000, just before a key stops being typing. */
export const MAX_CURSORS = 3000;

/** Cmd-L (VS Code's "select current line"): each selection grows to the
 * whole lines it touches, with the line break after them; a selection
 * that is whole lines already takes the next line too. */
export function lineSelection(state: EditorState): EditorSelection {
  const { doc } = state;
  const ranges = state.selection.ranges.map((r) => {
    const first = doc.lineAt(r.from);
    let last = doc.lineAt(r.to);
    // (whole lines already, ending at a line's beginning: that line too;
    // a selection that ends at a line's beginning otherwise stops before it)
    const whole = !r.empty && r.from === first.from && r.to === last.from;
    if (!r.empty && r.to === last.from && !whole) last = doc.lineAt(r.to - 1);
    return EditorSelection.range(first.from, Math.min(last.to + 1, doc.length));
  });
  return EditorSelection.create(ranges, state.selection.mainIndex);
}

/** Shift-Option-I (VS Code's "insert cursor at end of each line
 * selected"): a cursor at the end of every line a selection touches (a
 * selection that ends at a line's very beginning does not touch it). */
export function lineEnds(state: EditorState): EditorSelection {
  const { doc } = state;
  const ends: SelectionRange[] = [];
  let main = 0;
  for (const [i, r] of state.selection.ranges.entries()) {
    const first = doc.lineAt(r.from).number;
    let last = doc.lineAt(r.to).number;
    if (last > first && doc.line(last).from === r.to) last--;
    for (let n = first; n <= last; n++) {
      // (the main selection's cursor is on its last line)
      if (i === state.selection.mainIndex) main = ends.length;
      ends.push(EditorSelection.cursor(doc.line(n).to));
    }
  }
  return EditorSelection.create(ends, main);
}

/** Whether `from`..`to` is a whole word: no word's character right
 * before or after it. */
function wholeWord(state: EditorState, from: number, to: number): boolean {
  const cat = state.charCategorizer(from);
  return (
    (from === 0 || cat(state.sliceDoc(from - 1, from)) !== CharCategory.Word) &&
    (to === state.doc.length || cat(state.sliceDoc(to, to + 1)) !== CharCategory.Word)
  );
}

/** Cmd-Shift-L (VS Code's "select all occurrences"): a selection at every
 * occurrence of the main selection's text (case counts, as for Cmd-D);
 * with nothing selected, of the word at the cursor, as a whole word.
 * Null when there is nothing to look for. */
export function allOccurrences(state: EditorState): EditorSelection | null {
  const main = state.selection.main;
  const word = state.wordAt(main.head);
  const range = main.empty ? word : main;
  if (range === null || range.empty) return null;
  // (a selection that is exactly a word matches whole words only: so
  // CodeMirror's Cmd-D, which this goes on from)
  const byWord = word !== null && word.from === range.from && word.to === range.to;
  const text = state.sliceDoc(range.from, range.to);
  const doc = state.doc.toString();
  const ranges: SelectionRange[] = [];
  let first = 0;
  for (let at = doc.indexOf(text); at >= 0; at = doc.indexOf(text, at + text.length)) {
    if (byWord && !wholeWord(state, at, at + text.length)) continue;
    if (at === range.from) first = ranges.length;
    ranges.push(EditorSelection.range(at, at + text.length));
  }
  return ranges.length === 0 ? null : EditorSelection.create(ranges, first);
}

/** A place as a line (from 1) and a column (tabs counted to their stop;
 * past the line's end where the pointer was beyond it). */
export interface Column {
  line: number;
  col: number;
}

/** Where `pos` is as a line and a column. */
export function columnOf(state: EditorState, pos: number): Column {
  const line = state.doc.lineAt(pos);
  return { line: line.number, col: countColumn(line.text, state.tabSize, pos - line.from) };
}

/** A column (box) selection from `a` to `b`, as VS Code's Shift-Option
 * with the mouse: on each line between them, what is between the two
 * columns; a line too short to reach the nearer column has a cursor at
 * its end (CodeMirror's own rectangle does the same). The selections go the way the pointer went
 * (their heads on `b`'s side), and the main one is on `b`'s line. */
export function columnSelection(state: EditorState, a: Column, b: Column): EditorSelection {
  const [lo, hi] = a.col <= b.col ? [a.col, b.col] : [b.col, a.col];
  const step = a.line <= b.line ? 1 : -1;
  const ranges: SelectionRange[] = [];
  for (let n = a.line; ; n += step) {
    const line = state.doc.line(n);
    const from = findColumn(line.text, lo, state.tabSize, true);
    if (from < 0) ranges.push(EditorSelection.cursor(line.to));
    else {
      const to = findColumn(line.text, hi, state.tabSize, true);
      const end = to < 0 ? line.length : to;
      ranges.push(a.col <= b.col ? EditorSelection.range(line.from + from, line.from + end) : EditorSelection.range(line.from + end, line.from + from));
    }
    if (n === b.line) break;
  }
  // (EditorSelection.create sorts them; the main one is the last made)
  const main = ranges[ranges.length - 1]!;
  const sorted = [...ranges].sort((x, y) => x.from - y.from);
  return EditorSelection.create(sorted, sorted.indexOf(main));
}

/** The line comment of a language as a fence names it (```python):
 * the few that a code block in a note or a notebook's cell is likely to
 * be in. Null for one not known, or one with block comments only. */
export function lineCommentOf(language: string): string | null {
  const l = language.toLowerCase();
  for (const [token, names] of LINE_COMMENTS) if (names.includes(l)) return token;
  return null;
}

const LINE_COMMENTS: readonly (readonly [string, readonly string[]])[] = [
  [
    "#",
    ["python", "py", "python3", "ipython", "ipython3", "r", "julia", "jl", "sh", "bash", "zsh", "fish", "shell", "console", "ruby", "rb", "perl", "pl", "yaml", "yml", "toml", "make", "makefile", "dockerfile", "powershell", "ps1", "nix", "elixir", "ex", "coffeescript", "tcl", "awk", "conf", "nim", "crystal", "graphql", "stan"],
  ],
  [
    "//",
    ["javascript", "js", "mjs", "jsx", "typescript", "ts", "tsx", "c", "h", "cpp", "c++", "cc", "cxx", "hpp", "objective-c", "objc", "java", "rust", "rs", "go", "golang", "swift", "kotlin", "kt", "scala", "csharp", "cs", "c#", "fsharp", "f#", "dart", "php", "zig", "groovy", "glsl", "wgsl", "verilog", "solidity", "d", "jsonc", "json5", "proto", "protobuf", "typst"],
  ],
  ["--", ["sql", "postgresql", "mysql", "sqlite", "plsql", "haskell", "hs", "lua", "elm", "ada", "vhdl", "purescript", "idris", "agda"]],
  ["%", ["matlab", "octave", "tex", "latex", "erlang", "erl", "prolog", "mercury", "postscript"]],
  [";", ["lisp", "common-lisp", "elisp", "emacs-lisp", "clojure", "clj", "scheme", "racket", "asm", "nasm", "ini", "autohotkey"]],
  ["!", ["fortran", "f90"]],
  ['"', ["vim", "viml"]],
];

/** The language a code fence's line names (```python, ~~~ {.r}, ```{r
 * echo=FALSE}); null when it names none, or is no fence. */
export function fenceLanguage(text: string): string | null {
  const m = /^[ \t>]*(?:`{3,}|~{3,})[ \t]*\{?[ \t]*\.?([A-Za-z0-9_+#.-]+)/.exec(text);
  return m?.[1] ?? null;
}
