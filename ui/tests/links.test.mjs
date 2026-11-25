// Links in the editor: the link at a place, as the spans say (spans.ts),
// what its destination says, and the Markdown link `[[` writes (paths.ts),
// read back to the same note. Run by Node, which reads the TypeScript
// files as they are:
//
//     node --experimental-strip-types --test ui/tests/links.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { escapeText, hrefOfDestination, markdownLink, relativePath, resolveLink } from "../src/paths.ts";
import { definitionsIn, linkAt, normalLabel, tableOf } from "../src/spans.ts";

const NAMES = ["link", "link-text", "link-destination", "link-marker", "link-label", "link-definition-marker", "wikilink", "autolink", "image", "link-title"];

/** The tokens of spans given as the core gives them (an outer one before
 * those in it): `[start, end, name]`. */
function tokensOf(spans) {
  const out = [];
  const open = [];
  let last = 0;
  const token = (at, what) => {
    out.push(at - last, what);
    last = at;
  };
  for (const [start, end, name] of spans) {
    while (open.length > 0 && open[open.length - 1] <= start) token(open.pop(), 0);
    token(start, NAMES.indexOf(name) + 1);
    open.push(end);
  }
  while (open.length > 0) token(open.pop(), 0);
  return out;
}

const tableOfSpans = (spans) => tableOf(tokensOf(spans));

// `[a](<b c.md>) x [t][lab] ![i](p.png)` and, below, `[lab]: <x y.md> "T"`
//  0         1         2         3
//  0123456789012345678901234567890123456
const text = '[a](<b c.md>) x [t][lab] ![i](p.png)\n\n[lab]: <x y.md> "T"\n';
const table = tableOfSpans([
  [0, 13, "link"],
  [0, 1, "link-marker"],
  [1, 2, "link-text"],
  [2, 3, "link-marker"],
  [3, 4, "link-marker"],
  [4, 12, "link-destination"],
  [12, 13, "link-marker"],
  [16, 24, "link"],
  [16, 17, "link-marker"],
  [17, 18, "link-text"],
  [18, 19, "link-marker"],
  [19, 20, "link-marker"],
  [20, 23, "link-label"],
  [23, 24, "link-marker"],
  [25, 36, "image"],
  [25, 27, "link-marker"],
  [27, 28, "link-text"],
  [28, 29, "link-marker"],
  [29, 30, "link-marker"],
  [30, 35, "link-destination"],
  [35, 36, "link-marker"],
  [38, 39, "link-definition-marker"],
  [39, 42, "link-label"],
  [42, 44, "link-definition-marker"],
  [45, 53, "link-destination"],
  [54, 57, "link-title"],
]);
const slice = ([a, b]) => text.slice(a, b);

test("the link at a place: its ends count, an image is none", () => {
  for (const pos of [0, 1, 6, 13]) {
    const l = linkAt(table, NAMES, pos);
    assert.equal(l?.kind, "destination", `at ${pos}`);
    assert.equal(slice(l.at), "<b c.md>");
    assert.deepEqual([l.from, l.to], [0, 13]);
  }
  assert.equal(linkAt(table, NAMES, 14), null);
  const r = linkAt(table, NAMES, 18);
  assert.equal(r.kind, "reference");
  assert.equal(slice(r.at), "lab");
  // an image is not a link to follow
  assert.equal(linkAt(table, NAMES, 31), null);
  // two links side by side: the one that starts at the place
  const two = tableOfSpans([
    [0, 6, "link"],
    [1, 2, "link-text"],
    [4, 5, "link-destination"],
    [6, 12, "link"],
    [7, 8, "link-text"],
    [10, 11, "link-destination"],
  ]);
  assert.deepEqual(linkAt(two, NAMES, 6)?.at, [10, 11]);
  assert.deepEqual(linkAt(two, NAMES, 5)?.at, [4, 5]);
});

test("a link by reference finds its definition", () => {
  const defs = definitionsIn(table, NAMES);
  assert.equal(defs.length, 1);
  assert.equal(slice(defs[0].label), "lab");
  assert.equal(slice(defs[0].destination), "<x y.md>");
  assert.equal(normalLabel(" Foo\n  BAR "), normalLabel("foo bar"));
});

