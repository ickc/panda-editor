// What the page shows of a tab, and keeps for it while it is not shown
// (DESIGN, "Tabs inside one page"): a tab's notices (notices.ts), Contents'
// folds (folds.ts), and the one place that shows a tab and takes it away
// again (groupview.ts), with stand-ins for the page's parts. Run by Node,
// which reads the TypeScript files as they are:
//
//     node --experimental-strip-types --test ui/tests/groupview.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { Folds, FOLDS_BYTES, foldsOf, headingKeys, movedFolds, openFolds, withFolds } from "../src/folds.ts";
import { GroupView } from "../src/groupview.ts";
import { Notices } from "../src/notices.ts";
import { Renderings } from "../src/rendering.ts";
import { TabGroup } from "../src/tabs.ts";

/** The status line's states, as a list of what it shows. */
function line() {
  const shown = new Map();
  return { shown, raise: (k, t) => shown.set(k, t), clear: (k) => shown.delete(k) };
}

test("a tab's notices: raised, replaced, cleared", () => {
  const n = new Notices();
  n.raise("unshown", "too large");
  n.raise("removed-on-disk", "removed");
  n.raise("unshown", "too large still");
  n.raise("code-plain", "long");
  n.raise("code-plain", "");
  assert.equal(n.has("code-plain"), false);
  const l = line();
  n.raiseOn(l);
  assert.deepEqual([...l.shown], [
    ["unshown", "too large still"],
    ["removed-on-disk", "removed"],
  ]);
  l.raise("library", "the library's");
  n.clearFrom(l);
  // (only the tab's go; the line's others stay)
  assert.deepEqual([...l.shown], [["library", "the library's"]]);
  // kept by the tab
  assert.equal(n.has("removed-on-disk"), true);
  n.clear("removed-on-disk");
  assert.equal(n.has("removed-on-disk"), false);
});

test("a tab's notice with a button: shown with it, and without it once raised without", () => {
  const n = new Notices();
  const buttons = new Map();
  const l = { raise: (k, t, d, a) => buttons.set(k, a?.words), clear: (k) => buttons.delete(k) };
  n.raise("site", "not fetched", { words: "Retry", run: () => {} });
  n.raiseOn(l);
  assert.deepEqual([...buttons], [["site", "Retry"]]);
  n.raise("site", "fetching");
  n.showOn(l, "site");
  assert.deepEqual([...buttons], [["site", undefined]]);
});

/** A line that also keeps each state's dismissal, as the status line's ×. */
function dismissingLine() {
  const shown = new Map();
  const dismissals = new Map();
  return {
    shown,
    dismissals,
    raise: (k, t, d) => {
      shown.set(k, t);
      if (d === undefined) dismissals.delete(k);
      else dismissals.set(k, d);
    },
    clear: (k) => {
      shown.delete(k);
      dismissals.delete(k);
    },
    /** The person's × (or Escape) on `k`. */
    dismiss(k) {
      const d = dismissals.get(k);
      shown.delete(k);
      dismissals.delete(k);
      d();
    },
  };
}

test("a tab's notice told elsewhere on the page is dismissed for its tab, until it ends and comes again", () => {
  const n = new Notices();
  n.raise("removed-on-disk", "a.md was removed on disk");
  n.raise("unshown", "too large");
  n.raise("code-plain", "a long block");
  const l = dismissingLine();
  n.raiseOn(l);
  // the removal and the plain block have a ×; too large has none (nothing
  // else says why the preview is empty)
  assert.deepEqual([...l.dismissals.keys()].sort(), ["code-plain", "removed-on-disk"]);
  l.dismiss("removed-on-disk");
  assert.equal(l.shown.has("removed-on-disk"), false);
  // still true: the bar's name says it
  assert.equal(n.has("removed-on-disk"), true);
  assert.equal(n.shows("removed-on-disk"), false);
  // the tab hidden and shown again: it does not come back
  n.clearFrom(l);
  n.raiseOn(l);
  assert.deepEqual([...l.shown.keys()].sort(), ["code-plain", "unshown"]);
  // said again in the same words (a second event of the same removal):
  // still dismissed
  n.raise("removed-on-disk", "a.md was removed on disk");
  n.showOn(l, "removed-on-disk");
  assert.equal(l.shown.has("removed-on-disk"), false);
  // the file back (written again), then removed again: it shows
  n.raise("removed-on-disk", "");
  n.showOn(l, "removed-on-disk");
  n.raise("removed-on-disk", "a.md was removed on disk");
  n.showOn(l, "removed-on-disk");
  assert.equal(l.shown.get("removed-on-disk"), "a.md was removed on disk");
  // other words are news: a dismissed notice shows again
  l.dismiss("code-plain");
  n.raise("code-plain", "another long block");
  n.showOn(l, "code-plain");
  assert.equal(l.shown.get("code-plain"), "another long block");
  // one without a × is never dismissed, even when asked
  n.dismiss("unshown");
  assert.equal(n.shows("unshown"), true);
});

const h = (level, text) => ({ level, text });

