// The event record (record.ts): off until turned on, bounded, paths by
// number, a report of plain lines. Run by Node, which reads the
// TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/record.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { alias, MAX_ENTRIES, record, recording, report, reportName, setRecording } from "../src/record.ts";

const PLACE = { agent: "Test/1.0", width: 800, height: 600, narrow: false };

test("off by default: nothing is kept, and the report says how to turn it on", () => {
  assert.equal(recording(), false);
  record("command", { name: "format.strong", done: true });
  const r = report(PLACE);
  assert.match(r, /record: off/);
  assert.doesNotMatch(r, /format\.strong/);
});

test("on: events with their details, a line each", () => {
  setRecording(true);
  record("command", { name: "format.strong", done: true });
  record("message", { kind: "answer" });
  const lines = report(PLACE).split("\n");
  assert.ok(lines.some((l) => /^\+\d+\.\d{3} s {2}record on$/.test(l)));
  assert.ok(lines.some((l) => / command name=format\.strong done=true$/.test(l)));
  assert.ok(lines.some((l) => / message kind=answer$/.test(l)));
  setRecording(false);
});

test("notes are named by number, never by path", () => {
  setRecording(true);
  const a = alias("private/diary.md");
  assert.equal(a, "note 1");
  assert.equal(alias("other.md"), "note 2");
  assert.equal(alias("private/diary.md"), "note 1");
  assert.equal(alias(""), "");
  record("note", { opened: a });
  const r = report(PLACE);
  assert.doesNotMatch(r, /diary/);
  assert.match(r, /note opened=note 1/);
  // turned off and on: a new record, a new numbering
  setRecording(false);
  setRecording(true);
  assert.equal(alias("other.md"), "note 1");
  setRecording(false);
});

test("bounded: the oldest go, and the report says how many", () => {
  setRecording(true);
  for (let i = 0; i < MAX_ENTRIES + 5; i++) record("command", { name: "x", n: i });
  const r = report(PLACE);
  const events = r.split("\n").filter((l) => l.startsWith("+"));
  assert.equal(events.length, MAX_ENTRIES);
  assert.match(r, /the 6 oldest left out/);
  assert.match(events[events.length - 1], /n=1004$/);
  setRecording(false);
});

test("a value cannot break the report's lines, nor run long", () => {
  setRecording(true);
  record("closed", { why: "a\nb", long: "x".repeat(200) });
  const line = report(PLACE).split("\n").find((l) => l.includes(" closed "));
  assert.match(line, /why=a b /);
  assert.ok(line.length < 120, line);
  setRecording(false);
});

test("the file's name is the time, nothing else", () => {
  assert.equal(reportName(Date.UTC(2026, 10, 28, 9, 5, 7)), "panda-report-2026-11-28T09-05-07.txt");
});
