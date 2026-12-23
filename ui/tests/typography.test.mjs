// The words a person reads are set with typographic apostrophes and
// ellipses (DESIGN, "The look: ink and paper"): the interface's sources
// hold no typewriter ones between the letters of a sentence.
//
//     node --experimental-strip-types --test ui/tests/typography.test.mjs
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";

const src = new URL("../src/", import.meta.url);
// a string in double quotes or a template, on one line, with a space in it
const STRING = /"(?:[^"\\\n]|\\.)*"|`(?:[^`\\\n]|\\.)*`/g;
const WRONG = /[A-Za-z}]'(?:s|t|re|ll|ve|d)\b|[a-z]\.\.\.(?!\w)|⋯/;

test("no typewriter apostrophe, three dots or raised ellipsis in the interface's words", () => {
  const found = [];
  for (const name of readdirSync(src).filter((n) => n.endsWith(".ts"))) {
    for (const [i, line] of readFileSync(new URL(name, src), "utf8").split("\n").entries()) {
      if (/^\s*(\/\/|\/?\*)/.test(line)) continue;
      const code = line.replace(/\s\/\/\s.*$/, "");
      for (const s of code.match(STRING) ?? []) if (s.includes(" ") && WRONG.test(s)) found.push(`${name}:${i + 1} ${s}`);
    }
  }
  assert.deepEqual(found, []);
});
