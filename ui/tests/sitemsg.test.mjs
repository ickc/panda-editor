// The Site view's frame messages, checked as hostile (sitemsg.ts). Run by
// Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/sitemsg.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { MAX_HEADINGS, MAX_HREF, frameMessage, linkTarget } from "../src/sitemsg.ts";

const frame = { name: "the frame's window" };
const from = (data, over = {}) => frameMessage({ source: frame, origin: "null", data, ...over }, frame);

test("the four shapes, from the frame", () => {
  assert.deepEqual(from({ panda: "ready" }), { panda: "ready" });
  assert.deepEqual(from({ panda: "shown", version: 3 }), { panda: "shown", version: 3 });
  assert.deepEqual(from({ panda: "headings", at: [["a", 0], ["b", 12.5]] }), {
    panda: "headings",
    at: [["a", 0], ["b", 12.5]],
  });
  assert.deepEqual(from({ panda: "link", href: "https://x.org/" }), { panda: "link", href: "https://x.org/" });
  // what else a message holds is not taken
  assert.deepEqual(from({ panda: "ready", extra: { x: 1 } }), { panda: "ready" });
});

test("from anywhere else, nothing", () => {
  assert.equal(from({ panda: "ready" }, { source: {} }), null);
  assert.equal(from({ panda: "ready" }, { source: null }), null);
  assert.equal(frameMessage({ source: undefined, origin: "null", data: { panda: "ready" } }, undefined), null);
  assert.equal(frameMessage({ source: null, origin: "null", data: { panda: "ready" } }, null), null);
  // the frame given an origin (no longer sealed): refused
  assert.equal(from({ panda: "ready" }, { origin: "http://127.0.0.1:7263" }), null);
});

test("wrong shapes, types and sizes: nothing", () => {
  for (const data of [
    null,
    undefined,
    "ready",
    7,
    [],
    ["ready"],
    {},
    { panda: "Ready" },
    { panda: "page", html: "<p>" },
    { panda: "scroll", id: "a" },
    { panda: "shown" },
    { panda: "shown", version: -1 },
    { panda: "shown", version: 1.5 },
    { panda: "shown", version: "3" },
    { panda: "shown", version: 2 ** 60 },
    { panda: "headings" },
    { panda: "headings", at: {} },
    { panda: "headings", at: [["a"]] },
    { panda: "headings", at: [["a", 1, 2]] },
    { panda: "headings", at: [[1, 1]] },
    { panda: "headings", at: [["", 1]] },
    { panda: "headings", at: [["a".repeat(1025), 1]] },
    { panda: "headings", at: [["a", -1]] },
    { panda: "headings", at: [["a", Infinity]] },
    { panda: "headings", at: [["a", NaN]] },
    { panda: "headings", at: [["a", "1"]] },
    { panda: "headings", at: Array.from({ length: MAX_HEADINGS + 1 }, (_, i) => [`h${i}`, i]) },
    { panda: "link" },
    { panda: "link", href: "" },
    { panda: "link", href: 5 },
    { panda: "link", href: "x".repeat(MAX_HREF + 1) },
  ]) {
    assert.equal(from(data), null, JSON.stringify(data)?.slice(0, 80));
  }
  // a getter that throws is never reached: an own field of a plain object
  // is read once, and an object with a throwing `panda` is the site's own
  // fault (posted messages are structured clones: no getters arrive)
});

test("where a link leads", () => {
  const root = "http://127.0.0.1:7263/site/0123456789abcdef0123456789abcdef/";
  assert.deepEqual(linkTarget(root + "posts/other/#x", root), { site: "posts/other/#x" });
  assert.deepEqual(linkTarget(root, root), { site: "" });
  assert.deepEqual(linkTarget(root + "f.pdf?a=1", root), { site: "f.pdf?a=1" });
  // the same host, out of the frame's root: nothing (the editor's own
  // routes, another capability)
  assert.equal(linkTarget("http://127.0.0.1:7263/library/a.md", root), null);
  assert.equal(linkTarget("http://127.0.0.1:7263/site/ffffffffffffffffffffffffffffffff/x", root), null);
  assert.equal(linkTarget("http://u:p@127.0.0.1:7263/site/0123456789abcdef0123456789abcdef/x", root), null);
  // other sites: a tab
  assert.deepEqual(linkTarget("https://example.org/a", root), { tab: "https://example.org/a" });
  assert.deepEqual(linkTarget("http://127.0.0.1:9999/x", root), { tab: "http://127.0.0.1:9999/x" });
  assert.deepEqual(linkTarget("mailto:a@example.org", root), { tab: "mailto:a@example.org" });
  // other schemes: nowhere
  for (const href of ["javascript:alert(1)", "data:text/html,x", "file:///etc/passwd", "blob:null/x", "about:blank", "x", ""]) {
    assert.equal(linkTarget(href, root), null, href);
  }
});
