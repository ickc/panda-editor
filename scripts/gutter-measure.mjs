// What the changes beside the text cost (DESIGN, "Git in Panda", "Reading
// a repository"; ui/src/gitgutter.ts): @codemirror/merge's chunks built for a
// note of 10 KB, 1 MB and 10 MB against its last commit (once, when the
// note opens or a commit is made), then moved through one key (at every
// key), in Node, on made-up prose with a few lines changed; and a note
// rewritten (every line changed), where the comparison stops at
// linediff.ts's D_MAX.
//
//     node --experimental-strip-types scripts/gutter-measure.mjs

import { createRequire } from "node:module";
import { performance } from "node:perf_hooks";

const require = createRequire(new URL("../ui/package.json", import.meta.url));
const { Chunk } = require("@codemirror/merge");
const { ChangeSet, Text } = require("@codemirror/state");

// (ui/src/gitgutter.ts's: line by line)
const { D_MAX, lineDiff } = await import("../ui/src/linediff.ts");
const DIFF = { override: lineDiff };

function prose(bytes) {
  const lines = [];
  let n = 0;
  for (let i = 0; n < bytes; i++) {
    const l = i % 12 === 0 ? `## Section ${i}` : `Paragraph ${i} says something in plain words, with a link and some code, as prose does for a while.`;
    lines.push(l);
    n += l.length + 1;
  }
  return lines;
}

function median(v) {
  const s = [...v].sort((a, b) => a - b);
  return s[Math.floor(s.length / 2)];
}

for (const [kb, rewritten] of [[10, false], [1000, false], [10000, false], [1000, true], [10000, true]]) {
  const lines = prose(kb * 1000);
  const base = Text.of(lines);
  // the note now: a line changed every 500, one added in the middle (or
  // every line changed)
  const now = lines.map((l, i) => (rewritten || i % 500 === 250 ? `${l} Changed.` : l));
  now.splice(Math.floor(now.length / 2), 0, "A line added.");
  let doc = Text.of(now);
  const build = [];
  let chunks;
  for (let r = 0; r < 5; r++) {
    const t = performance.now();
    chunks = Chunk.build(base, doc, DIFF);
    build.push(performance.now() - t);
  }
  const keys = [];
  const at = doc.line(Math.floor(doc.lines / 3)).to;
  for (let k = 0; k < 50; k++) {
    const changes = ChangeSet.of({ from: at + k, insert: "x" }, doc.length);
    const next = changes.apply(doc);
    const t = performance.now();
    // (gitgutter.ts's rule: a note rewritten past D_MAX follows the
    // typing without comparing again)
    const span = (t, from, to) => t.lineAt(Math.min(to, t.length)).number - t.lineAt(Math.min(from, t.length)).number;
    const one = chunks.length === 1 && span(base, chunks[0].fromA, chunks[0].toA) > D_MAX && span(doc, chunks[0].fromB, chunks[0].toB) > D_MAX;
    chunks = one
      ? chunks.map((c) => new Chunk(c.changes, c.fromA, c.toA, changes.mapPos(c.fromB, -1), changes.mapPos(Math.min(c.toB, changes.length), 1) + Math.max(0, c.toB - changes.length)))
      : Chunk.updateB(chunks, base, next, changes, DIFF);
    keys.push(performance.now() - t);
    doc = next;
  }
  console.log(
    `${kb >= 1000 ? `${kb / 1000} MB` : `${kb} KB`}${rewritten ? ", rewritten" : ""} (${doc.lines} lines, ${chunks.length} parts changed): built ${median(build).toFixed(1)} ms (median of 5, largest ${Math.max(...build).toFixed(1)}), a key ${median(keys).toFixed(2)} ms (median of 50, largest ${Math.max(...keys).toFixed(2)})`,
  );
}
