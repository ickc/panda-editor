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
//
// Markup hidden in place (DESIGN's section of that name; a switch): away
// from the cursor, the markers that only delimit are not drawn (`**`, a
// code span's backticks, a link's brackets and destination, a heading's
// `#`s: `hiddenIn` in spans.ts has the rules). The text is never changed,
// and what the cursor is at is shown as typed.
//
// Drawn in place (DESIGN's section of that name; the same switch): a
// bullet, a task's box, a rule, a formula and an image are drawn as what
// they mean (`drawnIn` in spans.ts has the rules, drawing.ts the
// drawings). What takes whole lines (a display formula, an image) is the
// state's to give, for the whole text; the rest is given for the lines
// on screen.

import {
  type ChangeDesc,
  type EditorState,
  type Extension,
  Facet,
  type Range,
  StateEffect,
  StateField,
  type Transaction,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  showTooltip,
  type Tooltip,
  type TooltipView,
  ViewPlugin,
  type ViewUpdate,
} from "@codemirror/view";

import {
  type Drawing,
  drawBlock,
  drawInline,
  drawLive,
  type Formula,
  formulasOf,
  imageBase,
  liveMath,
  math,
  wholeLines,
} from "./drawing";
import type { Style } from "./protocol";
import { definitionsByLabel, drawnIn, drawnOf, halfTypedUnderline, heldHeadings, hiddenIn, normalLabel, type SpanTable, spansIn, spansNamed } from "./spans";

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
export function showSpans(view: EditorView, table: SpanTable, since: ChangeDesc, also: readonly StateEffect<unknown>[] = []): void {
  if (since.newLength !== view.state.doc.length) return;
  view.dispatch({ effects: [setStyled.of({ table, since }), ...also] });
}

/** The names of the core's styles (`styling` gives them), for what reads
 * the spans outside this module. */
const styleNames = Facet.define<readonly string[], readonly string[]>({ combine: (values) => values[0] ?? [] });

/** The spans of an editor's text, for a command that asks the reader what
 * something is (commands.ts): places are the editor's. */
export interface Syntax {
  table: SpanTable;
  names: readonly string[];
  /** A span's start and end in the editor's text. */
  startOf(pos: number): number;
  endOf(pos: number): number;
  /** The editor's places in the text the spans are of. */
  back: ChangeDesc;
  /** Whether `from`..`to` is as the reader saw it (nothing typed there
   * since the spans' version). */
  current(from: number, to: number): boolean;
}

/** The spans the editor shows now (a new table whenever the core's
 * answer is shown). */
export function spansOf(state: EditorState): SpanTable | null {
  return state.field(styled, false)?.table ?? null;
}

export function syntaxOf(state: EditorState): Syntax | null {
  const s = state.field(styled, false);
  if (s == null) return null;
  const p = placesOf(s);
  return {
    table: s.table,
    names: state.facet(styleNames),
    startOf: p.startOf,
    endOf: p.endOf,
    back: p.back,
    current: (from, to) => s.since.touchesRange(p.back.mapPos(from, -1), p.back.mapPos(to, 1)) === false,
  };
}

/** Up and down stepping into what is drawn in the place of whole lines
 * (`styling` gives it; the cursor's commands ask it first). */
const stepper = Facet.define<(view: EditorView, forward: boolean) => boolean>();

export function stepIntoDrawing(view: EditorView, forward: boolean): boolean {
  return view.state.facet(stepper).some((step) => step(view, forward));
}

/** Whether markup is hidden away from the cursor (a facet, so that the
 * switch reconfigures it). */
export const hideMarkup = Facet.define<boolean, boolean>({ combine: (values) => values.some((v) => v) });

/** Whether the editor has the focus, for what the state gives (a view
 * knows by itself): without it nothing is "at the cursor". */
const setFocused = StateEffect.define<boolean>();
const focused = StateField.define<boolean>({
  create: () => false,
  update(value, tr) {
    for (const e of tr.effects) if (e.is(setFocused)) return e.value;
    return value;
  },
});

/** The formulas' renderer arrived (drawing.ts): what was drawn without
 * it is drawn again. */
const mathReady = StateEffect.define<null>();

const hidden = Decoration.replace({});

/** The spans' places in the editor's text, and the editor's in theirs. */
function placesOf(s: Styled) {
  const before = (pos: number) => Math.min(pos, s.since.length);
  return {
    // what is typed at a span's edge is outside it
    startOf: (pos: number) => s.since.mapPos(before(pos), 1),
    endOf: (pos: number) => s.since.mapPos(before(pos), -1),
    back: s.since.invertedDesc,
  };
}

