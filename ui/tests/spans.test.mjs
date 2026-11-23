// The spans of the text as the core sends them (spans.ts): tokens, a
// patch of them, the spans they say, and those in a stretch of the text.
// Run by Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/spans.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { hiddenIn, spansIn, Stylings, tableOf } from "../src/spans.ts";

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

// ---- markup hidden in place

const NAMES = [
  "heading-1", "emphasis", "strong", "code", "link", "link-text", "link-destination", "image", "autolink",
  "heading-marker", "emphasis-marker", "code-marker", "link-marker", "escape", "block-quote", "quote-marker",
];
const N = (name) => NAMES.indexOf(name) + 1;

/** Tokens of spans given as [start, end, name], in the text's order (an
 * outer one first). */
function tokensOf(spans) {
  const out = [];
  const open = [];
  let last = 0;
  const put = (at, what) => {
    out.push(at - last, what);
    last = at;
  };
  for (const [start, end, name] of spans) {
    while (open.length > 0 && open[open.length - 1] <= start) put(open.pop(), 0);
    put(start, N(name));
    open.push(end);
  }
  while (open.length > 0) put(open.pop(), 0);
  return out;
}

/** What is hidden of `spans`, with the cursor at `cursor` (null: none). */
function hiddenOf(spans, cursor) {
  const t = tableOf(tokensOf(spans));
  const all = t.start.map((_, i) => i);
  const near = (from, to) => cursor !== null && cursor >= from && cursor <= to;
  return hiddenIn(t, NAMES, all, near).map((h) => [h.from, h.to, h.spaces]);
}

// `# A **b** and *c*`
const HEADING = [
  [0, 17, "heading-1"],
  [0, 1, "heading-marker"],
  [4, 9, "strong"],
  [4, 6, "emphasis-marker"],
  [7, 9, "emphasis-marker"],
  [14, 17, "emphasis"],
  [14, 15, "emphasis-marker"],
  [16, 17, "emphasis-marker"],
];

test("delimiters are hidden away from the cursor", () => {
  // no cursor: the heading's marker with its spaces, and every delimiter
  assert.deepEqual(hiddenOf(HEADING, null), [
    [0, 1, true],
    [4, 6, false],
    [7, 9, false],
    [14, 15, false],
    [16, 17, false],
  ]);
  // in the heading, outside both: its marker is shown
  assert.deepEqual(hiddenOf(HEADING, 11), [
    [4, 6, false],
    [7, 9, false],
    [14, 15, false],
    [16, 17, false],
  ]);
  // at the strong's edge (touching counts), and inside it
  for (const cursor of [4, 6, 9]) {
    assert.deepEqual(hiddenOf(HEADING, cursor), [
      [14, 15, false],
      [16, 17, false],
    ]);
  }
  // a closing marker of a heading, and a setext heading's line, stay
  const closed = [
    [0, 5, "heading-1"],
    [0, 1, "heading-marker"],
    [4, 5, "heading-marker"],
  ];
  assert.deepEqual(hiddenOf(closed, null), [[0, 1, true]]);
  assert.deepEqual(hiddenOf([[0, 9, "heading-1"], [6, 9, "heading-marker"]], null), []);
});

test("of a link, everything but its text is hidden", () => {
  // `[a b](u "t") <x>` and an image
  const spans = [
    [0, 12, "link"],
    [0, 1, "link-marker"],
    [1, 4, "link-text"],
    [4, 5, "link-marker"],
    [5, 6, "link-marker"],
    [6, 7, "link-destination"],
    [11, 12, "link-marker"],
    [13, 16, "autolink"],
    [13, 14, "link-marker"],
    [15, 16, "link-marker"],
    [17, 28, "image"],
    [17, 19, "link-marker"],
    [19, 22, "link-text"],
    [22, 23, "link-marker"],
  ];
  assert.deepEqual(hiddenOf(spans, null), [
    [0, 1, false],
    [4, 12, false],
    [13, 14, false],
    [15, 16, false],
  ]);
  // at the link: shown as typed; an image always is
  assert.deepEqual(hiddenOf(spans, 2), [
    [13, 14, false],
    [15, 16, false],
  ]);
  assert.deepEqual(hiddenOf(spans, 20).length, 4);
  // what is hidden in a link's hidden part is hidden with it: one stretch
  // (`[a](\*)`, the destination an escape)
  const escaped = [
    [0, 7, "link"],
    [0, 1, "link-marker"],
    [1, 2, "link-text"],
    [2, 3, "link-marker"],
    [4, 6, "link-destination"],
    [4, 5, "escape"],
  ];
  assert.deepEqual(hiddenOf(escaped, null), [
    [0, 1, false],
    [2, 7, false],
  ]);
  // a link with no text of its own keeps its brackets
  assert.deepEqual(hiddenOf([[0, 5, "link"], [0, 1, "link-marker"], [4, 5, "link-marker"]], null), []);
});

test("code, escapes, and what stays as typed", () => {
  // `\*`, a code span, a quote with its marker
  const spans = [
    [0, 1, "escape"],
    [3, 6, "code"],
    [3, 4, "code-marker"],
    [5, 6, "code-marker"],
    [8, 20, "block-quote"],
    [8, 9, "quote-marker"],
  ];
  assert.deepEqual(hiddenOf(spans, null), [
    [0, 1, false],
    [3, 4, false],
    [5, 6, false],
  ]);
  // the cursor after the escaped character shows the backslash
  assert.deepEqual(hiddenOf(spans, 2).length, 2);
  // a code block's fences are not a code span's backticks
  assert.deepEqual(hiddenOf([[0, 9, "heading-1"], [2, 3, "code-marker"]], null), []);
});
