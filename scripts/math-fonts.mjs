#!/usr/bin/env node
// The formulas' fonts (DESIGN, "The person's settings file", the math
// font), made from the MathJax font packages ui/package.json names
// (`@mathjax/mathjax-NAME-font`), the TeX font among them (MathJax's code
// carries none: vite.config.ts). For each font, ui/src/mathfont-NAME.ts
// imports the font's class and
// every file of glyphs MathJax would otherwise load on demand (its
// `svg/dynamic` folder: DESIGN, decision 8, nothing is loaded on demand),
// so that a new version of a font cannot leave a range out. And:
//
// - ui/src/mathfonts.ts: one `import()` a font, so that each is a file of
//   its own, fetched when the setting names it (mathload.ts);
// - e2e/tests/mathfonts.json: for each font, one glyph of each of those
//   files, as TeX that draws it and the start of its outline, which the
//   end-to-end test finds drawn (e2e/tests/mathfonts.spec.ts);
// - and a check that the core's list (crates/panda-core/src/user.rs,
//   `MATH_FONTS`) names the same fonts: "tex" (the default), then the
//   others.
//
//     node scripts/math-fonts.mjs           # writes the files
//     node scripts/math-fonts.mjs --check   # fails if one is not up to date
//
// To add a font: its package in ui/package.json (the version of
// @mathjax/src), its name in `MATH_FONTS`, its licence in
// ui/math-font-licences.json, then run this. (The TeX font's licence is
// MathJax's own, Apache-2.0: its package's.)

import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const root = new URL("..", import.meta.url);
const at = (path) => fileURLToPath(new URL(path, root));

const pkg = JSON.parse(readFileSync(at("ui/package.json"), "utf8"));
const NAMES = Object.keys(pkg.dependencies)
  .map((d) => /^@mathjax\/mathjax-([a-z0-9]+)-font$/.exec(d)?.[1])
  .filter((n) => n !== undefined)
  .sort((a, b) => (a === "tex" ? -1 : b === "tex" ? 1 : a < b ? -1 : 1));

const files = new Map();

/** The start of a glyph's outline that the test looks for. */
const PREFIX = 60;

/** The variants tried first for a file's glyph: those TeX names, then the
 * font's own (`-tex-calligraphic`, `-size3`, ...). */
const preferred = (v) => (v === "normal" ? 0 : v.startsWith("-") ? 2 : 1);

/** A character that is plain to put in TeX and in Markdown: a letter or
 * digit of ASCII, or one above it that is not combining, a variation
 * selector or a mathematical letter (which MathJax may remap), and that
 * stays itself when normalized (U+037E, the Greek question mark, becomes
 * a semicolon). */
function plain(c) {
  if (c < 0x80) return /[A-Za-z0-9]/.test(String.fromCodePoint(c));
  return (
    c >= 0xa0 &&
    String.fromCodePoint(c).normalize("NFC") === String.fromCodePoint(c) &&
    !(c >= 0x300 && c <= 0x36f) &&
    !(c >= 0x20d0 && c <= 0x20ff) &&
    !(c >= 0xfe00 && c <= 0xfe0f) &&
    !(c >= 0x1d400 && c <= 0x1d7ff)
  );
}

/** One glyph of a file of glyphs (`dynamicSetup(..., {variant: {char:
 * [h, d, w, {p: outline}]}})`), in the variant most plainly reached. */
function pick(font, range, text) {
  const variants = [];
  let current = null;
  for (const line of text.split("\n")) {
    const v = /^    '([^']+)': \{(\})?,?$/.exec(line);
    if (v) {
      variants.push({ name: v[1], chars: [] });
      current = v[2] === undefined ? variants.at(-1) : null;
      continue;
    }
    if (/^    \}/.test(line)) current = null;
    const c = current && /^        0x([0-9A-F]+): \[.*\bp: '([^']*)'/.exec(line);
    if (c && c[2].length >= 20) current.chars.push({ code: parseInt(c[1], 16), p: c[2] });
  }
  if (variants.length === 0) throw new Error(`${font}'s ${range}: no variant read (has MathJax's format changed?)`);
  const order = variants.map((v, i) => ({ v, i })).sort((a, b) => preferred(a.v.name) - preferred(b.v.name) || a.i - b.i);
  for (const strict of [true, false]) {
    for (const { v } of order) {
      const g = v.chars.find((g) => !strict || plain(g.code));
      if (g === undefined) continue;
      const char = String.fromCodePoint(g.code);
      return {
        range,
        char: `U+${g.code.toString(16).toUpperCase().padStart(4, "0")}`,
        variant: v.name,
        tex: `\\mmlToken{mi}[mathvariant="${v.name}"]{${char}}`,
        d: `M${g.p.slice(0, PREFIX)}`,
      };
    }
  }
  // (a file of no glyph: DejaVu has no bold or italic accents)
  if (variants.every((v) => v.chars.length === 0)) return { range, char: null };
  throw new Error(`${font}'s ${range}: no glyph that can be drawn`);
}

