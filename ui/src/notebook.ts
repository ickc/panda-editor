// A notebook in the editor (DESIGN, "Notebooks in the editor"): its text
// is Jupytext's Markdown, styled cell by cell by the core (the spans
// `cell-markdown`, `cell-code`, `cell-raw`); under each code cell, after
// its closing fence, what the core says is shown there (`styled`'s
// `cells`): the execution count, as a quiet label, and the outputs the
// page was sent (`outputs`), never run. Outputs are no part of the text:
// a block drawn after the fence's line, which cannot be edited, selected
// into the text, or typed in. Every string of an output reaches this page
// as text only (set text, build nodes); an HTML output is the preview's
// (a sandboxed frame), here it is its plain text or a line saying so.

import { type EditorState, type Extension, Facet, type Range, StateEffect, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, WidgetType } from "@codemirror/view";

import { serverAddress } from "./address";
import { showFigure } from "./figureload";
import { icon } from "./icons";
import { type CellPlace, contentLine } from "./jupyter";
import { FIGURE_TITLE, type LiveTarget, SCRIPTS_RESTRICTED, SCRIPTS_TRUSTED } from "./live";
import { longPress, menuOpen, showMenu } from "./menu";
import "./notebook.css";
import type { CellShown, RunFrom, ShownItem, ShownOutput } from "./protocol";
import { hideMarkup, spansOf, syntaxOf } from "./styling";

/** The outputs this page was sent for the open notebook, by hash, and
 * the notebook's path (for its images' addresses). */
export interface OutputStore {
  get(hash: string): ShownOutput | undefined;
  path(): string;
}

/** Where the outputs come from (the session gives it). */
export const outputStore = Facet.define<OutputStore, OutputStore | null>({ combine: (values) => values[0] ?? null });

/** Outputs arrived (or the library's trust changed): what is drawn is
 * drawn again. */
export const outputsArrived = StateEffect.define<null>();

/** What opens an output live (live.ts; the session gives it), and
 * whether this library is trusted. */
export interface LiveHooks {
  open(t: LiveTarget): void;
  trusted(): boolean;
}
export const liveHooks = Facet.define<LiveHooks, LiveHooks | null>({ combine: (values) => values[0] ?? null });

/** The image types of an output's address, by MIME type (the server's
 * `output/` route serves these only). */
const IMAGE_TYPES: Readonly<Record<string, string>> = {
  "image/png": "png",
  "image/jpeg": "jpeg",
  "image/gif": "gif",
  "image/webp": "webp",
  "image/svg+xml": "svg",
  // a plotly figure's JSON, which figures.ts draws
  "application/vnd.plotly.v1+json": "plotly",
};

/** The address of an output's image (or plotly figure): the server's
 * `output/` route, which serves it only when the cell, the output and the
 * hash agree. */
export function outputAddress(path: string, cell: number, output: ShownOutput, mime: string): string {
  const parts = path.split("/").map(encodeURIComponent).join("/");
  const type = IMAGE_TYPES[mime] ?? "png";
  return serverAddress(`output/${parts}?cell=${cell}&output=${output.index}&type=${type}&hash=${output.hash}`).href;
}

/** How large, in words. */
function size(bytes: number): string {
  return bytes >= 1 << 20 ? `${(bytes / (1 << 20)).toFixed(1)} MB` : `${Math.ceil(bytes / 1024)} KB`;
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text?: string): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  e.className = className;
  if (text !== undefined) e.textContent = text;
  return e;
}

/** A quiet line: what is not shown here, and why. */
function note(text: string): HTMLElement {
  return el("p", "pd-out-note", text);
}

/** Text, preformatted, with a line saying when there is more of it. */
function pre(item: ShownItem, className: string): HTMLElement[] {
  const out: HTMLElement[] = [el("pre", className, item.text ?? "")];
  if (item.more === true) out.push(note("… more in the preview"));
  return out;
}

