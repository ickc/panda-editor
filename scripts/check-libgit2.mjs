// What libgit2 compiles into Panda, checked (DESIGN, decision 9 and "Git
// in Panda"). `cargo deny` reads only what the crate `libgit2-sys`
// declares for itself (MIT or Apache-2.0), not the C it builds; that is
// listed part by part in crates/panda-core/libgit2-compiled.json. This
// fails when:
//
// - Cargo.lock's libgit2-sys is not the version listed (an upgrade: read
//   its build.rs and the headers again, and list them);
// - the source of that version, where cargo keeps it, has a folder in
//   libgit2/deps that the list does not name (a part newly bundled);
// - a part compiled is neither permissive, nor libgit2's own under its
//   linking exception, nor an exception that says why;
// - git2's features in Cargo.toml are not the list's (no https, no ssh).
//
//     node scripts/check-libgit2.mjs        # pixi run deny runs it

import { existsSync, readdirSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const root = new URL("..", import.meta.url).pathname;
const list = JSON.parse(readFileSync(join(root, "crates/panda-core/libgit2-compiled.json"), "utf8"));
const problems = [];

// decision 9's permissive licences, and libgit2's own
const PERMISSIVE = new Set(["MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "CC0-1.0", "LicenseRef-wildmatch"]);
const OWN = "GPL-2.0-only WITH libgit2-linking-exception";

const lock = readFileSync(join(root, "Cargo.lock"), "utf8");
const locked = /\[\[package\]\]\nname = "libgit2-sys"\nversion = "([^"]+)"/.exec(lock)?.[1];
if (locked !== list.version) problems.push(`Cargo.lock has libgit2-sys ${locked}, the list ${list.version}: read the new version's build.rs and headers, and list them`);

const cargo = readFileSync(join(root, "Cargo.toml"), "utf8");
const git2 = /^git2 = \{([^}]*)\}/m.exec(cargo)?.[1] ?? "";
if (!/default-features = false/.test(git2) || !/features = \["vendored-libgit2"\]/.test(git2)) {
  problems.push(`git2's features in Cargo.toml are not the list's (default-features = false, features = ["vendored-libgit2"]): ${git2.trim()}`);
}

const accepted = [];
for (const p of list.compiled) {
  if (p.licence === "none compiled" || p.licence === OWN || PERMISSIVE.has(p.licence)) continue;
  if (typeof p.exception === "string" && p.exception.length > 0) accepted.push(`${p.part}: ${p.licence} (${p.exception.split(":")[0]})`);
  else problems.push(`${p.part}: ${p.licence} is neither permissive nor under libgit2's linking exception`);
}

// the source cargo fetched, if it is here: every bundled folder named
const home = process.env.CARGO_HOME ?? join(homedir(), ".cargo");
const registry = join(home, "registry/src");
let seen = false;
if (existsSync(registry)) {
  for (const index of readdirSync(registry)) {
    const deps = join(registry, index, `libgit2-sys-${list.version}`, "libgit2/deps");
    if (!existsSync(deps)) continue;
    seen = true;
    for (const d of readdirSync(deps)) {
      if (!(d in list.deps)) problems.push(`libgit2/deps/${d} is not in the list: compiled or not?`);
    }
  }
}

if (problems.length > 0) {
  for (const p of problems) console.error(`libgit2: ${p}`);
  process.exit(1);
}
console.log(`libgit2 ${list.libgit2} (libgit2-sys ${list.version}): ${list.compiled.length} parts listed${seen ? ", its bundled folders all named" : " (its source not fetched here: its folders not compared)"}`);
for (const a of accepted) console.log(`  not permissive, an exception: ${a}`);
