// Finding a file by what one types: the sidebar's filter keeps the paths
// that contain every word typed; the quick-open ranks the paths that hold
// the typed characters in order (as VS Code's and Obsidian's do). Both are
// plain loops: a few thousand paths take well under a millisecond.

/** The paths that contain every word of `query`, ignoring case, in their
 * order. */
export function filterPaths(paths: readonly string[], query: string): string[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [...paths];
  return paths.filter((p) => {
    const l = p.toLowerCase();
    return words.every((w) => l.includes(w));
  });
}

/** The paths that hold the characters of `query` in order (spaces
 * ignored), best first: matches in the file's name, at the start of a
 * word, and in a run score higher; shorter paths break ties. */
export function rankPaths(paths: readonly string[], query: string, limit: number): string[] {
  const q = query.toLowerCase().replace(/\s+/g, "");
  if (q === "") return paths.slice(0, limit);
  const scored: { path: string; score: number }[] = [];
  for (const path of paths) {
    const score = fuzzyScore(path, q);
    if (score !== null) scored.push({ path, score });
  }
  scored.sort((a, b) => b.score - a.score || a.path.length - b.path.length || (a.path < b.path ? -1 : 1));
  return scored.slice(0, limit).map((s) => s.path);
}

/** The score of `q` (lower case, no spaces) in `path`, or null when its
 * characters are not all there in order. Greedy, from the end of the
 * path, so that a match in the file's name is preferred. */
function fuzzyScore(path: string, q: string): number | null {
  const l = path.toLowerCase();
  const nameStart = l.lastIndexOf("/") + 1;
  let score = 0;
  let j = q.length - 1;
  let previous = -2;
  for (let i = l.length - 1; i >= 0 && j >= 0; i--) {
    if (l[i] !== q[j]) continue;
    score += 1;
    if (i >= nameStart) score += 2;
    if (i === 0 || /[\s/_.\-]/.test(l[i - 1]!)) score += 3;
    if (previous === i + 1) score += 4;
    previous = i;
    j--;
  }
  return j < 0 ? score : null;
}
