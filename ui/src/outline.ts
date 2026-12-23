// A TaskPaper outline in the editor (DESIGN, "TaskPaper"): an outliner's
// keys and commands, the task's box that marks it done, and a filter by
// TaskPaper 3's queries. What an item is, where its subtree ends and what a
// query finds are the core's (pandadown's `taskpaper`): the page asks
// (`taskpaper`, `taskpaper-query`) and applies the answer as its own
// typing, as a table's operations are (tables.ts). Only Enter is the
// page's alone (outlinetext.ts), so that it is as quick as any key.
//
// The filter is this page's view of the text: lines are hidden, never
// removed, and the text is the same for every other page of the note.

import { getSyncedVersion } from "./collab";
import { insertNewlineAndIndent, isolateHistory } from "@codemirror/commands";
import { indentUnit } from "@codemirror/language";
import {
  Annotation,
  ChangeSet,
  EditorSelection,
  EditorState,
  type Extension,
  Facet,
  type Range,
  StateEffect,
  StateField,
  type TransactionSpec,
} from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, type Panel, showPanel, ViewPlugin, type ViewUpdate } from "@codemirror/view";

import { outlineBox } from "./drawing";
import { icon, iconButton } from "./icons";
import { type OutlineAnswer, type OutlineOp, ProtocolError, type QueryAnswer } from "./protocol";
import { spansIn } from "./spans";
import { syntaxOf } from "./styling";
import { besideHidden, entered, hiddenRuns, hiddenStretch, type LineKind, lineKindOf, localDate, localNow, reachesHidden } from "./outlinetext";

/** What the outline asks of the page (editor.ts gives it). */
export interface OutlineHost {
  ask(version: number, op: OutlineOp, at: [number, number], today?: string): Promise<OutlineAnswer>;
  /** `keep`: lines (from 1) to show with their ancestors whatever the
   * query (typed in while filtered). */
  query(version: number, query: string, now: string, keep: number[]): Promise<QueryAnswer>;
  /** Resolves when everything typed is confirmed by the core. */
  synced(): Promise<void>;
  /** A sentence for the person (the status line). */
  say(text: string): void;
}

export const outlineHost = Facet.define<OutlineHost, OutlineHost | null>({ combine: (values) => values[0] ?? null });

/** Marks the transactions that apply the core's edits. */
const fromCore = Annotation.define<boolean>();

/** The changes made since each request in flight was sent, by view. */
const inFlight = new WeakMap<EditorView, Set<{ since: ChangeSet }>>();

const followChanges = EditorView.updateListener.of((u) => {
  if (!u.docChanged) return;
  for (const p of inFlight.get(u.view) ?? []) p.since = p.since.compose(u.changes);
});

const OFFLINE = "The outline’s commands need the server, which is not reachable.";

/** Asks the core for an operation on the selection and applies its
 * edits: one step of undo (`userEvent` its event). Others' typing that
 * came meanwhile is moved through; if it touched the edits, the core is
 * asked again. The answer, or null when nothing was done (said). */