test("wikilinks and autolinks: what is between their markers", () => {
  // `[[Some Page]] [[P#s|T]] <https://e.org>`
  const t = tableOfSpans([
    [0, 13, "wikilink"],
    [0, 2, "link-marker"],
    [11, 13, "link-marker"],
    [14, 23, "wikilink"],
    [14, 16, "link-marker"],
    [16, 19, "link-destination"],
    [19, 20, "link-marker"],
    [20, 21, "link-text"],
    [21, 23, "link-marker"],
    [24, 39, "autolink"],
    [24, 25, "link-marker"],
    [38, 39, "link-marker"],
  ]);
  assert.deepEqual(linkAt(t, NAMES, 5), { from: 0, to: 13, kind: "wikilink", at: [2, 11] });
  assert.deepEqual(linkAt(t, NAMES, 20), { from: 14, to: 23, kind: "wikilink", at: [16, 19] });
  assert.deepEqual(linkAt(t, NAMES, 30), { from: 24, to: 39, kind: "autolink", at: [25, 38] });
});

test("a destination as written says its href", () => {
  assert.equal(hrefOfDestination("<b c.md>"), "b c.md");
  assert.equal(hrefOfDestination("a\\(b\\).md"), "a(b).md");
  assert.equal(hrefOfDestination("x&amp;y&#35;z&#x41;.md"), "x&y#zA.md");
  assert.equal(hrefOfDestination(" https://e.org/?q=1 "), "https://e.org/?q=1");
  // (a backslash before what is no punctuation stays)
  assert.equal(hrefOfDestination("a\\b"), "a\\b");
});

test("a path relative to the note's folder", () => {
  assert.equal(relativePath("a.md", "b.md"), "b.md");
  assert.equal(relativePath("a.md", "x/y/b.md"), "x/y/b.md");
  assert.equal(relativePath("x/a.md", "x/b.md"), "b.md");
  assert.equal(relativePath("x/y/a.md", "b.md"), "../../b.md");
  assert.equal(relativePath("x/y/a.md", "x/z/b.md"), "../z/b.md");
  // a folder named as the file is not the same thing
  assert.equal(relativePath("x/a.md", "x.md"), "../x.md");
});

test("the link written for a note", () => {
  assert.equal(markdownLink("Plain", "a.md", "Plain.md"), "[Plain](Plain.md)");
  assert.equal(markdownLink("My note", "a/b.md", "c/My note.md"), "[My note](<../c/My note.md>)");
  assert.equal(markdownLink("f(x)", "a.md", "f(x).md"), "[f(x)](<f(x).md>)");
  assert.equal(markdownLink("C# 100%?", "a.md", "C# 100%?.md"), "[C# 100%?](<C%23 100%25%3F.md>)");
  assert.equal(markdownLink("Ünïcödé 日本", "a.md", "z/Ünïcödé 日本.md"), "[Ünïcödé 日本](<z/Ünïcödé 日本.md>)");
  assert.equal(markdownLink("a:b", "n.md", "a:b.md"), "[a:b](./a:b.md)");
  assert.equal(markdownLink("x<y>", "n.md", "x<y>.md"), "[x\\<y\\>](x%3Cy%3E.md)");
});

test("a link's text: what would be syntax is escaped", () => {
  assert.equal(escapeText("[draft] *one* `two` $3 ~4~ ^5^"), "\\[draft\\] \\*one\\* \\`two\\` \\$3 \\~4\\~ \\^5\\^");
  assert.equal(escapeText("snake_case and me@home"), "snake_case and me@home");
  assert.equal(escapeText("_x_ @cite"), "\\_x\\_ \\@cite");
  assert.equal(escapeText("R&D &amp; a=b ==c== a|b \\"), "R&D \\&amp; a=b \\=\\=c\\=\\= a\\|b \\\\");
});

test("the link written is read back to the note", () => {
  const files = [
    "Plain.md",
    "c/My note.md",
    "f(x).md",
    "C# 100%?.md",
    "z/Ünïcödé 日本.md",
    "a:b.md",
    "x<y>.md",
    "deep/er/[brackets] & {braces}.md",
    "with\\backslash.md",
  ];
  const set = new Set(files);
  for (const from of ["n.md", "a/b.md", "deep/er/n.md", "z/q/r/s.md"]) {
    for (const to of files) {
      const link = markdownLink("t", from, to);
      const destination = /^\[t\]\((.*)\)$/.exec(link)[1];
      // as written (the editor reads it so) and as pandoc's HTML gives it
      // (spaces and what is not ASCII percent-encoded, a `%` left as it is)
      const written = hrefOfDestination(destination);
      for (const href of [written, written.replace(/[^!-~]/gu, encodeURIComponent)]) {
        assert.deepEqual(resolveLink(href, from, set), { kind: "file", path: to, fragment: "" }, `${from} → ${to}: ${link}`);
      }
    }
  }
});
