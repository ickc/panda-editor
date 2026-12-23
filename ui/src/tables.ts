// Tables in the text (DESIGN, "Tables in the text"): the helpers in a grid
// table, as org-mode's tables work on their syntax. Typing in a cell keeps
// the table's borders where they are: the padding before the cell's right
// side is given back or taken up, here, in the same transaction, while
// there is room and the characters are printable ASCII (cells.ts); else
// the core writes the table again (the table model's `set_text`, then
// `to_grid`: the core's `table.rs`) and its edit is applied as one
// transaction. Tab, Enter and the table's commands are the core's too.
//
// The helpers act in the grid tables the core's model reads (the span
// `grid-table`), in a cell (between the `|` and `+` separators of its
// line, from the spans); anywhere else typing is plain typing. While the
// core is asked, what is typed and every command of the keys waits, in
// order, and runs after its answer (typing that follows is sent as one).

import { getSyncedVersion } from "./collab";
import { isolateHistory } from "@codemirror/commands";
import {
  Annotation,
  ChangeSet,
  type ChangeSpec,
  EditorState,
  type Extension,
  Facet,
  StateField,
  Transaction,
  type TransactionSpec,
  type Text,
} from "@codemirror/state";
import { EditorView } from "@codemirror/view";

import { keepSides, type Sides, sidesAt } from "./cells";
import { ProtocolError, type TableAnswer, type TableFlags, type TableOp, type TableWindowAsk } from "./protocol";
import { record } from "./record";
import { spansIn } from "./spans";
import { type Syntax, syntaxOf } from "./styling";

/** What the page gives the helpers: the core, and the status line. */
export interface TableHost {
  /** The editor (a transaction's filter has none). */
  view(): EditorView | null;
  /** Asks the core for an operation at `at` of the text at `version`
   * (the table editor's with its flags). */
  ask(version: number, at: number, op: TableOp, flags?: TableFlags): Promise<TableAnswer>;
  /** Resolves when everything typed is confirmed by the core; rejects
   * when that cannot be soon (offline). */
  synced(): Promise<void>;
  /** A sentence for the person (the status line). */
  say(text: string): void;
}

export const tableHost = Facet.define<TableHost, TableHost | null>({ combine: (values) => values[0] ?? null });

/** Marks the transactions that apply the core's edits (not typing to look
 * at again). */
const fromCore = Annotation.define<boolean>();

/** Marks typing in a cell whose borders this page kept in place: the
 * spans' separators move through it exactly. */
const kept = Annotation.define<boolean>();

/** Where a grid table's text changed by other means than typing whose
 * borders this page kept (the core's edits, others' typing, typing as it
 * is): the spans' separators there cannot be moved through it, so typing
 * there is the core's until spans read after it come (the stretch is then
 * current, and dropped). */
interface Unsure {
  from: number;
  to: number;
  /** Written by the core as a grid table (a new table, a pipe table
   * converted): the helpers act there before the spans say so. */
  table: boolean;
}

const unsure = StateField.define<readonly Unsure[]>({
  create: () => [],
  update(value, tr) {
    let out = value;
    if (tr.docChanged) {
      out = value.map((r) => ({ from: tr.changes.mapPos(r.from, -1), to: tr.changes.mapPos(r.to, 1), table: r.table }));
      const syn = syntaxOf(tr.startState);
      const core = tr.annotation(fromCore) === true;
      if (tr.annotation(kept) !== true && syn !== null) {
        const added: Unsure[] = [];
        tr.changes.iterChangedRanges((fromA, toA, fromB, toB) => {
          if (core || spanAt(syn, fromA, "grid-table") !== null || spanAt(syn, toA, "grid-table") !== null) {
            added.push({ from: fromB, to: toB, table: core });
          }
        });
        if (added.length > 0) out = [...out, ...added];
      }
    }
    if (out.length === 0) return out;
    // (spans read after a change: it is current, and the stretch goes)
    const syn = syntaxOf(tr.state);
    if (syn === null) return out;
    const left = out.filter((r) => {
      const a = tr.state.doc.lineAt(Math.min(r.from, tr.state.doc.length)).from;
      const b = tr.state.doc.lineAt(Math.min(r.to, tr.state.doc.length)).to;
      return !syn.current(a, b);
    });
    return left.length === out.length ? out : left;
  },
});

