// HTML pasted as Markdown (pastehtml.ts; DESIGN, "HTML pasted as
// Markdown"): clipboards saved by hand as Safari, Chromium, Google Docs,
// Word, VS Code and a spreadsheet give them (tests/clipboards/), and a
// hostile set (tests/clipboards/hostile.json). Node has no DOMParser: the
// document is made by domino (@mixmark-io/domino, which Turndown's own
// Node build depends on: no package of the tests' own), an HTML5 parser
// that runs no script either. Where pandadown's command is built beside
// this repository (`../pandadown/target/release/pandadown`), every
// result is also read by it and its tree checked: no raw HTML, no address
// but the web's and mail's, and, for text that only looks like syntax,
// nothing but text. Run by Node:
//
//     node --experimental-strip-types --test ui/tests/pastehtml.test.mjs
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";

import domino from "@mixmark-io/domino";

import { destination, escapeText, htmlToMarkdown, PASTE_ELEMENTS_MAX, pipesEscaped, TooLarge } from "../src/pastehtml.ts";

const parse = (html) => domino.createDocument(html);
const clip = (name) => readFileSync(new URL(`clipboards/${name}`, import.meta.url), "utf8");
const md = (html, indent) => htmlToMarkdown(html, parse, indent);

const PANDADOWN = new URL("../../../pandadown/target/release/pandadown", import.meta.url).pathname;
const reader = existsSync(PANDADOWN);

/** The tree pandadown reads from `markdown` (pandoc's JSON). */
function read(markdown) {
  return JSON.parse(execFileSync(PANDADOWN, ["-f", "pfm", "-t", "json"], { input: markdown, encoding: "utf8" }));
}

/** Every element of a pandoc JSON tree, with its type. */
function* nodes(v) {
  if (Array.isArray(v)) for (const x of v) yield* nodes(x);
  else if (v !== null && typeof v === "object") {
    if (typeof v.t === "string") yield v;
    for (const x of Object.values(v)) yield* nodes(x);
  }
}

/** What the reader makes of `markdown` that would not be safe: raw HTML
 * or TeX, an address of another scheme. */
function unsafe(markdown) {
  const bad = [];
  for (const n of nodes(read(markdown).blocks)) {
    if (n.t === "RawInline" || n.t === "RawBlock") bad.push(`${n.t} ${JSON.stringify(n.c)}`);
    if (n.t === "Link" || n.t === "Image") {
      const target = n.c[2][0];
      if (!/^(https?:|mailto:)/i.test(target)) bad.push(`${n.t} to ${target}`);
    }
  }
  return bad;
}

// ---- the saved clipboards

test("Wikipedia (Safari): bold, italics, links, footnote marks, code; Safari's last line break dropped", () => {
  assert.equal(
    md(clip("wikipedia.html")),
    "**Markdown** is a [lightweight markup language](https://en.wikipedia.org/wiki/Lightweight_markup_language) for creating [formatted text](https://en.wikipedia.org/wiki/Formatted_text) using a [plain-text editor](https://en.wikipedia.org/wiki/Text_editor).[\\[1\\]](https://en.wikipedia.org/wiki/Markdown#cite_note-philosophy-1) [John Gruber](https://en.wikipedia.org/wiki/John_Gruber) created Markdown in 2004 as an *easy-to-read* markup language (see [Python](https://en.wikipedia.org/wiki/Python_\\(programming_language\\))), costing $0 & using `*asterisks*`.[\\[2\\]](https://en.wikipedia.org/wiki/Markdown#cite_note-2)",
  );
});

test("GitHub README: heading (its permalink dropped), inline code, a Python block, an aligned table, task boxes", () => {
  assert.equal(
    md(clip("github.html")),
    [
      "## Install",
      "",
      "Run `pip install tool`, then:",
      "",
      "```python",
      "import tool",
      "def main():",
      '    return tool.run("*.md")',
      "```",
      "",
      "| Option | Default | Meaning |",
      "| :--- | :---: | ---: |",
      "| `--fast` | off | skip the checks |",
      "| `--sep` | `|` | a \\| b |",
      "",
      "- [x] Write the docs",
      "- [ ] Release **1.0**",
    ].join("\n"),
  );
});

