// A note's changes since the last commit, beside its text (DESIGN, "Git in
// Panda", "Reading a repository"), as VS Code's editor marks them (its "dirty
// diff" decorations): a bar beside lines added and beside lines changed, a
// mark between two lines where lines were removed; the colours its
// `editorGutter.*`. Against the text as it is typed, not as saved: the
// core sends the note's text in the last commit (`git-base`), and each
// change of the text moves the changed parts through it, comparing again
// only what the change touched (@codemirror/merge's chunks).
//
// **No gutter of its own: the marks take no room.** They are drawn in a
// layer, in the left margin every line of the text already has
// (`--pad-left`, 12 to 20 px; in the text view right after the line
// numbers' border, as VS Code puts them beside its numbers), so the text
// never moves when they come or go. The layer is in the editor only
// while git is read for the note (`GitBase` not null): a person who does
// not use git has the editor's DOM unchanged.

import { Chunk } from "@codemirror/merge";
import { type ChangeDesc, Compartment, type EditorState, type Extension, RangeSet, RangeSetBuilder, RangeValue, StateEffect, StateField, Text } from "@codemirror/state";
import { type EditorView, layer, type LayerMarker, RectangleMarker } from "@codemirror/view";

import { D_MAX, lineDiff } from "./linediff";

/** Line by line, as git and VS Code compare (linediff.ts): whole lines
 * added, changed or removed. Measured (scripts/gutter-measure.mjs): the
 * whole comparison, once when the note opens or its last commit changes,
 * and a key after it, in DESIGN's table. */
const DIFF = { override: lineDiff };

class Mark extends RangeValue {
  constructor(readonly kind: "added" | "changed" | "removed") {
    super();
  }
  override eq(other: RangeValue): boolean {
    return other instanceof Mark && other.kind === this.kind;
  }
}
const ADDED = new Mark("added");
const CHANGED = new Mark("changed");
const REMOVED = new Mark("removed");

interface Compared {
  /** The text in the last commit; null: nothing to compare with (no
   * repository, the note not committed, git not read). */
  base: Text | null;
  chunks: readonly Chunk[];
  marks: RangeSet<Mark>;
}

/** What git says of a note: `null`, git not read for it (no repository,
 * restricted, a notebook, ...): nothing of git in the editor; else its
 * text in the last commit, `text` null when it is not there (new, or too
 * large to compare). */
export type GitBase = { text: string | null } | null;

const setBase = StateEffect.define<string | null>();

/** The text as the editor holds it: the core's lines, no byte order mark,
 * every line ending a `\n`. */
function asText(s: string): Text {
  const t = s.startsWith("\uFEFF") ? s.slice(1) : s;
  return Text.of(t.split(/\r\n?|\n/));
}

function marksOf(state: EditorState, chunks: readonly Chunk[]): RangeSet<Mark> {
  const b = new RangeSetBuilder<Mark>();
  const doc = state.doc;
  // (one mark a line: two parts that meet on a line, the first's)
  let last = -1;
  const add = (from: number, mark: Mark) => {
    if (from <= last) return;
    b.add(from, from, mark);
    last = from;
  };
  for (const c of chunks) {
    if (c.fromB === c.toB) {
      // removed lines: a mark on the line after them (VS Code's triangle)
      add(doc.lineAt(Math.min(c.fromB, doc.length)).from, REMOVED);
      continue;
    }
    const mark = c.fromA === c.toA ? ADDED : CHANGED;
    const end = doc.lineAt(Math.min(c.endB, doc.length)).number;
    for (let n = doc.lineAt(c.fromB).number; n <= end; n++) add(doc.line(n).from, mark);
  }
  return b.finish();
}

/** A part's end through a change (its end may be one past the text's). */
function follow(changes: ChangeDesc, pos: number, assoc: -1 | 1): number {
  const over = Math.max(0, pos - changes.length);
  return changes.mapPos(pos - over, assoc) + over;
}

/** Whether the comparison gave up (linediff.ts's `D_MAX`): one part of
 * more lines than that on both sides. */
