// Keystrokes as a keymap writes them (keys.ts), and what Enter and Tab do
// at a list item or a quote (lists.ts). Run by Node, which reads the
// TypeScript files as they are:
//
//     node --experimental-strip-types --test ui/tests/keys.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { canonicalKeys, nameOfKey, parseKeys, shownKeys, toCodeMirror } from "../src/keys.ts";
import { columnAt, entered, leadOf, nextMarker, reindent, renumber, shift, underMoved } from "../src/lists.ts";

const canon = (text, apple = false) => {
  const strokes = parseKeys(text, apple);
  return typeof strokes === "string" ? `refused: ${strokes}` : canonicalKeys(strokes);
};
const cm = (text, apple = false) => toCodeMirror(parseKeys(text, apple));

test("a keystroke is its modifiers and a key, however it is written", () => {
  assert.equal(canon("cmd-b"), "cmd-b");
  assert.equal(canon("Shift-Ctrl-P"), "ctrl-shift-p");
  assert.equal(canon("shift-alt-up"), "alt-shift-up");
  assert.equal(canon("super-k"), "cmd-k");
  assert.equal(canon("win-k"), "cmd-k");
  assert.equal(canon("f3"), "f3");
  assert.equal(canon("enter"), "enter");
});

test("secondary is Command on an Apple keyboard and Ctrl on another", () => {
  assert.equal(canon("secondary-p", true), "cmd-p");
  assert.equal(canon("secondary-p", false), "ctrl-p");
  assert.equal(canon("secondary-shift-g", true), "shift-cmd-g");
});

test("a hyphen, a bracket and a sequence of keys are keys too", () => {
  assert.equal(canon("cmd--"), "cmd--");
  assert.equal(canon("-"), "-");
  assert.equal(canon("ctrl-]"), "ctrl-]");
  assert.equal(canon("ctrl-k ctrl-s"), "ctrl-k ctrl-s");
  assert.equal(canon("é"), "é");
});

test("what is no keystroke is refused with a sentence", () => {
  assert.match(canon(""), /^refused: .*not a key/);
  assert.match(canon("ctrl-k  ctrl-s"), /^refused: .*one space/);
  assert.match(canon("hyper-b"), /^refused: .*"hyper" is not a modifier/);
  assert.match(canon("fn-f1"), /^refused: .*fn key cannot be seen/);
  assert.match(canon("cmd-return"), /^refused: .*"return" is not a key/);
  assert.match(canon("cmd-"), /^refused: /);
});

test("CodeMirror's way to write them", () => {
  assert.equal(cm("secondary-b", true), "Meta-b");
  assert.equal(cm("secondary-b"), "Ctrl-b");
  assert.equal(cm("shift-alt-up"), "Alt-Shift-ArrowUp");
  assert.equal(cm("ctrl-space"), "Ctrl-Space");
  assert.equal(cm("ctrl-k ctrl-s"), "Ctrl-k Ctrl-s");
  assert.equal(cm("shift-tab"), "Shift-Tab");
});

test("a browser's name of a key, as a keymap names it", () => {
  assert.equal(nameOfKey("ArrowUp"), "up");
  assert.equal(nameOfKey("P"), "p");
  assert.equal(nameOfKey(" "), "space");
  assert.equal(nameOfKey("?"), "?");
  assert.equal(nameOfKey("Shift"), null);
  assert.equal(nameOfKey("Dead"), null);
});

test("the beginning of a list item or a quote's line", () => {
  assert.deepEqual(leadOf("- one"), { before: "", quote: 0, marker: "-", markerAt: 0, gap: " ", task: "", end: 2 });
  assert.deepEqual(leadOf("  12. one"), { before: "  ", quote: 0, marker: "12.", markerAt: 2, gap: " ", task: "", end: 6 });
  assert.deepEqual(leadOf("* [x] done"), { before: "", quote: 0, marker: "*", markerAt: 0, gap: " ", task: "[x] ", end: 6 });
  assert.deepEqual(leadOf("> - in a quote"), { before: "> ", quote: 2, marker: "-", markerAt: 2, gap: " ", task: "", end: 4 });
  assert.deepEqual(leadOf("> > said"), { before: "> > ", quote: 4, marker: "", markerAt: 4, gap: "", task: "", end: 4 });
  assert.equal(leadOf("-")?.marker, "-");
  assert.equal(leadOf("(3) three")?.marker, "(3)");
  assert.equal(leadOf("#. numbered")?.marker, "#.");
});

test("what only looks like an item is none", () => {
  assert.equal(leadOf("plain"), null);
  assert.equal(leadOf("  indented"), null);
  assert.equal(leadOf("-no space"), null);
  assert.equal(leadOf("1.5 litres"), null);
  assert.equal(leadOf("* * *"), null);
  assert.equal(leadOf("- - -"), null);
  assert.equal(leadOf("---"), null);
  assert.equal(leadOf("**strong** words"), null);
  assert.equal(leadOf(""), null);
});