/** One output's nodes. */
function outputNodes(o: ShownOutput, cell: number, path: string, live: LiveHooks | null): HTMLElement[] {
  const text = o.items.find((i) => i.how === "text");
  switch (o.kind) {
    case "stream":
      return text === undefined ? [] : pre(text, o.name === "stderr" ? "pd-out-text pd-out-stderr" : "pd-out-text");
    case "error":
      return text !== undefined && (text.text ?? "") !== ""
        ? pre(text, "pd-out-text pd-out-error")
        : [el("pre", "pd-out-text pd-out-error", `${o.ename ?? ""}: ${o.evalue ?? ""}`)];
    case "result":
    case "display": {
      const image = o.items.find((i) => i.how === "image");
      if (image !== undefined) {
        const box = el("div", "pd-out-image");
        const img = document.createElement("img");
        img.alt = o.items.find((i) => i.mime === "text/plain")?.text ?? "";
        img.decoding = "async";
        img.draggable = false;
        img.addEventListener("error", () => img.replaceWith(note("This image could not be shown.")), { once: true });
        img.src = outputAddress(path, cell, o, image.mime);
        box.append(img);
        return [box];
      }
      // a plotly figure: drawn as a picture where an image would be
      const figure = o.items.find((i) => i.how === "figure");
      if (figure !== undefined) {
        const box = el("div", "pd-out-image pd-out-figure");
        const address = outputAddress(path, cell, o, figure.mime);
        showFigure(box, address, o.hash, "pd-out-note", false);
        // (a click on its picture opens it live: live.ts)
        if (live !== null) {
          box.title = FIGURE_TITLE;
          box.addEventListener("click", (e) => {
            if ((e.target as Element).localName !== "img") return;
            e.preventDefault();
            live.open({ kind: "figure", address, hash: o.hash });
          });
        }
        return [box];
      }
      const plain = o.items.find((i) => i.how === "text" && i.mime === "text/plain");
      if (plain !== undefined) return pre(plain, "pd-out-text");
      if (o.items.some((i) => i.how === "html")) return [note("An HTML output: shown in the preview.")];
      // (JavaScript alone: the cell's live place speaks for it)
      if (o.scripts === true) return [];
      if (text !== undefined) return pre(text, "pd-out-text");
      const large = o.items.find((i) => i.how === "large");
      if (large !== undefined) return [note(`An output of the type ${large.mime} of ${size(large.size ?? 0)}: too large to show.`)];
      const first = o.items[0];
      return first === undefined ? [] : [note(`An output of the type ${first.mime}: not shown.`)];
    }
    default:
      return [note(`An output of the type ${o.name ?? "unknown"}: not shown.`)];
  }
}

/** What is drawn under a code cell: its count and its outputs. */
class OutputsWidget extends WidgetType {
  constructor(
    private readonly cell: CellShown,
    private readonly shown: readonly (ShownOutput | undefined)[],
    private readonly path: string,
    private readonly live: LiveHooks | null,
    /** The library's trust when drawn (a cell's live place says it). */
    private readonly trusted: boolean,
  ) {
    super();
  }

  override eq(other: OutputsWidget): boolean {
    return (
      other.path === this.path &&
      other.trusted === this.trusted &&
      other.live === this.live &&
      other.cell.n === this.cell.n &&
      other.cell.count === this.cell.count &&
      other.cell.run === this.cell.run &&
      other.shown.length === this.shown.length &&
      other.shown.every((o, i) => o === this.shown[i])
    );
  }

  override toDOM(): HTMLElement {
    const dom = el("div", "pd-outputs");
    dom.setAttribute("role", "group");
    dom.setAttribute("aria-label", "Outputs (not part of the text)");
    const body = el("div", "pd-out-body");
    // (power mode: a cell the kernel runs is `[*]`, as Jupyter has it; one
    // it will run says so, quietly; when the run ends, its count)
    const run = this.cell.run;
    if (run !== undefined) {
      const label = el("span", "pd-out-count", run === "running" ? "[*]" : "[ ] queued");
      label.dataset["run"] = run;
      label.title = run === "running" ? "Running" : "Queued: it runs after the cells before it";
      body.append(label);
    } else if (this.cell.count !== undefined) body.append(el("span", "pd-out-count", `[${this.cell.count}]`));
    for (const o of this.shown) {
      if (o === undefined) continue;
      body.append(...outputNodes(o, this.cell.n, this.path, this.live));
    }
    // a cell whose outputs bring their own scripts: what the library's
    // trust allows, and the way to it (live.ts)
    const scripted = this.shown.find((o) => o?.scripts === true);
    const live = this.live;
    if (scripted !== undefined && live !== null) {
      const b = el("button", "pd-out-live", this.trusted ? SCRIPTS_TRUSTED : SCRIPTS_RESTRICTED);
      b.type = "button";
      b.dataset["trusted"] = String(this.trusted);
      b.addEventListener("mousedown", (e) => e.preventDefault());
      b.addEventListener("click", (e) => {
        e.preventDefault();
        live.open({ kind: "scripts", path: this.path, cell: this.cell.n, hash: scripted.hash });
      });
      body.append(b);
    }
    dom.append(body);
    return dom;
  }

