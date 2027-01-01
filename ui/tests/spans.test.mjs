// The spans of the text as the core sends them (spans.ts): tokens, a
// patch of them, the spans they say, and those in a stretch of the text.
// Run by Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/spans.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { depthsOf, drawnIn, halfTypedUnderline, headingAt, headingsIn, heldHeadings, hiddenIn, spansIn, spansNamed, Stylings, tableOf } from "../src/spans.ts";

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

test("a patch changes the page's tokens, never the event's; a large patch too", () => {
  const s = new Stylings();
  const whole = [...heading];
  s.take({ path: "a.md", version: 1, tokens: whole });
  s.take({ path: "a.md", version: 2, base: 1, keep: [6, 3], tokens: [4, 4] });
  assert.deepEqual(whole, heading);
  // a patch past what is spliced in place (a paste): put together anew,
  // the same tokens
  const many = Array.from({ length: 30_000 }, (_, i) => (i % 2 === 0 ? 1 : (i >> 1) % 2 === 0 ? 3 : 0));
  const big = s.take({ path: "a.md", version: 3, base: 2, keep: [1, 1], tokens: many });
  assert.equal(big.length, 4 + many.length);
  assert.deepEqual(big.slice(0, 2), [0, 1]);
  assert.deepEqual(big.slice(2, 2 + many.length), many);
  // and a small patch of that one
  const after = s.take({ path: "a.md", version: 4, base: 3, keep: [1, 1], tokens: [] });
  assert.deepEqual(after, [0, 1, 0, 0]);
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
  "wikilink", "list-marker", "task-marker", "thematic-break", "inline-math", "display-math", "math-marker",
  "table", "link-label",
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

test("of a wikilink with a text, everything but the text is hidden", () => {
  // `[[page|shown]]` (the title after the pipe) and `[[page]]`
  const spans = [
    [0, 14, "wikilink"],
    [0, 2, "link-marker"],
    [2, 6, "link-destination"],
    [6, 7, "link-marker"],
    [7, 12, "link-text"],
    [12, 14, "link-marker"],
    [15, 23, "wikilink"],
    [15, 17, "link-marker"],
    [21, 23, "link-marker"],
  ];
  assert.deepEqual(hiddenOf(spans, null), [
    [0, 7, false],
    [12, 14, false],
    [15, 17, false],
    [21, 23, false],
  ]);
  // the cursor at the first: all of it shown
  assert.deepEqual(hiddenOf(spans, 9), [
    [15, 17, false],
    [21, 23, false],
  ]);
});

// ---- drawn in place

/** What is drawn of `spans`, with the cursor at `cursor` (null: none). */
function drawnOf(spans, cursor) {
  const t = tableOf(tokensOf(spans));
  const all = t.start.map((_, i) => i);
  const near = (from, to) => cursor !== null && cursor >= from && cursor <= to;
  return drawnIn(t, NAMES, all, near);
}

test("bullets, task boxes, rules and a quote's markers are drawn", () => {
  // `- a`, `- [ ] b`, `---`, `> c`: the markers only (items have no style)
  const spans = [
    [0, 1, "list-marker"],
    [4, 5, "list-marker"],
    [6, 9, "task-marker"],
    [12, 15, "thematic-break"],
    [16, 19, "block-quote"],
    [16, 17, "quote-marker"],
  ];
  assert.deepEqual(drawnOf(spans, null), [
    { kind: "bullet", from: 0, to: 1, blank: false },
    // a task's box stands for its bullet too
    { kind: "bullet", from: 4, to: 5, blank: true },
    { kind: "task", from: 6, to: 9 },
    { kind: "rule", from: 12, to: 15 },
    { kind: "quote", from: 16, to: 17 },
  ]);
  // the cursor at one shows it as typed (touching counts), and only it
  assert.deepEqual(
    drawnOf(spans, 9).map((d) => d.kind),
    ["bullet", "bullet", "rule", "quote"],
  );
  assert.deepEqual(
    drawnOf(spans, 13).map((d) => d.kind),
    ["bullet", "bullet", "task", "quote"],
  );
});

test("a formula is drawn from what is between its delimiters", () => {
  // `$x$ and $$y$$`
  const spans = [
    [0, 3, "inline-math"],
    [0, 1, "math-marker"],
    [2, 3, "math-marker"],
    [8, 13, "display-math"],
    [8, 10, "math-marker"],
    [11, 13, "math-marker"],
  ];
  assert.deepEqual(drawnOf(spans, null), [
    { kind: "math", from: 0, to: 3, display: false, tex: [1, 2] },
    { kind: "math", from: 8, to: 13, display: true, tex: [10, 11] },
  ]);
  assert.deepEqual(drawnOf(spans, 3), [{ kind: "math", from: 8, to: 13, display: true, tex: [10, 11] }]);
  // one without its two delimiters at its ends is left as typed
  assert.deepEqual(drawnOf([[0, 3, "inline-math"], [0, 1, "math-marker"]], null), []);
  assert.deepEqual(drawnOf([[0, 3, "inline-math"]], null), []);
});

test("an image is drawn by its own destination or its definition's label", () => {
  // `![alt](pic.png)`, `![](p)` and `![i]` (an image by reference)
  const spans = [
    [0, 15, "image"],
    [0, 2, "link-marker"],
    [2, 5, "link-text"],
    [5, 6, "link-marker"],
    [6, 7, "link-marker"],
    [7, 14, "link-destination"],
    [14, 15, "link-marker"],
    [16, 22, "image"],
    [16, 18, "link-marker"],
    [18, 19, "link-marker"],
    [19, 20, "link-marker"],
    [20, 21, "link-destination"],
    [21, 22, "link-marker"],
    [23, 30, "image"],
    [23, 25, "link-marker"],
    [25, 26, "link-text"],
    [26, 27, "link-marker"],
  ];
  assert.deepEqual(drawnOf(spans, null), [
    { kind: "image", from: 0, to: 15, destination: [7, 14], label: null, text: [2, 5] },
    { kind: "image", from: 16, to: 22, destination: [20, 21], label: null, text: null },
    { kind: "image", from: 23, to: 30, destination: null, label: [25, 26], text: [25, 26] },
  ]);
  // `![i][r]`: the label after the description
  const full = [
    [0, 7, "image"],
    [0, 2, "link-marker"],
    [2, 3, "link-text"],
    [3, 4, "link-marker"],
    [4, 5, "link-marker"],
    [5, 6, "link-label"],
    [6, 7, "link-marker"],
  ];
  assert.deepEqual(drawnOf(full, null), [{ kind: "image", from: 0, to: 7, destination: null, label: [5, 6], text: [2, 3] }]);
  assert.deepEqual(drawnOf(spans, 15).length, 2);
});

test("the spans of some styles, all of them", () => {
  const t = tableOf(tokensOf([
    [0, 3, "inline-math"],
    [0, 1, "math-marker"],
    [2, 3, "math-marker"],
    [5, 8, "emphasis"],
    [9, 14, "display-math"],
  ]));
  assert.deepEqual(spansNamed(t, NAMES, ["inline-math", "display-math"]), [0, 4]);
  assert.deepEqual(spansNamed(t, NAMES, ["image"]), []);
  // (kept for the table: the same list again)
  assert.equal(spansNamed(t, NAMES, ["inline-math", "display-math"]), spansNamed(t, NAMES, ["inline-math", "display-math"]));
});

test("a table is as typed: nothing in it is hidden or drawn", () => {
  // `| **b** | $x$ |` in a table, and the same after it
  const cell = (at) => [
    [at + 2, at + 7, "strong"],
    [at + 2, at + 4, "emphasis-marker"],
    [at + 5, at + 7, "emphasis-marker"],
    [at + 10, at + 13, "inline-math"],
    [at + 10, at + 11, "math-marker"],
    [at + 12, at + 13, "math-marker"],
  ];
  const spans = [[0, 40, "table"], ...cell(0), ...cell(50)];
  assert.deepEqual(hiddenOf(spans, null), [
    [52, 54, false],
    [55, 57, false],
  ]);
  assert.deepEqual(drawnOf(spans, null), [{ kind: "math", from: 60, to: 63, display: false, tex: [61, 62] }]);
});

// ---- half-typed text does not restyle its neighbours

test("a lone - or = is a half-typed underline; two or more are typed on purpose", () => {
  for (const line of ["-", "=", "  - ", "\t=", "   -   "]) assert.equal(halfTypedUnderline(line), true, line);
  for (const line of ["--", "==", "---", "- a", "-a", "", "  ", "*", "+", "-=", "  -- "]) assert.equal(halfTypedUnderline(line), false, line);
});

/** The spans held in `text` (its spans `spans`) with the cursor on the
 * line `cursor` (1-based; null: none). */
function heldOf(text, spans, cursor) {
  const t = tableOf(tokensOf(spans));
  const lines = text.split("\n");
  const lineOf = (pos) => {
    let from = 0;
    for (let n = 0; n < lines.length; n++) {
      const to = from + lines[n].length;
      if (pos <= to) return { number: n + 1, from, text: lines[n] };
      from = to + 1;
    }
    throw new Error(`no line at ${pos}`);
  };
  const all = t.start.map((_, i) => i);
  return [...heldHeadings(t, NAMES, all, (n) => n === cursor, lineOf, (p) => p, (p) => p)].sort();
}

test("a heading whose underline is half-typed is held while the cursor is on that line", () => {
  // `- testing` then Enter and Tab: `  - ` under it, read as an underline
  const text = "- testing\n  - ";
  const spans = [
    [0, 1, "list-marker"],
    [2, 14, "heading-1"],
    [12, 13, "heading-marker"],
  ];
  assert.deepEqual(heldOf(text, spans, 2), [1, 2]);
  // the cursor away, or nowhere: as the preview has it
  assert.deepEqual(heldOf(text, spans, 1), []);
  assert.deepEqual(heldOf(text, spans, null), []);
});

test("an underline typed on purpose, and a heading of one line, are never held", () => {
  assert.deepEqual(heldOf("Title\n--", [[0, 8, "heading-1"], [6, 8, "heading-marker"]], 2), []);
  assert.deepEqual(heldOf("Title\n===", [[0, 9, "heading-1"], [6, 9, "heading-marker"]], 2), []);
  // an ATX heading's line
  assert.deepEqual(heldOf("# -", [[0, 3, "heading-1"], [0, 1, "heading-marker"]], 1), []);
  // a span that ends where the next line starts has none of it
  const text = "Title\n=\nnext";
  assert.deepEqual(heldOf(text, [[0, 8, "heading-1"], [6, 7, "heading-marker"]], 3), []);
  assert.deepEqual(heldOf(text, [[0, 8, "heading-1"], [6, 7, "heading-marker"]], 2), [0, 1]);
});

// The contents (contents.ts): the headings, their words as shown with
// markup hidden, their depth, the one the cursor is under.
const CNAMES = [
  "heading-1", "heading-2", "heading-3", "heading-marker", "emphasis", "emphasis-marker", "attributes", "block-quote",
  "link", "link-text", "link-marker", "link-destination", "cell-markdown", "cell-code", "code-block",
  "tp-project", "tp-body", "tp-colon", "tp-tag", "tp-tag-name", "tp-task",
];
function headingsOf(text, spans) {
  const tokens = [];
  const open = [];
  let last = 0;
  const put = (at, what) => {
    tokens.push(at - last, what);
    last = at;
  };
  for (const [start, end, name] of spans) {
    while (open.length > 0 && open[open.length - 1] <= start) put(open.pop(), 0);
    put(start, CNAMES.indexOf(name) + 1);
    open.push(end);
  }
  while (open.length > 0) put(open.pop(), 0);
  return headingsIn(tableOf(tokens), CNAMES, (a, b) => text.slice(a, b));
}

test("a note's headings: their words, their levels, not those in a quote", () => {
  const text = "# A *b* {#x}\n\nSet\n---\n\n> # Quoted\n\n### [Link](u) ##\n";
  const at = (s) => text.indexOf(s);
  const got = headingsOf(text, [
    [0, 12, "heading-1"],
    [0, 1, "heading-marker"],
    [4, 7, "emphasis"],
    [4, 5, "emphasis-marker"],
    [6, 7, "emphasis-marker"],
    [8, 12, "attributes"],
    [at("Set"), at("---") + 3, "heading-2"],
    [at("---"), at("---") + 3, "heading-marker"],
    [at("> #"), at("Quoted") + 6, "block-quote"],
    [at("# Quoted"), at("Quoted") + 6, "heading-1"],
    [at("### "), at(" ##\n") + 3, "heading-3"],
    [at("### "), at("### ") + 3, "heading-marker"],
    [at("[Link]"), at("(u)") + 3, "link"],
    [at("[Link]"), at("[Link]") + 1, "link-marker"],
    [at("Link"), at("Link") + 4, "link-text"],
    [at("](u)"), at("(u)") + 3, "link-destination"],
    [at(" ##\n") + 1, at(" ##\n") + 3, "heading-marker"],
  ]);
  assert.deepEqual(
    got.map((h) => [h.level, h.text]),
    [
      [1, "A b"],
      [2, "Set"],
      [3, "Link"],
    ],
  );
  // a setext heading's place is its first line
  assert.deepEqual([got[1].from, got[1].to], [at("Set"), at("Set") + 3]);
  assert.deepEqual(depthsOf(got), [0, 1, 2]);
  assert.deepEqual(depthsOf([{ level: 1 }, { level: 3 }, { level: 2 }, { level: 1 }, { level: 2 }]), [0, 1, 1, 0, 1]);
  assert.deepEqual(depthsOf([{ level: 2 }, { level: 1 }, { level: 3 }]), [0, 0, 1]);
  // the section the cursor is in
  assert.equal(headingAt(got, 0), 0);
  assert.equal(headingAt(got, at("Set") - 1), 0);
  assert.equal(headingAt(got, at("Set")), 1);
  assert.equal(headingAt(got, text.length), 2);
  assert.equal(headingAt([{ from: 5 }], 2), -1);
  assert.equal(headingAt([], 2), -1);
});

test("a notebook's Markdown cells' headings; a TaskPaper outline's projects", () => {
  const nb = "# Cell\n\n```python\n# not one\n```\n";
  assert.deepEqual(
    headingsOf(nb, [
      [0, 6, "cell-markdown"],
      [0, 6, "heading-1"],
      [0, 1, "heading-marker"],
      [8, nb.length - 1, "cell-code"],
      [8, nb.length - 1, "code-block"],
    ]).map((h) => h.text),
    ["Cell"],
  );
  const tp = "Home: @weekend\n\t- milk\n\tShop:\n";
  const at = (s) => tp.indexOf(s);
  const got = headingsOf(tp, [
    [0, 14, "tp-project"],
    [0, 4, "tp-body"],
    [4, 5, "tp-colon"],
    [6, 14, "tp-tag"],
    [6, 14, "tp-tag-name"],
    [at("\t- "), at("milk") + 4, "tp-task"],
    [at("\tShop"), at("Shop:") + 5, "tp-project"],
    [at("Shop"), at("Shop") + 4, "tp-body"],
    [at("Shop:") + 4, at("Shop:") + 5, "tp-colon"],
  ]);
  assert.deepEqual(
    got.map((h) => [h.level, h.text]),
    [
      [1, "Home"],
      [2, "Shop"],
    ],
  );
});

test("the core's words of the headings, and a patch of them", () => {
  // `# A *b*`, its words given: those, not the text's
  const t = tableOf(heading, [], [], ["A b (the core's)"]);
  assert.equal(t.headings[0], "A b (the core's)");
  const s = new Stylings();
  s.take({ path: "a.md", version: 1, tokens: heading, headings: ["one", "two", "three", "four"] });
  assert.deepEqual(s.headings, ["one", "two", "three", "four"]);
  // a patch of the tokens with none: the same words
  s.take({ path: "a.md", version: 2, base: 1, keep: [10, 0], tokens: [] });
  assert.deepEqual(s.headings, ["one", "two", "three", "four"]);
  // one changed, the others kept
  s.take({ path: "a.md", version: 3, base: 2, keep: [10, 0], tokens: [], headings: ["TWO", "new"], "headings-keep": [1, 2] });
  assert.deepEqual(s.headings, ["one", "TWO", "new", "three", "four"]);
  // whole again
  s.take({ path: "a.md", version: 4, tokens: heading });
  assert.deepEqual(s.headings, []);
});
