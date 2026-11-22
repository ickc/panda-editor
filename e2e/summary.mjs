// Prints, from Playwright's JSON report, the tests passed and failed in
// each browser and the times recorded (annotations), for scripts/e2e.
//
//     node e2e/summary.mjs e2e/test-results/results.json

import { readFileSync } from "node:fs";

const report = JSON.parse(readFileSync(process.argv[2], "utf8"));
const counts = {};
const notes = [];

function walk(suite) {
  for (const s of suite.suites ?? []) walk(s);
  for (const spec of suite.specs ?? []) {
    for (const t of spec.tests) {
      const project = t.projectName;
      const result = t.results.at(-1);
      const c = (counts[project] ??= { passed: 0, failed: 0, skipped: 0 });
      if (t.status === "expected") c.passed++;
      else if (t.status === "skipped") c.skipped++;
      else c.failed++;
      for (const a of result?.annotations ?? t.annotations ?? []) {
        if (a.type === "key-to-preview-ms") notes.push(`${project}: key to preview (ms) ${a.description}`);
      }
    }
  }
}
walk(report);

for (const [project, c] of Object.entries(counts).sort()) {
  console.log(`${project}: ${c.passed} passed, ${c.failed} failed, ${c.skipped} skipped`);
}
for (const n of notes.sort()) console.log(n);
