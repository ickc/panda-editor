#!/usr/bin/env node
// What plotly.js's bundle holds (DESIGN, "Plotly figures as pictures"):
// the bundle the page ships (ui/figure-bundle.json) is one prebuilt file
// that declares no dependencies, so the licence check cannot see inside it
// by itself. This lists every package whose code is in it, with its
// version, its declared licence and its licence's text, into
// ui/plotly-bundled.json, which scripts/check-js-licences.mjs checks and
// the build adds to dist/third-party-licences.txt. Run it again whenever
// the bundle's version changes (a test compares the versions).
//
//     node scripts/plotly-bundled.mjs        # needs the network (npm)
//
// How: the bundle's source package (`plotly.js`, the same version) is
// installed in a temporary folder with its production dependencies and no
// install scripts, and esbuild (ui's development dependency) bundles its
// entry point the way plotly's own build does (its aliases; GLSL and CSS
// stubbed: only the list of modules is wanted), writing nothing but a
// list of the files it read. Two parts of it are prebuilt bundles of their
// own, whose files esbuild cannot see into:
// - plotly's `stackgl_modules/index.js` (its 3D traces, bundled by
//   webpack): the same is done for it, from its own lock file;
// - maplibre-gl (its map traces), whose `dist/maplibre-gl.js` is a bundle
//   of its dependencies: its production dependencies, all of them, are
//   counted in (a few more than it may bundle). A package in PREBUILT.
// plotly's build also bundles two browser shims it lists as development
// dependencies (`buffer`, `stream-browserify`): they are installed too.

import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const ui = join(repo, "ui");
const choice = JSON.parse(readFileSync(join(ui, "figure-bundle.json"), "utf8"));
const uiPackage = JSON.parse(readFileSync(join(ui, "package.json"), "utf8"));
const version = uiPackage.dependencies[choice.package];
if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) throw new Error(`ui/package.json: ${choice.package} at an exact version, please`);
const esbuild = createRequire(join(ui, "package.json"))("esbuild");

/** Packages that reach the bundle as a prebuilt bundle of their own
 * dependencies. */
const PREBUILT = new Set(["maplibre-gl"]);

/** Declared licences that are not SPDX identifiers, and theirs (the check
 * compares SPDX identifiers). */
const SPDX = { BOOST: "BSL-1.0", zlib: "Zlib" };

const npm = (cwd, args) => execFileSync("npm", [...args, "--ignore-scripts", "--no-audit", "--no-fund", "--loglevel=error"], { cwd, stdio: ["ignore", "ignore", "inherit"] });
const json = (file) => JSON.parse(readFileSync(file, "utf8"));

/** A package's declared licence, as an SPDX expression ("" if none). */
function licenceOf(pkg) {
  if (typeof pkg.license === "string") return pkg.license;
  if (pkg.license?.type) return pkg.license.type;
  if (Array.isArray(pkg.licenses)) return pkg.licenses.map((l) => (typeof l === "string" ? l : l.type)).join(" OR ");
  return "";
}

/** A package's licence text, from its folder. */
function textOf(dir) {
  const file = readdirSync(dir).find((f) => /^(licen[cs]e|copying)([.-].*)?$/i.test(f));
  return file ? readFileSync(join(dir, file), "utf8").trim() : "";
}