test("Google Docs: the bold around it all is none; styled spans are bold, italic, struck out", () => {
  assert.equal(
    md(clip("googledocs.html")),
    [
      "# Meeting notes",
      "",
      "We agreed on **three things**, one of them *urgent* (see [the plan](https://www.google.com/url?q=https://example.org/plan&sa=D&source=editors)).",
      "",
      "- ~~Old idea~~",
      "",
      "- ***New idea***",
    ].join("\n"),
  );
});

test("Word: its head, styles, XML and list bullets left out; its local picture dropped", () => {
  assert.equal(
    md(clip("word.html")),
    ["## Budget", "", "The **total** is *£1,200*, see [the sheet](https://example.org/budget.xlsx).", "", "Rent", "", "Food"].join("\n"),
  );
});

test("VS Code: a code editor's copy pastes as its plain text", () => {
  assert.equal(md(clip("vscode.html")), null);
});

test("a spreadsheet's cells: a pipe table, a `|` escaped, a line break a space, an empty heading row", () => {
  assert.equal(
    md(clip("spreadsheet.html")),
    ["|     |     |     |", "| --- | ---: | --- |", "| Item | Price | Note |", "| Pens | $4.50 | blue \\| black |", "| Paper | $12 | A4 500 sheets |"].join("\n"),
  );
});

test("HTML that is its plain text in a wrapper pastes as plain text", () => {
  assert.equal(md("<meta charset='utf-8'><span style=\"color: red\">just words</span>"), null);
  assert.equal(md("<p>one</p><p>two</p>"), null);
  assert.equal(md("<div><span>a</span> <span>b</span></div>"), null);
});

test("Panda's Markdown: `-` bullets, `1.` numbers from the list's start, nested lists by the person's level, a line break as a backslash", () => {
  const html = "<ul><li>a<ul><li>b<ol start=\"3\"><li>c</li><li>d</li></ol></li></ul></li><li>e</li></ul><p>one<br>two</p>";
  assert.equal(md(html, 4), "- a\n    - b\n        3. c\n        4. d\n- e\n\none\\\ntwo");
  assert.equal(md(html, 2), "- a\n  - b\n    3. c\n    4. d\n- e\n\none\\\ntwo");
  assert.equal(md(html, "tab"), "- a\n\t- b\n\t\t3. c\n\t\t4. d\n- e\n\none\\\ntwo");
  // under `1. ` a level of 2 is not enough: 3, the marker's width
  assert.equal(md("<ol><li>a<ul><li>b</li></ul></li></ol>", 2), "1. a\n   - b");
  // a list item's paragraphs
  assert.equal(md("<ul><li><p>a</p><p>b</p></li><li><p>c</p></li></ul>", 4), "- a\n    \n    b\n\n- c".replace("    \n", "\n"));
});

test("code blocks: the language from GitHub's and the `language-` class; a fence longer than any backticks inside", () => {
  assert.equal(md('<div class="highlight highlight-source-rust"><pre>fn main() {}</pre></div>'), "```rust\nfn main() {}\n```");
  assert.equal(md('<pre><code class="language-js">let a = 1;\n</code></pre>'), "```js\nlet a = 1;\n```");
  assert.equal(md("<pre><code>a\n```\nb</code></pre>"), "````\na\n```\nb\n````");
  assert.equal(md("<pre>line one<br>line two</pre>"), "```\nline one\nline two\n```");
});

// ---- the hostile set

const HOSTILE = JSON.parse(clip("hostile.json"));

