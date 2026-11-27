// A file's icon by its name (DESIGN, "Icons"), for the tree and the quick
// open: one table, extension or whole name to an icon of icondata.ts. A
// note, a TaskPaper outline, a notebook; code by its language where Tabler
// has its mark, the generic code icon otherwise; data and text by their
// type. Monochrome, as every icon: a type is told by its drawing, never
// by a colour. A name not in the table: the generic code icon for a file
// of text (the core's kind, kinds.ts's `kindOfName`), the generic file
// else.
//
// Only erasable TypeScript, so that Node can run the tests on this file
// as it is.

import type { IconName } from "./icondata";
import type { Kind } from "./protocol";

/** Extensions, in lower case, to icons. */
export const BY_EXTENSION: Readonly<Record<string, IconName>> = {
  // notes and outlines
  md: "file-text",
  markdown: "file-text",
  qmd: "file-text",
  rmd: "file-text",
  taskpaper: "list-check",
  ipynb: "notebook",
  // code with a mark of its language
  py: "brand-python",
  pyi: "brand-python",
  rs: "brand-rust",
  js: "brand-javascript",
  mjs: "brand-javascript",
  cjs: "brand-javascript",
  ts: "brand-typescript",
  mts: "brand-typescript",
  cts: "brand-typescript",
  jsx: "brand-react",
  tsx: "brand-react",
  go: "brand-golang",
  cpp: "brand-cpp",
  cc: "brand-cpp",
  cxx: "brand-cpp",
  hpp: "brand-cpp",
  hh: "brand-cpp",
  cs: "brand-c-sharp",
  kt: "brand-kotlin",
  kts: "brand-kotlin",
  swift: "brand-swift",
  php: "brand-php",
  // shells
  sh: "terminal",
  bash: "terminal",
  zsh: "terminal",
  fish: "terminal",
  ps1: "terminal",
  bat: "terminal",
  // data and text
  json: "braces",
  jsonc: "braces",
  jsonl: "braces",
  csv: "file-type-csv",
  tsv: "file-type-csv",
  xml: "file-type-xml",
  html: "file-type-html",
  htm: "file-type-html",
  css: "file-type-css",
  sql: "file-type-sql",
  txt: "file-type-txt",
  text: "file-type-txt",
  log: "file-type-txt",
  toml: "file-settings",
  yaml: "file-settings",
  yml: "file-settings",
  ini: "file-settings",
  conf: "file-settings",
  cfg: "file-settings",
};

/** Whole names (no extension), in lower case, to icons. */
export const BY_NAME: Readonly<Record<string, IconName>> = {
  dockerfile: "brand-docker",
  license: "license",
  licence: "license",
  copying: "license",
  readme: "file-type-txt",
  todo: "file-type-txt",
};

/** A folder's icon, closed or open. */
export function folderIcon(open: boolean): IconName {
  return open ? "folder-open" : "folder";
}

/** The icon of the file at `path`, of the kind `kind`. */
export function fileIcon(path: string, kind: Kind | null): IconName {
  const base = path.slice(path.lastIndexOf("/") + 1).toLowerCase();
  // (own keys only: a name is untrusted, and `x.constructor` is no icon)
  if (Object.hasOwn(BY_NAME, base)) return BY_NAME[base]!;
  const dot = base.lastIndexOf(".");
  const ext = dot <= 0 ? "" : base.slice(dot + 1);
  if (Object.hasOwn(BY_EXTENSION, ext)) return BY_EXTENSION[ext]!;
  return kind === "text" ? "file-code" : "file";
}
