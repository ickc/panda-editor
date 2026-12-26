// A patch of a rendering, put into the rendering the page has
// (rendering.ts). Run by Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/rendering.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { Renderings } from "../src/rendering.ts";

// three pieces and the end: lengths in UTF-16 units (the second holds a
// character of two units)
const whole = {
  path: "a.md",
  version: 3,
  html: "<h1>One</h1>" + "\n<p>𝑥</p>" + "\n<p>Three</p>" + "\n",
  blocks: [12, 1, 0, 10, 2, 0, 13, 2, 0, 1, 0, 0],
};

test("a whole rendering is taken as it is", () => {
  const r = new Renderings();
  assert.deepEqual(r.take(whole), { html: whole.html, blocks: whole.blocks, version: 3 });
});

test("a patch replaces the pieces between", () => {
  const r = new Renderings();
  r.take(whole);
  // the second piece changed, and gained a line: the third begins further
  const next = r.take({ path: "a.md", version: 4, base: 3, keep: [1, 2], gap: 3, html: "\n<p>𝑥 and 𝑦</p>", blocks: [18, 2, 1] });
  assert.deepEqual(next, {
    html: "<h1>One</h1>" + "\n<p>𝑥 and 𝑦</p>" + "\n<p>Three</p>" + "\n",
    blocks: [12, 1, 0, 18, 2, 1, 13, 3, 0, 1, 0, 0],
    version: 4,
  });
  // and the next patch is of that one: a piece added at the start
  const third = r.take({ path: "a.md", version: 5, base: 4, keep: [0, 4], gap: 2, html: "<p>new</p>\n", blocks: [11, 1, 0] });
  assert.equal(third.html, "<p>new</p>\n" + next.html);
  assert.deepEqual(third.blocks, [11, 1, 0, 12, 2, 0, 18, 2, 1, 13, 3, 0, 1, 0, 0]);
});

test("nothing between, and nothing kept at the end", () => {
  const r = new Renderings();
  r.take(whole);
  assert.deepEqual(r.take({ path: "a.md", version: 4, base: 3, keep: [4, 0], gap: 0, html: "" }), { html: whole.html, blocks: whole.blocks, version: 4 });
  const cut = r.take({ path: "a.md", version: 5, base: 4, keep: [1, 0], gap: 0, html: "\n", blocks: [1, 0, 0] });
  assert.deepEqual(cut, { html: "<h1>One</h1>\n", blocks: [12, 1, 0, 1, 0, 0], version: 5 });
});

test("a patch of another rendering is refused, and changes nothing", () => {
  const r = new Renderings();
  const patch = { path: "a.md", version: 4, base: 3, keep: [1, 2], gap: 2, html: "\n<p>y</p>", blocks: [9, 2, 0] };
  assert.equal(r.take(patch), null); // no rendering yet
  r.take(whole);
  assert.equal(r.take({ ...patch, base: 2 }), null); // of an older one
  assert.equal(r.take({ ...patch, path: "b.md" }), null); // of another document
  assert.equal(r.take({ ...patch, keep: [3, 2] }), null); // more pieces than there are
  assert.notEqual(r.take(patch), null); // the right one still fits
  r.clear();
  assert.equal(r.take({ ...patch, version: 5, base: 4 }), null);
});

test("the rendering is read back whole, as the last one taken made it", () => {
  const r = new Renderings();
  assert.equal(r.current, null);
  r.take(whole);
  assert.deepEqual(r.current, { html: whole.html, blocks: whole.blocks, version: 3 });
  const next = r.take({ path: "a.md", version: 4, base: 3, keep: [1, 2], gap: 3, html: "\n<p>𝑥 and 𝑦</p>", blocks: [18, 2, 1] });
  assert.deepEqual(r.current, next);
  // a patch refused leaves it as it was
  assert.equal(r.take({ path: "a.md", version: 9, base: 7, keep: [1, 2], html: "" }), null);
  assert.deepEqual(r.current, next);
  r.clear();
  assert.equal(r.current, null);
});

test("the blocks inside the pieces: taken, patched, read back", () => {
  const r = new Renderings();
  // the second piece has two blocks inside (an item at its first line, a
  // row two lines further), the others none
  const first = r.take({ ...whole, inner: [0, 2, 0, 17, 0, 0] });
  assert.deepEqual(first.inner, [[], [0, 17], [], []]);
  // a patch of the third piece, which now has one; the second's kept
  const next = r.take({ path: "a.md", version: 4, base: 3, keep: [2, 1], gap: 2, html: "\n<p>Four</p>", blocks: [12, 2, 0], inner: [1, 0] });
  assert.deepEqual(next.inner, [[], [0, 17], [0], []]);
  assert.deepEqual(r.current, next);
  // a patch without `inner`: its pieces have none
  const third = r.take({ path: "a.md", version: 5, base: 4, keep: [1, 2], gap: 2, html: "\n<p>𝑥</p>", blocks: [10, 2, 0] });
  assert.deepEqual(third.inner, [[], [], [0], []]);
  // none left: no `inner` at all
  const fourth = r.take({ path: "a.md", version: 6, base: 5, keep: [2, 1], gap: 2, html: "\n<p>Five</p>", blocks: [12, 2, 0] });
  assert.equal("inner" in fourth, false);
  // an `inner` that does not fit its pieces: left out
  assert.equal("inner" in r.take({ ...whole, version: 9, inner: [5, 1] }), false);
});

test("the filters a note goes through: kept by a patch, or changed by it", () => {
  const r = new Renderings();
  const filter = { run: ["pandoc-xref"], meta: "{}" };
  assert.deepEqual(r.take({ ...whole, filter }).filter, filter);
  const patch = { path: "a.md", keep: [4, 0], gap: 0, html: "" };
  assert.deepEqual(r.take({ ...patch, version: 4, base: 3 }).filter, filter);
  const other = { ...filter, meta: '{"xref":{"t":"MetaBool","c":true}}' };
  assert.deepEqual(r.take({ ...patch, version: 5, base: 4, filter: other }).filter, other);
  assert.deepEqual(r.current.filter, other);
  // a whole rendering without any: none
  assert.equal("filter" in r.take({ ...whole, version: 6 }), false);
});