test("a heading's key: the path of words to it, how many alike before it", () => {
  const keys = headingKeys([h(1, "A"), h(2, "B"), h(2, "B"), h(1, "B")]);
  assert.equal(new Set(keys).size, 4);
  // a heading added above another leaves that one's key as it was
  const after = headingKeys([h(1, "New"), h(1, "A"), h(2, "B"), h(2, "B"), h(1, "B")]);
  assert.deepEqual(after.slice(1), keys);
});

test("folds are kept through edits; a heading gone takes its fold with it", () => {
  const f = new Folds();
  const keys = headingKeys([h(1, "A"), h(2, "B")]);
  f.set(keys[0], true);
  f.keep(headingKeys([h(1, "New"), h(1, "A"), h(2, "B")]));
  assert.equal(f.has(keys[0]), true);
  // gone, then back: unfolded
  f.keep(headingKeys([h(2, "B")]));
  assert.equal(f.size, 0);
  f.keep(keys);
  assert.equal(f.has(keys[0]), false);
  f.set(keys[1], true);
  f.set(keys[1], false);
  assert.equal(f.size, 0);
});

test("a heading renamed forgets its fold and moves no other", () => {
  const f = new Folds();
  const hs = [h(1, "A"), h(2, "Notes"), h(3, "x"), h(1, "B"), h(2, "Notes"), h(3, "y")];
  const keys = headingKeys(hs);
  f.load([keys[1], keys[4]], () => {});
  f.keep(headingKeys(hs.with(1, h(2, "Other"))));
  assert.equal(f.has(keys[1]), false);
  assert.equal(f.has(keys[4]), true);
});

test("the folds remembered: told at each change, moved, forgotten, bounded", () => {
  const told = [];
  const f = new Folds();
  f.load(["k"], (keys) => told.push(keys));
  f.set("k", true);
  f.keep(["k"]);
  assert.equal(told.length, 0);
  f.set("l", true);
  f.keep(["l"]);
  assert.deepEqual(told, [["k", "l"], ["l"]]);

  let v = withFolds(null, "a.md", ["k"]);
  v = withFolds(v, "__proto__", ["p"]);
  assert.deepEqual(foldsOf(v, "a.md"), ["k"]);
  assert.deepEqual(foldsOf(v, "__proto__"), ["p"]);
  assert.deepEqual(foldsOf(v, "other.md"), []);
  assert.deepEqual(foldsOf("not JSON", "a.md"), []);
  assert.deepEqual(foldsOf(movedFolds(v, "a.md", "b.md"), "b.md"), ["k"]);
  assert.equal(movedFolds(v, "none.md", "b.md"), null);
  assert.equal(openFolds(v, ["a.md", "__proto__"]), null);
  assert.deepEqual(foldsOf(openFolds(v, ["__proto__"]), "a.md"), []);
  assert.equal(withFolds(withFolds(null, "a.md", ["k"]), "a.md", []), "{}");
  // past the bound the note folded longest ago goes; one note's alone, its last
  const big = ["x".repeat(FOLDS_BYTES / 2)];
  v = withFolds(withFolds(null, "old.md", big), "new.md", big);
  assert.deepEqual(foldsOf(v, "old.md"), []);
  assert.deepEqual(foldsOf(v, "new.md"), big);
  v = withFolds(null, "a.md", ["k", "x".repeat(FOLDS_BYTES)]);
  assert.deepEqual(foldsOf(v, "a.md"), ["k"]);
});

/** A tab as groupview.ts sees it: its editor's element, its session's
 * update hook, and what it keeps. */
function tab(path, kind = "markdown") {
  const dom = { path, nextSibling: null };
  return {
    path,
    kind,
    view: { dom },
    session: { onUpdate: () => {} },
    // (its scroll place kept out of the page: tab.ts, run in the browser)
    leave() {
      this.session.onUpdate = () => {};
    },
    back() {},
    renderings: new Renderings(),
    folds: new Folds(),
    notices: new Notices(),
    kernel: { info: null },
    previewLine: null,
  };
}

/** The window's parts, as stand-ins that say what was done to them. */
function place() {
  const status = line();
  const p = {
    status,
    line: status,
    updates: [],
    labels: [],
    kinds: [],
    editor: {
      children: [],
      get firstChild() {
        return this.children[0] ?? null;
      },
      replaceChildren(...nodes) {
        this.children = nodes;
      },
    },
    preview: {
      shown: null,
      show(tab, { html, blocks }) {
        this.shown = { path: tab.path, html, blocks };
      },
      clear() {
        this.shown = null;
      },
    },
    following: {
      isOn: true,
      view: null,
      /** The line at the preview's top (the stand-in's). */
      top: null,
      attach(view) {
        this.view = view;
      },
      detach() {
        this.view = null;
      },
      editorUpdated: (u) => p.updates.push(["following", u]),
      previewLine() {
        return this.view === null ? null : this.top;
      },
      restorePreview(l) {
        this.top = l;
      },
    },
    contents: {
      view: null,
      folds: null,
      attach(view, kind, folds) {
        this.view = view;
        this.folds = folds ?? null;
      },
      editorUpdated: (u) => p.updates.push(["contents", u]),
    },
    power: {
      shown: null,
      show(t) {
        this.shown = t;
      },
    },
    kind: (k) => p.kinds.push(k),
    label: (t) => p.labels.push(t === null ? null : t.path),
    updated: (u) => p.updates.push(["table", u]),
  };
  return p;
}