/** Whether `pos` is in a grid table: the spans say so, or the core wrote
 * one there since they were read. */
function inGrid(state: EditorState, syn: Syntax, pos: number): boolean {
  if (spanAt(syn, pos, "grid-table") !== null) return true;
  return state.field(unsure, false)?.some((r) => r.table && r.from <= pos && pos <= r.to) ?? false;
}

/** Whether the spans' separators on the lines of `from`..`to` can be
 * trusted (nothing but kept typing changed them since they were read). */
function sure(state: EditorState, from: number, to: number): boolean {
  const a = state.doc.lineAt(from).from;
  const b = state.doc.lineAt(to).to;
  return !state.field(unsure, false)?.some((r) => r.from <= b && r.to >= a);
}

/** What waits for the core's answer, in order: typing (its change, as
 * places from the cursor then) and the keys' commands. */
type Waiting =
  | { kind: "typed"; from: number; to: number; insert: string; userEvent: string }
  | { kind: "run"; run: (view: EditorView) => boolean };

/** A request in flight: what waits for it, and what changed the text since
 * it was sent (others' typing, from the core). */
interface Pending {
  since: ChangeSet;
  waiting: Waiting[];
}

const pending = new WeakMap<EditorView, Pending>();

/** The span of a style that holds `pos`, in the editor's text: its ends
 * too (the cursor at the end of a table's last line is in it). */
function spanAt(syn: Syntax, pos: number, name: string): { from: number; to: number } | null {
  // (`spansIn` gives, of the spans that start before its `from`, those
  // that end after it: asked from one place earlier, a span that ends at
  // `pos` is among them, and the check below keeps it)
  const at = syn.back.mapPos(pos, -1);
  for (const i of spansIn(syn.table, Math.max(0, at - 1), syn.back.mapPos(pos, 1))) {
    if (syn.names[syn.table.style[i]!] !== name) continue;
    const from = syn.startOf(syn.table.start[i]!);
    const to = syn.endOf(syn.table.end[i]!);
    if (from <= pos && pos <= to) return { from, to };
  }
  return null;
}

/** The sides of the cell at `pos` on its line (in a grid table): from the
 * spans of the line's separators, moved through what was typed since. */
function sidesOf(state: EditorState, syn: Syntax, pos: number): Sides | null {
  const line = state.doc.lineAt(pos);
  const seps: [number, number][] = [];
  for (const i of spansIn(syn.table, syn.back.mapPos(line.from, -1), syn.back.mapPos(line.to, 1))) {
    const name = syn.names[syn.table.style[i]!];
    if (name !== "table-pipe" && name !== "table-border") continue;
    const a = syn.startOf(syn.table.start[i]!);
    const b = syn.endOf(syn.table.end[i]!);
    if (a >= line.from && b <= line.to && a < b) seps.push([a, b]);
  }
  const sides = sidesAt(seps, pos);
  if (sides === null) return null;
  // (the separators' characters are where the spans say they are)
  const at = (p: number) => state.sliceDoc(p, p + 1);
  if (!/[|+]/.test(at(sides.left - 1)) || !/[|+]/.test(at(sides.right))) return null;
  return sides;
}

/** Whether the cursor (one) is in a grid table that the core's model
 * reads, where the helpers act. */
export function inGridTable(state: EditorState): boolean {
  const syn = syntaxOf(state);
  if (syn === null || state.selection.ranges.length > 1) return false;
  return inGrid(state, syn, state.selection.main.head);
}

