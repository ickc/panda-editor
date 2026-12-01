// The open documents and the group that shows them (tabs.ts): a group's
// order and current tab, the registry's one document per path, found by
// its path through a rename, the order a reconnection resumes them in;
// the next and previous tab, a tab moved, one added behind the current;
// the tabs a reload brings back, checked as read from storage.
// Run by Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/tabs.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { REMEMBERED_BYTES, REMEMBERED_MAX, rememberedTabs, rememberedTabsOf, savedTabsOf, TabGroup, Tabs } from "../src/tabs.ts";

/** A tab as tabs.ts sees it: its path (a rename changes it). */
const tab = (path) => ({ path });

test("an empty page has no current tab", () => {
  const t = new Tabs();
  assert.equal(t.current(), null);
  assert.equal(t.isEmpty, true);
  assert.deepEqual(t.all(), []);
  assert.equal(t.find("a.md"), null);
});

test("a tab opened is the current one, and found by its path", () => {
  const t = new Tabs();
  const a = tab("a.md");
  t.open(a);
  assert.equal(t.current(), a);
  assert.equal(t.focused.current, a);
  assert.equal(t.find("a.md"), a);
  assert.equal(t.has(a), true);
  assert.equal(t.isEmpty, false);
});

test("a note is open once in a page", () => {
  const t = new Tabs();
  t.open(tab("a.md"));
  assert.throws(() => t.open(tab("a.md")));
  assert.equal(t.all().length, 1);
});

test("a renamed document is found by its new path", () => {
  const t = new Tabs();
  const a = tab("a.md");
  t.open(a);
  a.path = "b.md";
  assert.equal(t.find("a.md"), null);
  assert.equal(t.find("b.md"), a);
});

test("opening in the place of the one closed: what an opening does with one tab", () => {
  const t = new Tabs();
  const a = tab("a.md");
  t.open(a);
  const at = t.close(a);
  assert.equal(at, 0);
  assert.equal(t.current(), null);
  assert.equal(t.isEmpty, true);
  const b = tab("b.md");
  t.open(b, at);
  assert.equal(t.current(), b);
  assert.deepEqual(t.all(), [b]);
  assert.equal(t.has(a), false);
  assert.equal(t.find("a.md"), null);
});

test("a tab not there is not closed", () => {
  const t = new Tabs();
  t.open(tab("a.md"));
  assert.equal(t.close(tab("a.md")), -1);
  assert.equal(t.all().length, 1);
});

test("a group adds after its current tab, or at a place", () => {
  const g = new TabGroup();
  const [a, b, c, d] = ["a", "b", "c", "d"];
  g.add(a);
  g.add(b);
  assert.deepEqual(g.tabs, [a, b]);
  g.show(a);
  g.add(c);
  assert.deepEqual(g.tabs, [a, c, b]);
  assert.equal(g.current, c);
  g.add(d, 0);
  assert.deepEqual(g.tabs, [d, a, c, b]);
  assert.equal(g.current, d);
  assert.throws(() => g.add(d));
  assert.throws(() => g.show("e"));
});

test("a group's current tab closed: the one on its right shows, else on its left", () => {
  const g = new TabGroup();
  const [a, b, c] = ["a", "b", "c"];
  for (const x of [a, b, c]) g.add(x);
  g.show(b);
  assert.equal(g.remove(b), 1);
  assert.equal(g.current, c);
  assert.equal(g.remove(c), 1);
  assert.equal(g.current, a);
  assert.equal(g.remove(a), 0);
  assert.equal(g.current, null);
});

test("another tab closed leaves the current one", () => {
  const g = new TabGroup();
  const [a, b] = ["a", "b"];
  g.add(a);
  g.add(b);
  g.remove(a);
  assert.equal(g.current, b);
});

test("every open document, the current one first, then the others in their order", () => {
  const t = new Tabs();
  const [a, b, c] = [tab("a.md"), tab("b.md"), tab("c.md")];
  t.open(a);
  t.open(b);
  t.open(c);
  t.focused.show(b);
  assert.deepEqual(t.all(), [b, a, c]);
});

test("the next and the previous tab wrap, in the group's order; none with one tab", () => {
  const g = new TabGroup();
  assert.equal(g.beside(1), null);
  g.add("a");
  assert.equal(g.beside(1), null);
  assert.equal(g.beside(-1), null);
  g.add("b");
  g.add("c");
  assert.equal(g.current, "c");
  assert.equal(g.beside(1), "a");
  assert.equal(g.beside(-1), "b");
  g.show("a");
  assert.equal(g.beside(-1), "c");
  assert.equal(g.beside(1), "b");
});

test("a tab moved a place, not past either end; the current one stays", () => {
  const g = new TabGroup();
  for (const t of ["a", "b", "c"]) g.add(t);
  assert.equal(g.move("c", -1), true);
  assert.deepEqual(g.tabs, ["a", "c", "b"]);
  assert.equal(g.move("c", -1), true);
  assert.equal(g.move("c", -1), false);
  assert.deepEqual(g.tabs, ["c", "a", "b"]);
  assert.equal(g.move("b", 1), false);
  assert.equal(g.move("x", 1), false);
  assert.equal(g.current, "c");
});

