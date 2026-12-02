// What the Markdown commands write at the beginnings of lines (lists.ts:
// a list made or changed, a task ticked, a quote, a heading, a fence,
// inline code's backticks, an address pasted). Which lines are items is
// the reader's to say; here, as the editor would pass it. Run by Node:
//
//     node --experimental-strip-types --test ui/tests/format.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { codeTicks, fenceFor, headingAt, leadOf, pastedAddress, relist, setHeading, tickTasks, toggleQuote } from "../src/lists.ts";

/** The lines of `text` with each line that begins an item marked so (as
 * the reader would say it). */
const itemsOf = (lines) => lines.map((t) => {
  const l = leadOf(t);
  return l !== null && l.marker !== "";
});
const re = (text, kind) => {
  const lines = text.split("\n");
  return relist(lines, itemsOf(lines), kind).join("\n");
};

test("lines made a list: a paragraph is one item, its later lines under its text", () => {
  assert.equal(re("one\n\ntwo", "bullet"), "- one\n\n- two");
  assert.equal(re("one\ntwo\nthree", "bullet"), "- one\n  two\n  three");
  assert.equal(re("one\n\ntwo\n\nthree", "numbered"), "1. one\n\n2. two\n\n3. three");
  assert.equal(re("one\n\ntwo", "task"), "- [ ] one\n\n- [ ] two");
  assert.equal(re("> quoted", "bullet"), "> - quoted");
});

test("a list of one kind made another keeps its text, its boxes and the lines under its items", () => {
  assert.equal(re("- a\n- b\n  more\n  - c", "numbered"), "1. a\n2. b\n   more\n   1. c");
  assert.equal(re("1. a\n2. b\n   more", "bullet"), "- a\n- b\n  more");
  assert.equal(re("- [x] done\n- [ ] not", "bullet"), "- done\n- not");
  assert.equal(re("- a\n- [x] b", "task"), "- [ ] a\n- [x] b");
  assert.equal(re("- a\n  - b\n- c", "numbered"), "1. a\n   1. b\n2. c");
  // a lazy line stays as it is
  assert.equal(re("- a\nlazy\n- b", "numbered"), "1. a\nlazy\n2. b");
});

test("the same kind again: plain text, the lines under it moved back", () => {
  assert.equal(re("- a\n- b\n  more", "bullet"), "a\nb\nmore");
  assert.equal(re("1. a\n2. b", "numbered"), "a\nb");
  assert.equal(re("- [ ] a\n- [x] b", "task"), "a\nb");
  assert.equal(re("- a\n  - b", "bullet"), "a\nb");
  assert.equal(re("> - a\n> - b", "bullet"), "> a\n> b");
});

test("a task's box ticked, every one when some are not, else unticked", () => {
  const tick = (text) => {
    const lines = text.split("\n");
    return tickTasks(lines, itemsOf(lines))?.join("\n") ?? null;
  };
  assert.equal(tick("- [ ] a\n- [x] b\n- c"), "- [x] a\n- [x] b\n- c");
  assert.equal(tick("- [x] a\n- [X] b"), "- [ ] a\n- [ ] b");
  assert.equal(tick("1. [ ] a"), "1. [x] a");
  assert.equal(tick("- a\nplain"), null);
});

test("a block quote on and off: around an item, at one column for the run", () => {
  const q = (text) => {
    const lines = text.split("\n");
    return toggleQuote(lines, itemsOf(lines)).join("\n");
  };
  assert.equal(q("one\ntwo"), "> one\n> two");
  assert.equal(q("one\n\ntwo"), "> one\n>\n> two");
  assert.equal(q("> one\n>\n> two"), "one\n\ntwo");
  // an item: the quote around it, the item's later lines with it
  assert.equal(q("- item\n  more"), "> - item\n>   more");
  assert.equal(q("> - item\n>   more"), "- item\n  more");
  assert.equal(q("- a\n  1. b\n  2. c"), "> - a\n>   1. b\n>   2. c");
  assert.equal(q("- a\n- b"), "> - a\n> - b");
  assert.equal(q("1. [ ] a"), "> 1. [ ] a");
  // an item in an item whose beginning is not among the lines: inside it
  assert.equal(q("  - inner\n    more"), "  > - inner\n  >   more");
  assert.equal(q("  > - inner\n  >   more"), "  - inner\n    more");
  // a later paragraph of an item, and the blank line between two: at the
  // quote's column (at the line's start it would end the item)
  assert.equal(q("  words"), "  > words");
  assert.equal(q("  one\n\n  two"), "  > one\n  >\n  > two");
  assert.equal(q("  > one\n  >\n  > two"), "  one\n\n  two");
  // a quote typed inside an item is taken off; one inside is kept when
  // the item is quoted around
  assert.equal(q("- > item\n  > more"), "- item\n  more");
  assert.equal(q("- a\n  > b"), "> - a\n>   > b");
  assert.equal(q("> - > a"), "- > a");
  assert.equal(q("> one\ntwo"), "> one\n> two");
  assert.equal(q("> > deep"), "> deep");
  assert.equal(q(""), "> ");
});

test("headings: a level set, changed, taken off, after a list's beginning", () => {
  assert.equal(setHeading("Title", 0, 2), "## Title");
  assert.equal(setHeading("## Title", 0, 3), "### Title");
  assert.equal(setHeading("### Title ###", 0, 0), "Title");
  assert.equal(setHeading("- item", 2, 1), "- # item");
  assert.equal(headingAt("#### x", 0), 4);
  assert.equal(headingAt("#hashtag", 0), 0);
  assert.equal(headingAt("####### seven", 0), 0);
});

test("a fence longer than any in the block; inline code's backticks", () => {
  assert.equal(fenceFor(["a", "b"]), "```");
  assert.equal(fenceFor(["````js", "x", "````"]), "`````");
  assert.deepEqual(codeTicks("x"), { open: "`", close: "`" });
  assert.deepEqual(codeTicks("a ` b"), { open: "``", close: "``" });
  assert.deepEqual(codeTicks("`x``"), { open: "``` ", close: " ```" });
});

test("an address pasted: the web's and mail's, alone", () => {
  assert.equal(pastedAddress("https://example.org/a?b=c#d"), "https://example.org/a?b=c#d");
  assert.equal(pastedAddress("  http://example.org\n"), "http://example.org");
  assert.equal(pastedAddress("mailto:a@example.org"), "mailto:a@example.org");
  assert.equal(pastedAddress("https://a.org and more"), null);
  assert.equal(pastedAddress("ftp://example.org"), null);
  assert.equal(pastedAddress("example.org"), null);
  assert.equal(pastedAddress("javascript:alert(1)"), null);
  assert.equal(pastedAddress("https://"), null);
});