/** Whether there are several cursors and one of them is in a grid table
 * that the core's model reads: the helpers act at one cursor, so the
 * table's commands, and typing that reaches such a table, are refused
 * then (DESIGN, "Several cursors"). */
export function severalInGrid(state: EditorState): boolean {
  const syn = syntaxOf(state);
  if (syn === null || state.selection.ranges.length < 2) return false;
  return state.selection.ranges.some((r) => inGrid(state, syn, r.from) || inGrid(state, syn, r.to));
}

/** What is said when several cursors reach a grid table. */
export const SEVERAL_IN_GRID = "In a grid table, the table’s keys and typing act at one cursor: Escape makes one.";

/** Says `text` after the transaction being filtered (no update during one). */
function sayLater(state: EditorState, text: string): void {
  const host = state.facet(tableHost);
  if (host !== null) queueMicrotask(() => host.say(text));
}

/** A command of the keys: run now, or after the core's answer while the
 * helpers wait for one (so that keys act in the order they were pressed). */
export function inTurn(view: EditorView, run: (view: EditorView) => boolean): boolean {
  const p = pending.get(view);
  if (p === undefined) return run(view);
  p.waiting.push({ kind: "run", run });
  return true;
}

/** The place `c` of the text after `edit` (made of the text `since`
 * turned into the editor's) in the editor's text after the edit: moved
 * through `since`, where `since` does not touch the edit. */
function rebased(c: number, edit: { from: number; to: number; insert: string }, since: ChangeSet): number {
  const len = edit.insert.length;
  const from = since.mapPos(edit.from, -1);
  if (c < edit.from) return since.mapPos(c, -1);
  if (c <= edit.from + len) return from + (c - edit.from);
  const before = c - len + (edit.to - edit.from);
  const to = since.mapPos(edit.to, 1);
  return since.mapPos(before, 1) - to + from + len;
}

/** How an operation is asked of the core and its edit applied. */
export interface AskOptions {
  /** The table editor's (a cell named, a pipe table kept, the table read
   * after). */
  flags?: TableFlags;
  /** The user's event the edit is applied as: typing groups in undo as
   * typing does; null, the edit is one step of undo of its own. */
  typing?: string | null;
  /** With `typing`: a new step of undo begins with this edit. */
  isolate?: boolean;
  /** The change that waited for this, made as typed when the core cannot
   * be reached (so that nothing is lost). */
  typed?: { from: number; to: number; insert: string } | null;
  /** Said when the core cannot be reached and nothing waited. */
  offline?: string;
  /** Whether the edit is to be applied, now that the core answered: the
   * one place where a question could be asked first (the table editor's
   * conversion of a pipe table that changes what a cell means). */
  accept?: (a: TableAnswer) => boolean;
}

/** What came of asking: the answer (its edit applied; `moved` when the
 * text changed meanwhile by other means, so that the answer's table is no
 * longer the text's), a refusal (said), the core out of reach (said), or
 * nothing (the note closed, or the edit not accepted). */
export type Asked = { answer: TableAnswer; moved: boolean } | "refused" | "offline" | null;

/** Asks the core and applies its edit: one transaction, one step of undo
 * (as typing, `typing` being its event, which undo groups as it groups
 * typing). Others' typing that came meanwhile is moved through; if it
 * touched the table's edit, the core is asked again. A change that waited
 * for this (`typed`) is made as typed when the core cannot be reached, so
 * that nothing is lost. */
