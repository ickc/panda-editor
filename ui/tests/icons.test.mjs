// Icons (DESIGN, "Icons"): the generated module is what scripts/icons.mjs
// writes from the package installed; every icon the file table names is
// in it; files map to their icons. Run by Node, which reads the
// TypeScript files as they are:
//
//     node --experimental-strip-types --test ui/tests/icons.test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import { generate, NAMES } from "../../scripts/icons.mjs";
import { BY_EXTENSION, BY_NAME, fileIcon, folderIcon } from "../src/fileicons.ts";
import { ICONS } from "../src/icondata.ts";
import { kindOfName, setKindNames } from "../src/kinds.ts";

test("icondata.ts is what scripts/icons.mjs writes", () => {
  assert.equal(readFileSync(new URL("../src/icondata.ts", import.meta.url), "utf8"), generate());
  assert.deepEqual(Object.keys(ICONS).sort(), [...NAMES].sort());
});

test("every icon the file table names is generated", () => {
  for (const [key, name] of [...Object.entries(BY_EXTENSION), ...Object.entries(BY_NAME)]) {
    assert.ok(Object.hasOwn(ICONS, name), `${key}: ${name}`);
  }
  for (const name of ["file", "file-code", folderIcon(true), folderIcon(false)]) assert.ok(Object.hasOwn(ICONS, name), name);
});

test("files map to their icons", () => {
  setKindNames([
    { kind: "markdown", extensions: ["md", "qmd"] },
    { kind: "taskpaper", extensions: ["taskpaper"] },
    { kind: "text", extensions: ["py", "rs", "c", "json", "csv", "lua", "txt"], names: ["Makefile", "LICENSE"] },
  ]);
  const cases = Object.assign(Object.create(null), {
    "notes/idea.md": "file-text",
    "Report.QMD": "file-text",
    "plan.taskpaper": "list-check",
    "analysis.ipynb": "notebook",
    "src/tool.py": "brand-python",
    "main.rs": "brand-rust",
    "app.TS": "brand-typescript",
    "view.tsx": "brand-react",
    "run.sh": "terminal",
    "data.json": "braces",
    "table.csv": "file-type-csv",
    "Cargo.toml": "file-settings",
    "config.yaml": "file-settings",
    "page.html": "file-type-html",
    "notes.txt": "file-type-txt",
    "Dockerfile": "brand-docker",
    "LICENSE": "license",
    // code without a mark of its own: the generic code icon
    "x.c": "file-code",
    "init.lua": "file-code",
    "Makefile": "file-code",
    // no kind, or a name that is no key of the table
    "photo.png": "file",
    "odd.constructor": "file",
    ".hidden": "file",
  });
  // (not a key of the literal above: there it would set its prototype)
  cases["__proto__"] = "file";
  for (const [path, want] of Object.entries(cases)) assert.equal(fileIcon(path, kindOfName(path)), want, path);
});