/** Whether what a transaction did can change what is hidden or drawn. */
function touches(tr: Transaction): boolean {
  return (
    tr.docChanged ||
    tr.selection !== undefined ||
    tr.reconfigured ||
    tr.effects.some((e) => e.is(setStyled) || e.is(setFocused) || e.is(mathReady))
  );
}

/** The core's styles whose text is not words, which the system's
 * spelling checker is told to leave alone (DESIGN, "Spelling"): code,
 * formulas, addresses and labels, the header of metadata, raw HTML and
 * TeX, attributes, citation keys, a TaskPaper tag. */
export const NOT_SPELLED: ReadonlySet<string> = new Set([
  "code-block",
  "raw-block",
  "html-block",
  "metadata",
  "info-string",
  "code",
  "link-destination",
  "link-label",
  "autolink",
  "wikilink",
  "inline-math",
  "display-math",
  "raw-html",
  "html-comment",
  "raw-tex",
  "raw-inline",
  "citation-key",
  "footnote-reference",
  "emoji",
  "attributes",
  "footnote-marker",
  "link-definition-marker",
  "html-tag",
  "entity",
  "tp-tag",
]);

/** What `styling` makes of the core's styles. */
interface Looks {
  names: readonly string[];
  marks: readonly (Decoration | null)[];
  lines: readonly (Decoration | null)[];
}

/** The extension: shows what `showSpans` gives, in the core's `styles`
 * (`hello`): a style named `emphasis` is the class `ps-emphasis`, on the
 * span's characters or, for a style of lines, on each of its lines; every
 * marker has the class `ps-marker` too. `drawn` false (a note shown as
 * text: DESIGN, "Kinds and views"): the spans are kept for the commands
 * that ask what is at the cursor (a list going on at Enter), and nothing
 * of them is drawn. */