export async function askOutline(view: EditorView, op: OutlineOp, userEvent = "input", at?: number): Promise<OutlineAnswer | null> {
  const host = view.state.facet(outlineHost);
  if (host === null) return null;
  const p = { since: ChangeSet.empty(view.state.doc.length) };
  // (a place given, `at`: followed through what changes until it is sent)
  const fromAt = { since: ChangeSet.empty(view.state.doc.length) };
  let set = inFlight.get(view);
  if (set === undefined) inFlight.set(view, (set = new Set()));
  set.add(p);
  set.add(fromAt);
  try {
    for (let attempt = 0; ; attempt++) {
      await host.synced();
      p.since = ChangeSet.empty(view.state.doc.length);
      const version = getSyncedVersion(view.state);
      const sel = view.state.selection.main;
      const place = at === undefined ? null : fromAt.since.mapPos(at, 1);
      const range: [number, number] = place === null ? [sel.anchor, sel.head] : [place, place];
      let a: OutlineAnswer;
      try {
        a = await host.ask(version, op, range, op === "done" ? localDate(new Date()) : undefined);
      } catch (e) {
        if (e instanceof ProtocolError && e.code === "bad-version" && attempt < 3) {
          await new Promise((r) => setTimeout(r, 30 * (attempt + 1)));
          continue;
        }
        if (e instanceof ProtocolError && e.code === "taskpaper") {
          host.say(e.message);
          return null;
        }
        throw e;
      }
      if (op === "markdown") return a;
      const since = p.since;
      if (!since.empty && a.edits.some((e) => since.touchesRange(e.from, e.to))) {
        if (attempt < 3) continue;
        host.say("The outline changed while it was being worked on: nothing was done.");
        return null;
      }
      if (!view.dom.isConnected) return null;
      if (a.edits.length === 0) return a;
      const spec: TransactionSpec = {
        changes: a.edits.map((e) => ({ from: since.mapPos(e.from, -1), to: since.mapPos(e.to, 1), insert: e.insert })),
        scrollIntoView: true,
        userEvent,
        annotations: [fromCore.of(true), isolateHistory.of("full")],
      };
      if (a.selection !== undefined && since.empty) {
        // (at several cursors it acts at the main one; the others stay,
        // moved through its edits)
        const sel = view.state.selection;
        const main = EditorSelection.range(a.selection[0], a.selection[1]);
        spec.selection =
          sel.ranges.length > 1 ? EditorSelection.create([...sel.map(view.state.changes(spec.changes)).ranges.filter((_, i) => i !== sel.mainIndex), main], sel.ranges.length - 1) : main;
      }
      view.dispatch(spec);
      return a;
    }
  } catch {
    if (view.dom.isConnected) host.say(OFFLINE);
    return null;
  } finally {
    set.delete(p);
    set.delete(fromAt);
  }
}

/** An operation of the core's, as a command (the key is taken at once;
 * the edit comes with the answer). */
export function outlineOp(op: OutlineOp, userEvent = "input"): (view: EditorView) => boolean {
  return (view) => {
    if (view.state.facet(outlineHost) === null) return false;
    void askOutline(view, op, userEvent);
    return true;
  };
}

// ---- what a line is

const LINE_STYLES: Readonly<Record<string, LineKind>> = { "tp-project": "project", "tp-task": "task", "tp-note": "note" };

/** What the line at `pos` is: the core's reading where the line is as it
 * was read, the line's text where it was typed in since. */
export function lineKindAt(state: EditorState, pos: number): LineKind {
  const line = state.doc.lineAt(pos);
  const syn = syntaxOf(state);
  if (syn === null || !syn.current(line.from, line.to)) return lineKindOf(line.text);
  const from = syn.back.mapPos(line.from, 1);
  const to = syn.back.mapPos(line.to, -1);
  for (const i of spansIn(syn.table, from, to)) {
    const kind = LINE_STYLES[syn.names[syn.table.style[i]!] ?? ""];
    if (kind !== undefined && syn.table.start[i]! >= from && syn.table.start[i]! <= to) return kind;
  }
  return "blank";
}

/** Enter (outlinetext.ts's `entered`): the next task at the same level, an
 * empty task ended, a task one level in after a project. */
