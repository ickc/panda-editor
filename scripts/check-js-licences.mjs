#!/usr/bin/env node
// The JavaScript that ships in the page must be permissively licensed, as
// the Rust is (DESIGN, decision 9; deny.toml). This reads the licences the
// production dependencies declare in ui/package-lock.json (npm records
// them there) and fails on any outside the list. Development tools (Vite,
// TypeScript, the tests' Playwright) do not ship and are exempt.
//
//     node scripts/check-js-licences.mjs [ui/package-lock.json]

import { readFileSync } from "node:fs";

const ALLOWED = new Set([
  "MIT",
  "Apache-2.0",
  "BSD-2-Clause",
  "BSD-3-Clause",
  "ISC",
  "Zlib",
  "Unicode-3.0",
  "MPL-2.0",
]);

/** Whether an SPDX expression (ids, AND, OR, parentheses) is satisfied by
 * the allowed licences. */
function allowed(expression) {
  const tokens = expression.match(/\(|\)|[^\s()]+/g) ?? [];
  let i = 0;
  // or := and ("OR" and)*;  and := atom ("AND" atom)*;  atom := id | "(" or ")"
  const atom = () => {
    const t = tokens[i++];
    if (t === "(") {
      const v = or();
      i++; // ")"
      return v;
    }
    return ALLOWED.has(t);
  };
  const and = () => {
    let v = atom();
    while (tokens[i] === "AND") {
      i++;
      v = atom() && v;
    }
    return v;
  };
  const or = () => {
    let v = and();
    while (tokens[i] === "OR") {
      i++;
      v = and() || v;
    }
    return v;
  };
  const v = or();
  return v && i === tokens.length;
}

const lockFile = process.argv[2] ?? new URL("../ui/package-lock.json", import.meta.url);
const lock = JSON.parse(readFileSync(lockFile, "utf8"));
let bad = 0;
let shipped = 0;
for (const [path, pkg] of Object.entries(lock.packages ?? {})) {
  if (path === "" || pkg.dev || pkg.devOptional) continue;
  shipped++;
  const licence = typeof pkg.license === "string" ? pkg.license : "";
  if (!allowed(licence)) {
    console.error(`${path.replace(/^.*node_modules\//, "")}@${pkg.version}: ${licence || "no licence declared"}`);
    bad++;
  }
}
if (bad > 0) {
  console.error(`${bad} shipped package(s) without a permissive licence (DESIGN, decision 9)`);
  process.exit(1);
}
console.log(`JavaScript licences ok: ${shipped} shipped packages`);
