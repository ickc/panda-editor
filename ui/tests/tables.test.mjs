// A grid table's cell on a line, and what typing in it does to keep its
// borders in place (cells.ts). Run by Node, which reads the TypeScript
// files as they are:
//
//     node --experimental-strip-types --test ui/tests/tables.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { keepSides, sidesAt } from "../src/cells.ts";

/** The separators of a line of a grid table: each `|`, and each run of
 * `+`, `-`, `=`, `:` (as the core's spans give them). */
const seps = (line) => [...line.matchAll(/\||[+\-=:]+/g)].map((m) => [m.index, m.index + m[0].length]);

/** What typing `insert` over `from`..`to` of `line` makes of it, or null
 * (the core's to do). */
function typed(line, from, to, insert) {
  const sides = sidesAt(seps(line), from);
  if (sides === null) return null;
  const keep = keepSides(sides, from, to, line.slice(from, to), insert, line.slice(to, sides.right));
  if (keep === null) return null;
  // the change, then the padding (given in the places before the change)
  let out = line;
  for (const c of [{ from, to, insert }, ...keep].sort((a, b) => b.from - a.from)) {
    out = out.slice(0, c.from) + (c.insert ?? "") + out.slice(c.to ?? c.from);
  }
  return out;
}

test("a cell's sides on its line", () => {
  const line = "| ab  | c |";
  assert.deepEqual(sidesAt(seps(line), 3), { left: 1, right: 6 });
  assert.deepEqual(sidesAt(seps(line), 6), { left: 1, right: 6 });
  assert.deepEqual(sidesAt(seps(line), 7), { left: 7, right: 10 });
  // before the table, after it, and in a border
  assert.equal(sidesAt(seps(line), 0), null);
  assert.equal(sidesAt(seps(line), 11), null);
  assert.equal(sidesAt(seps("+---+---+"), 2), null);
  // a row's line through a cell that spans rows: a border's run is a side
  assert.deepEqual(sidesAt(seps("| an  +-----+"), 3), { left: 1, right: 6 });
});

test("typing takes up the padding while there is room, and gives it back", () => {
  assert.equal(typed("| ab  | c |", 4, 4, "x"), "| abx | c |");
  assert.equal(typed("| ab   | c |", 4, 4, "xy"), "| abxy | c |");
  // no room (a space always stays before the side): the core's
  assert.equal(typed("| abx | c |", 5, 5, "y"), null);
  assert.equal(typed("| ab  | c |", 4, 4, "xy"), null);
  // deleting gives it back
  assert.equal(typed("| abx | c |", 4, 5, ""), "| ab  | c |");
  assert.equal(typed("| abx | c |", 2, 5, "z"), "| z   | c |");
  // the same width: nothing else
  assert.equal(typed("| abx | c |", 3, 4, "q"), "| aqx | c |");
});

test("what only the core measures, or changes, is the core's", () => {
  // characters that are not printable ASCII: wide, combining, a break
  assert.equal(typed("| ab     |", 4, 4, "中"), null);
  assert.equal(typed("| ab     |", 4, 4, "́"), null);
  assert.equal(typed("| ab     |", 4, 4, "\n"), null);
  assert.equal(typed("| a中    |", 3, 4, ""), null);
  // at the space just inside the left side, or past the right one
  assert.equal(typed("| ab     |", 1, 1, "x"), null);
  assert.equal(typed("| ab     |", 2, 3, ""), "| b      |");
  assert.equal(typed("| ab     |", 1, 2, ""), null);
});