export function styling(styles: readonly Style[], drawn = true): Extension {
  // (the same fields in both: their values stay through the switch)
  const kept = [
    styled,
    focused,
    EditorView.focusChangeEffect.of((_, focusing) => setFocused.of(focusing)),
    styleNames.of(styles.map((s) => s.name)),
  ];
  if (!drawn) return kept;
  // (what is not words is not checked for spelling: `spellcheck="false"`
  // on it, inside the text's `spellcheck`, DESIGN, "Spelling")
  const words = (name: string) => (NOT_SPELLED.has(name) ? { attributes: { spellcheck: "false" } } : {});
  const marks = styles.map((s) =>
    s.shape === "line" ? null : Decoration.mark({ class: s.shape === "marker" ? `ps-marker ps-${s.name}` : `ps-${s.name}`, ...words(s.name) }),
  );
  const lines = styles.map((s) => (s.shape === "line" ? Decoration.line({ class: `ps-${s.name}`, ...words(s.name) }) : null));
  const names = styles.map((s) => s.name);
  const looks: Looks = { names, marks, lines };

  /** What drawing needs of a state (made once for each). */
  const drawings = new WeakMap<EditorState, Drawing>();
  const drawingOf = (state: EditorState, s: Styled): Drawing => {
    let x = drawings.get(state);
    if (x === undefined) {
      const p = placesOf(s);
      const read = (from: number, to: number) => state.doc.sliceString(p.startOf(from), p.endOf(to));
      // (made when an image by reference is met, once for a state)
      let defined: Map<string, readonly [number, number]> | undefined;
      x = {
        definedAt: ([from, to]) =>
          (defined ??= definitionsByLabel(s.table, names, read)).get(normalLabel(read(from, to))),
        doc: state.doc,
        startOf: p.startOf,
        endOf: p.endOf,
        formulas: formulasOf(state.doc, s.table, names, p),
        base: state.facet(imageBase),
      };
      drawings.set(state, x);
    }
    return x;
  };

  /** The formula the cursor is in (touching counts), which is drawn as
   * it is typed: `whole` when it is on lines of its own (drawn under
   * them; one in a line of text has a tooltip). TeX being typed often
   * stops being a formula for a moment (the reader wants its braces
   * closed): the formula is then `held`, while the cursor stays between
   * its delimiters, so that its drawing does not come and go. */
  interface AtCursor {
    f: Formula;
    whole: boolean;
  }
  const formulaAt = (state: EditorState, s: Styled): Formula | null => {
    const head = state.selection.main.head;
    const { back } = placesOf(s);
    const reaching = spansIn(s.table, Math.max(0, back.mapPos(head, -1) - 1), back.mapPos(head, 1));
    for (const i of reaching.reverse()) {
      const d = drawnOf(s.table, names, i);
      if (d === null || d.kind !== "math") continue;
      const f = drawingOf(state, s).formulas.get(d.from);
      if (f !== undefined && head >= f.from && head <= f.to) return f;
    }
    return null;
  };
  const atCursor = StateField.define<AtCursor | null>({
    create: () => null,
    update(value, tr) {
      if (!touches(tr)) return value;
      const state = tr.state;
      const s = state.field(styled);
      if (s === null || !state.facet(hideMarkup) || !state.field(focused)) return null;
      const whole = (f: Formula) => f.display && wholeLines(state.doc, f.from, f.to) !== null;
      const now = formulaAt(state, s);
      if (now !== null) return { f: now, whole: whole(now) };
      if (value === null) return null;
      // held: the same stretch of the text, its delimiters still there
      const was = value.f;
      const from = tr.changes.mapPos(was.from, 1);
      const to = tr.changes.mapPos(was.to, -1);
      const head = state.selection.main.head;
      const [a, b] = [from + was.open.length, to - was.close.length];
      if (a > b || head < from || head > to) return null;
      if (state.doc.sliceString(from, a) !== was.open || state.doc.sliceString(b, to) !== was.close) return null;
      const f = { ...was, from, to, source: state.doc.sliceString(from, to), tex: state.doc.sliceString(a, b) };
      return { f, whole: whole(f) };
    },
  });

  /** What takes whole lines: a display formula on lines of its own and an
   * image alone on its line, drawn in their place away from the cursor;
   * at the cursor, the formula is drawn under its source. */
  const blocksOf = (state: EditorState): DecorationSet => {
    const s = state.field(styled);
    if (s === null || !state.facet(hideMarkup)) return Decoration.none;
    const candidates = spansNamed(s.table, names, ["display-math", "image"]);
    const typed = state.field(atCursor);
    const live = typed !== null && typed.whole ? typed.f : null;
    if (candidates.length === 0 && live === null) return Decoration.none;
    try {
      const x = drawingOf(state, s);
      const cursors = state.field(focused) ? state.selection.ranges : [];
      const near = (a: number, b: number) => cursors.some((r) => r.from <= b && r.to >= a);
      const out: Range<Decoration>[] = [];
      let end = -1;
      for (const i of candidates) {
        const d = drawnOf(s.table, names, i);
        const b = d === null ? null : drawBlock(d, x, near);
        // (never two on one line)
        if (b === null || b.range.from <= end) continue;
        // (nor over the formula being typed, should the spans be behind)
        if (live !== null && b.range.from <= live.to && b.to >= live.from) continue;
        out.push(b.range);
        end = b.to;
      }
      if (live !== null) out.push(drawLive(live, state.doc));
      return Decoration.set(out, true);
    } catch (e) {
      // a drawing must never cost the text: as typed, then
      console.error("drawing in place failed", e);
      return Decoration.none;
    }
  };
  const blocks = StateField.define<DecorationSet>({
    create: blocksOf,
    update: (value, tr) => (touches(tr) ? blocksOf(tr.state) : value),
    provide: (f) => EditorView.decorations.from(f),
  });

  /** Up and down step into what is drawn in the place of whole lines (by
   * themselves they step over it, as over one thing): onto its first
   * line from above, its last from below, which shows its markup. */
  const stepInto = (view: EditorView, forward: boolean): boolean => {
    const state = view.state;
    const main = state.selection.main;
    const drawn = state.field(blocks);
    // (several cursors move as CodeMirror moves them: one stepping in
    // would leave the others behind)
    if (!main.empty || drawn.size === 0 || state.selection.ranges.length > 1) return false;
    const line = state.doc.lineAt(main.head);
    // (within a line that wraps, the keys move within it)
    const target = view.moveVertically(main, forward).head;
    if (target >= line.from && target <= line.to && target !== main.head) return false;
    const next = forward ? line.to + 1 : line.from - 1;
    if (next < 0 || next > state.doc.length) return false;
    let edge = -1;
    drawn.between(next, next, (a, b, value) => {
      if (b > a && value.spec.block === true) edge = forward ? a : b;
    });
    if (edge < 0) return false;
    view.dispatch({ selection: { anchor: edge }, scrollIntoView: true, userEvent: "select" });
    return true;
  };

  /** The tooltip of a formula being typed in a line of text. */
  const tipped = (state: EditorState): Formula | null => {
    const typed = state.field(atCursor);
    return typed === null || typed.whole ? null : typed.f;
  };
  // (one function for every tooltip: CodeMirror then keeps the tooltip
  // while its formula is typed, and `update` draws it again)
  const liveTip = (view: EditorView): TooltipView => {
    const live = liveMath();
    live.show(tipped(view.state));
    return { dom: live.dom, update: (u) => live.show(tipped(u.state)) };
  };
  const tip = StateField.define<Tooltip | null>({
    create: () => null,
    update(value, tr) {
      if (!touches(tr)) return value;
      const f = tipped(tr.state);
      if (f === null) return null;
      return value !== null && value.pos === f.from ? value : { pos: f.from, above: false, arrow: false, create: liveTip };
    },
    provide: (f) => showTooltip.from(f),
  });

  /** The decorations of the lines on screen (and those CodeMirror draws
   * around them). */
  const decorate = (view: EditorView): DecorationSet => {
    const state = view.state;
    const s = state.field(styled);
    if (s === null) return Decoration.none;
    const doc = state.doc;
    const { from, to } = view.viewport;
    // the lines on screen, in the text the spans are of
    const { startOf, endOf, back } = placesOf(s);
    const out: Range<Decoration>[] = [];
    const shown = spansIn(s.table, back.mapPos(from, -1), back.mapPos(to, 1));
    // Half-typed text does not restyle its neighbours (the one exception
    // to "the editor shows what the preview shows", DESIGN, "The text
    // styled"): a heading whose underline is a lone `-` or `=` on the
    // cursor's line is drawn as the preview has it once the cursor leaves
    // or text follows, not before.
    const cursorLines = new Set(view.hasFocus ? state.selection.ranges.map((r) => doc.lineAt(r.head).number) : []);
    const held =
      cursorLines.size === 0
        ? new Set<number>()
        : heldHeadings(s.table, names, shown, (n) => cursorLines.has(n), (pos) => doc.lineAt(Math.min(pos, doc.length)), startOf, endOf);
    if (state.facet(hideMarkup)) {
      // The cursor shows what it is at, while the editor has the focus (a
      // text just opened shows no markup: its cursor is nowhere yet).
      const cursors = view.hasFocus ? state.selection.ranges.map((r) => [back.mapPos(r.from, -1), back.mapPos(r.to, 1)] as const) : [];
      const near = (a: number, b: number) => cursors.some(([f, t]) => f <= b && t >= a);
      const replaced: Range<Decoration>[] = [];
      for (const h of hiddenIn(s.table, names, shown, near)) {
        const start = startOf(h.from);
        let end = endOf(h.to);
        const line = doc.lineAt(start);
        if (h.spaces) while (end < line.to && /[ \t]/.test(line.text[end - line.from]!)) end++;
        // (within its line: what hides a line break is not a plugin's to give)
        if (end > start && end <= line.to) replaced.push(hidden.range(start, end));
      }
      try {
        const x = drawingOf(state, s);
        for (const d of drawnIn(s.table, names, shown, near)) {
          const r = drawInline(d, x);
          if (r === null) continue;
          // (a quote's `>` keeps its room: a mark, nothing replaced)
          if (d.kind === "quote") out.push(r);
          else replaced.push(r);
        }
      } catch (e) {
        console.error("drawing in place failed", e);
      }
      // A line that begins with spaces, or with a list's or a quote's
      // markers, wraps under its text, not under its beginning: `--hang`
      // is how wide that beginning is, in characters (drawn.css).
      const leading = new Map<number, [number, number][]>();
      for (const i of shown) {
        const kind = names[s.table.style[i]!];
        if (kind !== "list-marker" && kind !== "task-marker" && kind !== "quote-marker") continue;
        const [a, b] = [startOf(s.table.start[i]!), endOf(s.table.end[i]!)];
        if (b <= a) continue;
        const line = doc.lineAt(a).from;
        leading.set(line, [...(leading.get(line) ?? []), [a, b]]);
      }
      for (let pos = from; pos <= to; ) {
        const line = doc.lineAt(pos);
        pos = line.to + 1;
        let at = line.from;
        for (const [a, b] of (leading.get(line.from) ?? []).sort((x, y) => x[0] - y[0])) {
          if (a < at || !/^ *$/.test(doc.sliceString(at, a))) break;
          at = b;
        }
        const hang = at - line.from + /^ */.exec(line.text.slice(at - line.from, at - line.from + 60))![0].length;
        // (not a line of spaces only, nor a beginning too wide to hang by)
        if (hang > 0 && hang <= 40 && hang < line.length) {
          out.push(Decoration.line({ attributes: { style: `--hang:${hang}ch` } }).range(line.from));
        }
      }
      // none inside another, nor in lines the state draws whole
      const taken: [number, number][] = [];
      state.field(blocks).between(from, to, (a, b) => {
        if (b > a) taken.push([a, b]);
      });
      replaced.sort((a, b) => a.from - b.from || b.to - a.to);
      let end = -1;
      for (const r of replaced) {
        if (r.from < end || taken.some(([a, b]) => r.from >= a && r.to <= b)) continue;
        end = r.to;
        out.push(r);
      }
    }
    for (const i of shown) {
      if (held.has(i)) continue;
      const start = startOf(s.table.start[i]!);
      const end = endOf(s.table.end[i]!);
      const style = s.table.style[i]!;
      const mark = marks[style];
      if (mark != null && end > start) out.push(mark.range(start, end));
      const line = looks.lines[style];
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
  };

  /** Whether a heading may be held, or was: a cursor was or is on a line
   * that could be a half-typed underline. */
  const mayHold = (u: ViewUpdate): boolean =>
    [u.startState, u.state].some((st) => st.selection.ranges.some((r) => halfTypedUnderline(st.doc.lineAt(r.head).text)));

  const plugin = ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      private readonly stop: () => void;
      constructor(view: EditorView) {
        this.decorations = decorate(view);
        this.stop = math.listen(() => view.dispatch({ effects: mathReady.of(null) }));
      }
      update(u: ViewUpdate): void {
        const hiding = u.state.facet(hideMarkup);
        if (
          u.docChanged ||
          u.viewportChanged ||
          u.startState.field(styled) !== u.state.field(styled) ||
          u.startState.facet(hideMarkup) !== hiding ||
          // (a heading held while its underline is half-typed: the cursor
          // leaving the line, or the focus the editor, draws it)
          ((u.selectionSet || u.focusChanged) && mayHold(u)) ||
          // what is hidden or drawn depends on where the cursor is, and
          // on the formulas' renderer
          (hiding &&
            (u.selectionSet ||
              u.focusChanged ||
              u.startState.field(blocks) !== u.state.field(blocks) ||
              u.transactions.some((tr) => tr.effects.some((e) => e.is(mathReady)))))
        ) {
          this.decorations = decorate(u.view);
        }
      }
      destroy(): void {
        this.stop();
      }
    },
    { decorations: (p) => p.decorations },
  );
  return [
    kept,
    atCursor,
    blocks,
    stepper.of(stepInto),
    tip,
    plugin,
    selectedHighlights,
  ];
}