test("a tab added behind the current one leaves it shown; in an empty group, none", () => {
  const t = new Tabs();
  const [a, b, c] = [tab("a.md"), tab("b.md"), tab("c.md")];
  t.open(a, undefined, false);
  assert.equal(t.current(), null);
  assert.equal(t.size, 1);
  t.focused.show(a);
  t.open(b, 0, false);
  t.open(c, 5, false);
  assert.equal(t.current(), a);
  assert.deepEqual(t.focused.tabs, [b, a, c]);
  assert.throws(() => t.open(tab("b.md"), 0, false));
});

test("the tabs a reload brings back: checked as read from storage", () => {
  const ok = { library: "id", paths: ["a.md", "d/b.md", "a.md"], current: "d/b.md" };
  // (kept before the temporary tab was: none is)
  assert.deepEqual(savedTabsOf(ok), { library: "id", paths: ["a.md", "d/b.md"], current: "d/b.md", temporary: "", text: [] });
  // shown as text: only paths of the list
  assert.deepEqual(savedTabsOf({ ...ok, text: ["d/b.md", "c.md"] })?.text, ["d/b.md"]);
  assert.deepEqual(savedTabsOf({ ...ok, temporary: "a.md" })?.temporary, "a.md");
  // the one shown, or the temporary one, not among them: none
  assert.deepEqual(savedTabsOf({ ...ok, current: "c.md" })?.current, "");
  assert.deepEqual(savedTabsOf({ ...ok, temporary: "c.md" })?.temporary, "");
  // every tab closed: an empty list, kept as it is
  assert.deepEqual(savedTabsOf({ library: "id", paths: [], current: "", temporary: "" }), { library: "id", paths: [], current: "", temporary: "", text: [] });
  // anything else is nothing
  for (const bad of [
    null,
    "a.md",
    [],
    { paths: ["a.md"], current: "" },
    { library: 1, paths: ["a.md"], current: "" },
    { library: "id", paths: "a.md", current: "" },
    { library: "id", paths: ["a.md", 3], current: "" },
    { library: "id", paths: [""], current: "" },
    { library: "id", paths: ["a\u0000.md"], current: "" },
    { library: "id", paths: ["a\n.md"], current: "" },
    { library: "id", paths: ["é".repeat(2049)], current: "" },
    { library: "id", paths: ["a.md"] },
    { library: "id", paths: ["a.md"], current: "", temporary: 1 },
    { library: "id", paths: ["a.md"], current: "", text: "a.md" },
  ]) {
    assert.equal(savedTabsOf(bad), null, JSON.stringify(bad));
  }
  // at the bound: 4,096 bytes
  assert.notEqual(savedTabsOf({ library: "id", paths: ["é".repeat(2048)], current: "" }), null);
});

test("a group tells who listens of each change of its order or current tab, and of nothing else", () => {
  const g = new TabGroup();
  let n = 0;
  g.listen(() => n++);
  const [a, b, c] = [tab("a.md"), tab("b.md"), tab("c.md")];
  g.add(a);
  g.add(b);
  g.add(c, undefined, false);
  assert.equal(n, 3);
  g.show(b);
  assert.equal(n, 3, "the current one shown again is no change");
  g.show(a);
  g.move(a, 1);
  assert.equal(n, 5);
  assert.equal(g.move(a, 5), true);
  assert.equal(g.move(a, 1), false);
  assert.equal(n, 6, "a move that moves nothing is no change");
  g.remove(c);
  g.showNone();
  assert.equal(n, 8);
});

test("the library's tabs remembered by the core: bounded, the one shown kept, read back checked", () => {
  const v = rememberedTabs(["a.md", "d/b.md"], "d/b.md", "a.md");
  assert.deepEqual(JSON.parse(v), { paths: ["a.md", "d/b.md"], current: "d/b.md", temporary: "a.md" });
  assert.deepEqual(rememberedTabsOf(v, "id"), { library: "id", paths: ["a.md", "d/b.md"], current: "d/b.md", temporary: "a.md", text: [] });
  // every tab closed: an empty list, not nothing
  assert.deepEqual(rememberedTabsOf(rememberedTabs([], "", ""), "id"), { library: "id", paths: [], current: "", temporary: "", text: [] });
  // too many: the first ones, the one shown kept
  const many = Array.from({ length: REMEMBERED_MAX + 20 }, (_, i) => `n/${i}.md`);
  const last = many.at(-1);
  const kept = JSON.parse(rememberedTabs(many, last, "n/0.md"));
  assert.equal(kept.paths.length, REMEMBERED_MAX);
  assert.equal(kept.paths.at(-1), last);
  assert.equal(kept.current, last);
  assert.equal(kept.temporary, "n/0.md");
  // too long: tabs left out from the end, the one shown kept
  const long = Array.from({ length: 30 }, (_, i) => `${i}/${"x".repeat(2000)}.md`);
  const fit = rememberedTabs(long, long[29], long[29]);
  assert.ok(new TextEncoder().encode(fit).length <= REMEMBERED_BYTES);
  assert.equal(JSON.parse(fit).current, long[29]);
  assert.ok(JSON.parse(fit).paths.length < 30);
  // what is not a list is nothing
  for (const bad of [null, "", "x", "[]", '["a.md"]', '{"paths":"a.md","current":"","temporary":""}', '{"paths":["a\\nb"],"current":"","temporary":""}']) {
    assert.equal(rememberedTabsOf(bad, "id"), null, String(bad));
  }
  // the core's library never comes from the value
  assert.equal(rememberedTabsOf('{"library":"other","paths":[],"current":"","temporary":""}', "id")?.library, "id");
});