export function newLine(view: EditorView): boolean {
  const { state } = view;
  if (state.selection.ranges.some((r) => !r.empty)) return insertNewlineAndIndent(view);
  if (state.selection.ranges.length === 1) {
    const sel = state.selection.main;
    const line = state.doc.lineAt(sel.head);
    const e = entered(line.text, sel.head - line.from, lineKindAt(state, sel.head));
    if (e.kind === "end") {
      view.dispatch({ changes: { from: line.from + e.from, to: line.from + e.to }, scrollIntoView: true, userEvent: "delete" });
      return true;
    }
  }
  // (at several cursors, each one's Enter)
  view.dispatch(
    state.update(
      state.changeByRange((r) => {
        const line = state.doc.lineAt(r.head);
        const e = entered(line.text, r.head - line.from, lineKindAt(state, r.head));
        if (e.kind === "end") {
          const changes = { from: line.from + e.from, to: line.from + e.to };
          return { changes, range: EditorSelection.cursor(state.changes(changes).mapPos(r.head, -1)) };
        }
        return { changes: { from: r.head, insert: e.insert }, range: EditorSelection.cursor(r.head + e.insert.length) };
      }),
      { scrollIntoView: true, userEvent: "input" },
    ),
  );
  return true;
}

// ---- tags

/** The tag at `pos` (touching counts), by the core's spans: `@name`. */
export function tagAt(state: EditorState, pos: number): string | null {
  const syn = syntaxOf(state);
  if (syn === null) return null;
  const at = syn.back.mapPos(pos, -1);
  for (const i of spansIn(syn.table, at, at)) {
    if (syn.names[syn.table.style[i]!] !== "tp-tag") continue;
    const from = syn.startOf(syn.table.start[i]!);
    const to = syn.endOf(syn.table.end[i]!);
    if (pos < from || pos > to) continue;
    const name = /^@[^(\s]+/.exec(state.sliceDoc(from, to));
    if (name !== null) return name[0];
  }
  return null;
}

// ---- the filter

interface Filter {
  /** Whether the field is shown. */
  open: boolean;
  query: string;
  /** The query's error, in words; null when it was read. */
  error: string | null;
  /** How many items matched, when the core last answered. */
  matched: number | null;
  /** The hidden runs of lines (replaced), and the ancestors shown for
   * context (a class on their lines). */
  hidden: DecorationSet;
  context: DecorationSet;
  /** Lines typed in while filtered (a place in each): shown until the
   * query changes, so that what is typed does not vanish as it is
   * typed. */
  kept: readonly number[];
}

const NONE: Filter = { open: false, query: "", error: null, matched: null, hidden: Decoration.none, context: Decoration.none, kept: [] };

const setQuery = StateEffect.define<{ query: string; open: boolean }>();
const setShown = StateEffect.define<{ answer: QueryAnswer; query: string }>();
const setError = StateEffect.define<{ error: string; query: string }>();

// (whole lines, as a block of no height: drawn within the shown line before
// them, they made that line's end the hidden lines' end, where End, a click
// beside the text and a deletion to the line's end then went)
const hide = Decoration.replace({ block: true });
const contextLine = Decoration.line({ class: "tp-context" });

/** The decorations of what the core says is shown (`answer`, of this very
 * text), with the lines kept. */
function shownOf(state: EditorState, answer: QueryAnswer, kept: readonly number[]): { hidden: DecorationSet; context: DecorationSet } {
  const doc = state.doc;
  const shown = new Set<number>([...answer.matches, ...answer.context]);
  for (const k of kept) shown.add(doc.lineAt(Math.min(k, doc.length)).number);
  const starts: number[] = [];
  for (let n = 1; n <= doc.lines; n++) starts.push(doc.line(n).from);
  const hidden: Range<Decoration>[] = [];
  for (const [first, last] of hiddenRuns(doc.lines, shown)) {
    hidden.push(hide.range(...hiddenStretch(first, last, starts, doc.length)));
  }
  const context: Range<Decoration>[] = answer.context
    .filter((n) => n >= 1 && n <= doc.lines)
    .map((n) => contextLine.range(doc.line(n).from));
  return { hidden: Decoration.set(hidden, true), context: Decoration.set(context, true) };
}

const filterField = StateField.define<Filter>({
  create: () => NONE,
  update(f, tr) {
    let out = f;
    if (tr.docChanged && (f.query !== "" || f.hidden.size > 0 || f.context.size > 0)) {
      const kept = f.kept.map((k) => tr.changes.mapPos(k, 1));
      // what is typed while filtered stays shown
      if (f.query !== "" && (tr.isUserEvent("input") || tr.isUserEvent("delete")) && tr.annotation(fromCore) !== true) {
        tr.changes.iterChangedRanges((_a, _b, fromB) => kept.push(fromB));
      }
      out = { ...f, hidden: f.hidden.map(tr.changes), context: f.context.map(tr.changes), kept };
    }
    for (const e of tr.effects) {
      if (e.is(setQuery)) {
        const changed = e.value.query !== out.query;
        out = {
          ...out,
          open: e.value.open,
          query: e.value.query,
          error: changed ? null : out.error,
          matched: changed ? null : out.matched,
          kept: changed ? [] : out.kept,
          ...(e.value.query.trim() === "" ? { hidden: Decoration.none, context: Decoration.none, matched: null, error: null } : {}),
        };
      } else if (e.is(setShown) && e.value.query === out.query) {
        out = { ...out, error: null, matched: e.value.answer.matches.length, ...shownOf(tr.state, e.value.answer, out.kept) };
      } else if (e.is(setError) && e.value.query === out.query) {
        // (the filter shown before stays: an error is said, never a
        // state of the text)
        out = { ...out, error: e.value.error };
      }
    }
    return out;
  },
  provide: (f) => [
    EditorView.decorations.from(f, (x) => x.hidden),
    EditorView.decorations.from(f, (x) => x.context),
    EditorView.atomicRanges.of((view) => view.state.field(f).hidden),
    showPanel.from(f, (x) => (x.open ? filterPanel : null)),
  ],
});

/** Whether a filter is on (something typed in its field). */
export function filtering(state: EditorState): boolean {
  const f = state.field(filterField, false);
  return f !== undefined && f.query.trim() !== "";
}

/** Opens the filter's field with `query` (or what it holds), and puts the
 * cursor there. */
export function openFilter(view: EditorView, query?: string): boolean {
  const f = view.state.field(filterField, false);
  if (f === undefined) return false;
  view.dispatch({ effects: setQuery.of({ query: query ?? f.query, open: true }) });
  const input = view.dom.querySelector<HTMLInputElement>(".tp-filter input");
  if (input !== null) {
    if (query !== undefined) input.value = query;
    input.focus();
    input.select();
  }
  return true;
}

/** Where the view goes when the filter is taken off (DESIGN, "TaskPaper",
 * the filter): the cursor's line stays where it is on the screen, or, out
 * of view, is put in the middle; as an editor's find or search taken off
 * leaves the view at the cursor (VS Code, Zed). Given always, so that a
 * scroll to the cursor still waiting from the key before (CodeMirror keeps
 * it to its next measure) never makes the place depend on timing.
 * */
function cursorKept(view: EditorView): StateEffect<unknown> {
  const head = view.state.selection.main.head;
  const at = view.coordsAtPos(head);
  const box = view.scrollDOM.getBoundingClientRect();
  if (at !== null && at.top >= box.top && at.bottom <= box.bottom) {
    return EditorView.scrollIntoView(head, { y: "start", yMargin: at.top - box.top });
  }
  return EditorView.scrollIntoView(head, { y: "center" });
}

/** Closes the filter: everything is shown again. */
export function closeFilter(view: EditorView): boolean {
  const f = view.state.field(filterField, false);
  if (f === undefined || (!f.open && f.query === "")) return false;
  view.dispatch({ effects: [setQuery.of({ query: "", open: false }), ...(filtering(view.state) ? [cursorKept(view)] : [])] });
  view.focus();
  return true;
}

/** The tag at the cursor (or the one clicked) as the filter's query. */
export function filterByTag(view: EditorView, pos = view.state.selection.main.head): boolean {
  const tag = tagAt(view.state, pos);
  if (tag === null) return false;
  return openFilter(view, tag);
}

function filterPanel(view: EditorView): Panel {
  const dom = document.createElement("div");
  dom.className = "tp-filter";
  const row = document.createElement("div");
  row.className = "tp-filter-row";
  const label = document.createElement("label");
  // (a filter's icon in place of the word: the field is named in full)
  label.append(icon("filter"));
  const input = document.createElement("input");
  input.type = "text";
  input.spellcheck = false;
  input.autocomplete = "off";
  input.placeholder = "@due < today, not @done, project Inbox//*";
  input.setAttribute("aria-label", "Filter the outline by a TaskPaper query");
  input.value = view.state.field(filterField).query;
  label.append(input);
  const count = document.createElement("span");
  count.className = "tp-filter-count";
  count.setAttribute("aria-live", "polite");
  const close = document.createElement("button");
  close.type = "button";
  iconButton(close, "x", "Show all", "Show all (Escape)");
  close.addEventListener("click", () => closeFilter(view));
  row.append(label, count, close);
  const error = document.createElement("p");
  error.className = "tp-filter-error";
  error.setAttribute("role", "status");
  dom.append(row, error);
  input.addEventListener("input", () => {
    // (the field emptied shows everything: the view as for Escape)
    const off = input.value.trim() === "" && filtering(view.state);
    view.dispatch({ effects: [setQuery.of({ query: input.value, open: true }), ...(off ? [cursorKept(view)] : [])] });
  });
  input.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.preventDefault();
      closeFilter(view);
    } else if (e.key === "Enter") {
      e.preventDefault();
      view.focus();
    }
  });
  const show = (f: Filter) => {
    error.textContent = f.error ?? "";
    error.hidden = f.error === null;
    count.textContent = f.query.trim() === "" || f.matched === null ? "" : f.matched === 1 ? "1 item" : `${f.matched} items`;
  };
  show(view.state.field(filterField));
  return {
    dom,
    top: true,
    update: (u) => show(u.state.field(filterField)),
  };
}

