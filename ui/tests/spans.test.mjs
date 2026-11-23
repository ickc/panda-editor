// The spans of the text as the core sends them (spans.ts): tokens, a
// patch of them, the spans they say, and those in a stretch of the text.
// Run by Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/spans.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { spansIn, Stylings, tableOf } from "../src/spans.ts";

// `# Hi *you*`: a heading (style 0) with its marker (2), emphasis (1) with
// its two markers (3)
const heading = [0, 1, 0, 3, 1, 0, 4, 2, 0, 4, 1, 0, 3, 4, 1, 0, 0, 0, 0, 0];

test("tokens are spans, an outer one before those in it", () => {
  assert.deepEqual(tableOf(heading), {
    start: [0, 0, 5, 5, 9],
    end: [10, 1, 10, 6, 10],
    style: [0, 2, 1, 3, 3],
    parent: [-1, 0, 0, 2, 2],
  });
  assert.deepEqual(tableOf([]), { start: [], end: [], style: [], parent: [] });
});

test("tokens that do not pair are read as far as they make sense", () => {
  // an end with nothing open; a span never ended
  assert.deepEqual(tableOf([2, 0, 1, 5, 3, 0, 2, 7]), {
    start: [3, 8],
    end: [6, 8],
    style: [4, 6],
    parent: [-1, -1],
  });
  assert.deepEqual(tableOf([1, 1, 4, 2, 2]).end, [5, 5]);
});

test("a patch replaces the tokens between", () => {
  const s = new Stylings();
  assert.deepEqual(s.take({ path: "a.md", version: 1, tokens: heading }), heading);
  // a character typed in the emphasis: its closing marker is one further
  const next = s.take({ path: "a.md", version: 2, base: 1, keep: [6, 3], tokens: [4, 4] });
  assert.deepEqual(next, [0, 1, 0, 3, 1, 0, 4, 2, 0, 4, 1, 0, 4, 4, 1, 0, 0, 0, 0, 0]);
  assert.deepEqual(tableOf(next).end, [11, 1, 11, 6, 11]);
  // and the next patch is of that one: everything taken away
  assert.deepEqual(s.take({ path: "a.md", version: 3, base: 2, keep: [0, 0], tokens: [] }), []);
  // nothing changed
  assert.deepEqual(s.take({ path: "a.md", version: 4, base: 3, keep: [0, 0], tokens: [] }), []);
});

test("a patch of tokens the page does not have is refused", () => {
  const s = new Stylings();
  const patch = { path: "a.md", version: 2, base: 1, keep: [1, 1], tokens: [] };
  assert.equal(s.take(patch), null);
  s.take({ path: "a.md", version: 1, tokens: heading });
  assert.equal(s.take({ ...patch, path: "b.md" }), null);
  assert.equal(s.take({ ...patch, base: 0 }), null);
  assert.equal(s.take({ ...patch, keep: [9, 2] }), null);
  assert.equal(s.take({ ...patch, keep: [1.5, 1] }), null);
  assert.equal(s.take({ ...patch, tokens: [1] }), null);
  // a refusal keeps what the page has
  assert.equal(s.take(patch).length, 4);
  s.clear();
  assert.equal(s.take(patch), null);
});

test("the spans in a stretch of the text", () => {
  // a quote over everything (0..40) holding two paragraphs' emphasis
  // (2..8, 30..36), and a span after it (42..44)
  const t = tableOf([0, 1, 2, 2, 6, 0, 22, 2, 6, 0, 4, 0, 2, 3, 2, 0]);
  assert.deepEqual([t.start, t.end], [
    [0, 2, 30, 42],
    [40, 8, 36, 44],
  ]);
  assert.deepEqual(spansIn(t, 0, 50), [0, 1, 2, 3]);
  // between the two: only the quote that holds the place
  assert.deepEqual(spansIn(t, 10, 20), [0]);
  // one that ends where the stretch begins is not in it; one that starts
  // where it ends is
  assert.deepEqual(spansIn(t, 8, 30), [0, 2]);
  assert.deepEqual(spansIn(t, 7, 29), [0, 1]);
  assert.deepEqual(spansIn(t, 2, 2), [0, 1]);
  assert.deepEqual(spansIn(t, 33, 34), [0, 2]);
  assert.deepEqual(spansIn(t, 41, 41), []);
  assert.deepEqual(spansIn(t, 45, 60), []);
  assert.deepEqual(spansIn(tableOf([]), 0, 9), []);
});

test("the spans in a stretch are those a plain search finds", () => {
  // random nests of spans, against looking at every span
  let seed = 7;
  const random = (n) => {
    seed = (seed * 48271) % 2147483647;
    return seed % n;
  };
  for (let round = 0; round < 300; round++) {
    const tokens = [];
    let depth = 0;
    for (let i = 0; i < 40; i++) {
      if (depth > 0 && random(2) === 0) {
        tokens.push(random(4), 0);
        depth--;
      } else {
        tokens.push(random(4), 1 + random(5));
        depth++;
      }
    }
    while (depth-- > 0) tokens.push(random(3), 0);
    const t = tableOf(tokens);
    const last = Math.max(0, ...t.end);
    for (let k = 0; k < 20; k++) {
      const from = random(last + 3);
      const to = from + random(8);
      const plain = t.start.map((_, i) => i).filter((i) => t.start[i] <= to && (t.start[i] >= from || t.end[i] > from));
      assert.deepEqual(spansIn(t, from, to), plain, JSON.stringify({ tokens, from, to }));
    }
  }
});