  override ignoreEvent(): boolean {
    // (a click or a selection there is nothing of the text's)
    return true;
  }
}

/** The outputs drawn under the text's code cells, as the newest spans
 * place them. */
function outputsOf(state: EditorState): DecorationSet {
  const syntax = syntaxOf(state);
  const store = state.facet(outputStore);
  const live = state.facet(liveHooks);
  const cells = syntax?.table.cells;
  if (syntax === null || store === null || cells === undefined || cells.length === 0) return Decoration.none;
  const code = syntax.names.indexOf("cell-code");
  const out: Range<Decoration>[] = [];
  let n = 0;
  for (let i = 0; i < syntax.table.style.length && n < cells.length; i++) {
    if (syntax.table.style[i] !== code) continue;
    const cell = cells[n++];
    if (cell == null) continue;
    const end = syntax.endOf(syntax.table.end[i]!);
    if (end > state.doc.length) continue;
    const shown = (cell.outputs ?? []).map((h) => store.get(h));
    const widget = new OutputsWidget(cell, shown, store.path(), live, live?.trusted() ?? false);
    out.push(Decoration.widget({ widget, block: true, side: 1 }).range(state.doc.lineAt(end).to));
  }
  return Decoration.set(out, true);
}

const drawn = StateField.define<DecorationSet>({
  create: outputsOf,
  update(value, tr) {
    if (spansOf(tr.state) !== spansOf(tr.startState) || tr.reconfigured || tr.effects.some((e) => e.is(outputsArrived))) {
      return outputsOf(tr.state);
    }
    return tr.docChanged ? value.map(tr.changes) : value;
  },
  provide: (f) => EditorView.decorations.from(f),
});

/** The extension: a notebook's outputs under its code cells, and (power
 * mode, while a kernel is connected and markup is hidden) a control at
 * each code cell that runs it. */
export function notebookOutputs(store: OutputStore, kernel = false): Extension {
  return [outputStore.of(store), drawn, kernelOn.init(() => kernel), runControls];
}

// ---- power mode (DESIGN, "Power mode: a Jupyter server") ----

/** Whether the notebook has a kernel connected (power.ts says it). */
export const kernelConnected = StateEffect.define<boolean>();

const kernelOn = StateField.define<boolean>({
  create: () => false,
  update(value, tr) {
    for (const e of tr.effects) if (e.is(kernelConnected)) value = e.value;
    return value;
  },
});

/** Whether a kernel is connected to the notebook of this text. */
export function hasKernel(state: EditorState): boolean {
  return state.field(kernelOn, false) ?? false;
}

/** The notebook's cells in the text, in order: their kind and where they
 * are (the core's spans `cell-markdown`, `cell-code`, `cell-raw`). */
export function cellsOf(state: EditorState): CellPlace[] {
  const syntax = syntaxOf(state);
  if (syntax === null) return [];
  const { table, names } = syntax;
  const kinds = new Map<number, CellPlace["kind"]>([
    [names.indexOf("cell-markdown"), "markdown"],
    [names.indexOf("cell-code"), "code"],
    [names.indexOf("cell-raw"), "raw"],
  ]);
  kinds.delete(-1);
  const out: CellPlace[] = [];
  for (let i = 0; i < table.style.length; i++) {
    const kind = kinds.get(table.style[i]!);
    if (kind === undefined) continue;
    const [from, to] = [syntax.startOf(table.start[i]!), Math.min(syntax.endOf(table.end[i]!), state.doc.length)];
    if (from <= to) out.push({ kind, from, to });
  }
  return out;
}

