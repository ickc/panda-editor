// The line-by-line comparison (ui/src/linediff.ts): its changes rebuild
// the second text from the first, each covers whole lines, none is empty,
// and the lines it leaves alone are as many as can be (a longest common
// subsequence's), on random texts and on the case that made it (a removed
// line not paired with the next).

import assert from "node:assert/strict";
import { test } from "node:test";

import { lineDiff } from "../src/linediff.ts";

function apply(a, b, changes) {
  let out = "";
  let at = 0;
  for (const c of changes) {
    assert.ok(c.fromA >= at, "in order");
    out += a.slice(at, c.fromA) + b.slice(c.fromB, c.toB);
    at = c.toA;
  }
  return out + a.slice(at);
}

function lcs(x, y) {
  const t = Array.from({ length: x.length + 1 }, () => new Array(y.length + 1).fill(0));
  for (let i = x.length - 1; i >= 0; i--)
    for (let j = y.length - 1; j >= 0; j--) t[i][j] = x[i] === y[j] ? t[i + 1][j + 1] + 1 : Math.max(t[i + 1][j], t[i][j + 1]);
  return t[0][0];
}

const lines = (s) => s.split(/(?<=\n)/).filter((l) => l !== "");

test("a removed line is a removal, not paired with the next", () => {
  const a = "# Alpha\n\nThe first line.\nThe second line, changed.\nThe third line.\nA fourth line.\n";
  const b = "# Alpha\n\nThe first line. More.\nThe second line, changed.\nA fourth line.\nA fifth line.\n";
  const c = lineDiff(a, b).map((x) => [a.slice(x.fromA, x.toA), b.slice(x.fromB, x.toB)]);
  assert.deepEqual(c, [
    ["The first line.\n", "The first line. More.\n"],
    ["The third line.\n", ""],
    ["", "A fifth line.\n"],
  ]);
});

test("random texts: rebuilt, whole lines, as few changed lines as can be", () => {
  let seed = 7;
  const rand = (n) => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return seed % n;
  };
  const words = ["a\n", "b\n", "c\n", "d\n", "e\n", "a b\n", ""];
  for (let round = 0; round < 500; round++) {
    const make = () => Array.from({ length: rand(12) }, () => words[rand(words.length)]).join("") + (rand(3) === 0 ? "tail" : "");
    const a = make();
    const b = make();
    const changes = lineDiff(a, b);
    assert.equal(apply(a, b, changes), b, JSON.stringify({ a, b }));
    for (const c of changes) {
      assert.ok(c.fromA < c.toA || c.fromB < c.toB, "not empty");
      for (const [s, from, to] of [[a, c.fromA, c.toA], [b, c.fromB, c.toB]]) {
        assert.ok(from === 0 || s[from - 1] === "\n", "starts a line");
        assert.ok(to === from || to === s.length || s[to - 1] === "\n", `ends a line: ${JSON.stringify({ a, b, changes })}`);
      }
    }
    const kept = lines(a).length - changes.reduce((n, c) => n + lines(a.slice(c.fromA, c.toA)).length, 0);
    assert.equal(kept, lcs(lines(a), lines(b)), JSON.stringify({ a, b }));
  }
});
