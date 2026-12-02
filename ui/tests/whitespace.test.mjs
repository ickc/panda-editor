// Whitespace shown (whitespace.ts; DESIGN, "Kinds and views", "Whitespace
// shown"): which characters of a line are drawn, and as what. VS Code's
// "boundary" rule for spaces and tabs, a mark for every other space of
// Unicode's. Run by Node, which reads the TypeScript files as they are:
//
//     node --experimental-strip-types --test ui/tests/whitespace.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { kindOf, lineMarks, SPACE_NAMES, spaceTitle, ZERO_WIDTH_NAMES } from "../src/whitespace.ts";

/** A line's marks as a string as long as the line: `.` a space drawn,
 * `>` a tab, `o` a non-breaking space, `#` another space, `_` nothing. */
function drawn(line) {
  const out = [...line].map(() => "_");
  const sign = { space: ".", tab: ">", nbsp: "o", other: "#" };
  for (const { at, kind } of lineMarks(line)) out[at] = sign[kind];
  return out.join("");
}

test("a single space between two words is not drawn; two or more are", () => {
  assert.equal(drawn("one two"), "_______");
  assert.equal(drawn("one  two"), "___..___");
  assert.equal(drawn("a b c   d"), "_____..._");
});

test("the spaces that begin and end a line are drawn, a single one too", () => {
  assert.equal(drawn(" x"), "._");
  assert.equal(drawn("x "), "_.");
  assert.equal(drawn("    if x:"), "...._____");
  assert.equal(drawn(" "), ".");
  assert.equal(drawn("   "), "...");
  assert.equal(drawn(""), "");
});

test("every tab is drawn, and a space beside a tab (VS Code's rule)", () => {
  assert.equal(drawn("\treturn"), ">______");
  assert.equal(drawn("a\tb"), "_>_");
  assert.equal(drawn("a \tb"), "_.>_");
  assert.equal(drawn("a\t b"), "_>._");
});

test("a non-breaking space is a ring, alone or not; the others a box", () => {
  assert.equal(drawn("10 km"), "__o__");
  assert.equal(drawn("10 km"), "__o__");
  assert.equal(drawn("a b"), "_#_");
  assert.equal(drawn("a　b"), "_#_");
  // a space beside one is not a single space between two words
  assert.equal(drawn("a  b"), "_o._");
  assert.equal(drawn("a  b"), "_.#_");
});

test("every space of Unicode's is drawn, and nothing else", () => {
  // Unicode's space separators, as the engine knows them
  const zs = [];
  for (let c = 0; c < 0x110000; c++) if (/\p{Zs}/u.test(String.fromCodePoint(c))) zs.push(c);
  assert.deepEqual(
    zs.filter((c) => c !== 0x20),
    [...SPACE_NAMES.keys()],
  );
  for (const c of zs) assert.notEqual(kindOf(c), null, c.toString(16));
  // characters of no width, line ends, letters: none of the switch's
  for (const c of [0x200b, 0xfeff, 0x180e, 0x2060, 0x200c, 0x0a, 0x0b, 0x0c, 0x0d, 0x85, 0x2028, 0x2029, 0x41]) {
    assert.equal(kindOf(c), null, c.toString(16));
  }
});

test("the names shown on hover", () => {
  assert.equal(spaceTitle(0xa0), "U+00A0 NO-BREAK SPACE");
  assert.equal(spaceTitle(0x3000), "U+3000 IDEOGRAPHIC SPACE");
  assert.equal(spaceTitle(0x2060), "U+2060 WORD JOINER");
  assert.deepEqual([...ZERO_WIDTH_NAMES.keys()], [0x180e, 0x2060]);
});