/** Where a cell's content begins: the start of its first line, or of the
 * line after its opening line when that is a fence or a marker (a code
 * cell's ```` ``` ````, `<!-- #raw -->`, `<!-- #region -->`). */
export function contentStart(state: EditorState, cell: CellPlace): number {
  const first = state.doc.lineAt(cell.from);
  if (contentLine(cell.kind, first.text) === 0 || first.number >= state.doc.lines) return first.from;
  return Math.min(state.doc.line(first.number + 1).from, cell.to);
}

/** Who runs a cell when its control is pressed (the session gives it):
 * `at` is a place in the cell's text, `what` what of it is run (the cell
 * itself without it). */
type CellRunner = (at: number, what?: RunFrom | "all") => void;
export const cellRunner = Facet.define<CellRunner, CellRunner | null>({ combine: (values) => values[0] ?? null });

/** The menu of a cell's control. */
const CELL_MENU: readonly (readonly [string, RunFrom | "all" | undefined] | null)[] = [
  ["Run cell", undefined],
  null,
  ["Run above", "above"],
  ["Run below", "below"],
  ["Run from here", "here"],
  ["Run all cells", "all"],
];

/** The control at a code cell's opening fence: an icon, its words its
 * name and its tooltip (DESIGN, "Icons"). */
class RunWidget extends WidgetType {
  override eq(): boolean {
    return true;
  }

  override toDOM(view: EditorView): HTMLElement {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "pd-run";
    b.append(icon("player-play"));
    b.setAttribute("aria-label", "Run this cell");
    b.title = "Run this cell";
    // (a press keeps the cursor and the focus where they are; the click
    // runs the cell it is at, wherever the text moved it since it was drawn)
    b.addEventListener("mousedown", (e) => e.preventDefault());
    const press = (what?: RunFrom | "all") => {
      const run = view.state.facet(cellRunner);
      if (run === null) return;
      const at = view.posAtDOM(b);
      run(view.state.doc.lineAt(at).to, what);
    };
    b.addEventListener("click", (e) => {
      e.preventDefault();
      press();
    });
    // the cell's menu: a right-click, the menu key, a long press
    const menu = (at: Element | { x: number; y: number }) => {
      const items = CELL_MENU.map((x) => (x === null ? null : { label: x[0], keys: "", run: () => press(x[1]) }));
      showMenu(items, at, "The cell’s menu");
    };
    b.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      if (!menuOpen()) menu(e.clientX === 0 && e.clientY === 0 ? b : { x: e.clientX, y: e.clientY });
    });
    longPress(b, menu);
    return b;
  }

  override ignoreEvent(): boolean {
    return true;
  }
}

const runWidget = Decoration.widget({ widget: new RunWidget(), side: 1 });

function controlsOf(state: EditorState): DecorationSet {
  if (!hasKernel(state) || !state.facet(hideMarkup)) return Decoration.none;
  const out: Range<Decoration>[] = [];
  for (const c of cellsOf(state)) if (c.kind === "code") out.push(runWidget.range(state.doc.lineAt(c.from).to));
  return Decoration.set(out, true);
}

const runControls = StateField.define<DecorationSet>({
  create: controlsOf,
  update(value, tr) {
    if (
      spansOf(tr.state) !== spansOf(tr.startState) ||
      tr.reconfigured ||
      hasKernel(tr.state) !== hasKernel(tr.startState)
    ) {
      return controlsOf(tr.state);
    }
    return tr.docChanged ? value.map(tr.changes) : value;
  },
  provide: (f) => EditorView.decorations.from(f),
});

/** The code cell the position `at` is in, as the core shows it (its
 * place in the notebook and its outputs' hashes), and its outputs this
 * page was sent; null when `at` is in none. */
