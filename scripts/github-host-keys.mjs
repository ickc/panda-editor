#!/usr/bin/env node
// GitHub's SSH host keys built into Panda (crates/panda-core/src/git/
// hosts.rs, GITHUB_KEYS; DESIGN, "Git in Panda", "Panda's own SSH")
// checked against the list GitHub publishes (api.github.com/meta,
// `ssh_keys`): run with each release, each bump of libgit2 or russh, and
// when GitHub announces new keys. Fails, naming the difference, when a key
// GitHub lists (other than its ECDSA one, which Panda's client does not
// take) is not built in, or one built in is no longer listed. The
// network is used only here, by hand; never by the tests or the build.
//
//     node scripts/github-host-keys.mjs

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const hosts = fileURLToPath(new URL("../crates/panda-core/src/git/hosts.rs", import.meta.url));
const source = readFileSync(hosts, "utf8");
const block = source.match(/pub const GITHUB_KEYS: &\[&str\] = &\[([\s\S]*?)\];/);
if (block === null) {
  console.error(`no GITHUB_KEYS in ${hosts}`);
  process.exit(1);
}
const built = new Set([...block[1].matchAll(/"([^"]+)"/g)].map((m) => m[1].trim()));

const answer = await fetch("https://api.github.com/meta", {
  headers: { accept: "application/vnd.github+json", "user-agent": "panda-host-keys-check" },
});
if (!answer.ok) {
  console.error(`api.github.com/meta answered ${answer.status}`);
  process.exit(1);
}
const meta = await answer.json();
const listed = new Set((meta.ssh_keys ?? []).map((k) => k.trim()).filter((k) => !k.startsWith("ecdsa-")));
if (listed.size === 0) {
  console.error("api.github.com/meta lists no SSH key");
  process.exit(1);
}

let ok = true;
for (const k of listed) {
  if (!built.has(k)) {
    ok = false;
    console.error(`GitHub lists a key Panda does not have built in: ${k}`);
  }
}
for (const k of built) {
  if (!listed.has(k)) {
    ok = false;
    console.error(`Panda has a key built in that GitHub no longer lists: ${k}`);
  }
}
if (!ok) {
  console.error(`Update GITHUB_KEYS in ${hosts} (and its test of the fingerprints), then release.`);
  process.exit(1);
}
console.log(`GitHub's ${listed.size} SSH host keys (ECDSA aside) are the ones built into Panda.`);