/** Asks the core for the filter's rows whenever the query or the text
 * changes (after a pause), for this view. */
const filterRunner = ViewPlugin.fromClass(
  class {
    private timer: ReturnType<typeof setTimeout> | null = null;
    private asking = false;
    private again = false;
    constructor(private readonly view: EditorView) {}
    update(u: ViewUpdate): void {
      const was = u.startState.field(filterField);
      const now = u.state.field(filterField);
      if (now.query.trim() === "") return;
      if (was.query !== now.query) this.schedule(150);
      else if (u.docChanged) this.schedule(250);
    }
    private schedule(ms: number): void {
      if (this.timer !== null) clearTimeout(this.timer);
      this.timer = setTimeout(() => {
        this.timer = null;
        void this.run();
      }, ms);
    }
    private async run(): Promise<void> {
      if (this.asking) {
        this.again = true;
        return;
      }
      const view = this.view;
      const host = view.state.facet(outlineHost);
      const query = view.state.field(filterField).query;
      if (host === null || query.trim() === "") return;
      this.asking = true;
      try {
        await host.synced();
        const doc = view.state.doc;
        // (the lines typed in while filtered: shown with their ancestors)
        const f = view.state.field(filterField);
        const keep = [...new Set(f.kept.map((k) => doc.lineAt(Math.min(k, doc.length)).number))];
        const answer = await host.query(getSyncedVersion(view.state), query, localNow(new Date()), keep);
        if (!view.dom.isConnected) return;
        // (of another text than the editor's now: asked again)
        if (view.state.doc !== doc) this.again = true;
        else view.dispatch({ effects: setShown.of({ answer, query }) });
      } catch (e) {
        if (!view.dom.isConnected) return;
        if (e instanceof ProtocolError && e.code === "query") view.dispatch({ effects: setError.of({ error: e.message, query }) });
        else if (e instanceof ProtocolError && e.code === "bad-version") this.again = true;
        else view.dispatch({ effects: setError.of({ error: "The filter needs the server, which is not reachable.", query }) });
      } finally {
        this.asking = false;
        if (this.again) {
          this.again = false;
          this.schedule(50);
        }
      }
    }
    destroy(): void {
      if (this.timer !== null) clearTimeout(this.timer);
    }
  },
);

