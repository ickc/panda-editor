// A block of cells on the clipboard (cellblock.ts): tab-separated text as
// spreadsheets write it, read and written.
//
//     node --experimental-strip-types --test ui/tests/cellblock.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { cellValue, fill, parseTsv, writeHtml, writeTsv } from "../src/cellblock.ts";

test("rows and cells, the last line break the last row's end", () => {
  assert.deepEqual(parseTsv("a\tb\r\nc\td\r\n"), [["a", "b"], ["c", "d"]]);
  assert.deepEqual(parseTsv("a\tb\nc"), [["a", "b"], ["c", ""]]);
  assert.deepEqual(parseTsv("a\t\n\tb"), [["a", ""], ["", "b"]]);
  assert.deepEqual(parseTsv("one\n"), [["one"]]);
  // no tab and no line break: the text as it is, quotes and all
  assert.deepEqual(parseTsv('"a"'), [['"a"']]);
});

test("quoted fields, and quotes that open none", () => {
  assert.deepEqual(parseTsv('"two\nlines"\t"a ""b"""\n"x\ty"\tz'), [["two\nlines", 'a "b"'], ["x\ty", "z"]]);
  assert.deepEqual(parseTsv('"open\n5\ta'), [['"open', ""], ["5", "a"]]);
  assert.deepEqual(parseTsv('"hi" there\tb'), [['"hi" there', "b"]]);
});

test("written as it is read", () => {
  const block = [["a", "two\nlines", 'say "x"'], ['"q', "t\tab", ""]];
  assert.deepEqual(parseTsv(writeTsv(block)), block);
  assert.equal(writeHtml([["<a&b>", "x\ny"]]), "<table><tr><td>&lt;a&amp;b&gt;</td><td>x<br>y</td></tr></table>");
});

test("a selection that is a whole number of the block is filled", () => {
  assert.deepEqual(fill([["a"]], 2, 2), [["a", "a"], ["a", "a"]]);
  assert.deepEqual(fill([["a", "b"]], 2, 2), [["a", "b"], ["a", "b"]]);
  assert.deepEqual(fill([["a", "b"]], 1, 3), [["a", "b"]]);
});

test("a note's cell as a value", () => {
  assert.equal(cellValue("one\\\ntwo \\| three"), "one\ntwo | three");
});