export async function ask(view: EditorView, at: number, op: TableOp, o: AskOptions = {}): Promise<Asked> {
  const host = view.state.facet(tableHost);
  if (host === null) return null;
  const typing = o.typing ?? null;
  const typed = o.typed ?? null;
  const p: Pending = { since: ChangeSet.empty(view.state.doc.length), waiting: [] };
  pending.set(view, p);
  // (what `typed` is made of: the text when it was typed)
  const asked = ChangeSet.empty(view.state.doc.length);
  let sinceTyped = asked;
  try {
    for (let attempt = 0; ; attempt++) {
      await host.synced();
      sinceTyped = sinceTyped.compose(p.since);
      p.since = ChangeSet.empty(view.state.doc.length);
      const version = getSyncedVersion(view.state);
      const now = (n: number) => sinceTyped.mapPos(n);
      let a: TableAnswer;
      let req = op;
      if (op.do === "replace") req = { ...op, from: now(op.from), to: now(op.to) };
      try {
        a = await host.ask(version, now(at), req, o.flags);
      } catch (e) {
        if (e instanceof ProtocolError && e.code === "bad-version" && attempt < 3) {
          // (others' typing on its way to this page)
          await new Promise((r) => setTimeout(r, 30 * (attempt + 1)));
          continue;
        }
        if (e instanceof ProtocolError && (e.code === "table" || e.code === "table-too-large")) {
          record("refused", { mode: "table", op: req.do });
          host.say(e.message);
          return "refused";
        }
        throw e;
      }
      const since = p.since;
      const edit = a.edit;
      if (edit !== undefined && !since.empty && since.touchesRange(edit.from, edit.to)) {
        if (attempt < 3) continue;
        record("refused", { mode: "table", op: req.do, why: "changed meanwhile" });
        host.say("The table changed while it was being written: nothing was done.");
        return "refused";
      }
      // (the note was closed meanwhile)
      if (!view.dom.isConnected || (a.cursor === null && edit === undefined)) return null;
      if (o.accept !== undefined && !o.accept(a)) return null;
      const [anchor, head] = a.cursor ?? [view.state.selection.main.anchor, view.state.selection.main.head];
      const isolate = typing === null ? [isolateHistory.of("full")] : o.isolate === true ? [isolateHistory.of("before")] : [];
      const spec: TransactionSpec = {
        scrollIntoView: true,
        annotations: [fromCore.of(true), ...isolate],
        userEvent: typing ?? "input",
      };
      if (edit !== undefined) {
        spec.changes = { from: since.mapPos(edit.from, -1), to: since.mapPos(edit.to, 1), insert: edit.insert };
        spec.selection = { anchor: rebased(anchor, edit, since), head: rebased(head, edit, since) };
      } else spec.selection = { anchor: since.mapPos(anchor), head: since.mapPos(head) };
      view.dispatch(spec);
      return { answer: a, moved: !since.empty };
    }
  } catch {
    if (!view.dom.isConnected) return null;
    if (typed !== null) {
      const map = sinceTyped.compose(p.since);
      view.dispatch({
        changes: { from: map.mapPos(typed.from, -1), to: map.mapPos(typed.to, 1), insert: typed.insert },
        annotations: fromCore.of(true),
        userEvent: typing ?? "input",
      });
      host.say("The table could not be aligned: the server is not reachable.");
    } else host.say(o.offline ?? "The table’s commands need the server, which is not reachable.");
    record("refused", { mode: "table", why: "offline" });
    return "offline";
  } finally {
    pending.delete(view);
    drain(view, p.waiting);
  }
}

/** The table at `at` as cells (the core's `read`; with `cell`, the cursor
 * at the end of that cell's text), of the text as the editor has it:
 * "refused" when there is none there that the model reads (`why` is given
 * the core's words), "offline" when the core cannot be reached, null
 * without a core. `at` may be asked for when the request goes (a place
 * followed through the text's changes). Nothing is changed. */
