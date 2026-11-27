// A grid table's cell on a line, and what typing in it does to keep its
// borders where they are (DESIGN, "Tables in the text"): plain functions,
// tested by Node (ui/tests/tables.test.mjs).
//
// Only erasable TypeScript, so that Node can run the tests on this file as
// it is.

/** A cell's inside on a line: from just after its left side (`left`) to
 * its right side (`right`, the place of that side's character). */
export interface Sides {
  left: number;
  right: number;
}

/** The sides of the cell at `pos` of a line, given the line's separators
 * (`|`, and runs of a border's `+`, `-`, `=`, `:`), each `[from, to)`, in
 * order: the end of the last one at or before `pos` and the start of the
 * first one at or after it. Null outside a cell (in a border, or past the
 * table's sides). */
export function sidesAt(separators: readonly (readonly [number, number])[], pos: number): Sides | null {
  let left: number | null = null;
  let right: number | null = null;
  for (const [a, b] of separators) {
    if (a < pos && pos < b) return null;
    if (b <= pos) left = b;
    else if (a >= pos && right === null) right = a;
  }
  return left === null || right === null ? null : { left, right };
}

/** A change of the text, in its places before the change. */
export interface Change {
  from: number;
  to?: number;
  insert?: string;
}

/** Printable ASCII: a column a character, as pandadown measures it. */
const ASCII = /^[\x20-\x7e]*$/;

/** What keeps a cell's right side in place when `from`..`to` of its line
 * (`deleted`) becomes `insert`: the padding before the side given back,
 * or taken up while there is room (a space always left); `[]` when the
 * width does not change; null when it cannot be done here (no room, a
 * character that is not printable ASCII, whose width the core measures,
 * a line break, or a change at the side or the space just inside it),
 * and the core must write the table again. `before` is the text from
 * `to` to the right side. */
export function keepSides(sides: Sides, from: number, to: number, deleted: string, insert: string, before: string): Change[] | null {
  if (from < sides.left + 1 || to > sides.right) return null;
  if (!ASCII.test(deleted) || !ASCII.test(insert)) return null;
  const delta = insert.length - deleted.length;
  if (delta === 0) return [];
  if (delta < 0) return [{ from: sides.right, insert: " ".repeat(-delta) }];
  const spaces = / *$/.exec(before)![0].length;
  if (spaces < delta + 1) return null;
  return [{ from: sides.right - delta, to: sides.right }];
}
