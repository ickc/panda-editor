// Where a word double-clicked in the preview is in the text, as plain
// functions of text (wordplace.ts; DESIGN, "The panes kept together"). Run
// by Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/wordplace.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { codePlace, findWord, occurrences, oneWord, wholeWord, wordsOfSource } from "../src/wordplace.ts";

test("one word, as a double click selects it", () => {
  assert.equal(oneWord("apple"), "apple");
  assert.equal(oneWord("apple "), "apple");
  assert.equal(oneWord("don’t"), "don't");
  assert.equal(oneWord("snake_case"), "snake_case");
  assert.equal(oneWord("café"), "café");
  assert.equal(oneWord("42"), "42");
  assert.equal(oneWord("two words"), null);
  assert.equal(oneWord(""), null);
  assert.equal(oneWord(","), null);
  assert.equal(oneWord("end."), null);
  assert.equal(wholeWord("an apple a day", 3, 8), true);
  assert.equal(wholeWord("an apple a day", 3, 6), false);
  assert.equal(wholeWord("an apple a day", 4, 8), false);
});

test("occurrences are whole words", () => {
  assert.deepEqual(occurrences("pear pears apear pear_pie pear", "pear"), [0, 17, 26]);
  assert.deepEqual(occurrences("it’s it's", "it's"), [0, 5]);
});

test("the source's markup blanked, its length kept", () => {
  // each source, and the words "pear" left in it (where they stand: the
  // same places as in the source)
  const cases = [
    ["[a pear](https://pear.example/pear 'pear title') and pear", 2],
    ["# Pear {#pear .pear} pear", 1],
    ["Note[^pear] here", 0],
    ["&pear; and pear", 1],
    ["\\*pear\\*", 1],
    ["`code [x](pear)` [y](pear)", 1],
    ['a <span class="pear">pear</span>', 1],
    ["see <https://pear.example>", 1],
    ["x $pear^2$ y, $5 pear $6", 1],
    ["```pear\ncode pear\n```", 1],
    ["::: pear\npear\n:::", 1],
    ["[[pear page|the pear]]", 1],
    ["a <!-- pear --> b", 0],
    ["text^[a pear note] and pear", 1],
    ["[pear][pear] pear", 2],
  ];
  for (const [source, left] of cases) {
    const got = wordsOfSource(source);
    assert.equal(got.length, source.length, source);
    const places = occurrences(got, "pear");
    assert.equal(places.length, left, `${source} -> ${got}`);
    for (const i of places) assert.equal(source.slice(i, i + 4), "pear");
  }
  assert.equal(wordsOfSource("AT&amp;T"), "AT    &T");
  assert.equal(wordsOfSource("&#112;ear, &#x70;ear"), "     pear,      pear");
  assert.equal(wordsOfSource("1. one\n2) two\n- [x] three"), "   one\n   two\n-     three");
});

/** The place in `source` of the `n`-th (from 0) whole `word` in it. */
function nth(source, word, n) {
  return occurrences(source, word)[n];
}

test("a word found: the same occurrence in the source", () => {
  // the third pear shown is the fourth in the source (one is an address)
  const source = "A *pear*, [a pear](pear.html), and **pear**: pear.";
  const rendered = "A pear, a pear, and pear: pear.";
  const at = nth(rendered, "pear", 2);
  assert.equal(findWord(source, rendered, at, "pear"), source.indexOf("**pear") + 2);
  // the first
  assert.equal(findWord(source, rendered, 2, "pear"), 3);
  // smart punctuation: the reader's apostrophe
  assert.equal(findWord("It's 'it's'", "It’s ‘it’s’", 6, "it's"), 6);
  // not in the source: null (the block's first line)
  assert.equal(findWord("Text[^1] here", "Text1 here", 4, "1"), null);
  // more shown than written: the last
  assert.equal(findWord("pear", "pear pear", 5, "pear"), 0);
});

test("code: the line and column carried over", () => {
  // plain, after a fence
  const plain = "```\nlet a = 1;\nlet b = a;\n```";
  const code = "let a = 1;\nlet b = a;";
  const b = code.indexOf("b");
  assert.deepEqual(codePlace(plain, code, 0, b, b + 1), [plain.indexOf("b"), plain.indexOf("b") + 1]);
  // in a list item, the fence indented
  const item = "- an item\n\n  ```\n  x = 1\n    y = 2\n  ```";
  const c2 = "x = 1\n  y = 2";
  const y = c2.indexOf("y");
  assert.deepEqual(codePlace(item, c2, 0, y, y + 1), [item.indexOf("y"), item.indexOf("y") + 1]);
  // in a quote
  const quote = "> ```\n> one two\n> ```";
  assert.deepEqual(codePlace(quote, "one two", 0, 4, 7), [quote.indexOf("two"), quote.indexOf("two") + 3]);
  // tabs kept in the code
  const tabs = "```\nall:\n\techo done\n```";
  const c3 = "all:\n\techo done";
  assert.deepEqual(codePlace(tabs, c3, 0, c3.indexOf("done"), c3.indexOf("done") + 4), [tabs.indexOf("done"), tabs.indexOf("done") + 4]);
  // indented code
  const ind = "    first\n    second";
  assert.deepEqual(codePlace(ind, "first\nsecond", 0, 6, 12), [ind.indexOf("second"), ind.indexOf("second") + 6]);
  // two identical blocks: the second
  const two = "```\nsame\n```\n\n```\nsame\n```";
  assert.deepEqual(codePlace(two, "same", 1, 0, 4), [two.lastIndexOf("same"), two.lastIndexOf("same") + 4]);
  // a paragraph line that reads like the code is not it
  const para = "same\n\n```\nsame\n```";
  assert.deepEqual(codePlace(para, "same", 0, 0, 4), [para.lastIndexOf("same"), para.lastIndexOf("same") + 4]);
  // not there
  assert.equal(codePlace("```\nother\n```", "same", 0, 0, 4), null);
});