function shown(p, t) {
  assert.deepEqual(p.editor.children, [t.view.dom]);
  assert.equal(p.following.view, t.view);
  assert.equal(p.contents.view, t.view);
  assert.equal(p.contents.folds, t.folds);
  assert.equal(p.power.shown, t);
  assert.equal(p.labels.at(-1), t.path);
  assert.equal(p.kinds.at(-1), t.kind);
}

function empty(p) {
  assert.deepEqual(p.editor.children, []);
  assert.equal(p.preview.shown, null);
  assert.equal(p.following.view, null);
  assert.equal(p.contents.view, null);
  assert.equal(p.power.shown, null);
}

const whole = { path: "a.md", version: 1, html: "<p>a</p>\n", blocks: [8, 1, 0, 1, 0, 0] };

test("a tab shown, taken away, and shown again as it was", () => {
  const group = new TabGroup();
  const p = place();
  const view = new GroupView(group, p);
  const a = tab("a.md");
  group.add(a);
  // made in the editor's place, as the page makes it
  p.editor.children = [a.view.dom];
  view.show(a);
  shown(p, a);
  assert.equal(view.shown, a);
  // no rendering yet: the preview stays empty until one comes
  assert.equal(p.preview.shown, null);
  a.renderings.take(whole);
  a.folds.set("1\u0000A\u00000", true);
  view.notice(a, "unshown", "too large");
  assert.deepEqual([...p.status.shown], [["unshown", "too large"]]);

  view.hide();
  empty(p);
  assert.equal(view.shown, null);
  assert.deepEqual([...p.status.shown], []);
  // (what the window says stays until another tab, or none, shows)
  assert.equal(p.labels.at(-1), "a.md");
  // kept by the tab
  assert.equal(a.notices.has("unshown"), true);
  assert.equal(a.folds.size, 1);

  view.show(a);
  shown(p, a);
  assert.deepEqual(p.preview.shown, { path: "a.md", html: whole.html, blocks: whole.blocks });
  assert.deepEqual([...p.status.shown], [["unshown", "too large"]]);
});

test("a notice about a tab not shown is kept, and raised when it shows", () => {
  const group = new TabGroup();
  const p = place();
  const view = new GroupView(group, p);
  const a = tab("a.md");
  const b = tab("b.md");
  group.add(a);
  group.add(b);
  view.show(a);
  view.notice(b, "removed-on-disk", "b.md was removed");
  view.notice(a, "code-plain", "long");
  assert.deepEqual([...p.status.shown], [["code-plain", "long"]]);
  view.show(b);
  shown(p, b);
  assert.equal(group.current, b);
  assert.deepEqual([...p.status.shown], [["removed-on-disk", "b.md was removed"]]);
  // cleared while hidden: not raised again
  view.notice(a, "code-plain", "");
  view.show(a);
  assert.deepEqual([...p.status.shown], []);
});

test("only the tab shown's updates reach what follows the editor", () => {
  const group = new TabGroup();
  const p = place();
  const view = new GroupView(group, p);
  const a = tab("a.md");
  const b = tab("b.md");
  group.add(a);
  group.add(b);
  view.show(a);
  a.session.onUpdate("u1");
  assert.deepEqual(p.updates, [
    ["following", "u1"],
    ["table", "u1"],
    ["contents", "u1"],
  ]);
  view.show(b);
  a.session.onUpdate("u2");
  assert.equal(p.updates.length, 3);
});

test("following off: the preview's place is kept and put back; on, the editor gives it", () => {
  const group = new TabGroup();
  const p = place();
  const view = new GroupView(group, p);
  const a = tab("a.md");
  a.renderings.take(whole);
  group.add(a);
  view.show(a);
  p.following.isOn = false;
  p.following.top = 12;
  view.hide();
  assert.equal(a.previewLine, 12);
  p.following.top = null;
  view.show(a);
  assert.equal(p.following.top, 12);
  // following on: nothing kept, nothing put back
  p.following.isOn = true;
  view.hide();
  assert.equal(a.previewLine, null);
  p.following.top = null;
  view.show(a);
  assert.equal(p.following.top, null);
});

test("no tab: the window says so; a tab not of the group is refused, and nothing changes", () => {
  const group = new TabGroup();
  const p = place();
  const view = new GroupView(group, p);
  const a = tab("a.md");
  group.add(a);
  view.show(a);
  assert.throws(() => view.show(tab("b.md")));
  shown(p, a);
  group.remove(a);
  view.show(group.current);
  empty(p);
  assert.equal(p.labels.at(-1), null);
});
