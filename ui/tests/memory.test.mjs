// What the page remembers (memory.ts): the browser's copy at the start,
// the core's values taken once, at the first `hello`, a change made before
// it winning, what the core lacks sent to it, a value lost with the
// connection sent again, a server that keeps nothing leaving the copy
// alone. Run by Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/memory.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

// a browser's storage, holding what a page before left
const stored = new Map([
  ["panda:left", "hidden"],
  ["panda:markup", "shown"],
  ["panda:last:Notes", "a.md"],
  // the one right side of before 2026-11-28
  ["panda:right", "history"],
]);
globalThis.window = {
  localStorage: {
    getItem: (k) => stored.get(k) ?? null,
    setItem: (k, v) => void stored.set(k, String(v)),
  },
};
const memory = await import("../src/memory.ts");

/** The core: what it was told, and how it answers. */
const told = [];
let answer = () => Promise.resolve(true);
memory.connect((key, value) => {
  told.push(`${key}=${value}`);
  return answer(key, value);
});
const settle = () => new Promise((r) => setTimeout(r, 0));

test("the copy first; the core's values at the first hello; the copy's extras sent", async () => {
  assert.equal(memory.recall("left"), "hidden");
  assert.equal(memory.recall("markup"), "shown");
  // the one right side of before: the preview shown, the sidebar on History
  assert.equal(memory.recall("preview"), "shown");
  assert.equal(memory.recall("panel"), "history");
  assert.deepEqual(memory.fromRight("closed"), ["hidden", "closed"]);
  assert.deepEqual(memory.fromRight("preview"), ["shown", "closed"]);
  // a library's value is known once hello names the library
  assert.equal(memory.recall("last"), null);
  const seen = [];
  memory.watch("left", (v) => seen.push(v));
  // changed before the core answered: this one wins
  memory.remember("follow", "off");
  assert.deepEqual(told, []);
  memory.hello({ library: "Notes", memory: { left: "shown", follow: "on", panel: "closed" } });
  await settle();
  assert.equal(memory.recall("left"), "shown");
  assert.deepEqual(seen, ["shown"]);
  assert.equal(memory.recall("panel"), "closed");
  assert.equal(memory.recall("follow"), "off");
  assert.equal(memory.recall("last"), "a.md");
  // the copy is the core's now
  assert.equal(stored.get("panda:left"), "shown");
  // what the core lacked, and the change made meanwhile, were sent
  assert.deepEqual(told.sort(), ["follow=off", "last=a.md", "markup=shown", "preview=shown"]);
});

test("later hellos do not change what the person sees", async () => {
  told.length = 0;
  memory.hello({ library: "Notes", memory: { left: "hidden", panel: "history" } });
  await settle();
  assert.equal(memory.recall("left"), "shown");
  assert.equal(memory.recall("panel"), "closed");
  assert.deepEqual(told, []);
});

test("a value lost with the connection is sent after the next hello; a refused one is not", async () => {
  told.length = 0;
  answer = () => Promise.reject(new Error("lost"));
  memory.remember("panel", "history");
  await settle();
  assert.deepEqual(told, ["panel=history"]);
  // nothing more is sent until the connection is back
  memory.remember("record", "on");
  await settle();
  assert.deepEqual(told, ["panel=history"]);
  answer = (key) => Promise.resolve(key !== "record");
  memory.hello({ library: "Notes", memory: {} });
  await settle();
  await settle();
  assert.deepEqual(told.sort(), ["record=on", "panel=history", "panel=history"].sort());
  told.length = 0;
  memory.hello({ library: "Notes", memory: {} });
  await settle();
  assert.deepEqual(told, []);
});

test("a server that keeps nothing is told nothing; the copy keeps the values", async () => {
  told.length = 0;
  memory.hello({ library: "Notes" });
  memory.remember("markup", "hidden");
  await settle();
  assert.deepEqual(told, []);
  assert.equal(stored.get("panda:markup"), "hidden");
  memory.remember("last", "b.md");
  assert.equal(stored.get("panda:last:Notes"), "b.md");
});
