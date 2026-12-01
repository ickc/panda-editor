// Several cursors (cursors.ts; DESIGN, "Several cursors"): the selections
// VS Code's keys make (Cmd-L, Shift-Option-I, Cmd-Shift-L), the column
// the mouse makes with Shift-Option, and the comment a code fence's
// language has. Run by Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/cursors.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { EditorSelection, EditorState } from "@codemirror/state";

import { allOccurrences, columnOf, columnSelection, fenceLanguage, lineCommentOf, lineEnds, lineSelection } from "../src/cursors.ts";

const state = (doc, ...ranges) =>
  EditorState.create({ doc, selection: EditorSelection.create(ranges), extensions: EditorState.allowMultipleSelections.of(true) });
const cursor = (n) => EditorSelection.cursor(n);
const range = (a, b) => EditorSelection.range(a, b);
/** The selection as [anchor, head] pairs, and which is the main one. */
const pairs = (sel) => ({ ranges: sel.ranges.map((r) => [r.anchor, r.head]), main: sel.mainIndex });

test("Cmd-L selects the line with its break; again, the next line too; at the end, no further", () => {
  const doc = "one\ntwo\nthree";
  let s = state(doc, cursor(1));
  s = s.update({ selection: lineSelection(s) }).state;
  assert.deepEqual(pairs(s.selection).ranges, [[0, 4]]);
  s = s.update({ selection: lineSelection(s) }).state;
  assert.deepEqual(pairs(s.selection).ranges, [[0, 8]]);
  s = s.update({ selection: lineSelection(s) }).state;
  assert.deepEqual(pairs(s.selection).ranges, [[0, 13]]);
  s = s.update({ selection: lineSelection(s) }).state;
  assert.deepEqual(pairs(s.selection).ranges, [[0, 13]]);
  // a part of two lines: both, whole
  assert.deepEqual(pairs(lineSelection(state(doc, range(2, 6)))).ranges, [[0, 8]]);
  // a selection that ends at a line's beginning, not whole lines: up to it
  assert.deepEqual(pairs(lineSelection(state(doc, range(2, 4)))).ranges, [[0, 4]]);
  // at each of several cursors
  assert.deepEqual(pairs(lineSelection(state(doc, cursor(0), cursor(9)))).ranges, [
    [0, 4],
    [8, 13],
  ]);
});

test("Shift-Option-I: a cursor at the end of each line a selection touches", () => {
  const doc = "ab\ncd\nef\ngh";
  assert.deepEqual(pairs(lineEnds(state(doc, range(1, 7)))), { ranges: [[2, 2], [5, 5], [8, 8]], main: 2 });
  // (a selection ending at a line's beginning does not touch that line)
  assert.deepEqual(pairs(lineEnds(state(doc, range(0, 6)))).ranges, [
    [2, 2],
    [5, 5],
  ]);
  // a cursor: the end of its line
  assert.deepEqual(pairs(lineEnds(state(doc, cursor(9)))).ranges, [[11, 11]]);
});

test("Cmd-Shift-L: every occurrence of the selection, case counting; of the word at a cursor, whole words", () => {
  const doc = "cat Cat cat concat cat";
  // a selection that is a whole word: whole words, case counting
  const s = allOccurrences(state(doc, range(0, 3)));
  assert.deepEqual(pairs(s), { ranges: [[0, 3], [8, 11], [19, 22]], main: 0 });
  // one that is not: anywhere (in "Cat" and "concat" too)
  const part = allOccurrences(state(doc, range(9, 11)));
  assert.deepEqual(pairs(part), { ranges: [[1, 3], [5, 7], [9, 11], [16, 18], [20, 22]], main: 2 });
  // a word at the cursor: whole words only, the main one where the cursor was
  const w = allOccurrences(state(doc, cursor(9)));
  assert.deepEqual(pairs(w), { ranges: [[0, 3], [8, 11], [19, 22]], main: 1 });
  // nothing to look for
  assert.equal(allOccurrences(state("  ", cursor(1))), null);
});

test("a column with Shift-Option: the same columns on every line, short lines a cursor at their end", () => {
  const doc = "abcdef\nab\nabcdef\na";
  const s = state(doc, cursor(1));
  const col = columnSelection(s, { line: 1, col: 1 }, { line: 3, col: 4 });
  assert.deepEqual(pairs(col), { ranges: [[1, 4], [8, 9], [11, 14]], main: 2 });
  // upwards and leftwards: the heads on the pointer's side, the main one on its line
  const up = columnSelection(s, { line: 3, col: 4 }, { line: 1, col: 1 });
  assert.deepEqual(pairs(up), { ranges: [[4, 1], [9, 8], [14, 11]], main: 0 });
  // a line too short for the column: a cursor at its end
  assert.deepEqual(pairs(columnSelection(s, { line: 3, col: 2 }, { line: 4, col: 4 })).ranges, [
    [12, 14],
    [18, 18],
  ]);
  // a tab counts to its stop
  const t = state("\tx\n12345678x", cursor(0));
  assert.deepEqual(columnOf(t, 1), { line: 1, col: 4 });
  assert.deepEqual(pairs(columnSelection(t, { line: 1, col: 4 }, { line: 2, col: 5 })).ranges, [
    [1, 2],
    [7, 8],
  ]);
});

test("a fence's language, and its line comment", () => {
  assert.equal(fenceLanguage("```python"), "python");
  assert.equal(fenceLanguage("~~~ {.r .numberLines}"), "r");
  assert.equal(fenceLanguage("```{r echo=FALSE}"), "r");
  assert.equal(fenceLanguage("> ```js"), "js");
  assert.equal(fenceLanguage("```"), null);
  assert.equal(fenceLanguage("text"), null);
  assert.equal(lineCommentOf("Python"), "#");
  assert.equal(lineCommentOf("rust"), "//");
  assert.equal(lineCommentOf("sql"), "--");
  assert.equal(lineCommentOf("css"), null);
});