/** Editing while filtered (DESIGN, "TaskPaper"): typing and deleting in
 * the shown lines as ever; a deletion that would reach a hidden line, or
 * the line break that keeps one apart from a shown line, is refused and
 * said. The outliner's own operations (the core's) act on items with
 * everything under them, hidden or not, and lose nothing. */
const keepHidden = EditorState.transactionFilter.of((tr) => {
  if (!tr.docChanged || tr.annotation(fromCore) === true) return tr;
  if (!tr.isUserEvent("input") && !tr.isUserEvent("delete")) return tr;
  const f = tr.startState.field(filterField, false);
  if (f === undefined || f.hidden.size === 0) return tr;
  const length = tr.startState.doc.length;
  const stretches: [number, number][] = [];
  f.hidden.between(0, length, (a, b) => {
    stretches.push([a, b]);
  });
  let reaches = false;
  tr.changes.iterChangedRanges((fromA, toA) => {
    if (stretches.some((s) => reachesHidden(fromA, toA, s, length))) reaches = true;
  });
  if (!reaches) return tr;
  const host = tr.startState.facet(outlineHost);
  queueMicrotask(() => host?.say("That would change lines the filter hides: show everything first (Escape)."));
  return [];
});

/** The cursor steps over hidden lines, never into them (all selected stays
 * all). */
