// What the macOS application tells the page (appevent.ts): a fixed
// vocabulary, anything else left alone. Run by Node, which reads the
// TypeScript files as they are:
//
//     node --experimental-strip-types --test ui/tests/appevent.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { readFileSync } from "node:fs";

import { answerApp, APP_COMMANDS, listenToApp, menuCommands } from "../src/appevent.ts";

/** The answers, recording what was asked; `acts`: what a command returns. */
function answers(acts = true) {
  const asked = [];
  return {
    asked,
    command: (name) => {
      asked.push(`command ${name}`);
      return acts;
    },
    open: (path) => asked.push(`open ${path}`),
  };
}

test("the application's key commands and an opening are done", () => {
  const a = answers();
  assert.equal(answerApp({ command: "tab.new" }, a), true);
  assert.equal(answerApp({ command: "tab.close" }, a), true);
  // (Ctrl-Tab and Ctrl-Shift-Tab, taken by the application before the web view)
  assert.equal(answerApp({ command: "tab.next" }, a), true);
  assert.equal(answerApp({ command: "tab.previous" }, a), true);
  assert.equal(answerApp({ open: "notes/a b.md" }, a), true);
  assert.equal(answerApp({ open: 'é/"); alert(1); ("#1?.md' }, a), true);
  assert.deepEqual(a.asked, ["command tab.new", "command tab.close", "command tab.next", "command tab.previous", "open notes/a b.md", 'open é/"); alert(1); ("#1?.md']);
});

test("a command that did nothing is left: Close Tab on the last tab", () => {
  const a = answers(false);
  assert.equal(answerApp({ command: "tab.close" }, a), false);
  assert.deepEqual(a.asked, ["command tab.close"]);
});

test("anything else is left alone, and nothing is run", () => {
  const a = answers();
  for (const detail of [
    undefined,
    null,
    "tab.close",
    ["tab.close"],
    {},
    { command: "note.remove" },
    { command: "files.removed" },
    { command: "debug.record" },
    { command: "tab.move_left" },
    { command: "tab.close", open: "a.md" },
    { command: ["tab.close"] },
    { command: { toString: () => "tab.close" } },
    { open: "" },
    { open: 3 },
    { open: "a\nb.md" },
    { open: "a\u0000.md" },
    { open: "a\u007f.md" },
    { open: "x".repeat(4097) },
    { open: "é".repeat(2049) },
    { path: "a.md" },
  ]) {
    assert.equal(answerApp(detail, a), false, JSON.stringify(detail));
  }
  assert.deepEqual(a.asked, []);
  // (4,096 bytes is still a path)
  assert.equal(answerApp({ open: "x".repeat(4096) }, a), true);
});

test("the listener prevents the default of what it did, so the line's value says so", () => {
  const target = new EventTarget();
  const a = answers(false);
  listenToApp(target, a);
  const dispatch = (detail) => target.dispatchEvent(new CustomEvent("panda-app", { detail, cancelable: true }));
  // done: not left
  assert.equal(dispatch({ open: "a.md" }), false);
  // not done (the last tab), or not the vocabulary's: left
  assert.equal(dispatch({ command: "tab.close" }), true);
  assert.equal(dispatch({ command: "note.remove" }), true);
  // another event's name: not heard
  assert.equal(target.dispatchEvent(new CustomEvent("panda", { detail: { open: "b.md" }, cancelable: true })), true);
  assert.deepEqual(a.asked, ["open a.md", "command tab.close"]);
});

test("the menus' commands are the application's to ask for, read from the one table", () => {
  // (the table as Rust reads it: crates/panda-server/src/menubar.rs)
  const table = JSON.parse(readFileSync(new URL("../src/menus.json", import.meta.url), "utf8"));
  const named = [];
  const walk = (items) => {
    for (const i of items) {
      if (typeof i === "string") continue;
      if (i.command !== undefined) named.push(i.command);
      if (i.items !== undefined) walk(i.items);
    }
  };
  for (const m of table.menus) walk(m.items);
  assert.deepEqual(menuCommands(), named);
  assert.ok(named.length > 30, `${named.length}`);
  assert.deepEqual([...APP_COMMANDS].sort(), [...new Set(["tab.new", "tab.close", "tab.next", "tab.previous", "note.save", ...named])].sort());
  const a = answers();
  for (const command of ["format.strong", "commands.show", "view.preview", "note.quick_open", "find.replace"]) {
    assert.equal(answerApp({ command }, a), true, command);
  }
  assert.deepEqual(a.asked, ["command format.strong", "command commands.show", "command view.preview", "command note.quick_open", "command find.replace"]);
});