export async function readTable(
  view: EditorView,
  at: number | (() => number),
  cell?: [number, number],
  why?: (message: string, tooLarge: boolean) => void,
  window?: () => TableWindowAsk | undefined,
): Promise<TableAnswer | "refused" | "offline" | null> {
  const host = view.state.facet(tableHost);
  if (host === null) return null;
  for (let attempt = 0; ; attempt++) {
    try {
      await host.synced();
      const before = view.state.doc;
      // (the place as it is once all typed is confirmed)
      const place = typeof at === "number" ? at : at();
      // (a CSV file's grid: the part of the table it shows, as it is when
      // the request goes)
      const w = window?.();
      const a = await host.ask(getSyncedVersion(view.state), place, { do: "read" }, { ...(cell === undefined ? {} : { cell }), ...(w === undefined ? {} : { window: w }) });
      // (the text changed meanwhile: read again)
      if (view.state.doc !== before && attempt < 3) continue;
      return a;
    } catch (e) {
      if (e instanceof ProtocolError && e.code === "bad-version" && attempt < 3) {
        await new Promise((r) => setTimeout(r, 30 * (attempt + 1)));
        continue;
      }
      if (e instanceof ProtocolError && (e.code === "table" || e.code === "table-too-large")) {
        why?.(e.message, e.code === "table-too-large");
        return "refused";
      }
      return "offline";
    }
  }
}

/** Runs what waited, in order, until something asks the core again (the
 * rest then waits for that). Text typed one key after another at the
 * cursor is put together, so that it is sent as one. */
function drain(view: EditorView, waiting: Waiting[]): void {
  while (waiting.length > 0) {
    const p = pending.get(view);
    if (p !== undefined) {
      p.waiting.push(...waiting);
      return;
    }
    const w = waiting.shift()!;
    if (w.kind === "run") {
      w.run(view);
      continue;
    }
    let { insert } = w;
    while (w.from === 0 && w.to === 0) {
      const n = waiting[0];
      if (n?.kind !== "typed" || n.from !== 0 || n.to !== 0) break;
      insert += n.insert;
      waiting.shift();
    }
    const head = view.state.selection.main.head;
    const from = Math.max(0, head + w.from);
    const to = Math.min(view.state.doc.length, Math.max(from, head + w.to));
    view.dispatch({ changes: { from, to, insert }, selection: { anchor: from + insert.length }, scrollIntoView: true, userEvent: w.userEvent });
  }
}

/** The user's event of a transaction that the helpers look at: typing,
 * pasting, deleting. Not an input method's composition (the system draws
 * it as it goes), a drop, undo and redo, the core's own, others'. */
function typingOf(tr: Transaction): string | null {
  if (tr.annotation(fromCore) === true) return null;
  for (const e of ["input.type.compose", "input.drop", "move", "undo", "redo"]) if (tr.isUserEvent(e)) return null;
  for (const e of ["input.type", "input.paste", "input", "delete"]) if (tr.isUserEvent(e)) return e;
  return null;
}

/** An input method's composition in a grid table: the system draws it as
 * it goes (it is typed as it is meanwhile); when it ends, what it typed
 * is taken back and given to the core as typing (`endComposition`). */
interface Composing {
  start: Text;
  changes: ChangeSet;
  /** Nothing but the composition changed the text since it began. */
  clean: boolean;
  /** It was typed at several cursors: taken back when it ends. */
  several: boolean;
}

const composing = new WeakMap<EditorView, Composing>();

/** The composition's text, now that it ended: taken back (outside the
 * history), and asked of the core as typing, as one change. */
function endComposition(view: EditorView): void {
  const c = composing.get(view);
  composing.delete(view);
  if (c?.several === true && !view.composing && c.changes.newLength === view.state.doc.length) {
    // (at several cursors: refused, as typing is, once the system is done)
    view.dispatch({ changes: c.changes.invert(c.start), annotations: [fromCore.of(true), Transaction.addToHistory.of(false)] });
    sayLater(view.state, SEVERAL_IN_GRID);
    return;
  }
  if (c === undefined || !c.clean || c.changes.empty || view.composing) return;
  if (c.changes.length !== c.start.length || c.changes.newLength !== view.state.doc.length) return;
  let from = Infinity;
  let to = -Infinity;
  let fromB = Infinity;
  let toB = -Infinity;
  c.changes.iterChanges((a, b, x, y) => {
    from = Math.min(from, a);
    to = Math.max(to, b);
    fromB = Math.min(fromB, x);
    toB = Math.max(toB, y);
  });
  const insert = view.state.doc.sliceString(fromB, toB);
  view.dispatch({
    changes: c.changes.invert(c.start),
    selection: { anchor: from },
    annotations: [fromCore.of(true), Transaction.addToHistory.of(false)],
  });
  void ask(view, to, { do: "replace", from, to, text: insert }, { typing: "input.type", typed: { from, to, insert } });
}

