// The sealed frame's half that keeps a note's blocks and says what its
// filters changed (ui/frame/note-worker.js), run here as the Worker runs it,
// with the programs Panda ships (ui/filters.mjs builds them): after any
// edits, the pieces it has are those of the note opened anew.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import vm from "node:vm";

const ui = join(import.meta.dirname, "..");

/** A Worker of the frame: its answers to a message. */
function worker() {
  const said = [];
  const self = {};
  const port = { postMessage: (m) => said.push(JSON.parse(JSON.stringify(m))) };
  const code = ["runner-worker.js", "note-worker.js"].map((f) => readFileSync(join(ui, "frame", f), "utf8")).join("");
  vm.runInNewContext(code, { self, TextEncoder, TextDecoder, WebAssembly, crypto });
  self.onmessage({ ports: [port] });
  const ask = (m) => {
    said.length = 0;
    port.onmessage({ data: { id: 1, limits: { output: 1 << 28, said: 1 << 16 }, ...m } });
    return said.slice();
  };
  for (const name of ["pandoc-xref", "panda-pieces"]) {
    assert.equal(ask({ load: name, bytes: readFileSync(join(ui, "filters", `${name}.wasm`)) })[0].why, null);
  }
  return (m) => ask({ steps: [{ key: "pandoc-xref", args: ["filter", "html"], env: {} }], writer: "panda-pieces", ...m });
}

const META = '{"xref":{"t":"MetaBool","c":true}}';
const str = (s) => s.split(" ").map((w) => ({ t: "Str", c: w })).flatMap((w, i) => (i > 0 ? [{ t: "Space" }, w] : [w]));
const block = (...b) => JSON.stringify(b);
const note = (s) => ({ t: "Note", c: [{ t: "Para", c: str(s) }] });
const cite = (id) => ({
  t: "Cite",
  c: [[{ citationId: id, citationPrefix: [], citationSuffix: [], citationMode: { t: "AuthorInText" }, citationNoteNum: 0, citationHash: 0 }], str(`@${id}`)],
});
const figure = (id) => block({ t: "Figure", c: [[id, [], []], [null, [{ t: "Plain", c: str("caption") }]], [{ t: "Plain", c: [{ t: "Image", c: [["", [], []], [], ["a.png", ""]] }] }]] });
const para = (...x) => block({ t: "Para", c: x });

/** What a page keeps of the answers. */
class Page {
  constructor(ask, trees) {
    this.ask = ask;
    this.trees = trees;
    this.html = trees.map(() => null);
    this.take(ask({ note: "open", meta: META, trees })[0]);
  }
  take(a) {
    assert.equal(a.why, null, JSON.stringify(a));
    a.changed.forEach((i, k) => (this.html[i] = a.html[k]));
    [this.end, this.head, this.changed, this.notes] = [a.end, a.head, a.changed, a.notes];
  }
  edit(from, to, trees, typed) {
    this.trees.splice(from, to - from, ...trees);
    this.html.splice(from, to - from, ...trees.map(() => null));
    const said = this.ask({ note: "edit", meta: META, edits: [[from, to, trees]], ...(typed && { typed: from }) });
    this.take(said.at(-1));
    return said;
  }
}

test("only what came out otherwise is made again", () => {
  const p = new Page(worker(), [figure("fig:a"), para(...str("text"), note("one")), para(cite("fig:a")), "null"]);
  assert.match(p.html[0], /Figure\s1:/);
  assert.match(p.html[2], /href="#fig:a">1</);
  assert.match(p.end, /<li id="fn1">/);
  p.edit(0, 0, [figure("fig:new")]);
  assert.deepEqual(p.changed, [0, 1, 3]);
  assert.match(p.html[3], />2</);
  // a footnote before another: that one's number, and the end
  p.edit(0, 0, [para(...str("x"), note("zero"))]);
  assert.deepEqual(p.changed, [0, 3]);
  assert.match(p.html[3], /#fn2/);
  assert.match(p.end, /fn1"><p>zero[^]*fn2"><p>one/);
  // and gone again
  p.edit(0, 1, []);
  assert.match(p.end, /fn1"><p>one/);
  assert.doesNotMatch(p.end, /zero/);
  // the styles that its work needs, with the first equation
  assert.deepEqual(p.head, []);
  p.edit(0, 0, [para({ t: "Span", c: [["eq:a", [], []], [{ t: "Math", c: [{ t: "DisplayMath" }, "x"] }]] })]);
  assert.match(p.html[0], /xref-number/);
  assert.match(p.head.join(""), /<style>/);
});

test("the piece typed in comes first when it is the same alone", () => {
  const p = new Page(worker(), [figure("fig:a"), para(...str("text")), para(cite("fig:a"))]);
  let said = p.edit(1, 2, [para(...str("text typed"))], true);
  assert.deepEqual([said.length, said[0].early, said[0].made.html, said[1].same], [2, true, "<p>text typed</p>", true]);
  said = p.edit(2, 3, [para(cite("fig:a"), ...str("more"))], true);
  assert.deepEqual([said.length, said[0].same], [1, false]);
  const [alone] = p.ask({ note: "alone", meta: META, tree: para(...str("a"), note("n")), before: 4 });
  assert.match(alone.made.html, /#fn5/);
  assert.equal(alone.made.notes.length, 1);
});

test("after any edits, the note opened anew", () => {
  const ask = worker();
  let seed = 7;
  const random = (n) => (seed = (seed * 48271) % 2147483647) % n;
  const some = () =>
    [
      () => figure(`fig:${random(6)}`),
      () => para(cite(`fig:${random(6)}`), ...str("see it")),
      () => para(...str("words"), note(`n${random(99)}`), note("m")),
      () => para(...str(`plain ${random(9)}`)),
      () => block({ t: "RawBlock", c: ["html", "<!--c-->"] }),
      () => "[]",
    ][random(6)]();
  const p = new Page(ask, [some(), some(), some()]);
  for (let i = 0; i < 120; i++) {
    const from = random(p.trees.length + 1);
    const to = Math.min(p.trees.length, from + random(3));
    p.edit(from, to, Array.from({ length: random(3) }, some), false);
    if (p.trees.length === 0) p.edit(0, 0, [some()]);
    if (i % 4 > 0) continue;
    const anew = new Page(worker(), p.trees.slice());
    assert.deepEqual([p.html, p.end, p.notes], [anew.html, anew.end, anew.notes], `edit ${i}`);
  }
});

test("a filter that fails says so, and the next text is tried", () => {
  const ask = worker();
  const [bad] = ask({ note: "open", meta: META, trees: ['[{"t":"Nothing of pandoc\'s"}]'] });
  assert.equal(bad.why, "failed");
  assert.ok(bad.said[0].length > 0);
  new Page(ask, [para(...str("fine"))]);
});
