// Format Document's edits applied over what was typed meanwhile
// (formatdoc.ts; DESIGN, "Formatting"): moved over it, dropped where they
// touch it. Run by Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/formatdoc.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { ChangeSet, EditorState } from "@codemirror/state";

import { editsNow, formatsOnSave } from "../src/formatdoc.ts";

/** The text after `edits` of `base`, with `typed` (changes of `base`)
 * made first, as the page has it when the answer comes. */
function after(base, typed, edits) {
  const state = EditorState.create({ doc: base });
  const since = typed === null ? ChangeSet.empty(base.length) : ChangeSet.of(typed, base.length);
  const now = since.apply(state.doc);
  const { changes, dropped } = editsNow(edits, since);
  return { text: ChangeSet.of(changes, now.length).apply(now).toString(), dropped };
}

test("nothing typed: the edits as they are", () => {
  const r = after("a  b\nc\n=\n", null, [
    { from: 1, to: 3, insert: " " },
    { from: 5, to: 5, insert: "# " },
    { from: 6, to: 8, insert: "" },
  ]);
  assert.deepEqual(r, { text: "a b\n# c\n", dropped: 0 });
});

test("typed elsewhere: moved over it", () => {
  // "xyz" typed at the start, before both edits
  const r = after("a  b\n\nc  d\n", { from: 0, insert: "xyz" }, [
    { from: 1, to: 3, insert: " " },
    { from: 7, to: 9, insert: " " },
  ]);
  assert.deepEqual(r, { text: "xyza b\n\nc d\n", dropped: 0 });
});

test("typed over an edit: that edit dropped, the others kept", () => {
  // the second run of spaces replaced by the person meanwhile
  const r = after("a  b\n\nc  d\n", { from: 7, to: 9, insert: "-" }, [
    { from: 1, to: 3, insert: " " },
    { from: 7, to: 9, insert: " " },
  ]);
  assert.deepEqual(r, { text: "a b\n\nc-d\n", dropped: 1 });
});

test("typed at an insertion's place: dropped, nothing typed is lost", () => {
  const r = after("x\n", { from: 0, insert: "y" }, [{ from: 0, to: 0, insert: "# " }]);
  assert.deepEqual(r, { text: "yx\n", dropped: 1 });
});

test("format_on_save: the library's over the person's, off by default", () => {
  assert.equal(formatsOnSave(undefined, undefined), false);
  assert.equal(formatsOnSave(undefined, "on"), true);
  assert.equal(formatsOnSave("off", "on"), false);
  assert.equal(formatsOnSave("on", "off"), true);
});