/** What each hostile clipboard must give (exactly, or the test given). */
const EXPECT = {
  "a script and its text": "x **y**",
  "an image whose error runs a script": "![pic](https://example.org/i.png)**t**",
  "the text of a script tag (Turndown's issue 395)": "**a** \\<script>alert(1)\\</script> and \\<img src=x onerror=alert(1)>",
  "javascript: in every disguise": "**s** one two three four five six seven",
  "other schemes": "**s** data vb file ftp blob relative anchor",
  "brackets and backticks in a link's text": "[a \\[b\\] \\`c\\` \\*d\\* \\\\](https://example.org/)",
  "an address that tries to end its link and start another": "[t](https://example.org/a\\)%20[x]\\(javascript:alert\\(1\\))",
  "an address with quotes, a title and angle brackets": "[t](https://example.org/%22%20onclick=%22alert\\(1\\)) [u](https://example.org/%3Cscript%3E)",
  "a mailto with markup in it": "[mail](mailto:x@example.org?subject=%3Cscript%3Ealert\\(1\\)%3C/script%3E&body=a\\)b)",
  "pipes in table cells": "| a\\|b | c\\|\\|d |\n| --- | --- |\n| `x|y` | \\\\\\| |",
  "a fence inside a code block": "`````\n```\n<script>\n````\n`````",
  "a code block's language with backticks": "```\na\n```\n\n```py\nb\n```",
  "entities that decode to markup": "**e** \\&lt;script\\&gt; \\&#60;b\\&#62; \\&amp; \\<i>",
  "an image inside a link": "[![i\\]](https://example.org/i.png)](https://example.org/)",
  "images that are not kept": "**i**",
  "what is not text, with its content": "form text\n\n**kept**",
  "comments and hidden text": "**v**",
  "pandoc's syntax in text": "**p** \\$x$ $5 \\@doe a@b.org H\\~2\\~O 2\\^10\\^ \\[\\^1\\] \\[t\\]\\{.c\\} \\`x\\`\\{=html\\} \\=\\=mark\\=\\= \\<http://example.org> \\\\(x\\\\) \\:smile:",
  "an image's ! before a link": "**x**\\![y](https://example.org/i.png)",
  "a heading with a link and a line break": "## A [link](https://example.org/) and more",
  "markup split across elements": "**s** \\<script\\> \\&lt; \\=\\=x\\=\\= \\[*a*\\](javascript:alert(1))",
  "a link around blocks": "[one two](https://example.org/)",
  "backticks in inline code": "``a`b`` `` ` `` ` ``x`` ` **c**",
  "a hostile list start and colspan": "1. a\n\n1. b\n\n| h   |\n| --- |\n| c   |",
  "a code editor's copy with a script": null,
  "a base and a meta refresh": "rel **b**",
  "a backslash at a line's end": "**a** b\\\\\n\nc\\\\\\\nd",
};

/** The cases whose text only looks like syntax: the reader must find
 * nothing but text, emphasis and line breaks in them. */
const ONLY_TEXT = new Set(["pandoc's syntax in text", "syntax at the beginnings of lines", "markup split across elements", "entities that decode to markup", "the text of a script tag (Turndown's issue 395)"]);

test("the hostile set: at least twenty clipboards, each named", () => {
  assert.ok(HOSTILE.length >= 20, `${HOSTILE.length} cases`);
  for (const c of HOSTILE) assert.ok(c.name in EXPECT || c.name === "syntax at the beginnings of lines" || c.name === "a caption and a table in a table", c.name);
});