function rewritten(base: Text, doc: Text, chunks: readonly Chunk[]): boolean {
  if (chunks.length !== 1) return false;
  const c = chunks[0]!;
  const lines = (t: Text, from: number, to: number) => t.lineAt(Math.min(to, t.length)).number - t.lineAt(Math.min(from, t.length)).number;
  return lines(base, c.fromA, c.toA) > D_MAX && lines(doc, c.fromB, c.toB) > D_MAX;
}

const compared = StateField.define<Compared>({
  create: () => ({ base: null, chunks: [], marks: RangeSet.empty }),
  update(value, tr) {
    let next = value;
    for (const e of tr.effects) {
      if (!e.is(setBase)) continue;
      const base = e.value === null ? null : asText(e.value);
      const chunks = base === null ? [] : Chunk.build(base, tr.state.doc, DIFF);
      next = { base, chunks, marks: marksOf(tr.state, chunks) };
    }
    if (next === value && tr.docChanged && value.base !== null) {
      const chunks = rewritten(value.base, tr.startState.doc, value.chunks)
        ? // (a note rewritten, past what is compared line by line: its one
          // part follows the typing, not compared again at each key)
          value.chunks.map((c) => new Chunk(c.changes, c.fromA, c.toA, follow(tr.changes, c.fromB, -1), follow(tr.changes, c.toB, 1)))
        : Chunk.updateB(value.chunks, value.base, tr.state.doc, tr.changes, DIFF);
      next = { base: value.base, chunks, marks: marksOf(tr.state, chunks) };
    }
    return next;
  },
});

/** Where a mark is drawn: this far into the line's left margin, and as
 * wide (the wedge of lines removed is square). */
const INSET = 2;
const BAR = 3;
const WEDGE = 6;

/** The marks of the lines on screen, in the line's left margin. */
function marksOnScreen(view: EditorView): readonly LayerMarker[] {
  const { marks } = view.state.field(compared);
  if (marks.size === 0) return [];
  // (positions relative to the scroller's content, as CodeMirror's own
  // layers place theirs: the selection's)
  const scroller = view.scrollDOM.getBoundingClientRect();
  const baseLeft = scroller.left - view.scrollDOM.scrollLeft * view.scaleX;
  const baseTop = scroller.top - view.scrollDOM.scrollTop * view.scaleY;
  const left = (view.contentDOM.getBoundingClientRect().left - baseLeft) / view.scaleX + INSET;
  const top = (view.documentTop - baseTop) / view.scaleY;
  const out: LayerMarker[] = [];
  let last = -1;
  for (const r of view.visibleRanges) {
    marks.between(r.from, r.to, (from, _to, m) => {
      if (from <= last) return;
      last = from;
      const block = view.lineBlockAt(from);
      out.push(
        m.kind === "removed"
          ? new RectangleMarker("cm-git-removed", left, top + block.top, WEDGE, WEDGE)
          : new RectangleMarker(`cm-git-${m.kind}`, left, top + block.top, BAR, block.height),
      );
    });
  }
  return out;
}

const marksLayer = layer({
  above: true,
  class: "cm-git-marks",
  markers: marksOnScreen,
  update: (u) => u.docChanged || u.viewportChanged || u.geometryChanged || u.startState.field(compared) !== u.state.field(compared),
});

/** The layer is there only while git is read for the note. */
const shown = new Compartment();

/** A note's changes since the last commit, beside its text: in the
 * editor's extensions (no DOM until `gitBaseEffects` gives a base). */
export const gitGutter: Extension = [compared, shown.of([])];

/** The effects that give the editor `base`. */
export function gitBaseEffects(base: GitBase): StateEffect<unknown>[] {
  return [setBase.of(base?.text ?? null), shown.reconfigure(base === null ? [] : marksLayer)];
}

/** How many parts of the text differ from the last commit (for tests and
 * the measurement). */
export function changedParts(state: EditorState): number {
  return state.field(compared, false)?.chunks.length ?? 0;
}
