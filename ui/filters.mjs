// Builds the programs that run in the page's sealed frame (DESIGN, "Filters
// in the preview") into `filters/`: pandoc-xref from the folder beside this
// repository, and crates/panda-pieces, which writes what filters changed as
// HTML. `npm run build` calls it; it needs Rust, and adds its WebAssembly
// target when rustup has not got it.

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { join, resolve } from "node:path";

const TARGET = "wasm32-wasip1";
const here = import.meta.dirname;
const root = resolve(here, "..");
const built = join(resolve(root, process.env["CARGO_TARGET_DIR"] ?? "target"), "filters");

const run = (program, args) => execFileSync(program, args, { cwd: root, stdio: ["ignore", "inherit", "inherit"] });
try {
  if (!execFileSync("rustup", ["target", "list", "--installed"], { cwd: root, encoding: "utf8" }).split("\n").includes(TARGET)) run("rustup", ["target", "add", TARGET]);
} catch {
  // (a Rust that is not rustup's: cargo says what is missing)
}

// (nothing of a build around this one: an application's flags are for its
// own target)
const env = { ...process.env, CARGO_PROFILE_RELEASE_STRIP: "true", CARGO_PROFILE_RELEASE_DEBUG: "false" };
for (const name of ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARGO_BUILD_TARGET"]) delete env[name];
mkdirSync(join(here, "filters"), { recursive: true });
for (const [name, manifest] of [
  ["pandoc-xref", "../pandoc-xref/Cargo.toml"],
  ["panda-pieces", "crates/panda-pieces/Cargo.toml"],
]) {
  execFileSync("cargo", ["build", "--quiet", "--release", "--locked", "--target", TARGET, "--target-dir", built, "--manifest-path", join(root, manifest), "--bin", name], {
    cwd: root,
    env,
    stdio: ["ignore", "inherit", "inherit"],
  });
  copyFileSync(join(built, TARGET, "release", `${name}.wasm`), join(here, "filters", `${name}.wasm`));
}
