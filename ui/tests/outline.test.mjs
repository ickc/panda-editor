// A TaskPaper outline's keys and filter, as pure functions of text
// (outlinetext.ts; DESIGN, "TaskPaper"). Run by Node, which reads the
// TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/outline.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { besideHidden, entered, hiddenRuns, hiddenStretch, lineKindOf, localDate, localNow, markdownNames, reachesHidden } from "../src/outlinetext.ts";

test("a line read as the core reads it", () => {
  assert.equal(lineKindOf("- milk"), "task");
  assert.equal(lineKindOf("\t\t-"), "task");
  assert.equal(lineKindOf("\t-\tx"), "task");
  assert.equal(lineKindOf("-x"), "note");
  assert.equal(lineKindOf("Home:"), "project");
  assert.equal(lineKindOf("Home: @weekend @a(b c)  "), "project");
  assert.equal(lineKindOf("Re: plan:"), "project");
  assert.equal(lineKindOf("see: x"), "note");
  assert.equal(lineKindOf("mail bob@example.com:"), "project");
  assert.equal(lineKindOf("a note @tag"), "note");
  assert.equal(lineKindOf("  \t "), "blank");
});

test("Enter: the next task, an empty one ended, a task in after a project", () => {
  // after a task's text: the next task at its level, what follows the
  // cursor with it
  assert.deepEqual(entered("\t- buy milk", 11, "task"), { kind: "insert", insert: "\n\t- " });
  assert.deepEqual(entered("\t- buy milk", 6, "task"), { kind: "insert", insert: "\n\t- " });
  // in its indentation or marker: a plain line break
  assert.deepEqual(entered("\t- buy", 1, "task"), { kind: "insert", insert: "\n\t" });
  // an empty task: its marker goes, its level stays
  assert.deepEqual(entered("\t\t- ", 4, "task"), { kind: "end", from: 2, to: 4 });
  assert.deepEqual(entered("-", 1, "task"), { kind: "end", from: 0, to: 1 });
  // after a project: a task one level in
  assert.deepEqual(entered("\tHome: @weekend", 15, "project"), { kind: "insert", insert: "\n\t\t- " });
  assert.deepEqual(entered("Home:  ", 5, "project"), { kind: "insert", insert: "\n\t- " });
  // in a project's name, after a note: a line break at its indentation
  assert.deepEqual(entered("Home:", 2, "project"), { kind: "insert", insert: "\n" });
  assert.deepEqual(entered("\t\ta note", 8, "note"), { kind: "insert", insert: "\n\t\t" });
  assert.deepEqual(entered("", 0, "blank"), { kind: "insert", insert: "\n" });
});

test("the filter's hidden runs, and what may be changed", () => {
  assert.deepEqual(hiddenRuns(6, new Set([2, 3, 6])), [
    [1, 1],
    [4, 5],
  ]);
  assert.deepEqual(hiddenRuns(3, new Set()), [[1, 3]]);
  assert.deepEqual(hiddenRuns(3, new Set([1, 2, 3])), []);
  // "A\nbb\ncc\nd\n": lines start at 0, 2, 5, 8, and an empty fifth at 10
  const text = "A\nbb\ncc\nd\n";
  const starts = [0, 2, 5, 8, 10];
  // lines 2 and 3 hidden: from the end of line 1 to the end of line 3
  const mid = hiddenStretch(2, 3, starts, text.length);
  assert.deepEqual(mid, [2, 7]);
  // line 1 hidden
  assert.deepEqual(hiddenStretch(1, 1, starts, text.length), [0, 1]);
  // the last lines hidden
  assert.deepEqual(hiddenStretch(4, 5, starts, text.length), [8, 10]);
  // typing at the end of line 1 and at the start of line 4: allowed
  assert.equal(reachesHidden(1, 1, mid, text.length), false);
  assert.equal(reachesHidden(8, 8, mid, text.length), false);
  // deleting line 1's last character, line 4's first: allowed
  assert.equal(reachesHidden(0, 1, mid, text.length), false);
  assert.equal(reachesHidden(8, 9, mid, text.length), false);
  // Backspace at line 4's start, Delete at line 1's end, a selection
  // across: refused
  assert.equal(reachesHidden(7, 8, mid, text.length), true);
  assert.equal(reachesHidden(1, 2, mid, text.length), true);
  assert.equal(reachesHidden(0, 9, mid, text.length), true);
  // in the hidden stretch (no cursor can be there): refused
  assert.equal(reachesHidden(4, 4, mid, text.length), true);
  // the first line hidden: Backspace at line 2's start is refused, typing
  // there is not
  const first = hiddenStretch(1, 1, starts, text.length);
  assert.equal(reachesHidden(1, 2, first, text.length), true);
  assert.equal(reachesHidden(2, 2, first, text.length), false);
  assert.equal(reachesHidden(2, 3, first, text.length), false);
  // the last lines hidden: typing at the text's end is typing in them
  const last = hiddenStretch(4, 5, starts, text.length);
  assert.equal(reachesHidden(10, 10, last, text.length), true);
  assert.equal(reachesHidden(7, 7, last, text.length), false);
  // a cursor steps over a run the way it goes, and never past the text
  assert.equal(besideHidden(2, true, mid, text.length), 8);
  assert.equal(besideHidden(7, false, mid, text.length), 1);
  assert.equal(besideHidden(8, true, last, text.length), 7);
  assert.equal(besideHidden(1, false, first, text.length), 2);
  assert.equal(besideHidden(1, true, mid, text.length), 1);
});

test("the person's date and time, and the copy's names", () => {
  const d = new Date(2026, 0, 5, 7, 3, 9);
  assert.equal(localDate(d), "2026-01-05");
  assert.equal(localNow(d), "2026-01-05T07:03");
  assert.deepEqual(markdownNames("a/todo.taskpaper", 3), ["a/todo.md", "a/todo 2.md", "a/todo 3.md"]);
  assert.deepEqual(markdownNames("x.y/plan.TaskPaper", 1), ["x.y/plan.md"]);
});
