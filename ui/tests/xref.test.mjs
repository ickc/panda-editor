// How the preview counts (xref.ts), as pandoc-xref does. Run by Node, which
// reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/xref.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { Counter } from "../src/xref.ts";

/** The numbers of marks written `counter`, `counter<levels` or `#level`. */
function count(...marks) {
  const c = new Counter();
  return marks.map((m) => {
    const heading = /^#(\d)(.*)$/.exec(m);
    if (heading) return c.next({ counter: `section ${heading[1]}`, theorems: heading[2] || undefined });
    const [counter, within] = m.split("<");
    return c.next({ counter, within });
  });
}

test("each kind has its counter", () => {
  assert.deepEqual(count("figure", "table", "figure", "algorithm"), ["1", "1", "2", "1"]);
});

test("headings are numbered as pandoc numbers them", () => {
  assert.deepEqual(count("#2", "#1", "#3", "#2"), ["0.1", "1", "1.0.1", "1.1"]);
});

test("a kind within a level starts again when what is before its number changes", () => {
  assert.deepEqual(count("figure<1", "#1", "figure<1", "#2", "figure<1", "#1", "figure<1"), [
    "0.1", "1", "1.1", "1.1", "1.2", "2", "2.1",
  ]);
  assert.deepEqual(count("#1", "#2", "figure<1 2", "#1", "figure<1 2"), ["1", "1.1", "1.1.1", "2", "2.0.1"]);
});

test("a class with chapters leaves out the 0", () => {
  assert.deepEqual(count("figure<1?", "#1", "figure<1?", "figure<1?"), ["1", "1", "1.1", "1.2"]);
});

test("an equation has what comes before MathJax's number", () => {
  assert.deepEqual(count("equation", "#1", "equation<1"), ["", "1", "1."]);
});

test("theorems share counters, and have their own count of the headings", () => {
  assert.deepEqual(count("#1", "theorem T<1", "theorem T<1", "theorem U", "#1skip", "theorem T<1", "#1", "theorem T<1"), [
    "1", "1.1", "1.2", "1", "2", "1.3", "3", "2.1",
  ]);
});

test("a part is a Roman numeral, and nothing before the first", () => {
  assert.deepEqual(count("theorem T<R1 2", "#1part", "#2", "theorem T<R1 2", "#1part", "theorem T<R1 2"), [
    ".0.1", "1", "1.1", "I.1.1", "2", "II.1.1",
  ]);
});
