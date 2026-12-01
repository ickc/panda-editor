// What the tab strip (strip.ts) says of each tab, and where a tab dragged
// along it lands (DESIGN, "Tabs inside one page": the strip). A tab shows
// its file's name as the tree does (a note without `.md`, other files with
// their extension); two tabs of the same name show their folders too, the
// shortest end of each that tells them apart (VS Code's way).
//
// Only erasable TypeScript and no imports, so that Node can run the tests
// on this file as it is.

/** A tab's words: its name, and its folder when another tab has the same
 * name ("" otherwise; "/" for the library's top folder). */
export interface TabName {
  name: string;
  folder: string;
}

const base = (p: string) => p.slice(p.lastIndexOf("/") + 1);
const dirParts = (p: string) => {
  const cut = p.lastIndexOf("/");
  return cut < 0 ? [] : p.slice(0, cut).split("/");
};
/** The tree's name of a file (tree.ts's `shownName`). */
const shown = (p: string) => base(p).replace(/\.md$/i, "");

/** The words of tabs of `paths` (each once), in the same order. */
export function tabNames(paths: readonly string[]): TabName[] {
  const out: TabName[] = paths.map((p) => ({ name: shown(p), folder: "" }));
  const byName = new Map<string, number[]>();
  paths.forEach((p, i) => {
    const key = shown(p);
    byName.set(key, [...(byName.get(key) ?? []), i]);
  });
  for (const same of byName.values()) {
    if (same.length < 2) continue;
    // a note and a file of the same name in one folder (`x.md`, `x`):
    // their whole names tell them apart
    const dirs = same.map((i) => dirParts(paths[i]!).join("/"));
    for (const [k, i] of same.entries()) {
      if (dirs.some((d, j) => j !== k && d === dirs[k])) out[i]!.name = base(paths[i]!);
    }
    for (const [k, i] of same.entries()) {
      // (only those in other folders: the folder tells nothing apart in one)
      const others = same.filter((_, j) => dirs[j] !== dirs[k]).map((j) => dirParts(paths[j]!));
      if (others.length > 0) out[i]!.folder = folderHint(dirParts(paths[i]!), others);
    }
  }
  return out;
}

/** The shortest end of `dir` (its last folders) that no folder of
 * `others` ends with; the whole of it, "/" at the top, else "…/" before
 * the end shown. */
function folderHint(dir: readonly string[], others: readonly (readonly string[])[]): string {
  if (dir.length === 0) return "/";
  const end = (d: readonly string[], n: number) => d.slice(Math.max(0, d.length - n)).join("/");
  for (let n = 1; n <= dir.length; n++) {
    const mine = end(dir, n);
    // (another folder ends the same way only if it is as deep at least)
    if (others.every((o) => o.length < n || end(o, n) !== mine)) return n === dir.length ? mine : `…/${mine}`;
  }
  return dir.join("/");
}

/** Where a tab dragged along the strip lands: its place among the other
 * tabs, given their centres in their order and the dragged tab's centre
 * (the number of tabs whose centre it has passed). */
export function placeAmong(centres: readonly number[], at: number): number {
  let i = 0;
  while (i < centres.length && centres[i]! < at) i++;
  return i;
}
