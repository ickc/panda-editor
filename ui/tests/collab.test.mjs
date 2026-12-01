// The page's typing and the changes it receives, at one place (collab.ts;
// DESIGN, "Typing and a change at one place"): a core that orders updates
// and pages that push their typing and rebase it on what they receive,
// as editor.ts does, with the changes the core sends for another
// program's lines (merge.rs's tests have the same ones). Each case ends
// with every page and the core on one text; and, drawn at random, pages
// typing, pushing, receiving late and missing pushes while another
// program changes the text, all end on the core's text.
// Run by Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/collab.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { ChangeSet, EditorState, Text } from "@codemirror/state";

import { collab, getSyncedVersion, receiveUpdates, sendableUpdates } from "../src/collab.ts";

const textOf = (s) => Text.of(s.split("\n"));

/** The core: a text and its updates in order; a push is taken only
 * against the newest version (protocol 0's `push`). */
class Core {
  constructor(text) {
    this.text = textOf(text);
    this.log = [];
    /** The text at each version. */
    this.texts = [this.text];
  }
  push(version, updates) {
    if (version !== this.log.length) return false;
    for (const u of updates) this.add(u);
    return true;
  }
  /** Another program's change, as the core sends it (JSON). */
  outside(json) {
    this.add({ clientID: "disk", changes: ChangeSet.fromJSON(json) });
  }
  add(update) {
    this.text = update.changes.apply(this.text);
    this.log.push(update);
    this.texts.push(this.text);
  }
}

/** A page on the core's text at its newest version. */
class Page {
  constructor(core, id) {
    this.id = id;
    this.state = EditorState.create({ doc: core.text, extensions: [collab({ startVersion: core.log.length, clientID: id })] });
  }
  get doc() {
    return this.state.doc.toString();
  }
  /** Typed: `insert` put in at `from`, one character at a time (each a
   * transaction, as keys are), the cursor after it. */
  type(from, insert) {
    for (const ch of insert) {
      this.state = this.state.update({ changes: { from, insert: ch }, selection: { anchor: from + 1 } }).state;
      from++;
    }
  }
  /** Types at the cursor. */
  typeOn(insert) {
    this.type(this.state.selection.main.head, insert);
  }
  /** Pushes what it has not sent; whether the core took it. */
  push(core) {
    const updates = sendableUpdates(this.state);
    if (updates.length === 0) return true;
    return core.push(getSyncedVersion(this.state), updates.map((u) => ({ clientID: u.clientID, changes: u.changes })));
  }
  /** Receives what the core has after its version (`count` of them, or
   * all). */
  receive(core, count = Infinity) {
    const synced = getSyncedVersion(this.state);
    const fresh = core.log.slice(synced, synced + count);
    if (fresh.length > 0) this.state = receiveUpdates(this.state, fresh).state;
  }
  /** Its text is the core's at its synced version with its unconfirmed
   * typing applied (what makes every page end on the core's text). */
  consistent(core) {
    let doc = core.texts[getSyncedVersion(this.state)];
    for (const u of sendableUpdates(this.state)) doc = u.changes.apply(doc);
    assert.equal(this.doc, doc.toString(), `${this.id}'s text is not the core's with its typing`);
  }
  /** Pushes and receives until the core has all its typing. */
  settle(core) {
    for (let i = 0; i < 10 && sendableUpdates(this.state).length > 0; i++) {
      this.receive(core);
      this.push(core);
    }
    this.receive(core);
    assert.equal(sendableUpdates(this.state).length, 0, `${this.id} has typing the core has not`);
  }
}

/** Every page settled, and every page on the core's text. */
function converged(core, pages) {
  for (const p of pages) p.settle(core);
  for (const p of pages) p.receive(core);
  for (const p of pages) assert.equal(p.doc, core.text.toString(), `${p.id} and the core differ`);
  return core.text.toString();
}

test("a word half confirmed stays whole when another program appends a line after it (the soak's split word)", () => {
  const core = new Core("# Note\n\nsk");
  const page = new Page(core, "p");
  page.type(10, "000");
  assert.ok(page.push(core));
  page.receive(core);
  // the rest of the word typed, its push lost; a line appended meanwhile
  page.typeOn("001z");
  core.outside([13, [0, "", "external 7", ""]]);
  page.receive(core);
  assert.equal(page.doc, "# Note\n\nsk000001z\nexternal 7\n");
  // the person goes on typing where they were
  page.typeOn(" sk000002z");
  assert.equal(converged(core, [page]), "# Note\n\nsk000001z sk000002z\nexternal 7\n");
});

test("a new line typed after a word stays before the line another program appends", () => {
  const core = new Core("# Note\n\nsk000");
  const page = new Page(core, "p");
  page.type(13, "\nabc");
  core.outside([13, [0, "", "external 7", ""]]);
  page.receive(core);
  assert.equal(converged(core, [page]), "# Note\n\nsk000\nabc\nexternal 7\n");
});

test("typing on the last line, empty, of a file ending in a line break stays whole when a line is appended", () => {
  const core = new Core("# Note\n\nsk000\n");
  const page = new Page(core, "p");
  page.type(14, "sk0001");
  core.outside([14, [0, "", "external 7", ""]]);
  page.receive(core);
  assert.equal(converged(core, [page]), "# Note\n\nsk000\n\nexternal 7\nsk0001");
});

