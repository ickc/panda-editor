// What the menus say of each item now (menustate.ts; DESIGN, "Menus that
// say their state"): the table's rules, and the state a situation gives.
// Run by Node, which reads the TypeScript files as they are:
//
//     node --experimental-strip-types --test ui/tests/menustate.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { menuCommands } from "../src/appevent.ts";
import { canAct, isSwitch, menuState, NEEDS, RULES, rulesOf, sentence, titleNow } from "../src/menustate.ts";

/** A situation: every need met, but those named. */
function now(...unmet) {
  return Object.fromEntries(NEEDS.map((n) => [n, !unmet.includes(n)]));
}

const everything = () => true;
const nothingOn = () => false;

test("every command of the menus has a rule, every need is one the page knows", () => {
  assert.deepEqual([...RULES.keys()], menuCommands());
  for (const r of RULES.values()) {
    for (const n of r.when) assert.ok(NEEDS.includes(n), `${r.name}: ${n}`);
    // one or the other: a tick, or words
    assert.ok(!(r.tick && r.on !== undefined), r.name);
  }
});

test("each switch takes one convention, as DESIGN's table says", () => {
  // what is shown and hidden: Apple's Show/Hide words (HIG, "The menu
  // bar"; the Finder's View > Show Sidebar, Show Preview)
  assert.equal(titleNow("view.files", false), "Show Sidebar");
  assert.equal(titleNow("view.files", true), "Hide Sidebar");
  assert.equal(titleNow("view.preview", true), "Hide Preview");
  assert.equal(titleNow("view.right", true), "Hide Right Sidebar");
  // an attribute in effect, one choice of several: a tick (HIG, "Menus";
  // Xcode's Editor > Invisibles, VS Code's Word Wrap)
  for (const n of ["view.whitespace", "view.spelling", "view.hide_markup", "view.follow", "view.contents", "view.history", "view.show_text", "view.show_document", "view.site"]) {
    assert.equal(RULES.get(n).tick, true, n);
    assert.equal(titleNow(n, true), titleNow(n, false), n);
  }
  // and nothing else is a switch
  const switches = [...RULES.keys()].filter(isSwitch);
  assert.equal(switches.length, 12);
  assert.equal(isSwitch("format.strong"), false);
  assert.equal(isSwitch("nothing"), false);
});

test("Edit > Undo and Redo are the page's commands, greyed with no step to take", () => {
  assert.ok(RULES.has("edit.undo") && RULES.has("edit.redo"));
  assert.equal(RULES.get("edit.undo").title, "Undo");
  assert.equal(canAct("edit.undo", now()), true);
  assert.equal(canAct("edit.undo", now("undoable")), false);
  assert.equal(canAct("edit.undo", now("redoable")), true);
  assert.equal(canAct("edit.redo", now("redoable")), false);
  assert.equal(canAct("edit.redo", now("undoable")), true);
  assert.ok(menuState(now("undoable"), everything, nothingOn).off.includes("edit.undo"));
});

test("Show Whitespace acts in the text view only; a note's commands with a note; Insert Table outside a table", () => {
  assert.equal(canAct("view.whitespace", now()), true);
  assert.equal(canAct("view.whitespace", now("text-view")), false);
  assert.equal(canAct("view.hide_markup", now("document-view")), false);
  assert.equal(canAct("view.spelling", now("document-view")), false);
  for (const n of ["find.open", "find.next", "view.show_text", "table.open_editor"]) assert.equal(canAct(n, now("note")), false, n);
  for (const n of ["format.strong", "format.heading_2", "list.bullets", "table.insert"]) assert.equal(canAct(n, now("editable")), false, n);
  assert.equal(canAct("table.insert", now("outside-table")), false);
  assert.equal(canAct("table.open_editor", now("outside-table")), true);
  assert.equal(canAct("view.preview", now("preview")), false);
  assert.equal(canAct("view.follow", now("preview")), false);
  assert.equal(canAct("tab.keep", now("temporary-tab")), false);
  assert.equal(canAct("tab.reopen", now("closed-tab")), false);
  assert.equal(canAct("files.rename", now("file-chosen")), false);
  assert.equal(canAct("files.new_note", now("file-chosen")), true);
  assert.equal(canAct("files.new_note", now("writable-library")), false);
  // what needs nothing acts with nothing open
  const none = now(...NEEDS);
  for (const n of ["note.quick_open", "note.search", "commands.show", "library.switch", "view.files", "view.right"]) assert.equal(canAct(n, none), true, n);
  // a command not in the menus: the table says nothing of it
  assert.equal(canAct("cursor.left", none), true);
});

test("the state: what cannot act or is not offered, and the switches on, in the table's order", () => {
  const all = menuState(now(), everything, nothingOn);
  assert.deepEqual(all, { off: [], on: [] });
  const empty = menuState(now(...NEEDS), everything, (n) => n === "view.spelling" || n === "view.files");
  assert.ok(empty.off.includes("view.whitespace") && empty.off.includes("format.strong") && empty.off.includes("find.open"));
  assert.ok(!empty.off.includes("note.quick_open") && !empty.off.includes("view.files"));
  assert.deepEqual(empty.on, ["view.spelling", "view.files"].sort((a, b) => menuCommands().indexOf(a) - menuCommands().indexOf(b)));
  // a command the page does not have here (a build's, a kind of file's)
  const code = menuState(now(), (n) => !n.startsWith("format."), nothingOn);
  assert.ok(code.off.every((n) => n.startsWith("format.")) && code.off.length > 0);
  // only switches are ever on
  assert.ok(menuState(now(), everything, everything).on.every(isSwitch));
});

test("the page's own menus write the same words in their case", () => {
  assert.equal(sentence("Hide Preview"), "Hide preview");
  assert.equal(sentence("Show Right Sidebar"), "Show right sidebar");
  // a table with an item of each kind
  const rules = rulesOf([{ command: "a", title: "Show A", on: "Hide A" }, "-", { submenu: "S", items: [{ command: "b", title: "B", tick: true, when: ["note"] }] }]);
  assert.deepEqual(rules, [
    { name: "a", title: "Show A", on: "Hide A", tick: false, when: [] },
    { name: "b", title: "B", tick: true, when: ["note"] },
  ]);
});
