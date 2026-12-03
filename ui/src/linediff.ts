// What changed between two texts, line by line (DESIGN, "Git in Panda",
// "Reading a repository"): git's way, and VS Code's for its marks beside the
// text, where a line is the same or it is not. @codemirror/merge compares
// characters, which pairs a removed line with the next one when their
// ends are alike ("The third line." taken for "A fifth line."): this is
// its `override`, so its chunks are made of whole lines.
//
// Myers's comparison (1986) on the lines, each line a number, after the
// lines the two have in common at their start and end are set aside.
// Past `D_MAX` differences the rest is one change (a text rewritten):
// the cost stays bounded.

import { Change } from "@codemirror/merge";

/** The most differences compared one by one (measured: 2,000 differences
 * in 100,000 lines take about 0.1 s; scripts/gutter-measure.mjs). */
export const D_MAX = 2000;

/** The lines of `s`, each with its `\n`. */
function linesOf(s: string): string[] {
  const out: string[] = [];
  let at = 0;
  for (;;) {
    const i = s.indexOf("\n", at);
    if (i < 0) break;
    out.push(s.slice(at, i + 1));
    at = i + 1;
  }
  if (at < s.length) out.push(s.slice(at));
  return out;
}

/** The changes from `a` to `b`, whole lines each, in characters. */
export function lineDiff(a: string, b: string): readonly Change[] {
  const la = linesOf(a);
  const lb = linesOf(b);
  // each line a number
  const ids = new Map<string, number>();
  const id = (l: string) => {
    let n = ids.get(l);
    if (n === undefined) {
      n = ids.size;
      ids.set(l, n);
    }
    return n;
  };
  const A = Int32Array.from(la, id);
  const B = Int32Array.from(lb, id);
  // where each line starts, in characters
  const startA = new Float64Array(A.length + 1);
  for (let i = 0; i < la.length; i++) startA[i + 1] = startA[i]! + la[i]!.length;
  const startB = new Float64Array(B.length + 1);
  for (let j = 0; j < lb.length; j++) startB[j + 1] = startB[j]! + lb[j]!.length;

  // the lines in common at the start and the end
  let pre = 0;
  while (pre < A.length && pre < B.length && A[pre] === B[pre]) pre++;
  let suf = 0;
  while (suf < A.length - pre && suf < B.length - pre && A[A.length - 1 - suf] === B[B.length - 1 - suf]) suf++;
  const n = A.length - pre - suf;
  const m = B.length - pre - suf;
  const changes: Change[] = [];
  const change = (i0: number, i1: number, j0: number, j1: number) => {
    if (i0 === i1 && j0 === j1) return;
    changes.push(new Change(startA[pre + i0]!, startA[pre + i1]!, startB[pre + j0]!, startB[pre + j1]!));
  };
  if (n === 0 || m === 0) {
    change(0, n, 0, m);
    return changes;
  }
  const at = (i: number) => A[pre + i]!;
  const bt = (j: number) => B[pre + j]!;

  // forward, keeping each round's furthest points for the way back
  const max = n + m;
  const off = max + 1;
  const v = new Int32Array(2 * max + 3);
  const trace: Int32Array[] = [];
  let end = -1;
  for (let d = 0; d <= Math.min(max, D_MAX); d++) {
    trace.push(v.slice(off - d - 1, off + d + 2));
    for (let k = -d; k <= d; k += 2) {
      let x = k === -d || (k !== d && v[off + k - 1]! < v[off + k + 1]!) ? v[off + k + 1]! : v[off + k - 1]! + 1;
      let y = x - k;
      while (x < n && y < m && at(x) === bt(y)) {
        x++;
        y++;
      }
      v[off + k] = x;
      if (x >= n && y >= m) {
        end = d;
        break;
      }
    }
    if (end >= 0) break;
  }
  if (end < 0) {
    // (too many differences: one change)
    change(0, n, 0, m);
    return changes;
  }

  // back: the lines matched, last first
  const pairs: number[] = [];
  let x = n;
  let y = m;
  for (let d = end; d > 0; d--) {
    const t = trace[d]!;
    const get = (k: number) => t[k + d + 1]!;
    const k = x - y;
    const pk = k === -d || (k !== d && get(k - 1) < get(k + 1)) ? k + 1 : k - 1;
    const px = get(pk);
    const py = px - pk;
    // (the lines in common after that round's one change)
    while (x > px && y > py) {
      x--;
      y--;
      pairs.push(x, y);
    }
    x = px;
    y = py;
  }
  while (x > 0 && y > 0) {
    x--;
    y--;
    pairs.push(x, y);
  }
  // forward again: a change for each gap between matched lines
  let i = 0;
  let j = 0;
  for (let p = pairs.length - 2; p >= 0; p -= 2) {
    const pi = pairs[p]!;
    const pj = pairs[p + 1]!;
    change(i, pi, j, pj);
    i = pi + 1;
    j = pj + 1;
  }
  change(i, n, j, m);
  return changes;
}