for (const c of HOSTILE) {
  test(`hostile: ${c.name}`, () => {
    const out = md(c.html);
    if (c.name in EXPECT) assert.equal(out, EXPECT[c.name]);
    if (out === null) return;
    // nothing that runs or fetches, in any form (outside code blocks)
    assert.doesNotMatch(out.replace(/^(`{3,})[^\n]*\n[\s\S]*?\n\1$/gm, ""), /(?<!\\)<(script|img|iframe|svg|object|embed|style|form|base|meta)/i);
    assert.doesNotMatch(out, /(?<!\\)\]\((?!https?:|mailto:)/);
  });
}

test("hostile: every line's beginning that looks like syntax is escaped", () => {
  const out = md(HOSTILE.find((c) => c.name === "syntax at the beginnings of lines").html);
  assert.equal(
    out,
    ["**l**", "1\\) one", "2\\. two", "\\: def", "\\::: div", "\\| line", "\\% title", "\\# h", "\\- item", "\\+ item", "\\> quote", "(\\@) ex", "\\#. x", "\\=\\=\\=", "indented", "\\~\\~\\~", "\\`\\`\\`"].join("\n\n"),
  );
});

test("hostile: a caption and a table in a table: the caption escaped before it, the tables flattened", () => {
  const out = md(HOSTILE.find((c) => c.name === "a caption and a table in a table").html);
  assert.equal(out, ["\\<script>alert(1)\\</script>", "a", "b", "in", "```\ncode\n```", "x"].join("\n\n"));
});

test("hostile: deeply nested lists come out nested, and a deeper document than a browser builds does not fail", () => {
  let html = "";
  for (let i = 0; i < 100; i++) html += `<ul><li>level ${i}`;
  for (let i = 0; i < 100; i++) html += "</li></ul>";
  const out = md(html, 2);
  const lines = out.split("\n");
  assert.equal(lines.length, 100);
  assert.equal(lines[99], `${" ".repeat(2 * 99)}- level 99`);
});

test("hostile: a 2 MB clipboard is converted (its time printed)", () => {
  const row = '<p>Some <b>bold</b> and <a href="https://example.org/x">a link</a> &lt;script&gt; with `ticks` and *stars*.</p>\n';
  const html = row.repeat(Math.ceil(2_000_000 / row.length));
  const t = performance.now();
  const out = md(html);
  const ms = performance.now() - t;
  assert.ok(out.startsWith("Some **bold** and [a link](https://example.org/x) \\<script> with \\`ticks\\` and \\*stars\\*."));
  assert.equal(out.split("\n\n").length, Math.ceil(2_000_000 / row.length));
  console.log(`# 2 MB (${html.length.toLocaleString("en")} bytes) converted in ${Math.round(ms)} ms under Node`);
});

test("the reader of pandadown finds no raw HTML and no address of another scheme in any result", { skip: reader ? false : `no ${PANDADOWN}` }, () => {
  const all = [...["wikipedia.html", "github.html", "googledocs.html", "word.html", "spreadsheet.html"].map((f) => [f, clip(f)]), ...HOSTILE.map((c) => [c.name, c.html])];
  for (const [name, html] of all) {
    const out = md(html);
    if (out === null) continue;
    assert.deepEqual(unsafe(out), [], name);
  }
  for (const c of HOSTILE.filter((c) => ONLY_TEXT.has(c.name))) {
    const kinds = new Set([...nodes(read(md(c.html)).blocks)].map((n) => n.t));
    for (const k of kinds) assert.ok(["Para", "Plain", "Str", "Space", "SoftBreak", "LineBreak", "Strong", "Emph"].includes(k), `${c.name}: ${k}`);
  }
  // a link the hostile address tried to break is one link to one address
  const links = [...nodes(read(EXPECT["an address that tries to end its link and start another"]).blocks)].filter((n) => n.t === "Link");
  assert.deepEqual(
    links.map((l) => l.c[2][0]),
    // (its brackets kept, as commonmark_x reads an address: pfm since
    // 2026-12-16; pandoc's markdown percent-encoded them)
    ["https://example.org/a)%20[x](javascript:alert(1)"],
  );
});

// ---- the parts

test("escapeText: what is syntax only where it is", () => {
  assert.equal(escapeText("snake_case a@b.org"), "snake_case a@b.org");
  assert.equal(escapeText("_x_ @doe"), "\\_x\\_ \\@doe");
  assert.equal(escapeText("AT&T &amp; a < b <b>"), "AT&T \\&amp; a < b \\<b>");
  assert.equal(escapeText("$5 or $x$"), "$5 or \\$x\\$");
  assert.equal(escapeText("a=b a==b"), "a=b a\\=\\=b");
  // at the node's end: escaped, whatever follows
  assert.equal(escapeText("x <"), "x \\<");
  assert.equal(escapeText("x &"), "x \\&");
  assert.equal(escapeText("wow!"), "wow\\!");
  // an emoji's name between colons; a lone colon is text
  assert.equal(escapeText("a :smile: b: c :x"), "a \\:smile: b: c :x");
  assert.equal(escapeText(":+1:"), "\\:+1:");
});

test("destination: the web's and mail's addresses, nothing in them that ends the link", () => {
  assert.equal(destination("https://example.org/a b"), "https://example.org/a%20b");
  assert.equal(destination(" HTTPS://Example.org/(x) "), "https://example.org/\\(x\\)");
  assert.equal(destination("mailto:a@b.c"), "mailto:a@b.c");
  assert.equal(destination("https://e.org/?a=1&amp;b"), "https://e.org/?a=1\\&amp;b");
  for (const bad of ["javascript:alert(1)", "java\tscript:x", "\u0001javascript:x", "data:text/html,x", "/relative", "#top", "file:///x", "", null]) assert.equal(destination(bad), null, String(bad));
});

test("pipesEscaped: a cell's pipes, not in code, not escaped twice", () => {
  assert.equal(pipesEscaped("a | b"), "a \\| b");
  assert.equal(pipesEscaped("`a|b` c|d"), "`a|b` c\\|d");
  assert.equal(pipesEscaped("\\| x"), "\\| x");
  assert.equal(pipesEscaped("`` a`|`b `` |"), "`` a`|`b `` \\|");
  assert.equal(pipesEscaped("`open | no close"), "`open \\| no close");
});

test("a small table in a browser's styles, 5 million characters of them, is a table", () => {
  const style = ` style="${Array.from({ length: 130 }, (_, i) => `--tw-prop-${i}: 0 0 #0000`).join("; ")}"`;
  const row = (c, n) => `<tr${style}>${`<${c}${style}>${n}</${c}>`.repeat(3)}</tr>`;
  const html = `<table${style}><thead${style}>${row("th", "h")}</thead><tbody${style}>${Array.from({ length: 359 }, (_, i) => row("td", i)).join("")}</tbody></table>`;
  assert.ok(html.length > 4_500_000, String(html.length));
  const lines = md(html).split("\n");
  assert.equal(lines.length, 361);
  assert.match(lines[0], /^\| h +\| h +\| h +\|$/);
  assert.match(lines[360], /^\| 358 \| 358 \| 358 \|$/);
});

test("a table's head of two rows: one delimiter row, after the first", () => {
  const out = md("<table><thead><tr><th>a</th><th>b</th></tr><tr><th>c</th><th>d</th></tr></thead><tbody><tr><td>1</td><td>2</td></tr></tbody></table>");
  assert.deepEqual(out.split("\n").map((l) => l.replace(/ +/g, " ")), ["| a | b |", "| --- | --- |", "| c | d |", "| 1 | 2 |"]);
});

test("items are numbered from the list's start, text between them or not", () => {
  assert.equal(md('<ol start="9"><li>a</li>\n<li>b</li>\n<li>c</li></ol>'), "9. a\n10. b\n11. c");
});

test("too much to convert is said, not tried: elements, cells by colspan, places in a table", () => {
  assert.throws(() => md("<b>x</b>".repeat(PASTE_ELEMENTS_MAX + 1)), TooLarge);
  assert.throws(() => md(`<table><tr>${"<td>a</td>".repeat(1000)}</tr>${"<tr><td colspan=1000>x</td></tr>".repeat(1000)}</table>`), TooLarge);
  assert.throws(() => md(`<table><tr>${"<td>a</td>".repeat(4000)}</tr>${"<tr><td>x</td></tr>".repeat(4000)}</table>`), TooLarge);
});
