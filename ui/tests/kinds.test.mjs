// Kinds of document (DESIGN, "Kinds, and files of text"): the core's list
// of files of text covers the languages CodeMirror knows; what a name
// typed makes; a file's language by its name; the commands of a file of
// text; a link to a file of text. Run by Node, which reads the
// TypeScript files as they are:
//
//     node --experimental-strip-types --test ui/tests/kinds.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import { languages } from "@codemirror/language-data";

import { fileLanguage } from "../src/code.ts";
import { besideName, extensionOf, kindOfName, madeName, setKindNames } from "../src/kinds.ts";
import { resolveLink, resolveWikilink } from "../src/paths.ts";

/** The core's list (crates/panda-core/src/text-files.txt), read as
 * kind.rs reads it. */
function textFiles() {
  const text = readFileSync(new URL("../../crates/panda-core/src/text-files.txt", import.meta.url), "utf8");
  const extensions = new Set();
  const names = new Set();
  for (const line of text.split("\n")) {
    for (const word of line.split("#")[0].split(/\s+/).filter((w) => w !== "")) {
      if (word.startsWith(".")) extensions.add(word.slice(1).toLowerCase());
      else names.add(word.toLowerCase());
    }
  }
  return { extensions, names };
}

/** Extensions CodeMirror's languages list that Panda leaves out, and why:
 * Markdown's own; manual pages' section numbers; an image (an SVG is a
 * note's picture); signatures and keys; source maps (a build's); `BUILD`,
 * which is a name (in the list as one). */
const LEFT_OUT = new Set(["md", "markdown", "mkd", "1", "2", "3", "4", "5", "6", "7", "8", "9", "svg", "sig", "pgp", "asc", "map", "build"]);

test("every extension of a language CodeMirror knows is a file of text, or left out on purpose", () => {
  const { extensions } = textFiles();
  const missing = [];
  for (const l of languages) {
    for (const e of l.extensions) {
      const ext = e.toLowerCase();
      // (`cmake.in`: two parts, never one extension)
      if (ext.includes(".") || LEFT_OUT.has(ext)) continue;
      if (!extensions.has(ext)) missing.push(`${l.name}: ${ext}`);
    }
  }
  assert.deepEqual(missing, []);
  for (const e of LEFT_OUT) assert.ok(!extensions.has(e), e);
  assert.ok(!extensions.has("ipynb"));
});

test("what a name typed makes, and names beside a file", () => {
  const { extensions, names } = textFiles();
  setKindNames([
    { kind: "markdown", extensions: ["md", "markdown", "qmd", "rmd"] },
    { kind: "text", extensions: [...extensions], names: [...names] },
  ]);
  assert.equal(madeName("idea"), "idea.md");
  assert.equal(madeName("v1.2"), "v1.2.md");
  assert.equal(madeName("plan.qmd"), "plan.qmd");
  assert.equal(madeName("tool.py"), "tool.py");
  assert.equal(madeName("TODO"), "TODO.md");
  assert.equal(kindOfName("a/b.md"), "markdown");
  assert.equal(kindOfName("x.Rmd"), "markdown");
  assert.equal(kindOfName("tool.PY"), "text");
  assert.equal(kindOfName("Makefile"), "text");
  assert.equal(kindOfName("photo.png"), null);
  assert.equal(extensionOf(".bashrc"), "");
  assert.equal(besideName("a/b.md", "kept typing"), "a/b (kept typing).md");
  assert.equal(besideName("x.py", "kept typing 2"), "x (kept typing 2).py");
  assert.equal(besideName("d/Makefile", "typed after its removal"), "d/Makefile (typed after its removal).txt");
});

test("a file's language, by its name", () => {
  const name = (f) => fileLanguage(languages, f)?.name ?? null;
  assert.equal(name("run.py"), "Python");
  assert.equal(name("a/b/lib.rs"), "Rust");
  assert.equal(name("X.PY"), "Python");
  assert.equal(name("Dockerfile"), "Dockerfile");
  assert.equal(name("CMakeLists.txt"), "CMake");
  assert.equal(name("data.json"), "JSON");
  assert.equal(name("paper.tex"), "LaTeX");
  // plain: uncoloured
  assert.equal(name("notes.txt"), null);
  assert.equal(name("notes.text"), null);
  assert.equal(name("data.csv"), null);
  assert.equal(name("LICENSE"), null);
});

test("a link to a file the list has opens it in the editor, whatever its kind", () => {
  const files = new Set(["a.md", "code/run.py", "plan.qmd"]);
  assert.deepEqual(resolveLink("code/run.py", "a.md", files), { kind: "file", path: "code/run.py", fragment: "" });
  assert.deepEqual(resolveLink("plan.qmd", "a.md", files), { kind: "file", path: "plan.qmd", fragment: "" });
  assert.deepEqual(resolveLink("missing.qmd", "a.md", files), { kind: "none", why: "no such file: missing.qmd", missing: "missing.qmd" });
  assert.deepEqual(resolveLink("img.png", "a.md", files), { kind: "asset", path: "img.png" });
  assert.deepEqual(resolveLink("other.py", "a.md", files), { kind: "asset", path: "other.py" });
  // (what is not listed is named: a list still arriving says so)
  assert.equal(resolveWikilink("Nowhere", files).missing, "Nowhere.md");
  assert.equal(resolveWikilink("a", files).missing, undefined);
});