test("typing at the start of a line stays joined to it when another program puts a line before it", () => {
  const core = new Core("prev\nfoo");
  const page = new Page(core, "p");
  page.type(5, "X");
  core.outside([5, [0, "bar", ""], 3]);
  page.receive(core);
  page.typeOn("Y");
  assert.equal(converged(core, [page]), "prev\nbar\nXYfoo");
});

test("typing at the very start stays joined to the first line when a line is put before it", () => {
  const core = new Core("foo");
  const page = new Page(core, "p");
  page.type(0, "X");
  core.outside([[0, "bar", ""], 3]);
  page.receive(core);
  page.typeOn("Y");
  assert.equal(converged(core, [page]), "bar\nXYfoo");
});

test("two pages typing at one place in a line each keep their run whole, whichever is first", () => {
  for (const first of [0, 1]) {
    const core = new Core("abc");
    const pages = [new Page(core, "p1"), new Page(core, "p2")];
    pages[0].type(3, "def");
    pages[1].type(3, "XYZ");
    assert.ok(pages[first].push(core));
    assert.equal(pages[1 - first].push(core), false);
    pages[1 - first].receive(core);
    pages[0].typeOn("g");
    pages[1].typeOn("W");
    // a page's typing stays before what it receives at its place
    assert.equal(converged(core, pages), first === 0 ? "abcXYZWdefg" : "abcdefgXYZW");
  }
});

test("two pages typing at the start of one line each keep their run whole", () => {
  for (const first of [0, 1]) {
    const core = new Core("x\nfoo");
    const pages = [new Page(core, "p1"), new Page(core, "p2")];
    pages[0].type(2, "AB");
    pages[1].type(2, "CD");
    assert.ok(pages[first].push(core));
    pages[1 - first].receive(core);
    // at a line's start, what a page receives stays before its typing
    assert.equal(converged(core, pages), first === 0 ? "x\nABCDfoo" : "x\nCDABfoo");
  }
});

test("a whole file rewritten by another program keeps the typing in it", () => {
  const core = new Core("one\ntwo\nthree");
  const page = new Page(core, "p");
  page.type(7, "!");
  // (what the core sends: no line kept, nothing in common at either end)
  core.outside([[13, "uno", "dos", "tres", ""]]);
  page.receive(core);
  assert.equal(converged(core, [page]), "uno\ndos\ntres\n!");
});

test("a line changed by another program keeps the typing in it in its place", () => {
  const core = new Core("Some text.\nNext\n");
  const page = new Page(core, "p");
  page.type(9, "s");
  // "Some" became "Other" (the core keeps " text.\n" in place)
  core.outside([[4, "Other"], 12]);
  page.receive(core);
  assert.equal(converged(core, [page]), "Other texts.\nNext\n");
});

/** A small seeded generator (mulberry32), as the soak's. */
function generator(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

test("pages and another program, drawn at random, end on the core's text", () => {
  const pieces = ["a", "b", "\n", "xy", "\nz\n", "é", "😀"];
  for (let seed = 1; seed <= 1000; seed++) {
    const r = generator(seed);
    const pick = (n) => Math.floor(r() * n);
    const core = new Core(["", "a\nb", "line\n", "ab\ncd\n\nef"][pick(4)]);
    const pages = [new Page(core, "p1"), new Page(core, "p2"), new Page(core, "p3")];
    for (let step = 0; step < 60; step++) {
      const p = pages[pick(pages.length)];
      const len = p.state.doc.length;
      // (a place not inside a surrogate pair)
      const at = (n) => {
        let pos = n;
        const s = p.doc;
        if (pos > 0 && pos < s.length && /[\uDC00-\uDFFF]/.test(s[pos])) pos--;
        return pos;
      };
      switch (pick(7)) {
        case 0:
        case 1:
          p.type(at(pick(len + 1)), pieces[pick(pieces.length)]);
          break;
        case 2: {
          if (len === 0) break;
          const from = at(pick(len));
          const to = at(Math.min(len, from + 1 + pick(3)));
          if (to > from) p.state = p.state.update({ changes: { from, to } }).state;
          break;
        }
        case 3:
          p.push(core);
          break;
        case 4:
          // (all, or some: events arrive one by one)
          p.receive(core, r() < 0.5 ? Infinity : 1 + pick(3));
          break;
        case 5: {
          // another program: some of the core's text replaced, or a line
          // put in at a line's start or appended
          const t = core.text;
          const n = t.length;
          const kind = pick(3);
          let changes;
          if (kind === 0) {
            let from = pick(n + 1);
            let to = Math.min(n, from + pick(4));
            const s = t.toString();
            if (from > 0 && from < n && /[\uDC00-\uDFFF]/.test(s[from])) from--;
            if (to > 0 && to < n && /[\uDC00-\uDFFF]/.test(s[to])) to++;
            changes = ChangeSet.of({ from, to, insert: pieces[pick(pieces.length)] }, n);
          } else if (kind === 1) {
            const line = t.line(1 + pick(t.lines));
            changes = ChangeSet.of({ from: line.from, insert: `out${step}\n` }, n);
          } else changes = ChangeSet.of({ from: n, insert: `\nout${step}\n` }, n);
          core.outside(changes.toJSON());
          break;
        }
        default:
          // a push that never arrived, then typing on
          p.typeOn(pieces[pick(pieces.length)]);
      }
      for (const q of pages) q.consistent(core);
    }
    converged(core, pages);
  }
});
