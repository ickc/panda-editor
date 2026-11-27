// Code coloured (code.ts, and spans.ts's `codeBlocksIn`): which language a
// class names, the trees made and made again, the tokens' classes, and a
// code block's lines in the editor's text. Run by Node, which reads the
// TypeScript files as they are:
//
//     node --experimental-strip-types --test ui/tests/code.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { languages } from "@codemirror/language-data";
import { Text } from "@codemirror/state";

import { findLanguage, languageName, onCodeArrived, parserFor, shared, tokensOf, treeOf } from "../src/code.ts";
import { codeBlocksIn, spansIn, Stylings, tableOf } from "../src/spans.ts";

test("a class names a language by its name, an alias or an extension", () => {
  const name = (cls) => findLanguage(languages, languageName(cls))?.name ?? null;
  assert.equal(name("python"), "Python");
  assert.equal(name("Python"), "Python");
  assert.equal(name("{python}"), "Python");
  assert.equal(name("{r}"), "R");
  assert.equal(name("py"), "Python");
  assert.equal(name("js"), "JavaScript");
  assert.equal(name("rs"), "Rust");
  assert.equal(name("haskell"), "Haskell");
  assert.equal(name("c++"), "C++");
  assert.equal(name("sh"), "Shell");
  // not a name inside another (CodeMirror's fuzzy match takes `text` for
  // LaTeX's `tex`, and `ipython` for Python)
  assert.equal(name("text"), null);
  assert.equal(name("plaintext"), null);
  assert.equal(name("nosuchlanguage"), null);
  assert.equal(name("numberLines"), null);
  assert.equal(name(""), null);
  assert.equal(name("{}"), null);
});

test("what two texts share at their start and their end", () => {
  assert.deepEqual(shared("abcXdef", "abcYYdef"), [3, 3]);
  assert.deepEqual(shared("aaa", "aaaa"), [3, 0]);
  assert.deepEqual(shared("", "x"), [0, 0]);
  assert.deepEqual(shared("same", "same"), [4, 0]);
});

/** The parser of `cls`, once its code is here. */
async function parser(cls) {
  for (;;) {
    const p = parserFor(cls);
    if (p !== undefined) return p;
    await new Promise((done) => {
      const stop = onCodeArrived(() => {
        stop();
        done();
      });
    });
  }
}

/** The tokens of `text` as [text, classes]. */
function tokens(tree, text, from = 0, to = text.length) {
  const out = [];
  tokensOf(tree, from, to, (a, b, classes) => out.push([text.slice(a, b), classes]));
  return out;
}

test("Python's tokens, by CodeMirror's highlighter", async () => {
  const p = await parser("python");
  assert.equal(parserFor("nosuchlanguage"), null);
  const text = 'def f(x):\n    return "s" + 1  # note\n';
  const got = tokens(treeOf("python", p, text), text);
  const of = (t) => got.find(([s]) => s === t)?.[1];
  assert.equal(of("def"), "tok-keyword");
  assert.equal(of("f"), "tok-variableName tok-definition");
  assert.equal(of('"s"'), "tok-string");
  assert.equal(of("1"), "tok-number");
  assert.equal(of("# note"), "tok-comment");
  // only what is asked for: the second line
  assert.ok(tokens(treeOf("python", p, text), text, 10, text.length).every(([s]) => !["def", "f"].includes(s)));
  // the same text: the same tree, not parsed again
  assert.equal(treeOf("python", p, text), treeOf("python", p, text));
});

test("a long text typed in is parsed from the tree before, to the same tokens", async () => {
  const p = await parser("python");
  const lines = [];
  for (let i = 0; i < 500; i++) lines.push(`def f${i}(x):\n    return x + ${i}  # n ${i}`);
  const before = lines.join("\n");
  treeOf("python", p, before);
  // a key in the middle
  const at = before.indexOf("return x + 250");
  const after = before.slice(0, at) + 'y = "q"; ' + before.slice(at);
  const reused = treeOf("python", p, after);
  const fresh = p.parse(after);
  assert.deepEqual(tokens(reused, after), tokens(fresh, after));
});