export function codeCellAt(state: EditorState, at: number): { n: number; outputs: (ShownOutput | undefined)[] } | null {
  const syntax = syntaxOf(state);
  const store = state.facet(outputStore);
  const cells = syntax?.table.cells;
  if (syntax === null || store === null || cells === undefined) return null;
  const code = syntax.names.indexOf("cell-code");
  let n = 0;
  for (let i = 0; i < syntax.table.style.length && n < cells.length; i++) {
    if (syntax.table.style[i] !== code) continue;
    const cell = cells[n++];
    const [from, to] = [syntax.startOf(syntax.table.start[i]!), syntax.endOf(syntax.table.end[i]!)];
    if (at < from || at > to) continue;
    if (cell == null) return null;
    return { n: cell.n, outputs: (cell.outputs ?? []).map((h) => store.get(h)) };
  }
  return null;
}

/** What the cell at the cursor can open live: its first figure, else its
 * outputs' own scripts; a sentence when nothing. */
export function liveAtCursor(state: EditorState): LiveTarget | string {
  const store = state.facet(outputStore);
  const c = codeCellAt(state, state.selection.main.head);
  if (c === null || store === null) return "Put the cursor in a code cell whose output can be live (a plotly figure, or an output with scripts of its own).";
  for (const o of c.outputs) {
    const figure = o?.items.find((i) => i.how === "figure");
    if (o !== undefined && figure !== undefined) return { kind: "figure", address: outputAddress(store.path(), c.n, o, figure.mime), hash: o.hash };
  }
  const scripted = c.outputs.find((o) => o?.scripts === true);
  if (scripted !== undefined) return { kind: "scripts", path: store.path(), cell: c.n, hash: scripted.hash };
  return "This cell has no output that can be live: a plotly figure, or an output with scripts of its own.";
}

/** The language of the notebook's code cells: the first code cell's, as
 * its fence names it, else the header's kernel's (`language:`), else
 * Python. */
function languageOf(state: EditorState): string {
  const syntax = syntaxOf(state);
  if (syntax !== null) {
    const { table, names } = syntax;
    const [cell, block] = [names.indexOf("cell-code"), names.indexOf("code-block")];
    let n = 0;
    for (let i = 0; i < table.style.length; i++) {
      if (table.style[i] !== block) continue;
      const language = table.languages?.[n++] ?? "";
      const p = table.parent[i]!;
      if (p >= 0 && table.style[p] === cell && language !== "") return language;
    }
  }
  const header = /^---\n[\s\S]*?\n---\n/.exec(state.doc.sliceString(0, Math.min(state.doc.length, 1 << 16)));
  const m = header === null ? null : /^\s+language:\s*([A-Za-z0-9_+#.-]+)\s*$/m.exec(header[0]);
  return m?.[1] ?? "python";
}

/** "New code cell": a fenced block in the notebook's language after the
 * cell the cursor is in (or after the cursor's line when it is in none),
 * a blank line apart, the cursor inside it. */
export function newCodeCell(view: EditorView): boolean {
  const state = view.state;
  const head = state.selection.main.head;
  let at = state.doc.lineAt(head).to;
  const syntax = syntaxOf(state);
  if (syntax !== null) {
    const { table, names } = syntax;
    const cells = new Set(["cell-markdown", "cell-code", "cell-raw"].map((n) => names.indexOf(n)));
    for (let i = 0; i < table.style.length; i++) {
      if (!cells.has(table.style[i]!)) continue;
      const [from, to] = [syntax.startOf(table.start[i]!), syntax.endOf(table.end[i]!)];
      if (from <= head && head <= to) {
        at = to;
        break;
      }
    }
  }
  const fence = "```" + languageOf(state);
  const before = at === 0 ? "" : "\n\n";
  const insert = `${before}${fence}\n\n\`\`\``;
  view.dispatch({
    changes: { from: at, insert },
    selection: { anchor: at + before.length + fence.length + 1 },
    scrollIntoView: true,
    userEvent: "input.cell",
  });
  return true;
}

/** The names a copy is tried under, beside the document at `path` with
 * the extension `ext` (`run.ipynb` as Markdown: `run.md`, then
 * `run 2.md`, …): `create` never writes over a file. */
export function copyNames(path: string, ext: string, tries = 50): string[] {
  const stem = path.replace(/\.[^./]*$/, "");
  return Array.from({ length: tries }, (_, i) => (i === 0 ? `${stem}.${ext}` : `${stem} ${i + 1}.${ext}`));
}