const work = mkdtempSync(join(tmpdir(), "plotly-bundled-"));
try {
  writeFileSync(join(work, "package.json"), JSON.stringify({ name: "plotly-bundled", private: true }));
  npm(work, ["install", "--omit=dev", `${choice.source}@${version}`]);
  const source = join(work, "node_modules", choice.source);
  const dev = json(join(source, "package.json")).devDependencies ?? {};
  npm(work, ["install", "--omit=dev", "--no-save", `buffer@${dev.buffer}`, `stream-browserify@${dev["stream-browserify"]}`]);

  /** The package folders (absolute) whose files esbuild read for `entry`. */
  async function inputs(root, entry, external = []) {
    const stub = {
      name: "stub",
      setup(b) {
        b.onLoad({ filter: /\.(glsl|vert|frag|css)$/ }, () => ({ contents: "module.exports = ''", loader: "js" }));
      },
    };
    const r = await esbuild.build({
      entryPoints: [entry],
      absWorkingDir: root,
      bundle: true,
      write: false,
      metafile: true,
      format: "iife",
      platform: "browser",
      alias: { regl: "@plotly/regl", stream: "stream-browserify" },
      define: { global: "window", "define.amd": "false" },
      plugins: [stub],
      external,
      logLevel: "error",
      outfile: "out.js",
    });
    const found = new Map();
    for (const f of Object.keys(r.metafile.inputs)) {
      // (a module the package's `browser` field turns off is not bundled)
      if (f.startsWith("(disabled)")) continue;
      const m = /^(.*node_modules\/(?:@[^/]+\/)?[^/]+)\/(.*)$/.exec(f);
      if (!m) continue;
      const dir = join(root, m[1]);
      const files = found.get(dir) ?? [];
      files.push(m[2]);
      found.set(dir, files);
    }
    return found;
  }

  const packages = new Map();
  const add = (dir, via) => {
    const pkg = json(join(dir, "package.json"));
    const key = `${pkg.name}@${pkg.version}`;
    if (packages.has(key)) return;
    const declared = licenceOf(pkg);
    const entry = { name: pkg.name, version: pkg.version, license: SPDX[declared] ?? declared };
    if (entry.license !== declared) entry.declared = declared;
    packages.set(key, { ...entry, via, text: textOf(dir) });
  };
  /** A prebuilt package's production dependencies, all of them. */
  const closure = (dir, root, via, seen = new Set()) => {
    for (const name of Object.keys(json(join(dir, "package.json")).dependencies ?? {})) {
      // node's resolution: its own node_modules, then upwards
      let d = dir;
      let at = null;
      while (d.startsWith(root)) {
        if (existsSync(join(d, "node_modules", name, "package.json"))) {
          at = join(d, "node_modules", name);
          break;
        }
        d = dirname(d);
      }
      if (at === null || seen.has(at)) continue;
      seen.add(at);
      if (name.startsWith("@types/")) continue;
      add(at, via);
      closure(at, root, via, seen);
    }
  };

  const main = await inputs(work, join(source, choice.entry));
  for (const dir of main.keys()) {
    add(dir, "");
    const name = json(join(dir, "package.json")).name;
    if (PREBUILT.has(name)) closure(dir, work, `bundled by ${name}`);
  }

  // plotly's 3D traces: a webpack bundle in its own folder, from its lock
  const stackgl = join(source, "stackgl_modules");
  if (existsSync(join(stackgl, "package-lock.json"))) {
    const copy = join(work, "stackgl");
    cpSync(stackgl, copy, { recursive: true });
    npm(copy, ["ci", "--omit=dev"]);
    // (glslify's calls are compiled away by plotly's webpack loader: its
    // own code, for Node, is not in the bundle)
    const gl = await inputs(copy, join(copy, "main.js"), ["glslify"]);
    for (const dir of gl.keys()) add(dir, "plotly.js's stackgl_modules");
  }

  const list = [...packages.values()].sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
  const out = {
    "//": "Made by scripts/plotly-bundled.mjs: do not edit. Every package whose code is in the bundle below, its declared licence and its licence's text (checked by scripts/check-js-licences.mjs; gathered into dist/third-party-licences.txt by the build).",
    bundle: `${choice.package}@${version}`,
    source: `${choice.source}@${version}`,
    packages: list,
  };
  writeFileSync(join(ui, "plotly-bundled.json"), JSON.stringify(out, null, 1) + "\n");
  const count = {};
  for (const p of list) count[p.license || "(none)"] = (count[p.license || "(none)"] ?? 0) + 1;
  console.log(`ui/plotly-bundled.json: ${list.length} packages in ${out.bundle}`, count);
} finally {
  rmSync(work, { recursive: true, force: true });
}