// The spans of a text as the core sends them: [from, to, name], an outer
// one before those in it.
const NAMES = ["code-block", "code-marker", "info-string", "quote-marker", "block-quote", "list-marker"];
function tokensFrom(spans) {
  const out = [];
  const open = [];
  let at = 0;
  const to = (pos, what) => {
    out.push(pos - at, what);
    at = pos;
  };
  for (const [from, end, name] of spans) {
    while (open.length > 0 && open.at(-1) <= from) to(open.pop(), 0);
    to(from, NAMES.indexOf(name) + 1);
    open.push(end);
  }
  while (open.length > 0) to(open.pop(), 0);
  return out;
}

function blocks(text, spans, languages) {
  const doc = Text.of(text.split("\n"));
  const t = tableOf(tokensFrom(spans), languages);
  const shown = spansIn(t, 0, doc.length);
  return codeBlocksIn(t, NAMES, shown, doc, (p) => p, (p) => p).map((b) => ({
    language: b.language,
    code: b.lines.map(([a, z]) => doc.sliceString(a, z)),
  }));
}

test("a code block's lines, between its fences", () => {
  const text = "```py\nx = 1\n\ny\n```\n";
  const spans = [
    [0, 18, "code-block"],
    [0, 3, "code-marker"],
    [3, 5, "info-string"],
    [15, 18, "code-marker"],
  ];
  assert.deepEqual(blocks(text, spans, ["py"]), [{ language: "py", code: ["x = 1", "", "y"] }]);
  // none without a language
  assert.deepEqual(blocks(text, spans, []), []);
  assert.deepEqual(blocks(text, spans, [""]), []);
  // not closed: to its end
  assert.deepEqual(blocks("```py\nx\n", [[0, 7, "code-block"], [0, 3, "code-marker"], [3, 5, "info-string"]], ["py"]), [
    { language: "py", code: ["x"] },
  ]);
  // a fence not in the text where the spans say (they are older)
  assert.deepEqual(blocks("abcpy\nx\n", [[0, 7, "code-block"], [0, 3, "code-marker"], [3, 5, "info-string"]], ["py"]), []);
});

test("the second block's language is the second in the list", () => {
  const text = "```\na\n```\n\n```js\nb\n```";
  const spans = [
    [0, 9, "code-block"],
    [0, 3, "code-marker"],
    [6, 9, "code-marker"],
    [11, 22, "code-block"],
    [11, 14, "code-marker"],
    [14, 16, "info-string"],
    [19, 22, "code-marker"],
  ];
  assert.deepEqual(blocks(text, spans, ["", "js"]), [{ language: "js", code: ["b"] }]);
});

test("a block in a list item or a quote: its lines without what is the item's or the quote's", () => {
  // as pandadown gives them
  const item = "- item\n\n  ```c\n  x\n    y\n  ```";
  assert.deepEqual(
    blocks(
      item,
      [
        [0, 1, "list-marker"],
        [10, 30, "code-block"],
        [10, 13, "code-marker"],
        [13, 14, "info-string"],
        [27, 30, "code-marker"],
      ],
      ["c"],
    ),
    [{ language: "c", code: ["x", "  y"] }],
  );
  const quote = "> ```lua\n> y\n>  z\n> ```";
  assert.deepEqual(
    blocks(
      quote,
      [
        [0, 23, "block-quote"],
        [0, 1, "quote-marker"],
        [2, 23, "code-block"],
        [2, 5, "code-marker"],
        [5, 8, "info-string"],
        [9, 10, "quote-marker"],
        [13, 14, "quote-marker"],
        [18, 19, "quote-marker"],
        [20, 23, "code-marker"],
      ],
      ["lua"],
    ),
    [{ language: "lua", code: ["y", " z"] }],
  );
});

test("the languages of a patch without them are those of its base", () => {
  const s = new Stylings();
  s.take({ path: "a.md", version: 1, tokens: [0, 1, 5, 0], languages: ["py"] });
  assert.deepEqual(s.languages, ["py"]);
  s.take({ path: "a.md", version: 2, base: 1, keep: [1, 1], tokens: [] });
  assert.deepEqual(s.languages, ["py"]);
  s.take({ path: "a.md", version: 3, base: 2, keep: [1, 1], tokens: [], languages: [] });
  assert.deepEqual(s.languages, []);
  // all of them, without: none
  s.take({ path: "a.md", version: 4, tokens: [0, 1, 5, 0], languages: ["js"] });
  s.take({ path: "a.md", version: 5, tokens: [0, 1, 5, 0] });
  assert.deepEqual(s.languages, []);
});
