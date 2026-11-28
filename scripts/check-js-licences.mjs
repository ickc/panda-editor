#!/usr/bin/env node
// The JavaScript that ships in the page must be permissively licensed, as
// the Rust is (DESIGN, decision 9; deny.toml). The build records which
// packages' code is in the page (ui/dist/shipped.json, from vite.config.ts);
// this reads the licence each declares in ui/package-lock.json (npm
// records them there) and fails on any outside the list. What does not
// reach the page does not ship: development tools (Vite, TypeScript,
// Playwright), and what a package lists but the page never imports
// (MathJax lists its build tools, rimraf and glob, under BlueOak-1.0.0).
// A prebuilt bundle that ships (plotly.js's, which the sealed frame draws
// figures with; DESIGN, "Plotly figures as pictures") declares nothing it
// holds: what it holds is listed in ui/plotly-bundled.json (made by
// scripts/plotly-bundled.mjs), and each of those is checked too.
//
//     node scripts/check-js-licences.mjs     # after building the interface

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
  // polytope-closest-point, in plotly.js's bundle (its 3D traces, through
  // its stackgl_modules): the Boost Software License, named in
  // decision 9
  "BSL-1.0",
  // gl-format-compiler-error, in plotly.js's bundle (the same): a
  // public-domain dedication, named in decision 9
  "Unlicense",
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

const lock = JSON.parse(readFileSync(new URL("../ui/package-lock.json", import.meta.url), "utf8"));
let shipped;
try {
  shipped = JSON.parse(readFileSync(new URL("../ui/dist/shipped.json", import.meta.url), "utf8"));
} catch {
  console.error("ui/dist/shipped.json is missing: build the interface first (cd ui && npm run build)");
  process.exit(1);
}
let bad = 0;
for (const folder of shipped) {
  const pkg = lock.packages?.[folder];
  const licence = typeof pkg?.license === "string" ? pkg.license : "";
  if (!allowed(licence)) {
    console.error(`${folder.replace(/^.*node_modules\//, "")}@${pkg?.version}: ${licence || "no licence declared"}`);
    bad++;
  }
}
// what plotly's bundle holds, made for the version that ships
const bundle = JSON.parse(readFileSync(new URL("../ui/figure-bundle.json", import.meta.url), "utf8"));
const bundleFolder = `node_modules/${bundle.package}`;
let inside = 0;
if (shipped.includes(bundleFolder)) {
  const held = JSON.parse(readFileSync(new URL("../ui/plotly-bundled.json", import.meta.url), "utf8"));
  const ships = `${bundle.package}@${lock.packages?.[bundleFolder]?.version}`;
  if (held.bundle !== ships) {
    console.error(`ui/plotly-bundled.json lists ${held.bundle}, the page ships ${ships}: run scripts/plotly-bundled.mjs`);
    bad++;
  }
  for (const pkg of held.packages) {
    inside++;
    if (!allowed(pkg.license)) {
      console.error(`${pkg.name}@${pkg.version} (in ${bundle.package}${pkg.via ? ", " + pkg.via : ""}): ${pkg.license || "no licence declared"}`);
      bad++;
    }
  }
}
if (bad > 0) {
  console.error(`${bad} shipped package(s) without a permissive licence (DESIGN, decision 9)`);
  process.exit(1);
}
console.log(`JavaScript licences ok: ${shipped.length} shipped packages${inside > 0 ? `, ${inside} inside ${bundle.package}` : ""}`);