const selected = Decoration.mark({ class: "pd-selected" });

/** The selected stretches of highlighted words, marked:
 * the selection is drawn behind the text, and a highlight's ground
 * is the other ground, which no see-through tint can be; style.css draws
 * the selection over it there. Only where a selection meets a highlight:
 * no other text is split by it. */
function selectedIn(state: EditorState): DecorationSet {
  const ranges = state.selection.ranges.filter((r) => !r.empty);
  const syntax = ranges.length === 0 ? null : syntaxOf(state);
  if (syntax === null) return Decoration.none;
  const out: Range<Decoration>[] = [];
  for (const i of spansNamed(syntax.table, syntax.names, ["highlight"])) {
    const from = syntax.startOf(syntax.table.start[i]!);
    const to = syntax.endOf(syntax.table.end[i]!);
    for (const r of ranges) {
      const a = Math.max(from, r.from);
      const b = Math.min(to, r.to);
      if (a < b) out.push(selected.range(a, b));
    }
  }
  return Decoration.set(out, true);
}

const selectedHighlights = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = selectedIn(view.state);
    }
    update(u: ViewUpdate): void {
      if (u.selectionSet || u.docChanged || u.startState.field(styled) !== u.state.field(styled)) {
        this.decorations = selectedIn(u.state);
      }
    }
  },
  { decorations: (p) => p.decorations },
);