const compositionEnds = EditorView.domEventHandlers({
  compositionend(_e, view) {
    // (after CodeMirror has read what the composition left)
    if (composing.has(view)) setTimeout(() => endComposition(view), 0);
    return false;
  },
});

/** Typing in a cell of a grid table, its borders kept (DESIGN). */
const typingInCells = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged) return tr;
  let event = typingOf(tr);
  if (tr.isUserEvent("input.type.compose")) {
    const view = tr.startState.facet(tableHost)?.view() ?? null;
    const syn = syntaxOf(tr.startState);
    if (view === null || syn === null) return tr;
    const c = composing.get(view);
    let pos = 0;
    tr.changes.iterChangedRanges((a) => (pos = a));
    if (c !== undefined) c.changes = c.changes.compose(tr.changes);
    else if (view.composing && inGrid(tr.startState, syn, pos)) {
      composing.set(view, { start: tr.startState.doc, changes: tr.changes, clean: true, several: tr.startState.selection.ranges.length > 1 });
    }
    // (a composition read only after it ended, as one change: typing)
    else if (!view.composing) event = "input.type";
    if (event === null) {
      if (!view.composing) setTimeout(() => endComposition(view), 0);
      return tr;
    }
  }
  if (event === null) return tr;
  const state = tr.startState;
  const host = state.facet(tableHost);
  const view = host?.view() ?? null;
  const syn = syntaxOf(state);
  if (syn === null || view === null) return tr;
  if (state.selection.ranges.length > 1) {
    // several cursors: refused where it reaches a grid table, said
    let reaches = false;
    tr.changes.iterChangedRanges((a, b) => {
      reaches ||= inGrid(state, syn, a) || inGrid(state, syn, b);
    });
    if (!reaches) return tr;
    sayLater(state, SEVERAL_IN_GRID);
    return [];
  }
  // the change as one range of the text before it
  let from = Infinity;
  let to = -Infinity;
  let fromB = Infinity;
  let toB = -Infinity;
  tr.changes.iterChanges((a, b, c, d) => {
    from = Math.min(from, a);
    to = Math.max(to, b);
    fromB = Math.min(fromB, c);
    toB = Math.max(toB, d);
  });
  if (!inGrid(state, syn, from) || !inGrid(state, syn, to)) return tr;
  const head = state.selection.main.head;
  const insert = tr.newDoc.sliceString(fromB, toB);
  // while the core is asked, typing waits (in order)
  const p = pending.get(view);
  if (p !== undefined) {
    p.waiting.push({ kind: "typed", from: from - head, to: to - head, insert, userEvent: event });
    return [];
  }
  // (where the spans cannot be trusted, the core says what is a cell)
  const trusted = sure(state, from, to);
  const sides = trusted ? sidesOf(state, syn, from) : null;
  // outside a cell (a border's line): the text as typed (a change from a
  // cell into another is the core's, which refuses it)
  if (trusted && sides === null) return tr;
  const sameLine = state.doc.lineAt(from).number === state.doc.lineAt(to).number;
  // (Delete in the padding after a line's text joins the cell's next
  // line: the core's)
  const joins = from < to && head === from && sides !== null && /^ *$/.test(state.sliceDoc(from, sides.right));
  const keep =
    sides !== null && sameLine && to <= sides.right && !joins
      ? keepSides(sides, from, to, state.sliceDoc(from, to), insert, state.sliceDoc(to, sides.right))
      : null;
  if (keep !== null) {
    if (keep.length === 0) return [tr, { annotations: kept.of(true) }];
    const padding: ChangeSpec[] = keep.map((c) =>
      c.to === undefined ? { from: tr.changes.mapPos(c.from, 1), insert: c.insert ?? "" } : { from: tr.changes.mapPos(c.from, 1), to: tr.changes.mapPos(c.to, 1) },
    );
    return [tr, { changes: padding, sequential: true, annotations: kept.of(true) }];
  }
  // the core writes the table again; meanwhile nothing changes (the
  // cursor where the change put it in what it typed: a bracket's pair)
  const op: TableOp = { do: "replace", from, to, text: insert };
  const inside = tr.newSelection.main.head - fromB;
  if (tr.newSelection.main.empty && inside >= 0 && inside < insert.length) op.cursor = inside;
  // (at once: what is typed next waits for it; `ask` changes nothing
  // before the core answers)
  void ask(view, head, op, { typing: event, typed: { from, to, insert } });
  return [];
});

