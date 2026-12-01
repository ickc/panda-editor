// What the tab strip says of each tab (tabnames.ts): the tree's name (a
// note without `.md`), the folders of tabs of the same name (the shortest
// end that tells them apart), and where a dragged tab lands. Run by Node,
// which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/tabnames.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { placeAmong, tabNames } from "../src/tabnames.ts";

const words = (paths) => tabNames(paths).map((n) => (n.folder === "" ? n.name : `${n.name} ${n.folder}`));

test("a note without .md, any other file with its extension, no folder when the names differ", () => {
  assert.deepEqual(words(["a/Plans.md", "b/tool.py", "data.csv", "LICENSE", "x/Notes.MD"]), ["Plans", "tool.py", "data.csv", "LICENSE", "Notes"]);
});

test("two of one name: the last folder of each, marked when more is above it", () => {
  assert.deepEqual(words(["work/one/note.md", "work/two/note.md", "other.md"]), ["note …/one", "note …/two", "other"]);
  assert.deepEqual(words(["one/note.md", "two/note.md"]), ["note one", "note two"]);
});

test("the shortest end that tells them apart, each its own", () => {
  assert.deepEqual(words(["a/b/two/note.md", "c/two/note.md", "d/one/note.md"]), ["note …/b/two", "note c/two", "note …/one"]);
  // one folder's end is the whole of another's
  assert.deepEqual(words(["x/two/note.md", "two/note.md"]), ["note x/two", "note two"]);
});

test("at the library's top: /", () => {
  assert.deepEqual(words(["note.md", "a/note.md"]), ["note /", "note a"]);
});

test("a note and a file of one name in one folder: their whole names", () => {
  assert.deepEqual(words(["a/x.md", "a/x", "b/x.md"]), ["x.md a", "x a", "x b"]);
  assert.deepEqual(words(["x.md", "x"]), ["x.md", "x"]);
});

test("the same name in another case is another name", () => {
  assert.deepEqual(words(["a/Note.md", "b/note.md"]), ["Note", "note"]);
});

test("a dragged tab lands after the tabs whose middle it has passed", () => {
  const centres = [50, 150, 250];
  assert.equal(placeAmong(centres, 10), 0);
  assert.equal(placeAmong(centres, 50), 0);
  assert.equal(placeAmong(centres, 51), 1);
  assert.equal(placeAmong(centres, 200), 2);
  assert.equal(placeAmong(centres, 900), 3);
  assert.equal(placeAmong([], 5), 0);
});