const stepOver = EditorState.transactionFilter.of((tr) => {
  if (tr.docChanged || tr.selection === undefined || !tr.isUserEvent("select")) return tr;
  const f = tr.startState.field(filterField, false);
  if (f === undefined || f.hidden.size === 0) return tr;
  const length = tr.startState.doc.length;
  const was = tr.startState.selection.main.head;
  let moved = false;
  const ranges = tr.selection.ranges.map((r) => {
    if (r.from === 0 && r.to === length) return r;
    const out = (pos: number) => {
      let at = pos;
      f.hidden.between(pos, pos, (a, b) => {
        at = besideHidden(pos, pos > was, [a, b], length);
        return false;
      });
      return at;
    };
    const head = out(r.head);
    const anchor = r.empty ? head : out(r.anchor);
    if (head === r.head && anchor === r.anchor) return r;
    moved = true;
    return EditorSelection.range(anchor, head);
  });
  return moved ? [tr, { selection: EditorSelection.create(ranges, tr.selection.mainIndex) }] : tr;
});

/** A click on a task's box (drawing.ts): marks it done, or not. */
function clickBox(view: EditorView, at: number): void {
  void askOutline(view, "done", "input", at);
}

/** Command-click (Ctrl-click elsewhere) on a tag filters by it: the
 * gesture that follows a link in a note. */
function tagClicks(apple: boolean): Extension {
  return EditorView.domEventHandlers({
    mousedown(e, view) {
      if (e.button !== 0 || e.altKey || e.shiftKey || !(apple ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey)) return false;
      const pos = view.posAtCoords({ x: e.clientX, y: e.clientY }, false);
      if (pos === null || tagAt(view.state, pos) === null) return false;
      e.preventDefault();
      return filterByTag(view, pos);
    },
  });
}

/** What a TaskPaper outline has in the editor beside what every document
 * has: tabs four columns wide, a tab a level, the filter, the box's click,
 * the tags' click. */
export function outlineMode(host: OutlineHost, apple: boolean): Extension {
  return [
    outlineHost.of(host),
    EditorState.tabSize.of(4),
    indentUnit.of("\t"),
    EditorView.contentAttributes.of({ "data-kind": "taskpaper" }),
    followChanges,
    filterField,
    filterRunner,
    keepHidden,
    stepOver,
    outlineBox.of(clickBox),
    tagClicks(apple),
  ];
}