test("the next item's marker", () => {
  assert.equal(nextMarker("-"), "-");
  assert.equal(nextMarker("1."), "2.");
  assert.equal(nextMarker("9)"), "10)");
  assert.equal(nextMarker("(3)"), "(4)");
  assert.equal(nextMarker("#."), "#.");
});

test("Enter at an item: the next one; in an empty one: it ends", () => {
  assert.deepEqual(entered("- one", 5), { kind: "continue", insert: "\n- " });
  assert.deepEqual(entered("  3. three", 10), { kind: "continue", insert: "\n  4. " });
  assert.deepEqual(entered("- [x] done", 10), { kind: "continue", insert: "\n- [ ] " });
  assert.deepEqual(entered("> said", 6), { kind: "continue", insert: "\n> " });
  assert.deepEqual(entered("> - a", 5), { kind: "continue", insert: "\n> - " });
  // in the middle of an item, the rest of it is the next one's
  assert.deepEqual(entered("- one two", 5), { kind: "continue", insert: "\n- " });
  assert.deepEqual(entered("- ", 2), { kind: "end", from: 0 });
  assert.deepEqual(entered("  - ", 4), { kind: "end", from: 2 });
  assert.deepEqual(entered("- [ ] ", 6), { kind: "end", from: 0 });
  assert.deepEqual(entered("> ", 2), { kind: "end", from: 0 });
  assert.deepEqual(entered("> - ", 4), { kind: "end", from: 2 });
});

test("Enter elsewhere is a line break as anywhere", () => {
  assert.deepEqual(entered("plain", 5), { kind: "plain" });
  // in the item's beginning, the item is pushed down as it is
  assert.deepEqual(entered("- one", 0), { kind: "plain" });
  assert.deepEqual(entered("- one", 1), { kind: "plain" });
  assert.deepEqual(entered("* * *", 5), { kind: "plain" });
});

test("an item goes in under the item before it, by a level, and out to its parent's level", () => {
  const item = (text) => leadOf(text);
  // in: by a level (4 spaces by default), kept from the item before's
  // marker and its spaces to three columns more
  assert.equal(shift(item("- b"), ["- a"], true), 4);
  assert.equal(shift(item("- b"), ["- a"], true, 2), 2);
  assert.equal(shift(item("- b"), ["- a"], true, 1), 2);
  assert.equal(shift(item("- b"), ["- a"], true, 8), 5);
  assert.equal(shift(item("- b"), ["- a"], true, "tab"), 4);
  assert.equal(shift(item("2. b"), ["1. a"], true), 4);
  assert.equal(shift(item("2. b"), ["1. a"], true, 2), 3);
  // under a marker wider than the level: its width
  assert.equal(shift(item("101. b"), ["100. a"], true), 5);
  assert.equal(shift(item("101. b"), ["100. a"], true, "tab"), 5);
  assert.equal(shift(item("(10) b"), ["(9) a"], true, 2), 4);
  // a list in the item before already: it joins that list, at its column
  assert.equal(shift(item("- b"), ["  - deeper", "- a"], true), 2);
  assert.equal(shift(item("- b"), ["    - deeper", "- a"], true, 2), 4);
  assert.equal(shift(item("- b"), ["", "- a"], true), 4);
  // the first item of a list has nothing to go under
  assert.equal(shift(item("- a"), [], true), 0);
  assert.equal(shift(item("- a"), ["a paragraph"], true), 0);
  assert.equal(shift(item("  - b"), ["- a"], true), 0);
  // out: to the parent's column, in columns (a tab is a stop of 4)
  assert.equal(shift(item("  - b"), ["- a"], false), -2);
  assert.equal(shift(item("   - c"), ["   - b", "1. a"], false), -3);
  assert.equal(shift(item("\t- b"), ["- a"], false), -4);
  assert.equal(shift(item("\t\t- c"), ["\t- b", "- a"], false), -4);
  assert.equal(shift(item("- a"), ["- before"], false), 0);
  // a list beside it at a lesser column is no parent: the item they are in is
  assert.equal(shift(item("    1) w8"), ["     - [ ] w5", "   - [ ] w4", "2) w2"], false), -4);
  // a quote's items among themselves
  assert.equal(shift(item("> - b"), ["> - a"], true), 4);
  assert.equal(shift(item("> - b"), ["- outside"], true), 0);
});

test("a line moved by columns: a tab where it gives a level, spaces else; out takes back what in gave", () => {
  assert.equal(columnAt("\t- a", 1), 4);
  assert.equal(columnAt("  \t- a", 3), 4);
  assert.equal(reindent("- b", 4), "    - b");
  assert.equal(reindent("- b", 4, "tab"), "\t- b");
  assert.equal(reindent("    - c", 4, "tab"), "\t    - c");
  assert.equal(reindent("    more", 3), "       more");
  // in a quote a tab would give 2 columns: spaces
  assert.equal(reindent("> - b", 4, "tab"), ">     - b");
  assert.equal(reindent("", 4), "");
  assert.equal(reindent("    - b", -4), "- b");
  assert.equal(reindent("\t- b", -4, "tab"), "- b");
  assert.equal(reindent("\t    - c", -4, "tab"), "    - c");
  // spaces before a tab: the tab's stop is kept
  assert.equal(reindent("  \t- c", -4), "- c");
  assert.equal(reindent("\t\t- c", -4), "\t- c");
  // a line less indented than the move goes as far as it can
  assert.equal(reindent("  lazy", -4), "lazy");
  assert.equal(reindent(">     - b", -4), "> - b");
});

