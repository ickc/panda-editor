// The Site view's frame messages, checked as hostile (sitemsg.ts). Run by
// Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/sitemsg.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { MAX_HEADINGS, MAX_HREF, autoId, frameMessage, headingIds, headOf, isSiteFrame, linkTarget } from "../src/sitemsg.ts";

const frame = { name: "the frame's window" };
const from = (data, over = {}) => frameMessage({ source: frame, origin: "null", data, ...over }, frame);

test("the six shapes, from the frame", () => {
  assert.deepEqual(from({ panda: "ready" }), { panda: "ready" });
  assert.deepEqual(from({ panda: "shown", version: 3 }), { panda: "shown", version: 3, full: false });
  assert.deepEqual(from({ panda: "shown", version: 3, full: true }), { panda: "shown", version: 3, full: true });
  assert.deepEqual(from({ panda: "scrolled", y: 120.5 }), { panda: "scrolled", y: 120.5 });
  assert.deepEqual(from({ panda: "heading", id: "a", y: -40 }), { panda: "heading", id: "a", y: -40 });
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
    { panda: "shown", version: 1, full: "yes" },
    { panda: "scrolled" },
    { panda: "scrolled", y: -1 },
    { panda: "scrolled", y: "1" },
    { panda: "scrolled", y: Infinity },
    { panda: "scrolled", y: 1e9 },
    { panda: "heading" },
    { panda: "heading", id: "a" },
    { panda: "heading", id: "", y: 0 },
    { panda: "heading", id: 1, y: 0 },
    { panda: "heading", id: "a".repeat(1025), y: 0 },
    { panda: "heading", id: "a", y: NaN },
    { panda: "heading", id: "a", y: -1e9 },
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

test("a page's head", () => {
  assert.equal(headOf("<!DOCTYPE html><html><head><title>a</title></head><body><p>x</p>"), "<!DOCTYPE html><html><head><title>a</title>");
  assert.equal(headOf("<HTML><HEAD><TITLE>a</TITLE></HEAD><BODY>"), "<HTML><HEAD><TITLE>a</TITLE>");
  // two pages that differ in their body only have one head
  assert.equal(headOf("<head><title>t</title></head><body><p>1</p>"), headOf("<head><title>t</title></head><body><p>2</p>"));
  // none to be found: null (a load each time)
  assert.equal(headOf("<p>no head</p>"), null);
  assert.equal(headOf("x".repeat(300 << 10) + "</head>"), null);
});

test("headings' ids, as pandoc's manual says", () => {
  // the manual's examples (auto_identifiers)
  assert.equal(autoId("Heading identifiers in HTML"), "heading-identifiers-in-html");
  assert.equal(autoId("Maître d'hôtel"), "maître-dhôtel");
  assert.equal(autoId("Dogs?--in my house?"), "dogs--in-my-house");
  assert.equal(autoId("HTML, S5, or RTF?"), "html-s5-or-rtf");
  assert.equal(autoId("3. Applications"), "applications");
  assert.equal(autoId("33"), "section");
  assert.equal(autoId("v1.2_x"), "v1.2_x");
  // written ids kept; the same words made unique
  assert.deepEqual(
    headingIds(["# Intro", "## Intro", "# Other {#mine}", "# Intro", "# Classes {.unnumbered #given}", "## Intro-1"], ["Intro", "Intro", "Other", "Intro", "Classes", "Intro-1"]),
    ["intro", "intro-1", "mine", "intro-2", "given", "intro-1-1"],
  );
});

test("a frame's address is the Site view's, never another of the server's", () => {
  assert.ok(isSiteFrame("/site/0a1b2c/"));
  for (const f of ["", "/", "library/", "/library/", "/s3cret/library/", "/site/", "/site//", "/site/../library/", "/site/a/b/", "//evil.example/", "https://evil.example/site/a/", "javascript:x"]) {
    assert.ok(!isSiteFrame(f), f);
  }
});
