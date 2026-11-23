// The text styled: CodeMirror shows the spans the core found in the text
// (spans.ts; DESIGN, "The text styled"), so the editor's styling is the
// reader's that makes the preview: one parser, no grammar of the editor's
// own.
//
// The spans are of a version of the text; the editor's text may be ahead
// of it (typing the core has not read yet, or has not answered). So the
// spans are kept with what changed since, and each place is moved through
// those changes when it is shown: what was typed in emphasis is in it at
// once, and the core's answer, a moment later, says what the typing made.
// Only the spans of the lines on screen are made into decorations.

import { type ChangeDesc, type Extension, type Range, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, type EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";

import type { Style } from "./protocol";
import { type SpanTable, spansIn } from "./spans";

interface Styled {
  table: SpanTable;
  /** What turned the text the spans are of into the editor's. */
  since: ChangeDesc;
}

const setStyled = StateEffect.define<Styled>();

const styled = StateField.define<Styled | null>({
  create: () => null,
  update(value, tr) {
    for (const e of tr.effects) if (e.is(setStyled)) return e.value;
    if (value === null || !tr.docChanged) return value;
    return { table: value.table, since: value.since.composeDesc(tr.changes.desc) };
  },
});

/** Shows `table`, the spans of a text that `since` turned into the
 * editor's. */
export function showSpans(view: EditorView, table: SpanTable, since: ChangeDesc): void {
  if (since.newLength !== view.state.doc.length) return;
  view.dispatch({ effects: setStyled.of({ table, since }) });
}

/** The decorations of the lines on screen (and those CodeMirror draws
 * around them). */
function decorate(view: EditorView, marks: readonly (Decoration | null)[], lines: readonly (Decoration | null)[]): DecorationSet {
  const s = view.state.field(styled);
  if (s === null) return Decoration.none;
  const doc = view.state.doc;
  const { from, to } = view.viewport;
  // the lines on screen, in the text the spans are of
  const back = s.since.invertedDesc;
  const before = (pos: number) => Math.min(pos, s.since.length);
  const out: Range<Decoration>[] = [];
  for (const i of spansIn(s.table, back.mapPos(from, -1), back.mapPos(to, 1))) {
    // what is typed at a span's edge is outside it
    const start = s.since.mapPos(before(s.table.start[i]!), 1);
    const end = s.since.mapPos(before(s.table.end[i]!), -1);
    const style = s.table.style[i]!;
    const mark = marks[style];
    if (mark != null && end > start) out.push(mark.range(start, end));
    const line = lines[style];
    if (line == null || end < start) continue;
    // each line the span has a part of (a span that ends where a line
    // starts has none of that line)
    const last = Math.min(end, to);
    let l = doc.lineAt(Math.max(start, from));
    for (;;) {
      out.push(line.range(l.from));
      if (l.to + 1 >= last || l.number >= doc.lines) break;
      l = doc.line(l.number + 1);
    }
  }
  return Decoration.set(out, true);
}

/** The extension: shows what `showSpans` gives, in the core's `styles`
 * (`hello`): a style named `emphasis` is the class `ps-emphasis`, on the
 * span's characters or, for a style of lines, on each of its lines; every
 * marker has the class `ps-marker` too. */
export function styling(styles: readonly Style[]): Extension {
  const marks = styles.map((s) =>
    s.shape === "line" ? null : Decoration.mark({ class: s.shape === "marker" ? `ps-marker ps-${s.name}` : `ps-${s.name}` }),
  );
  const lines = styles.map((s) => (s.shape === "line" ? Decoration.line({ class: `ps-${s.name}` }) : null));
  const plugin = ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      constructor(view: EditorView) {
        this.decorations = decorate(view, marks, lines);
      }
      update(u: ViewUpdate): void {
        if (u.docChanged || u.viewportChanged || u.startState.field(styled) !== u.state.field(styled)) {
          this.decorations = decorate(u.view, marks, lines);
        }
      }
    },
    { decorations: (p) => p.decorations },
  );
  return [styled, plugin];
}