test("the rest of a list an item moved out of goes under the item", () => {
  // `  - [ ] c` / `    1) d` / `    2) e`: d out to 2 columns, its text at
  // 5; e, at 4, would be d's neighbour: it goes to 5
  const lines = ["  - [ ] c", "  1) d", "    2) e", "      more of e", "", "    3) f", "- g"];
  assert.deepEqual(underMoved(lines, 1, 2, 4), [2, 3, 5]);
  assert.deepEqual(lines, ["  - [ ] c", "  1) d", "     2) e", "       more of e", "", "     3) f", "- g"]);
  // into the list the item has: at its column
  const own = ["- b", "  - x", "    - c", "- d"];
  assert.deepEqual(underMoved(own, 0, 2, 4), [2]);
  assert.deepEqual(own, ["- b", "  - x", "  - c", "- d"]);
  // already under it: nothing
  const four = ["- a", "- b", "    - c"];
  assert.deepEqual(underMoved(four, 1, 2, 4), []);
});

test("the numbered lists an item left and joined are counted again", () => {
  const all = (lines) => lines.map(() => true);
  const counted = (before, after) => renumber(before, after, all(before));
  // a new list in the item before begins at 1; the list left counts on
  assert.deepEqual(counted(["1. a", "2. b", "3. c"], ["1. a", "    2. b", "3. c"]), ["1. a", "    1. b", "2. c"]);
  // a list joined: its next number
  assert.deepEqual(counted(["1. a", "    1. x", "2. b", "3. c"], ["1. a", "    1. x", "    2. b", "3. c"]), ["1. a", "    1. x", "    2. b", "2. c"]);
  assert.deepEqual(counted(["1. a", "    7. x", "2. b"], ["1. a", "    7. x", "    2. b"]), ["1. a", "    7. x", "    8. b"]);
  // out: the next number in the parent's list, which counts on; the items
  // left behind begin a list of their own, at 1
  assert.deepEqual(counted(["1. a", "    1. b", "    2. c", "2. d"], ["1. a", "1. b", "    2. c", "2. d"]), ["1. a", "2. b", "    1. c", "3. d"]);
  // a list of one number stays so
  assert.deepEqual(counted(["1. a", "1. b", "1. c"], ["1. a", "    1. b", "1. c"]), ["1. a", "    1. b", "1. c"]);
  // a list's own first number is kept; bullets and other lists are left
  assert.deepEqual(counted(["3. a", "4. b", "5. c"], ["3. a", "    4. b", "5. c"]), ["3. a", "    1. b", "4. c"]);
  assert.deepEqual(counted(["- a", "- b", "", "1. x"], ["- a", "    - b", "", "1. x"]), ["- a", "    - b", "", "1. x"]);
  assert.deepEqual(counted(["1) a", "2) b"], ["1) a", "    2) b"]), ["1) a", "    1) b"]);
  assert.deepEqual(counted(["(1) a", "(2) b"], ["(1) a", "    (2) b"]), ["(1) a", "    (1) b"]);
  // the text keeps its column where the marker narrows; where it grows,
  // the item's later lines move with its text
  assert.deepEqual(counted(["9. a", "10. b", "11. c"], ["9. a", "    10. b", "11. c"]), ["9. a", "    1.  b", "10. c"]);
  assert.deepEqual(counted(["9. a", "    1. b", "       its text"], ["9. a", "1. b", "   its text"]), ["9. a", "10. b", "    its text"]);
  // a line the reader says is no item (code) is never counted
  assert.deepEqual(renumber(["1. a", "2. b", "    3. code"], ["1. a", "    2. b", "    3. code"], [true, true, false]), ["1. a", "    1. b", "    3. code"]);
});

test("a key as the command list shows it, in an Apple keyboard's words or another's", () => {
  const shown = (text, apple) => shownKeys(parseKeys(text, apple), apple);
  assert.equal(shown("secondary-shift-p", true), "Shift-Cmd-P");
  assert.equal(shown("secondary-shift-p", false), "Ctrl-Shift-P");
  assert.equal(shown("secondary-alt-enter", true), "Option-Cmd-Enter");
  assert.equal(shown("secondary-alt-enter", false), "Ctrl-Alt-Enter");
  assert.equal(shown("f1", true), "F1");
  assert.equal(shown("secondary-]", true), "Cmd-]");
  assert.equal(shown("ctrl-k ctrl-e", false), "Ctrl-K Ctrl-E");
  assert.equal(shown("shift-pageup", false), "Shift-Page Up");
});
