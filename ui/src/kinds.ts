// The kinds of document (DESIGN, "Kinds, and files of text"): the core
// decides each file's kind (`list`, `files`, `open`) and sends the names
// of each kind in `hello`, which the page uses only to say what a name
// typed would make ("Make the note x.md", "Make the file x.py"), and to
// name a file it makes beside another. One list, the core's: none here.
//
// Only erasable TypeScript, so that Node can run the tests on this file
// as it is.

import type { Kind, KindNames } from "./protocol";

/** Markdown's extensions, before the core says them (an older core). */
const MARKDOWN = ["md", "markdown", "qmd", "rmd"];

let extensions = new Map<string, Kind>(MARKDOWN.map((e) => [e, "markdown"]));
let names = new Map<string, Kind>();

/** The core's names of each kind (`hello`'s `kinds`). */
export function setKindNames(kinds: readonly KindNames[] | undefined): void {
  if (kinds === undefined || kinds.length === 0) return;
  extensions = new Map();
  names = new Map();
  for (const k of kinds) {
    for (const e of k.extensions) extensions.set(e.toLowerCase(), k.kind);
    for (const n of k.names ?? []) names.set(n.toLowerCase(), k.kind);
  }
}

/** The extension of a file's name, in lower case ("" for none; a name
 * that begins with `.` has none). */
export function extensionOf(path: string): string {
  const base = path.slice(path.lastIndexOf("/") + 1);
  const dot = base.lastIndexOf(".");
  return dot <= 0 ? "" : base.slice(dot + 1).toLowerCase();
}

/** The kind of a file by its name, as the core decides it; null for a
 * file Panda does not open. */
export function kindOfName(path: string): Kind | null {
  const base = path.slice(path.lastIndexOf("/") + 1);
  return extensions.get(extensionOf(base)) ?? names.get(base.toLowerCase()) ?? null;
}

/** What `create` makes of a name typed: the name as it is when its
 * extension says a kind, else a note (`.md` added), as the core does
 * (`names::note`). */
export function madeName(name: string): string {
  return extensions.has(extensionOf(name)) ? name : `${name}.md`;
}

/** A new file's path beside `path` with `label` after its name, of the
 * same kind: `a (label).md`, `x (label).py`, and for a name with no
 * extension (`Makefile`) `Makefile (label).txt`. */
export function besideName(path: string, label: string): string {
  const ext = extensionOf(path);
  if (ext === "") return `${path} (${label}).txt`;
  return `${path.slice(0, path.length - ext.length - 1)} (${label}).${path.slice(path.length - ext.length)}`;
}