const glyphs = {};
const loaders = [];
for (const name of NAMES) {
  const dir = at(`ui/node_modules/@mathjax/mathjax-${name}-font/mjs`);
  const svg = readFileSync(`${dir}/svg.js`, "utf8");
  const cls = /export class (MathJax\w+Font)\b/.exec(svg)?.[1];
  if (cls === undefined) throw new Error(`@mathjax/mathjax-${name}-font: no font class in svg.js`);
  // (the TeX font has none: all its glyphs are in its class)
  const ranges = existsSync(`${dir}/svg/dynamic`)
    ? readdirSync(`${dir}/svg/dynamic`)
        .filter((f) => f.endsWith(".js"))
        .map((f) => f.slice(0, -3))
        .sort()
    : [];
  if (ranges.length === 0 && name !== "tex") throw new Error(`@mathjax/mathjax-${name}-font: no file in svg/dynamic`);
  const p = `@mathjax/mathjax-${name}-font`;
  files.set(
    `ui/src/mathfont-${name}.ts`,
    `// Generated by scripts/math-fonts.mjs from ${p} ${pkg.dependencies[p]}: do not edit.
//
// The formulas' font \`${name}\` (the person's settings file, \`math.font\`),
// a file of its own that the page fetches only when the setting names it
// (mathload.ts). ${
      ranges.length === 0
        ? `All its glyphs are in its class: MathJax would load
// nothing more for it.`
        : `Its glyphs for less common characters are in files MathJax
// would load when a formula first needs one; Panda loads nothing on demand
// (DESIGN, decision 8), so every one of them is imported here, with the
// font, and given to each renderer whole (mathjax.ts, \`wholeFont\`).`
    }

import type { SvgFontData } from "@mathjax/src/js/output/svg/FontData.js";
import { ${cls} } from "${p}/js/svg.js";

${
    ranges.length === 0
      ? "// (no file of glyphs beside the class)"
      : `// (each registers its glyphs with the font's class when imported)\n${ranges.map((r) => `import "${p}/js/svg/dynamic/${r}.js";`).join("\n")}`
  }

export const fontData: typeof SvgFontData = ${cls};
`,
  );
  loaders.push(`  ${name}: () => import("./mathfont-${name}").then((m) => m.fontData),`);
  glyphs[name] = ranges.map((r) => pick(name, r, readFileSync(`${dir}/svg/dynamic/${r}.js`, "utf8")));
}

files.set(
  "ui/src/mathfonts.ts",
  `// Generated by scripts/math-fonts.mjs from ui/package.json: do not edit.
//
// The formulas' fonts, by the setting's name (the core's
// \`user::MATH_FONTS\`): one \`import()\` each, so that each is a file of its
// own, fetched only when \`math.font\` names it (mathload.ts), the TeX font
// (the default) too.

import type { SvgFontData } from "@mathjax/src/js/output/svg/FontData.js";

export const MATH_FONT_MODULES: Readonly<Record<string, () => Promise<typeof SvgFontData>>> = {
${loaders.join("\n")}
};
`,
);
files.set("e2e/tests/mathfonts.json", JSON.stringify({ _: "Generated by scripts/math-fonts.mjs: do not edit. For each font, one glyph of each of its files of glyphs: TeX that draws it, and the start of its outline.", ...glyphs }, null, 1) + "\n");

// the core's list: "tex", then the same fonts
const rust = readFileSync(at("crates/panda-core/src/user.rs"), "utf8");
const listed = /pub const MATH_FONTS: \[&str; \d+\] = \[([^\]]*)\]/.exec(rust)?.[1];
const core = [...(listed ?? "").matchAll(/"([^"]+)"/g)].map((m) => m[1]);
const want = NAMES;
let bad = 0;
if (core.join() !== want.join()) {
  console.error(`crates/panda-core/src/user.rs: MATH_FONTS is [${core.join(", ")}]; ui/package.json's fonts make it [${want.join(", ")}]`);
  bad++;
}
const licences = JSON.parse(readFileSync(at("ui/math-font-licences.json"), "utf8"));
for (const name of NAMES.filter((n) => n !== "tex")) {
  if (licences[`@mathjax/mathjax-${name}-font`] === undefined) {
    console.error(`ui/math-font-licences.json: nothing for @mathjax/mathjax-${name}-font`);
    bad++;
  }
}

if (process.argv.includes("--check")) {
  for (const [path, text] of files) {
    let old = "";
    try {
      old = readFileSync(at(path), "utf8");
    } catch {}
    if (old !== text) {
      console.error(`${path} is not up to date: run node scripts/math-fonts.mjs`);
      bad++;
    }
  }
} else {
  for (const [path, text] of files) writeFileSync(at(path), text);
  console.log(`${NAMES.length} fonts: ${NAMES.map((n) => `${n} (${glyphs[n].length})`).join(", ")}`);
}
if (bad > 0) process.exit(1);