/** Others' typing while the core is asked, to move its edit through. */
const followChanges = EditorView.updateListener.of((u) => {
  const p = pending.get(u.view);
  if (p !== undefined && u.docChanged) p.since = p.since.compose(u.changes);
  // (a composition with others' typing in it is left as it is)
  const c = composing.get(u.view);
  if (c !== undefined && u.transactions.some((t) => t.docChanged && !t.isUserEvent("input.type.compose"))) c.clean = false;
});

/** The helpers, for the editor. */
export const tableHelpers: Extension = [unsure, typingInCells, followChanges, compositionEnds];

/** A command of the table: in a grid table, asks the core for `op` at the
 * cursor; elsewhere false (the key's other meaning then acts). */
export function tableCommand(op: TableOp): (view: EditorView) => boolean {
  return (view) => {
    if (severalInGrid(view.state)) {
      view.state.facet(tableHost)?.say(SEVERAL_IN_GRID);
      return true;
    }
    if (!inGridTable(view.state) || view.state.readOnly) return false;
    void ask(view, view.state.selection.main.head, op);
    return true;
  };
}

/** Enter in a grid table: a line in the cell (the row grows on every
 * column), as typing a line break is (on a border's line, a line break). */
export function lineInCell(view: EditorView): boolean {
  if (severalInGrid(view.state)) {
    view.state.facet(tableHost)?.say(SEVERAL_IN_GRID);
    return true;
  }
  if (!inGridTable(view.state)) return false;
  const sel = view.state.selection.main;
  view.dispatch({ changes: { from: sel.from, to: sel.to, insert: "\n" }, selection: { anchor: sel.from + 1 }, userEvent: "input" });
  return true;
}

/** Converts the pipe table at the cursor to a grid table. */
export function toGrid(view: EditorView): boolean {
  const syn = syntaxOf(view.state);
  const head = view.state.selection.main.head;
  const host = view.state.facet(tableHost);
  if (syn === null || spanAt(syn, head, "table") === null || spanAt(syn, head, "grid-table") !== null) {
    record("refused", { mode: "table", op: "to-grid", why: "not in a pipe table" });
    host?.say("The cursor is not in a pipe table.");
    return true;
  }
  void ask(view, head, { do: "to-grid" });
  return true;
}

/** A new grid table at the cursor (not in a table). */
export function newTable(view: EditorView): boolean {
  if (view.state.readOnly) return true;
  void ask(view, view.state.selection.main.head, { do: "new" });
  return true;
}

/** The table (pipe or grid) that holds `pos`, as the spans say: its
 * stretch of the text; null outside one. */
export function tableAt(state: EditorState, pos: number): { from: number; to: number } | null {
  const syn = syntaxOf(state);
  return syn === null ? null : spanAt(syn, pos, "table");
}
