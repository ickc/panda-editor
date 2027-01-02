// The table editor (DESIGN, "The table editor"): a panel over the editor's
// pane that shows the table at the cursor as a grid of cells, merged cells
// as cells that span rows and columns, each cell's Markdown source as plain
// text. It holds no copy of the truth: every change is the core's `table`
// request on the document (tables.ts's `ask`), applied as an edit of the
// text, one step of the text's undo, and the grid is the core's reading of
// the table after it. When the text changes by other means (undo, another
// page) the grid reads the table again, or closes when it is gone.
//
// The keys are a spreadsheet's: the arrows move, Shift with them selects a
// rectangle, Enter or F2 edits a cell, typing replaces its text, Escape
// leaves the cell and then the editor, Tab goes to the next cell (a new
// row after the last). In a cell being edited the text area's keys are the
// system's; Enter ends the edit, Option-Enter (Alt-Enter) is a line. On a
// phone a tap selects a cell, a second tap edits it (a quick double tap
// too, which iOS may tell as one tap and a double click), and the line's
// "Extend" makes taps grow the selection.
//
// What it shows follows three levels (DESIGN, "The table editor"): one
// line always (Close, Undo, Redo, "⋯"); Merge and Split when the selection
// allows them, Extend and Line on touch; every table command in a menu (a
// cell's, by a right-click, a long press or `table.menu`, and the "⋯"),
// each with its key, and in the command list. The menu's items and the
// line's buttons are the commands' names below; their words are the
// command list's (`TITLES`).
//
// Escape is heard on the whole page while the editor is open (macOS's
// WebKit gives a clicked button no focus, so the focus is often nowhere),
// and the focus goes back to the active cell after every button. Undo and
// redo stop at the state the editor opened on.
//
// A CSV or TSV file (DESIGN, "CSV files in the table editor") is one table,
// its whole text, and the grid is its main view: opened with the file,
// "Show as text" (and Escape) where Close is, no caption, and only what a
// CSV has (rows and columns; no merged cells, alignment or parts). Its
// undo is the whole text's.
//
// A CSV file's grid is windowed (DESIGN, "A windowed grid"): the core
// answers the head row and the rows and columns near the screen (the
// answer's `window`), and the grid draws only those, a table placed in a
// box as large as the whole table would be (each row as many lines high
// as its cell of the most lines, each column as wide as its widest line,
// both given by the core), so that the scroll bars are the table's. A
// scroll that reaches past what is drawn asks for the part it shows. The
// selection, the keys and the menu work on rows and columns (points), not
// on what is drawn; a cell the keys reach that is not drawn is asked for
// and then given the focus. The browser's own find sees only what is
// drawn.
//
// A note's table of many cells is drawn in the same way (`hold`): the core
// answers it whole, and the part drawn is cut from it here, at once. One
// with cells merged across rows is drawn whole, whatever its size.

import { redo, redoDepth, undo, undoDepth } from "@codemirror/commands";
import { type EditorState, type Extension, StateField } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, type ViewUpdate, WidgetType } from "@codemirror/view";

import { TITLES } from "./commands";
import { type Formula, formulasOf, liveMath, math } from "./drawing";
import { type IconName, iconButton } from "./icons";
import { closeMenu, type MenuItems, type MenuPlace, menuOpen, showMenu } from "./menu";
import { type Block, cellValue, clipboardBlock, fill, writeHtml, writeTsv } from "./cellblock";
import type { TableAnswer, TableModel, TableOp, TableWindow, TableWindowAsk } from "./protocol";
import { record } from "./record";
import { syntaxOf } from "./styling";
import { ask, readTable, tableAt } from "./tables";
import { shownAsText } from "./textmode";

/** The line's commands after Close, and their short words (each named in
 * full by its title): Merge and Split only show when the selection allows
 * them. */
const LINE: readonly (readonly [string, string])[] = [
  ["edit.undo", "Undo"],
  ["edit.redo", "Redo"],
  ["table.merge", "Merge"],
  ["table.split", "Split"],
];

/** The line's buttons drawn as an icon alone. */
const LINE_ICONS: Readonly<Record<string, IconName>> = {
  close: "x",
  "edit.undo": "arrow-back-up",
  "edit.redo": "arrow-forward-up",
};

/** The menu (a cell's, and the line's "⋯"): every command of the table
 * editor, in groups (a CSV file's: the first three). */
const MENU: readonly (readonly string[])[] = [
  ["table.insert_row_above", "table.insert_row_below", "table.insert_column_left", "table.insert_column_right"],
  ["table.move_row_up", "table.move_row_down", "table.move_column_left", "table.move_column_right"],
  ["table.delete_row", "table.delete_column"],
  ["table.merge", "table.split"],
  ["table.row_head", "table.row_body", "table.row_foot"],
  ["table.align_default", "table.align_left", "table.align_center", "table.align_right"],
];

/** A command's words in the table editor: the command list's, without
 * its "Table: " ("Insert a row above"). */
export function wordsOf(name: string): string {
  const t = (TITLES[name] ?? name).replace(/^Table: /, "");
  return t.charAt(0).toUpperCase() + t.slice(1);
}

/** What the table editor needs of the page. */
export interface GridHost {
  /** The keys of a command as the keyboard says them ("Shift-Cmd-Enter";
   * "" for none). */
  keys(name: string): string;
  /** An answer to what the person just did (status.ts's kinds). */
  say(text: string): void;
  /** Something that happened to the person's table or work that they did
   * not ask for: it stays until they acknowledge it. */
  event(text: string): void;
  /** The command the text's keymap gives a key, if one (one keystroke). */
  commandOf(e: KeyboardEvent): string | null;
  /** Whether the page shows one pane at a time (a phone). */
  narrow(): boolean;
}

type Cell = TableModel["cells"][number];
type Point = [number, number];

/** The tallest and widest a windowed grid's box is drawn: past it (a
 * million rows) the scroll bar moves through the table faster than the
 * box (Firefox draws no box taller than about 17.9 million pixels). */
const BOX_MOST = 15_000_000;

/** The most cells the core puts in an answer (csv.rs's
 * `MAX_ANSWER_CELLS`): a request asks for no more. */
const ANSWER_CELLS = 20_000;

/** A note's table of more cells than this is windowed (up to it the whole
 * is drawn: its columns as the browser makes them, its long lines
 * wrapped). Measured (e2e/tests/tableeditor.spec.ts, "by hand: a note's
 * large pipe tables"; the table in DESIGN, "A windowed grid"): drawn whole
 * in WebKit, the slowest, Enter takes 0.06 s at 2,000 cells, 0.2 s at
 * 5,000 and 0.4 s at 10,000, the most a note's table has. */
const WHOLE_CELLS = 2_000;

/** The most head rows of a windowed grid, which stay at the top as it
 * scrolls. */
const HEAD_MOST = 10;

/** The widest column's characters (csv.rs's `WIDTH_MOST`). */
const WIDTH_MOST = 40;

/** How many rows are the table's head, its first. */
const headRows = (m: TableModel): number => (m.parts[0]?.kind === "head" ? m.parts[0].rows : 0);

/** A windowed grid's measures, in pixels: a line of a row (a row of one
 * line's height), the head row's height, a character's width, and where
 * each column starts (one more than the columns: the last is the table's
 * width). */
interface Geometry {
  line: number;
  head: number;
  ch: number;
  x: Float64Array;
  /** The widths the places were made of (a column's characters). */
  widths: string;
}

/** A rectangle of the grid: its first and last row and column. */
interface Rect {
  r0: number;
  c0: number;
  r1: number;
  c1: number;
}

/** The commands of the keymap and of the command list that act on the
 * grid while it is open, and what each does (the text's keys that would
 * do the table's command in a grid table do it here too). */
const OPS: Readonly<Record<string, TableOp>> = {
  "table.insert_row_above": { do: "insert-row", below: false },
  "table.insert_row_below": { do: "insert-row", below: true },
  "line.new_below": { do: "insert-row", below: true },
  "table.delete_row": { do: "delete-row" },
  "delete.line": { do: "delete-row" },
  "table.move_row_up": { do: "move-row", down: false },
  "line.move_up": { do: "move-row", down: false },
  "table.move_row_down": { do: "move-row", down: true },
  "line.move_down": { do: "move-row", down: true },
  "table.insert_column_left": { do: "insert-column", right: false },
  "table.insert_column_right": { do: "insert-column", right: true },
  "table.delete_column": { do: "delete-column" },
  "table.move_column_left": { do: "move-column", right: false },
  "line.outdent": { do: "move-column", right: false },
  "table.move_column_right": { do: "move-column", right: true },
  "line.indent": { do: "move-column", right: true },
  "table.align_default": { do: "align", align: "default" },
  "table.align_left": { do: "align", align: "left" },
  "table.align_center": { do: "align", align: "center" },
  "table.align_right": { do: "align", align: "right" },
  "table.realign": { do: "realign" },
  "table.split": { do: "split" },
  "table.row_head": { do: "part", part: "head" },
  "table.row_body": { do: "part", part: "body" },
  "table.row_foot": { do: "part", part: "foot" },
};

/** A text being typed (a cell's, the caption's): written to the document
 * as it is typed, one request at a time, the newest text each time. */
interface Typing {
  /** The cell typed in, or null for the caption. */
  cell: Point | null;
  /** The text typed, the newest. */
  text: string;
  /** The text the document has (as last written). */
  written: string;
  /** Whether a request for it is on its way. */
  sending: boolean;
  /** Whether the next write begins a new step of undo. */
  first: boolean;
  /** The core could not be reached: the text waits here. */
  unwritten: boolean;
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, props: Partial<HTMLElementTagNameMap[K]> = {}, attrs: Record<string, string> = {}): HTMLElementTagNameMap[K] {
  const e = Object.assign(document.createElement(tag), props);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  return e;
}

/** The texts of a table's rows, or of its columns, each as one; the cell
 * at `own` with `text`. */
function linesOf(m: TableModel, by: "row" | "col", own?: Point, text?: string): string[] {
  const out: string[][] = Array.from({ length: by === "row" ? m.rows : m.columns.length }, () => []);
  for (const c of m.cells) out[c[by]]?.push(own !== undefined && c.row === own[0] && c.col === own[1] ? text! : c.text);
  return out.map((x) => JSON.stringify(x));
}

/** Where line `i` of `before` is in `after`: a line of the same texts,
 * with the lines before it, or those after it, as they were; or the only
 * one of these texts. Null: none, or not known which. */
function wentTo(before: string[], after: string[], i: number): number | null {
  const own = before[i];
  const more = after.length - before.length;
  if (after[i] === own && before.slice(0, i).every((x, k) => x === after[k])) return i;
  if (after[i + more] === own && before.slice(i + 1).every((x, k) => x === after[i + more + 1 + k])) return i + more;
  const first = after.indexOf(own!);
  return first >= 0 && first === after.lastIndexOf(own!) ? first : null;
}

/** The most cells copied at once, and filled by a paste: what the core
 * answers at once (`csv::MAX_ANSWER_CELLS`, measured in the grid). */
const MOST_COPIED = 20_000;

export class TableEditor {
  private view: EditorView | null = null;
  /** The table is a CSV or TSV file's whole text (`open`'s `csv`). */
  private csv = false;
  private model: TableModel | null = null;
  /** A place in the table, in the editor's text, followed through every
   * change of the text: where the core is asked. */
  private at = 0;
  /** The selection: where it began and where it is (points of the grid,
   * each covered by a cell). */
  private anchor: Point = [0, 0];
  private focus: Point = [0, 0];
  /** The cell being edited, and its text area. */
  private editing: { cell: Point; area: HTMLTextAreaElement; typing: Typing } | null = null;
  private caption: Typing | null = null;
  /** The table editor's requests, one after another. */
  private queue: Promise<void> = Promise.resolve();
  /** How many of its own edits are being applied (the text's changes then
   * are not another's). */
  private busy = 0;
  /** A reading of the table is asked for. */
  private reading = false;
  /** Taps grow the selection (the toolbar's switch, for a phone). */
  private extending = false;
  /** A mouse button held down on a cell: the selection follows it; and
  * whether it moved to another cell. */
  private dragging = false;
  private dragMoved = false;
  /** The pointer went down on the cell that was selected alone: the tap
   * (or click) edits it. */
  private tapOnActive = false;
  /** Texts typed that the core could not be given yet (offline). */
  private readonly unwritten = new Set<Typing>();
  /** Close was asked while a text could not be written. */
  private warnedUnwritten = false;
  /** Counts the openings: a close that waits for the core does not take
   * the focus from an editor opened again meanwhile. */
  private opened = 0;
  /** Where the caret was in the cell's text area when it lost the focus
   * (to the toolbar's "Line" button). */
  private caret: [number, number] = [0, 0];
  /** The text's undo and redo steps that are not the editor's (made
   * before it opened): undo and redo stop at them. */
  private undoBase = 0;
  private redoBase = 0;
  /** Where the lines of the cell being edited are in the text (the core's
   * answer), and the cell's text they hold: the formula at the caret is
   * found in the text's spans by them. */
  private lines: { cell: Point; text: string; at: [number, number][] } | null = null;
  /** The formula at the caret of the cell being edited, drawn under it. */
  private readonly drawn = liveMath();
  /** A windowed grid's measures, and its asking: a part
   * asked for, another to ask after it, the point to show when it comes. */
  private geo: Geometry | null = null;
  private fetching = false;
  private fetchAgain = false;
  private revealAfter: Point | null = null;
  /** A note's windowed table: the lines of its body before each of its
   * body's rows, and of all (`hold`). */
  private linesTo: number[] = [];

  private readonly tools: HTMLElement;
  private readonly scroll: HTMLElement;
  private readonly sheet: HTMLElement;
  private readonly probe: HTMLElement;
  private readonly table: HTMLTableElement;
  private readonly captionField: HTMLInputElement;
  /** The line's buttons, by the command's name (or `close`, `extend`,
   * `line`, `more`). */
  private readonly buttons = new Map<string, HTMLButtonElement>();
  /** A finger held on a cell: the menu opens when it has stayed (a long
   * press), and the tap that ends it does nothing more. */
  private press: { timer: ReturnType<typeof setTimeout>; x: number; y: number } | null = null;
  private pressed = false;

  constructor(
    private readonly panel: HTMLElement,
    private readonly host: GridHost,
  ) {
    panel.replaceChildren();
    // (a click on its empty space gives it the focus, where its keys are
    // heard, rather than to nothing)
    panel.tabIndex = -1;
    // The one line (DESIGN, "The table editor": always shown only what is
    // always needed; the rest in context, in the menu and in the command
    // list). After a button (done or refused) the focus is the active
    // cell's: macOS's WebKit gives a clicked button none.
    this.tools = el("div", { className: "te-tools" }, { role: "toolbar", "aria-label": "The table’s commands" });
    const button = (name: string, text: string, label: string, run: () => void, className = "") => {
      const b = el("button", { type: "button", textContent: text, className }, { "aria-label": label, "data-command": name });
      // Close, Undo and Redo are icons alone (DESIGN, "Icons"), their
      // words their names and tooltips; Merge, Split, Extend and Line
      // keep their words
      const drawn = LINE_ICONS[name];
      if (drawn !== undefined) iconButton(b, drawn, label);
      b.addEventListener("click", () => {
        run();
        this.refocus();
      });
      this.buttons.set(name, b);
      this.tools.append(b);
      return b;
    };
    button("close", "Close", "Close the table editor (Escape)", () => void this.close());
    // (a CSV file's grid is its view: the other view is its text)
    button("as-text", "Show as text", "Show as text (Escape)", () => void this.close()).hidden = true;
    for (const [name, text] of LINE) button(name, text, wordsOf(name), () => this.run(name));
    // a phone's substitutes for Shift and Option-Enter, on touch only (the
    // style sheet): Extend while no cell is edited, Line while one is
    const extend = button(
      "extend",
      "Extend",
      "Extend the selection: taps add cells to it",
      () => {
        this.extending = !this.extending;
        extend.setAttribute("aria-pressed", String(this.extending));
      },
      "te-touch",
    );
    extend.setAttribute("aria-pressed", "false");
    button("line", "Line", "A new line in the cell being edited (Option-Enter, Alt-Enter)", () => this.newLine(), "te-touch");
    // every table command, in the menu that is also the cell's own
    const more = el("button", { type: "button", className: "te-more" }, { "aria-haspopup": "menu", "aria-expanded": "false", "data-command": "more" });
    iconButton(more, "dots", "More of the table’s commands");
    more.addEventListener("click", () => {
      if (menuOpen()) closeMenu();
      else this.openMenu(more);
    });
    this.buttons.set("more", more);
    this.tools.append(more);
    // the caption, part of the table: under the grid, where the preview
    // shows it, edited in place
    this.captionField = el("input", { type: "text", className: "te-caption", placeholder: "Add caption", spellcheck: true }, { "aria-label": "The table’s caption" });
    this.captionField.addEventListener("input", () => {
      this.endEdit();
      this.typed(this.captionTyping(), this.captionField.value);
    });
    this.captionField.addEventListener("keydown", (e) => {
      if (e.isComposing) return;
      if (e.key === "Escape" || e.key === "Enter" || e.key === "ArrowUp") {
        e.preventDefault();
        e.stopPropagation();
        this.focusActive();
      }
    });
    this.table = el("table", {}, { role: "grid", "aria-label": "The table’s cells", "aria-multiselectable": "true" });
    // (the table's own focus: a windowed grid's active cell may not be
    // drawn, and the keys are heard here meanwhile)
    this.table.tabIndex = -1;
    this.scroll = el("div", { className: "te-scroll" });
    this.sheet = el("div", { className: "te-sheet" });
    // (a windowed grid's measures: a character and a line of a row in the
    // cells' font)
    this.probe = el("span", { className: "te-probe", textContent: "0".repeat(10) }, { "aria-hidden": "true" });
    this.sheet.append(this.table, this.captionField, this.probe);
    this.scroll.append(this.sheet);
    panel.append(this.tools, this.scroll);
    this.scroll.addEventListener("scroll", () => this.scrolled(), { passive: true });
    new ResizeObserver(() => this.scrolled()).observe(this.scroll);
    this.table.addEventListener("keydown", (e) => this.key(e));
    this.table.addEventListener("click", (e) => this.click(e));
    this.table.addEventListener("dblclick", (e) => this.doubleClick(e));
    this.table.addEventListener("pointerdown", (e) => {
      const p = this.cellOf(e.target);
      this.dragMoved = false;
      this.tapOnActive = false;
      if (p === null || (this.editing !== null && same(this.editing.cell, p))) return;
      const r = this.rect();
      const active = this.activePoint();
      const c = this.cellAt(p);
      this.tapOnActive = r.r0 === r.r1 && r.c0 === r.c1 && active !== null && c !== null && same(active, [c.row, c.col]) && !this.extending && !e.shiftKey;
      if (e.pointerType === "mouse" && e.button === 0 && !e.shiftKey && !this.extending && !this.tapOnActive) {
        this.dragging = true;
        this.endEdit();
        this.moveTo(p, false);
      }
    });
    this.table.addEventListener("pointerover", (e) => {
      const p = this.cellOf(e.target);
      if (!this.dragging || p === null || same(p, this.focus)) return;
      this.dragMoved = true;
      this.focus = p;
      this.showSelection();
    });
    window.addEventListener("pointerup", () => (this.dragging = false));
    // the cell's menu: a right-click (or the browser's menu key), a long
    // press on touch; the cell joins the selection first (as a
    // spreadsheet's), and a cell's text area keeps the system's menu
    this.table.addEventListener("contextmenu", (e) => {
      const p = this.cellOf(e.target);
      if (p === null || (this.editing !== null && e.target === this.editing.area)) return;
      e.preventDefault();
      this.cancelPress();
      if (menuOpen()) return;
      this.menuOn(p, e.clientX, e.clientY);
    });
    this.table.addEventListener("pointerdown", (e) => {
      const p = this.cellOf(e.target);
      this.cancelPress();
      this.pressed = false;
      if (e.pointerType !== "touch" || p === null || (this.editing !== null && same(this.editing.cell, p))) return;
      const { clientX: x, clientY: y } = e;
      this.press = {
        x,
        y,
        timer: setTimeout(() => {
          this.press = null;
          this.pressed = true;
          this.menuOn(p, x, y);
        }, 500),
      };
    });
    this.table.addEventListener("pointermove", (e) => {
      if (this.press !== null && Math.hypot(e.clientX - this.press.x, e.clientY - this.press.y) > 10) this.cancelPress();
    });
    for (const name of ["pointerup", "pointercancel"]) this.table.addEventListener(name, () => this.cancelPress());
    // a block of cells copied and pasted (cellblock.ts). Firefox's and
    // WebKit's events go where the page's selection is, which is the text
    // behind the grid (or the body), not the focused cell: they are heard
    // on the document before the text hears them, and kept from it, or a
    // paste on a cell would also type into the note. WebKit asks first
    // whether a place that takes no text has them (`beforecopy`,
    // `beforepaste`).
    const clipboard = (name: string, take: (e: Event) => void) =>
      document.addEventListener(
        name,
        (e) => {
          if (!this.onGrid()) return;
          e.preventDefault();
          e.stopImmediatePropagation();
          take(e);
        },
        true,
      );
    clipboard("beforecopy", () => {});
    clipboard("beforepaste", () => {});
    clipboard("copy", (e) => this.copy(e as ClipboardEvent));
    // (a cut does nothing: kept from the text behind)
    clipboard("cut", () => {});
    clipboard("paste", (e) => this.paste(e as ClipboardEvent));
    // the text's keys for the table's commands (undo, a row moved) act from
    // a cell, a button or the panel, not where something is typed (Escape
    // is the page's while the editor is open: `escape`)
    panel.addEventListener("keydown", (e) => {
      if (e.defaultPrevented || e.isComposing) return;
      const at = e.target instanceof HTMLElement ? e.target : null;
      if (at !== null && /^(INPUT|TEXTAREA|SELECT)$/.test(at.tagName)) return;
      const name = this.host.commandOf(e);
      if (name !== null && this.run(name)) e.preventDefault();
    });
    // (the renderer of formulas arrived: the one at the caret drawn)
    math.listen(() => this.showMath());
  }

  isOpen(): boolean {
    return this.view !== null;
  }

  /** Whether Undo (`back`) or Redo has a step of the editor's own left
   * (`run`'s rule: the text's steps from before it opened are not its
   * own), for the menus. */
  canStep(back: boolean): boolean {
    const view = this.view;
    if (view === null || view.state.readOnly) return false;
    return back ? undoDepth(view.state) > this.undoBase : redoDepth(view.state) > this.redoBase;
  }

  /** Whether what is open is a CSV file's grid. */
  isCsv(): boolean {
    return this.view !== null && this.csv;
  }

  /** Opens the table at the editor's cursor (a pipe table or a grid
   * table), the cell the cursor is in selected; outside a table, a new
   * one is made after the block the cursor is in (one step of undo), and
   * opened on its first cell. `csv`: the text is a CSV or TSV file, one
   * table (a file too large for the grid stays text, and the core's words
   * say why). */
  async open(view: EditorView, csv = false): Promise<boolean> {
    if (this.view === view) {
      this.focusActive();
      return true;
    }
    if (this.view !== null) this.dismiss(undefined, "opened on another note");
    if (!csv && tableAt(view.state, view.state.selection.main.head) === null) {
      if (view.state.readOnly) return false;
      // (the core says why where it cannot make one: in code)
      const made = await ask(view, view.state.selection.main.head, { do: "new" });
      if (made === null || typeof made !== "object") return false;
    }
    const head = view.state.selection.main.head;
    let why = "";
    let tooLarge = false;
    const a = await readTable(view, head, undefined, (w, large) => ((why = w), (tooLarge = large)));
    if (a === "offline") {
      record("refused", { mode: "table-editor", why: "offline" });
      this.host.say("The table editor needs the server, which is not reachable.");
      return false;
    }
    if (csv && (a === null || a === "refused" || a.table === undefined)) {
      record("refused", { mode: "table-editor", why: "csv not read" });
      this.host.say(why || "This file cannot be shown as a table: it is shown as text.");
      return false;
    }
    if (a === null || a === "refused" || a.table === undefined) {
      record("refused", { mode: "table-editor", why: "not read as cells" });
      // (a table too large: the core's words, which say its size)
      this.host.say(tooLarge ? why : "This table cannot be read as cells (its lines do not line up): it stays as text.");
      return false;
    }
    this.view = view;
    this.csv = csv;
    this.opened++;
    this.at = a.table.from;
    this.anchor = this.focus = a.cell ?? [0, 0];
    this.hold(a.table);
    this.editing = null;
    this.caption = null;
    this.unwritten.clear();
    this.warnedUnwritten = false;
    this.extending = false;
    this.buttons.get("extend")?.setAttribute("aria-pressed", "false");
    // (the keys in the names: a person's keymap may have changed)
    for (const [name] of LINE) {
      const k = this.keysOf(name);
      this.buttons.get(name)?.setAttribute("title", k === "" ? wordsOf(name) : `${wordsOf(name)} (${k})`);
    }
    const k = this.host.keys("table.menu");
    this.buttons.get("more")?.setAttribute("title", k === "" ? "More of the table’s commands" : `More of the table’s commands (${k})`);
    // (a CSV file's undo is the whole text's: its text is the table)
    this.undoBase = csv ? 0 : undoDepth(view.state);
    this.redoBase = csv ? 0 : redoDepth(view.state);
    this.buttons.get("close")!.hidden = csv;
    this.buttons.get("as-text")!.hidden = !csv;
    this.captionField.hidden = csv;
    this.lines = null;
    this.panel.hidden = false;
    document.body.dataset["tableEditor"] = "";
    document.addEventListener("keydown", this.escape, true);
    window.addEventListener("blur", this.left);
    document.addEventListener("focusout", this.left, true);
    document.addEventListener("focusin", this.left, true);
    this.render();
    this.focusActive();
    record("opened", { mode: "table-editor", rows: a.table.rows, cols: a.table.columns.length });
    return true;
  }

  /** Escape, wherever the focus is while the editor is open (on nothing,
   * the panel, a button, the text beneath), closes it; a text being typed
   * in (a cell's, the caption's) and a dialog over the page (the command
   * list) take it first. */
  private readonly escape = (e: KeyboardEvent): void => {
    if (e.key !== "Escape" || e.isComposing || e.defaultPrevented || this.view === null) return;
    const t = e.target instanceof Element ? e.target : null;
    if (t !== null && (t === this.captionField || t === this.editing?.area)) return;
    if (document.querySelector("dialog[open]") !== null || menuOpen()) return;
    e.preventDefault();
    e.stopPropagation();
    void this.close();
  };

  /** The focus moved: if into the preview's frame (a click there), it
   * comes back to the active cell, since a key pressed in the frame is
   * not heard here (WebKit runs none of this page's listeners in a
   * document whose scripts are off); if into the text under the panel (a
   * click in the preview moves the text's cursor there), too: what is
   * typed would go where it cannot be seen. */
  private readonly left = (): void => {
    setTimeout(() => {
      const view = this.view;
      const a = document.activeElement;
      if (view !== null && (a instanceof HTMLIFrameElement || view.dom.contains(a))) this.focusActive();
    }, 0);
  };

  /** The focus back on the active cell (or the text being edited) after
   * an action, unless the person put it somewhere of their own meanwhile
   * (the caption, outside the panel). */
  private refocus(): void {
    if (this.view === null) return;
    const a = document.activeElement;
    const lost = a === null || a === document.body || a === this.panel || a instanceof HTMLIFrameElement;
    const ours = a instanceof HTMLElement && this.panel.contains(a) && a !== this.captionField && !(a instanceof HTMLTextAreaElement);
    if (lost || ours) this.focusActive();
  }

  /** Closes it (Escape, Close): back to the text, the cursor at the end
   * of the text of the cell that was selected. What is being typed is
   * written first; what cannot be (offline) keeps the panel open once. */
  async close(): Promise<void> {
    const view = this.view;
    if (view === null) return;
    this.endEdit();
    await this.queue;
    if (this.unwritten.size > 0 && !this.warnedUnwritten) {
      this.warnedUnwritten = true;
      record("refused", { mode: "table-editor", why: "close: typing not written" });
      this.host.say("What you typed in the table is not written yet: the server is not reachable. It is written when the server is back; close again to leave it.");
      return;
    }
    const cell = this.activeCell();
    const at = this.at;
    this.dismiss(undefined, "closed by the person");
    // the text has the focus at once (nothing typed is lost meanwhile);
    // the cursor goes into the cell when the core says where, unless
    // something was typed or the cursor moved before then
    document.body.dataset["tableEditorClosing"] = "";
    if (!this.host.narrow()) view.focus();
    const before = view.state;
    const opened = this.opened;
    const a = cell === null ? null : await readTable(view, at, [cell.row, cell.col]);
    delete document.body.dataset["tableEditorClosing"];
    if (!view.dom.isConnected || this.opened !== opened) return;
    if (view.state.doc !== before.doc || !view.state.selection.eq(before.selection)) return;
    const pos = a !== null && typeof a === "object" && a.cursor !== null ? a.cursor[0] : Math.min(at, view.state.doc.length);
    view.dispatch({ selection: { anchor: pos }, scrollIntoView: true });
  }

  /** Closes it at once, without going back to the text (another note);
   * `why`, said, when it was open and the person did not close it: an
   * event, which stays (DESIGN, "Messages"). `reason` is what the event
   * record says when there is no `why`. Whether it was open. */
  dismiss(why?: string, reason = "dismissed"): boolean {
    const was = this.view !== null;
    if (was) closeMenu();
    this.view = null;
    this.model = null;
    this.editing = null;
    this.caption = null;
    this.lines = null;
    this.unwritten.clear();
    this.panel.hidden = true;
    delete document.body.dataset["tableEditor"];
    document.removeEventListener("keydown", this.escape, true);
    window.removeEventListener("blur", this.left);
    document.removeEventListener("focusout", this.left, true);
    document.removeEventListener("focusin", this.left, true);
    this.drawn.dom.remove();
    this.table.replaceChildren();
    this.unwindow();
    this.revealAfter = null;
    if (was) record("closed", { mode: "table-editor", why: why ?? reason });
    if (was && why !== undefined) this.host.event(`The table editor closed: ${why}.`);
    return was;
  }

  /** The editor's text changed: the place followed; a change that is not
   * this editor's own reads the table again. The steps of undo that are
   * not the editor's are fewer when the text's history lost some (others'
   * changes map them away; a new change empties the redo). */
  editorUpdated(u: ViewUpdate): void {
    if (this.view === null || u.view !== this.view) return;
    this.undoBase = Math.min(this.undoBase, undoDepth(u.state));
    this.redoBase = Math.min(this.redoBase, redoDepth(u.state));
    if (u.docChanged) {
      this.at = u.changes.mapPos(this.at, 1);
      if (this.lines !== null) this.lines.at = this.lines.at.map(([a, b]) => [u.changes.mapPos(a, -1), u.changes.mapPos(b, 1)]);
      if (this.busy === 0) this.readAgain();
    }
    // (the spans of a formula typed come after the text)
    if (this.editing !== null) this.showMath();
  }

  /** Runs a command of the keymap or of the command list on the grid;
   * false when it is not one of the grid's. */
  run(name: string): boolean {
    const view = this.view;
    if (view === null) return false;
    if (name === "table.open_editor") {
      this.focusActive();
      return true;
    }
    if (name === "table.menu") {
      this.endEdit();
      const p = this.activePoint();
      const td = p === null ? null : this.tdOf(p);
      if (td !== null) this.openMenu(td);
      return true;
    }
    if (name === "edit.undo" || name === "edit.redo") {
      this.endEdit();
      // (after what is being written: the step it makes is undone too)
      void this.enqueue(async () => {
        if (this.view !== view) return;
        const back = name === "edit.undo";
        // only the editor's own steps: the text's before it opened are the
        // text's (undoing the table's making would close it)
        const left = back ? undoDepth(view.state) - this.undoBase : redoDepth(view.state) - this.redoBase;
        if (left > 0) (back ? undo : redo)(view);
        else {
          record("refused", { mode: "table-editor", command: name, why: "no step of its own left" });
          this.host.say(
            !back
              ? "Nothing more to redo in the table editor."
              : this.csv
                ? "Nothing more to undo."
                : "Nothing more to undo in the table editor: the table is as it was when the editor opened. Close it (Escape) to undo in the text.",
          );
        }
        this.refocus();
      });
      return true;
    }
    if (name === "table.next_cell" || name === "table.previous_cell") {
      this.step(name === "table.next_cell");
      return true;
    }
    if (name === "table.merge") {
      this.endEdit();
      const r = this.rect();
      if (r.r0 === r.r1 && r.c0 === r.c1) {
        record("refused", { mode: "table-editor", command: name, why: "one cell selected" });
        this.host.say("Select the cells to merge first: Shift with the arrows, or Extend and a tap.");
        return true;
      }
      const cell = this.model?.cells.find((c) => c.row === r.r0 && c.col === r.c0) ?? null;
      if (cell !== null && cell.rows === r.r1 - r.r0 + 1 && cell.cols === r.c1 - r.c0 + 1) {
        record("refused", { mode: "table-editor", command: name, why: "one cell already" });
        this.host.say("The selection is one cell already.");
        return true;
      }
      this.operate({ do: "merge", rows: r.r1 - r.r0 + 1, cols: r.c1 - r.c0 + 1 }, [r.r0, r.c0]);
      return true;
    }
    const op = OPS[name];
    if (op === undefined) return false;
    this.endEdit();
    // (a CSV file's selection of several rows: they are deleted together)
    const r = this.rect();
    if (op.do === "delete-row" && this.csv && r.r1 > r.r0) {
      this.operate({ do: "delete-rows", rows: r.r1 - r.r0 + 1 }, [r.r0, this.focus[1]]);
      return true;
    }
    this.operate(op);
    return true;
  }

  // ---- the requests

  private enqueue(job: () => Promise<void>): Promise<void> {
    const next = this.queue.then(job).catch(() => {});
    this.queue = next;
    return next;
  }

  /** The table editor's flags for a cell. */
  private flags(cell: Point) {
    const window = this.csv ? this.wanted() : undefined;
    return { cell, "keep-pipe": true, "read-after": true, ...(window === undefined ? {} : { window }) } as const;
  }

  /** An operation on the selected cell (or `cell`): its edit applied as
   * one step of undo, the grid the table after it. */
  private operate(op: TableOp, cell?: Point, block?: [number, number]): void {
    void this.enqueue(async () => {
      const view = this.view;
      const c = cell ?? this.activePoint();
      if (view === null || c === null) return;
      this.busy++;
      let r;
      try {
        r = await ask(view, this.at, op, { flags: this.flags(c), accept: (a) => this.accept(a) });
      } finally {
        this.busy--;
      }
      if (this.view !== view) return;
      if (r !== null && typeof r === "object") {
        this.took(r.answer, r.moved);
        if (r.answer.cell !== undefined) {
          const [row, col] = (this.anchor = this.focus = r.answer.cell);
          // (what was pasted is selected, its first cell the active one)
          if (block !== undefined) this.anchor = [row + block[0] - 1, col + block[1] - 1];
        }
        this.render();
        this.focusActive();
      } else {
        this.refocus();
        // (refused, perhaps as too large: read again, so that a table past
        // the bound goes to its text, saying why)
        if (r === "refused") this.readAgain();
      }
    });
  }

  /** The edit is to be applied: what a pipe table's conversion changes is
   * said here (the one place where it could be asked first instead). */
  private accept(a: TableAnswer): boolean {
    const why = a["became-grid"];
    if (why === undefined) return true;
    let words = `The table is a grid table now: a pipe table cannot hold ${why}.`;
    const odd = a.misfits ?? [];
    if (odd.length > 0) {
      const named = odd.map(([r, c]) => `row ${r + 1}, column ${c + 1}`).join("; ");
      words += ` In a grid table ${odd.length === 1 ? "the cell" : "the cells"} at ${named} may not read as before (an image alone, --- alone, or HTML that begins a block): look at the preview.`;
    }
    // (what was done to the person's table that they did not ask for: it
    // stays until they have seen it)
    this.host.event(words);
    return true;
  }

  /** The table as the core read it after this editor's edit; read again
   * when the text changed meanwhile by other means. */
  private took(a: TableAnswer, moved: boolean): void {
    if (a.table !== undefined && !moved) {
      this.hold(a.table);
      this.at = a.table.from;
      this.tookLines(a);
    } else this.readAgain();
  }

  /** Where the lines of the cell being edited are, from an answer of the
   * core that has them, and the formula at the caret drawn again. */
  private tookLines(a: TableAnswer): void {
    const e = this.editing;
    const c = a.cell;
    const at = a["cell-lines"];
    if (e === null || c === undefined || at === undefined || !same(e.cell, c)) return;
    const text = a.table?.cells.find((x) => x.row === c[0] && x.col === c[1])?.text;
    if (text === undefined) return;
    this.lines = { cell: c, text, at };
    this.showMath();
  }

  /** Reads the table again (the text changed by other means: undo,
   * another page), after what waits. */
  private readAgain(): void {
    if (this.reading) return;
    this.reading = true;
    void this.enqueue(async () => {
      this.reading = false;
      const view = this.view;
      if (view === null) return;
      const at = () => Math.min(this.at, view.state.doc.length);
      let why = "";
      let tooLarge = false;
      const window = () => (this.csv ? this.wanted() : undefined);
      let a = await readTable(view, at, undefined, (w, large) => ((why = w), (tooLarge = large)), window);
      // (once more, a moment later: another page's typing on its way)
      if (a === "refused") {
        await new Promise((r) => setTimeout(r, 200));
        if (this.view === view) a = await readTable(view, at, undefined, (w, large) => ((why = w), (tooLarge = large)), window);
      }
      if (this.view !== view) return;
      if (a === "offline" || a === null) return;
      if ((a === "refused" || a.table === undefined) && this.csv) {
        // (the file grew past what the grid shows: its text, saying why)
        this.dismiss(undefined, "csv not read");
        this.host.event(why || "This file cannot be shown as a table any more: it is shown as text.");
        if (!this.host.narrow()) view.focus();
        return;
      }
      if ((a === "refused" || a.table === undefined) && tooLarge) {
        // (the table grew past the bound by other means: the core's words)
        this.dismiss(undefined, "too large");
        this.host.event(why);
        if (!this.host.narrow()) view.focus();
        return;
      }
      if (a === "refused" || a.table === undefined) {
        this.dismiss("the table is not in the note any more (it was changed or removed elsewhere)");
        if (!this.host.narrow()) view.focus();
        return;
      }
      if (!this.follow(a.table)) {
        this.dismiss("the cell you were typing in is not in the table any more, or moved (the table was changed elsewhere)");
        if (!this.host.narrow()) view.focus();
        return;
      }
      this.hold(a.table);
      this.at = a.table.from;
      this.render();
      // (typed while the table was being read: written in its cell)
      if (this.editing !== null) this.typed(this.editing.typing, this.editing.area.value);
    });
  }

  private captionTyping(): Typing {
    if (this.caption === null) {
      const now = this.model?.caption?.text ?? "";
      this.caption = { cell: null, text: now, written: now, sending: false, first: true, unwritten: false };
    }
    return this.caption;
  }

  /** A text typed (a cell's, the caption's): written now, or after the
   * request on its way, the newest text then. */
  private typed(t: Typing, text: string): void {
    t.text = text;
    if (t.sending || text === t.written) return;
    t.sending = true;
    void this.enqueue(async () => {
      const view = this.view;
      try {
        for (;;) {
          const now = t.text;
          if (view === null || this.view !== view || now === t.written) return;
          // (the table is to be read again, its cells perhaps elsewhere:
          // written after that, `readAgain`)
          if (this.reading && t.cell !== null && this.editing?.typing === t) return;
          const cell = t.cell ?? this.activePoint() ?? [0, 0];
          const op: TableOp = t.cell === null ? { do: "caption", text: now } : { do: "set-text", text: now };
          this.busy++;
          let r;
          try {
            r = await ask(view, this.at, op, {
              flags: this.flags(cell),
              typing: "input.type",
              isolate: t.first,
              offline: "The server is not reachable: what you type in the table waits here and is written when it is back.",
              accept: (a) => this.accept(a),
            });
          } finally {
            this.busy--;
          }
          if (r === "offline") {
            t.unwritten = true;
            this.unwritten.add(t);
            setTimeout(() => this.typed(t, t.text), 2000);
            return;
          }
          t.unwritten = false;
          this.unwritten.delete(t);
          if (r === null || r === "refused") return;
          t.first = false;
          t.written = now;
          this.took(r.answer, r.moved);
          // (the cell's text area stays; the rest is drawn after the edit)
        }
      } finally {
        t.sending = false;
      }
    });
  }

  // ---- the grid

  /** The cell that covers a point. */
  private cellAt(p: Point): Cell | null {
    const [r, c] = p;
    const m = this.model;
    const found = m?.cells.find((x) => x.row <= r && r < x.row + x.rows && x.col <= c && c < x.col + x.cols) ?? null;
    // (a windowed grid's cell that is not drawn: every cell of a CSV file
    // is one row and column)
    if (found === null && m?.window !== undefined && r >= 0 && r < m.rows && c >= 0 && c < m.columns.length) return { row: r, col: c, rows: 1, cols: 1, text: "" };
    return found;
  }

  private activeCell(): Cell | null {
    return this.cellAt(this.focus);
  }

  private activePoint(): Point | null {
    const c = this.activeCell();
    return c === null ? null : [c.row, c.col];
  }

  /** The selection's rectangle, grown until no cell is partly in it. */
  private rect(): Rect {
    const r: Rect = {
      r0: Math.min(this.anchor[0], this.focus[0]),
      r1: Math.max(this.anchor[0], this.focus[0]),
      c0: Math.min(this.anchor[1], this.focus[1]),
      c1: Math.max(this.anchor[1], this.focus[1]),
    };
    // (a CSV file has no merged cells)
    const cells = this.csv ? [] : (this.model?.cells ?? []);
    for (let grew = true; grew; ) {
      grew = false;
      for (const c of cells) {
        const meets = c.row <= r.r1 && r.r0 < c.row + c.rows && c.col <= r.c1 && r.c0 < c.col + c.cols;
        if (!meets) continue;
        const [a, b, x, y] = [Math.min(r.r0, c.row), Math.max(r.r1, c.row + c.rows - 1), Math.min(r.c0, c.col), Math.max(r.c1, c.col + c.cols - 1)];
        if (a !== r.r0 || b !== r.r1 || x !== r.c0 || y !== r.c1) {
          Object.assign(r, { r0: a, r1: b, c0: x, c1: y });
          grew = true;
        }
      }
    }
    return r;
  }

  /** The part of the table a row is in. */
  private partOf(row: number): { kind: "head" | "body" | "foot"; start: number; rows: number } | null {
    let start = 0;
    for (const p of this.model?.parts ?? []) {
      if (row < start + p.rows) return { kind: p.kind, start, rows: p.rows };
      start += p.rows;
    }
    return null;
  }

  /** A cell's element. */
  private cellDrawn(m: TableModel, c: Cell, head: boolean): HTMLTableCellElement {
    const td = document.createElement(head ? "th" : "td");
    td.setAttribute("role", head ? "columnheader" : "gridcell");
    td.dataset["row"] = String(c.row);
    td.dataset["col"] = String(c.col);
    td.setAttribute("aria-colindex", String(c.col + 1));
    if (c.rows > 1) td.rowSpan = c.rows;
    if (c.cols > 1) td.colSpan = c.cols;
    td.tabIndex = -1;
    const align = m.columns[c.col]?.align ?? "default";
    if (align !== "default") td.style.textAlign = align;
    td.append(el("span", { className: "te-text", textContent: c.text }));
    return td;
  }

  /** The caption as the model has it, under the grid wherever the source
   * has it (not while it is typed in). */
  private showCaption(m: TableModel): void {
    if (document.activeElement === this.captionField) return;
    this.captionField.value = m.caption?.text ?? "";
    this.caption = null;
  }

  /** Draws the grid (and the caption) from the model; the selection kept
   * within it; a cell being edited keeps its text area. */
  private render(): void {
    const m = this.model;
    if (m === null) return;
    if (m.window !== undefined) {
      this.renderWindow(m, m.window);
      return;
    }
    this.unwindow();
    const nc = m.columns.length;
    const clamp = (p: Point): Point => [Math.max(0, Math.min(p[0], m.rows - 1)), Math.max(0, Math.min(p[1], nc - 1))];
    this.anchor = clamp(this.anchor);
    this.focus = clamp(this.focus);
    const byRow = new Map<number, Cell[]>();
    for (const c of m.cells) {
      const list = byRow.get(c.row) ?? [];
      list.push(c);
      byRow.set(c.row, list);
    }
    const sections: HTMLTableSectionElement[] = [];
    let row = 0;
    for (const part of m.parts) {
      const sec = document.createElement(part.kind === "head" ? "thead" : part.kind === "foot" ? "tfoot" : "tbody");
      sec.className = `te-${part.kind}`;
      for (let r = row; r < row + part.rows; r++) {
        const tr = el("tr", {}, { role: "row", "aria-rowindex": String(r + 1) });
        for (const c of byRow.get(r) ?? []) tr.append(this.cellDrawn(m, c, part.kind === "head"));
        sec.append(tr);
      }
      sections.push(sec);
      row += part.rows;
    }
    // (the focus on a cell, which is drawn again, goes to its new one)
    const onCell = document.activeElement instanceof HTMLElement && this.table.contains(document.activeElement) && document.activeElement.dataset["row"] !== undefined;
    this.table.setAttribute("aria-rowcount", String(m.rows));
    this.table.setAttribute("aria-colcount", String(nc));
    const held = this.redraw(sections);
    this.showCaption(m);
    this.keepEditing(held);
    this.showSelection();
    if (onCell) this.focusActive();
  }

  /** The caret of the cell being edited, if it has the focus: asked
   * before the grid is drawn again, which takes its text area out of the
   * page, and the focus with it. */
  private caretHeld(): [number, number] | null {
    const area = this.editing?.area;
    return area !== undefined && document.activeElement === area ? [area.selectionStart, area.selectionEnd] : null;
  }

  /** The table's rows replaced by `sections`. While a cell is edited and
   * the table has the same cells as before (another page typed, in it or
   * elsewhere), only the other cells are: the text area is not touched, so
   * that no key and no input method's composition in it is lost. Else the
   * caret to give back (`keepEditing`). */
  private redraw(sections: HTMLTableSectionElement[]): [number, number] | null {
    const held = this.caretHeld();
    const e = this.editing;
    const td = e === null ? null : this.tdOf(e.cell);
    const old = [...this.table.rows];
    const rows = sections.flatMap((x) => [...x.rows]);
    const shape = (x: HTMLTableCellElement) => [x.tagName, x.dataset["row"], x.dataset["col"], x.rowSpan, x.colSpan].join();
    const alike =
      td !== null &&
      td.contains(e!.area) &&
      this.table.children.length === sections.length &&
      old.length === rows.length &&
      old.every((a, i) => {
        const b = rows[i]!;
        return a.parentElement!.className === b.parentElement!.className && a.sectionRowIndex === b.sectionRowIndex && [...a.cells].map(shape).join(";") === [...b.cells].map(shape).join(";");
      });
    if (!alike) {
      this.table.replaceChildren(...sections);
      return held;
    }
    old.forEach((a, i) => {
      const cells = [...rows[i]!.cells];
      [...a.cells].forEach((x, j) => {
        if (x === td) x.style.textAlign = cells[j]!.style.textAlign;
        else x.replaceWith(cells[j]!);
      });
    });
    return null;
  }

  /** A cell being edited keeps its text area, and its caret (`held`) when
   * the grid is drawn again; one that is not drawn any more (a windowed
   * grid scrolled away from it) ends, what was typed written already. */
  private keepEditing(held: [number, number] | null): void {
    const e = this.editing;
    if (e === null) return;
    const td = this.tdOf(e.cell);
    if (td === null) {
      this.editing = null;
      return;
    }
    if (!td.contains(e.area)) td.replaceChildren(e.area);
    td.classList.add("te-editing");
    if (held !== null) {
      e.area.focus({ preventScroll: true });
      e.area.setSelectionRange(...held);
    }
  }

  /** The table read again is `next`: the cell being edited, known by its
   * place, is where its row and its column are now (another page may have
   * added, moved or taken away some). False: that cannot be told, and what
   * is typed must not be written over another cell. */
  private follow(next: TableModel): boolean {
    const e = this.editing;
    const m = this.model;
    if (e === null || m === null) return true;
    const size = m.rows === next.rows && m.columns.length === next.columns.length;
    // (of a windowed grid the cells drawn: a row not drawn is as an empty one)
    const [r, c] = e.cell;
    const text = e.typing.written;
    if (size && next.cells.some((x) => x.row === r && x.col === c && x.text === text)) return true;
    const row = wentTo(linesOf(m, "row", e.cell, text), linesOf(next, "row"), r);
    const col = m.columns.length === next.columns.length ? c : wentTo(linesOf(m, "col", e.cell, text), linesOf(next, "col"), c);
    // (columns added: no row has the same texts, and the other way round)
    const at: Point | null = m.columns.length === next.columns.length ? (row === null ? null : [row, c]) : m.rows === next.rows && col !== null ? [r, col] : null;
    // (the same cell typed in by both: the last to type has it, as in the text)
    if (at === null) return size;
    if (at[0] !== r || at[1] !== c) {
      e.cell = e.typing.cell = at;
      this.anchor = this.focus = at;
      this.lines = null;
    }
    return true;
  }

  // ---- a windowed grid (DESIGN, "A windowed grid")

  /** Takes the table the core answered. A note's, which comes whole, is
   * given the part of it to draw when it has many cells (and stays
   * windowed while it is open), its columns' widths and its rows' lines
   * counted as csv.rs counts a file's; the part is the one drawn before,
   * for the scroll to move. */
  private hold(m: TableModel): void {
    const was = this.model?.window;
    this.model = m;
    if (this.csv) return;
    if (m.cells.length <= WHOLE_CELLS && this.geo === null) return;
    const head = headRows(m);
    if (head > HEAD_MOST || m.cells.some((c) => c.rows > 1)) return;
    const lines = new Array<number>(m.rows).fill(1);
    const widths = new Array<number>(m.columns.length).fill(0);
    for (const c of m.cells) {
      const own = c.text.split("\n");
      lines[c.row] = Math.max(lines[c.row]!, own.length);
      if (c.cols === 1) for (const l of own) widths[c.col] = Math.max(widths[c.col]!, Math.min(WIDTH_MOST, l.length));
    }
    m.columns.forEach((c, i) => (c.width = widths[i]!));
    this.linesTo = [0];
    for (let r = head; r < m.rows; r++) this.linesTo.push(this.linesTo[r - head]! + lines[r]!);
    m.window = this.cut(
      m,
      was === undefined ? { row: this.focus[0] - 50, rows: 100, columns: [0, m.columns.length] } : { row: was.rows[0], rows: was.rows[1] - was.rows[0], columns: was.columns },
    );
  }

  /** The part of a note's table `ask` asks for, as the core answers a CSV
   * file's (every column where cells are merged across some). */
  private cut(m: TableModel, ask: TableWindowAsk): TableWindow {
    const to = this.linesTo;
    const head = headRows(m);
    const nc = m.columns.length;
    let r = ask.row ?? 0;
    if (ask.line !== undefined) {
      // (the last row that starts at the line or before it)
      let hi = m.rows - 1 - head;
      let lo = 0;
      while (lo < hi) {
        const mid = (lo + hi + 1) >> 1;
        if (to[mid]! <= ask.line) lo = mid;
        else hi = mid - 1;
      }
      r = head + lo;
    }
    const r0 = Math.max(head, Math.min(r, m.rows - 1));
    const r1 = Math.min(m.rows, r0 + ask.rows);
    const c0 = Math.min(ask.columns[0], nc - 1);
    const merged = m.cells.some((c) => c.cols > 1);
    return {
      rows: [r0, r1],
      columns: merged ? [0, nc] : [c0, Math.max(c0 + 1, Math.min(nc, ask.columns[1]))],
      before: to[r0 - head]!,
      lines: to[m.rows - head]!,
      heights: Array.from({ length: Math.max(0, r1 - r0) }, (_, i) => to[r0 - head + i + 1]! - to[r0 - head + i]!),
    };
  }

  /** Back to a grid drawn whole (a note's table). */
  private unwindow(): void {
    this.panel.classList.remove("te-windowed");
    this.geo = null;
    this.table.removeAttribute("style");
    this.sheet.removeAttribute("style");
  }

  /** The measures of a windowed grid of `m`: a character and a line from
   * the probe (a line of a row is the line, its padding and its border;
   * the drawing corrects it), the columns' places from their widths (a
   * column's widest line, 3 to 32 characters, with its padding). */
  private measure(m: TableModel): Geometry {
    const widths = m.columns.map((c) => c.width).join(",");
    const box = this.probe.getBoundingClientRect();
    const ch = box.width / 10 || 8;
    const rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
    const old = this.geo;
    let x = old !== null && old.widths === widths && old.ch === ch ? old.x : null;
    if (x === null) {
      const at = new Float64Array(m.columns.length + 1);
      m.columns.forEach((c, i) => (at[i + 1] = at[i]! + (Math.min(Math.max(c.width, 3), 32) + 1) * ch + rem + 1));
      x = at;
    }
    const line = old?.line ?? (box.height || 23) + 0.5 * rem + 1;
    return { line, head: old?.head ?? line, ch, x, widths };
  }

  /** The box's size (the whole table's, at most `BOX_MOST`), the screen's,
   * and how much faster than the box the table moves (1 but past it). */
  private box(): { height: number; width: number; v: number; vw: number; sy: number; sx: number } {
    const m = this.model!;
    const w = m.window!;
    const g = this.geo!;
    const t = g.head + w.lines * g.line;
    const wide = g.x[m.columns.length]!;
    const v = this.scroll.clientHeight;
    const vw = this.scroll.clientWidth;
    const sy = t > BOX_MOST ? (t - v) / (BOX_MOST - v) : 1;
    const sx = wide > BOX_MOST ? (wide - vw) / (BOX_MOST - vw) : 1;
    return { height: Math.min(t, BOX_MOST), width: Math.min(wide, BOX_MOST), v, vw, sy, sx };
  }

  /** Draws the window of the table: its head rows (which
   * stay at the top as the rows scroll) and its rows, each as high as
   * its lines, in its columns, placed in the box where they are in the
   * table. */
  private renderWindow(m: TableModel, w: TableWindow): void {
    const nc = m.columns.length;
    const clamp = (p: Point): Point => [Math.max(0, Math.min(p[0], m.rows - 1)), Math.max(0, Math.min(p[1], nc - 1))];
    this.anchor = clamp(this.anchor);
    this.focus = clamp(this.focus);
    this.panel.classList.add("te-windowed");
    const g = (this.geo = this.measure(m));
    const [r0, r1] = w.rows;
    const [c0, c1] = w.columns;
    const byRow = new Map<number, Cell[]>();
    for (const c of m.cells) {
      const list = byRow.get(c.row) ?? [];
      list.push(c);
      byRow.set(c.row, list);
    }
    const cols = el("colgroup");
    for (let c = c0; c < c1; c++) {
      const col = el("col");
      col.style.width = `${g.x[c + 1]! - g.x[c]!}px`;
      cols.append(col);
    }
    const row = (r: number, head: boolean): HTMLTableRowElement => {
      const tr = el("tr", {}, { role: "row", "aria-rowindex": String(r + 1) });
      if (!head) tr.style.height = `${(w.heights[r - r0] ?? 1) * g.line}px`;
      for (const c of byRow.get(r) ?? []) if (c.col >= c0 && c.col < c1) tr.append(this.cellDrawn(m, c, head));
      return tr;
    };
    const heads = headRows(m);
    const head = el("thead", { className: "te-head" });
    for (let r = 0; r < heads; r++) head.append(row(r, true));
    const body = el("tbody", { className: "te-body" });
    const foot = el("tfoot", { className: "te-foot" });
    const rows: HTMLTableRowElement[] = [];
    for (let r = r0; r < r1; r++) {
      const tr = row(r, false);
      rows.push(tr);
      (this.partOf(r)?.kind === "foot" ? foot : body).append(tr);
    }
    const a = document.activeElement;
    const onCell = a === this.table || (a instanceof HTMLElement && this.table.contains(a) && a.dataset["row"] !== undefined);
    this.table.setAttribute("aria-rowcount", String(m.rows));
    this.table.setAttribute("aria-colcount", String(nc));
    this.table.style.width = `${g.x[c1]! - g.x[c0]!}px`;
    const held = this.caretHeld();
    this.table.replaceChildren(cols, ...[head, body, foot].filter((x) => x.rows.length > 0));
    // the head as drawn; a line of a row as drawn, when the rows are
    // taller than the measure said (it only grows: no back and forth)
    g.head = heads === 0 ? 0 : head.getBoundingClientRect().height || g.line;
    // (each head row under the one before)
    const tops = [...head.rows].map((tr) => tr.offsetTop);
    for (const tr of [...head.rows].slice(1)) for (const th of tr.cells) th.style.top = `${tops[tr.rowIndex]! - tops[0]!}px`;
    if (rows.length >= 2) {
      const first = rows[0]!.getBoundingClientRect();
      const last = rows[rows.length - 1]!.getBoundingClientRect();
      const lines = w.heights.reduce((x, y) => x + y, 0);
      const pitch = (last.bottom - first.top) / lines;
      if (pitch > g.line + 0.05) {
        g.line = pitch;
        rows.forEach((tr, i) => (tr.style.height = `${(w.heights[i] ?? 1) * pitch}px`));
      }
    }
    this.showCaption(m);
    this.place();
    this.keepEditing(held);
    this.showSelection();
    if (onCell) this.focusActive(false);
    // the cell the keys reached, now drawn: its focus, and shown
    const p = this.revealAfter;
    if (p !== null && (p[0] < heads || (p[0] >= r0 && p[0] < r1))) {
      this.revealAfter = null;
      if (onCell) this.focusActive();
      else this.reveal(p);
    }
    // (the screen may have moved on meanwhile)
    this.scrolled();
  }

  /** The box as large as the table, and the part drawn where it is in it
   * (moved with the scroll when the box is smaller than the table). */
  private place(): void {
    const w = this.model?.window;
    const g = this.geo;
    if (w === undefined || g === null) return;
    const b = this.box();
    // (a note's caption is under the table)
    const under = this.csv ? 0 : this.captionField.offsetHeight + 16;
    this.sheet.style.height = `${b.height + under}px`;
    this.sheet.style.minWidth = this.csv ? "" : "100%";
    this.sheet.style.width = `${b.width}px`;
    this.table.style.top = `${w.before * g.line - this.scroll.scrollTop * (b.sy - 1)}px`;
    this.table.style.left = `${g.x[w.columns[0]]! - this.scroll.scrollLeft * (b.sx - 1)}px`;
  }

  /** The grid scrolled or changed its size: the part drawn placed, and
   * the part the screen shows asked for when it is not drawn. */
  private scrolled(): void {
    const m = this.model;
    if (m?.window === undefined || this.geo === null) return;
    // (an answer with other columns than those drawn: measured again)
    if (this.geo.x.length !== m.columns.length + 1) this.geo = this.measure(m);
    this.place();
    if (!this.covered()) this.fetchWindow();
  }

  /** Where the screen is in the table (pixels of the whole table). */
  private screen(): { y: number; x: number; v: number; vw: number } {
    const b = this.box();
    return { y: this.scroll.scrollTop * b.sy, x: this.scroll.scrollLeft * b.sx, v: b.v, vw: b.vw };
  }

  /** Whether what is drawn covers the screen and a quarter of it around. */
  private covered(): boolean {
    const m = this.model!;
    const w = m.window!;
    const g = this.geo!;
    const s = this.screen();
    const margin = s.v / 4 / g.line;
    const top = (s.y - g.head) / g.line - margin;
    const bottom = (s.y + s.v - g.head) / g.line + margin;
    const drawn = w.heights.reduce((x, y) => x + y, 0);
    const rows = (w.rows[0] <= headRows(m) || w.before <= top) && (w.rows[1] >= m.rows || w.before + drawn >= bottom);
    const [c0, c1] = w.columns;
    const cols = (c0 === 0 || g.x[c0]! <= s.x - s.vw / 4) && (c1 >= m.columns.length || g.x[c1]! >= s.x + s.vw * 1.25);
    return rows && cols;
  }

  /** The column at `x` pixels of the table. */
  private columnAt(x: number): number {
    const at = this.geo!.x;
    let lo = 0;
    let hi = at.length - 2;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (at[mid]! <= x) lo = mid;
      else hi = mid - 1;
    }
    return lo;
  }

  /** The part of the table a request asks for: the screen and one more
   * above, below and on each side; around the cell the keys reached when
   * it is not drawn. None for a grid drawn whole. */
  private wanted(): TableWindowAsk | undefined {
    const m = this.model;
    const g = this.geo;
    if (m?.window === undefined || g === null) return undefined;
    const s = this.screen();
    const nc = m.columns.length;
    const p = this.revealAfter === null ? null : [Math.min(this.revealAfter[0], m.rows - 1), Math.min(this.revealAfter[1], nc - 1)];
    const x = p === null ? s.x : g.x[p[1]!]! - s.vw / 2;
    const c0 = this.columnAt(Math.max(0, x - s.vw));
    const c1 = Math.max(c0 + 1, Math.min(nc, this.columnAt(x + 2 * s.vw) + 1));
    const columns: [number, number] = [c0, c1];
    // (no more than an answer holds, the head row's included)
    const rows = Math.max(1, Math.min(Math.ceil((3 * s.v) / g.line) + 2, Math.floor(ANSWER_CELLS / (c1 - c0)) - 1));
    const head = headRows(m);
    if (p !== null && p[0]! >= head) return { row: Math.max(head, p[0]! - Math.floor(rows / 2)), rows, columns };
    return { line: Math.max(0, Math.floor((s.y - g.head - s.v) / g.line)), rows, columns };
  }

  /** Asks the core for the part of the table the screen shows (after
   * what waits; one request at a time, the screen's place when it goes).
   * A note's is here already: drawn at once. */
  private fetchWindow(): void {
    const m = this.model;
    const wanted = this.csv ? undefined : this.wanted();
    if (m?.window !== undefined && wanted !== undefined) {
      const w = this.cut(m, wanted);
      const other = JSON.stringify(w) !== JSON.stringify(m.window);
      m.window = w;
      if (other || this.revealAfter !== null) this.render();
      this.revealAfter = null;
      return;
    }
    if (this.fetching) {
      this.fetchAgain = true;
      return;
    }
    this.fetching = true;
    void this.enqueue(async () => {
      const p = this.revealAfter;
      try {
        const view = this.view;
        if (view === null || this.model?.window === undefined) return;
        const a = await readTable(view, () => Math.min(this.at, view.state.doc.length), undefined, undefined, () => this.wanted());
        if (this.view !== view) return;
        if (a === "refused") {
          this.readAgain();
          return;
        }
        if (a === null || a === "offline" || a.table?.window === undefined) return;
        // (the same part again: the screen cannot be covered, the answer
        // being made smaller to hold its most cells; drawn as it is)
        const same = JSON.stringify(a.table.window) === JSON.stringify(this.model?.window) && this.revealAfter === null;
        this.model = a.table;
        if (!same) this.render();
      } finally {
        // (the cell to show is not in the answer, or there was none: given
        // up, not asked again)
        if (p !== null && this.revealAfter === p) this.revealAfter = null;
        this.fetching = false;
        // (asked for meanwhile: a cell to show, or the screen moved)
        const again = this.fetchAgain;
        this.fetchAgain = false;
        if (this.revealAfter !== null) this.fetchWindow();
        else if (again) this.scrolled();
      }
    });
  }

  /** Scrolls the grid to show the cell at `p` (under the head row, which
   * stays at the top): at once when its row is drawn, else when the core
   * has answered the part around it. */
  private reveal(p: Point): void {
    const m = this.model;
    const w = m?.window;
    const g = this.geo;
    if (m === null || w === undefined || g === null) return;
    const s = this.screen();
    const b = this.box();
    let { x, y } = s;
    const [r, c] = p;
    const x0 = g.x[c]!;
    const x1 = g.x[c + 1]!;
    if (x1 - x0 > s.vw || x0 < x) x = x0;
    else if (x1 > x + s.vw) x = x1 - s.vw;
    if (r >= headRows(m)) {
      if (r < w.rows[0] || r >= w.rows[1]) {
        this.revealAfter = p;
        this.fetchWindow();
        return;
      }
      let before = w.before;
      for (let i = w.rows[0]; i < r; i++) before += w.heights[i - w.rows[0]] ?? 1;
      const y0 = g.head + before * g.line;
      const y1 = y0 + (w.heights[r - w.rows[0]] ?? 1) * g.line;
      if (y0 - g.head < y) y = y0 - g.head;
      else if (y1 > y + s.v) y = y1 - s.v;
    }
    this.scroll.scrollTop = y / b.sy;
    this.scroll.scrollLeft = x / b.sx;
    this.place();
  }

  private tdOf(p: Point): HTMLElement | null {
    return this.table.querySelector<HTMLElement>(`[data-row="${p[0]}"][data-col="${p[1]}"]`);
  }

  private cellOf(target: EventTarget | null): Point | null {
    const td = target instanceof Element ? target.closest<HTMLElement>("[data-row]") : null;
    if (td === null || !this.table.contains(td)) return null;
    return [Number(td.dataset["row"]), Number(td.dataset["col"])];
  }

  /** Marks the selected cells and the active one (the only one the Tab
   * key reaches), and what the toolbar can do there. */
  private showSelection(): void {
    const r = this.rect();
    const active = this.activePoint();
    for (const td of this.table.querySelectorAll<HTMLElement>("[data-row]")) {
      const row = Number(td.dataset["row"]);
      const col = Number(td.dataset["col"]);
      const on = row >= r.r0 && row <= r.r1 && col >= r.c0 && col <= r.c1;
      const is = active !== null && active[0] === row && active[1] === col;
      // (only what changes: a cell written to is styled again)
      if (td.getAttribute("aria-selected") !== String(on)) td.setAttribute("aria-selected", String(on));
      if (td.tabIndex !== (is ? 0 : -1)) td.tabIndex = is ? 0 : -1;
      if (td.classList.contains("te-active") !== is) td.classList.toggle("te-active", is);
    }
    this.refreshTools();
  }

  /** Whether a command of the menu can act on the selection: what would
   * be refused is disabled in the menu, and Merge and Split are shown in
   * the line only when they can (the core says why for the rest). */
  private can(name: string): boolean {
    const m = this.model;
    const c = this.activeCell();
    if (m === null || c === null) return false;
    const part = this.partOf(c.row);
    const r = this.rect();
    // (a CSV file's rows move across its head: the head is its first row)
    if (this.csv) {
      if (name === "table.move_row_up") return c.row > 0;
      if (name === "table.move_row_down") return c.row + 1 < m.rows;
      if (name === "table.merge" || name === "table.split") return false;
    }
    switch (name) {
      case "table.delete_row":
        return m.rows > 1;
      case "table.delete_column":
        return m.columns.length > 1;
      case "table.move_row_up":
        return c.rows === 1 && part !== null && c.row > part.start;
      case "table.move_row_down":
        return c.rows === 1 && part !== null && c.row + 1 < part.start + part.rows;
      case "table.move_column_left":
        return c.cols === 1 && c.col > 0;
      case "table.move_column_right":
        return c.cols === 1 && c.col + 1 < m.columns.length;
      case "table.merge": {
        // several cells, in one part of the table
        const one = this.cellAt([r.r0, r.c0]);
        const single = one !== null && one.rows === r.r1 - r.r0 + 1 && one.cols === r.c1 - r.c0 + 1;
        return !single && this.partOf(r.r0)?.start === this.partOf(r.r1)?.start;
      }
      case "table.split":
        return c.rows > 1 || c.cols > 1;
      default:
        return true;
    }
  }

  /** Which of a group of choices holds (a column's alignment, a row's
   * part); undefined for a command that is no such choice. */
  private checked(name: string): boolean | undefined {
    const c = this.activeCell();
    if (this.model === null || c === null) return undefined;
    if (name.startsWith("table.align_")) return `table.align_${this.model.columns[c.col]?.align ?? "default"}` === name;
    if (name.startsWith("table.row_")) return `table.row_${this.partOf(c.row)?.kind ?? "body"}` === name;
    return undefined;
  }

  /** The line in context: Merge with several cells selected that can be
   * merged, Split with one merged cell selected (so never both), Extend
   * while no cell is edited, Line while one is (those two on touch only:
   * the style sheet). */
  private refreshTools(): void {
    const c = this.activeCell();
    if (this.model === null || c === null) return;
    const r = this.rect();
    const show = (name: string, on: boolean) => {
      const b = this.buttons.get(name);
      if (b !== undefined && b.hidden === on) b.hidden = !on;
    };
    show("table.merge", this.can("table.merge"));
    show("table.split", this.can("table.split") && r.r0 === c.row && r.c0 === c.col && r.r1 === c.row + c.rows - 1 && r.c1 === c.col + c.cols - 1);
    show("extend", this.editing === null);
    show("line", this.editing !== null);
  }

  /** A command's keys in the grid: its own, and those of the text's
   * commands that do the same here (`line.new_below`'s for a row below). */
  private keysOf(name: string): string {
    const op = OPS[name];
    const same = op === undefined ? [] : Object.keys(OPS).filter((n) => n !== name && JSON.stringify(OPS[n]) === JSON.stringify(op));
    return [name, ...same]
      .map((n) => this.host.keys(n))
      .filter((k) => k !== "")
      .join(", ");
  }

  /** A command's words in the menu: a CSV file's rows deleted together
   * when several are selected say how many. */
  private labelOf(name: string): string {
    const r = this.rect();
    if (name === "table.delete_row" && this.csv && r.r1 > r.r0) return `Delete the ${(r.r1 - r.r0 + 1).toLocaleString("en")} rows selected`;
    return wordsOf(name);
  }

  /** The menu of every table command, at `place` (a cell, the "⋯"), the
   * selection's: each command with its words and keys, what would be
   * refused disabled, the alignment and the part checked. */
  private openMenu(place: MenuPlace): void {
    const items: MenuItems = (this.csv ? MENU.slice(0, 3) : MENU).flatMap((group, i) => [
      ...(i > 0 ? [null] : []),
      ...group.map((name) => ({
        label: this.labelOf(name),
        keys: this.keysOf(name),
        disabled: !this.can(name),
        checked: this.checked(name),
        run: () => {
          this.run(name);
          this.refocus();
        },
      })),
    ]);
    const more = this.buttons.get("more");
    const fromMore = place === more;
    if (fromMore) more?.setAttribute("aria-expanded", "true");
    showMenu(items, place, "The table’s commands", {
      opener: fromMore ? more : undefined,
      closed: (chosen) => {
        more?.setAttribute("aria-expanded", "false");
        // (closed with nothing chosen and the focus on nothing: the cell's)
        if (!chosen && this.view !== null && (document.activeElement === null || document.activeElement === document.body)) this.focusActive();
      },
    });
  }

  /** Gives the active cell the focus (not while one is edited). */
  private focusActive(reveal = true): void {
    if (this.editing !== null) {
      this.editing.area.focus();
      return;
    }
    const p = this.activePoint();
    const td = p === null ? null : this.tdOf(p);
    if (this.model?.window !== undefined) {
      // (a windowed grid: a cell not drawn is asked for; the table holds
      // the focus meanwhile, where the keys are heard)
      if (td !== null) td.focus({ preventScroll: true });
      else this.table.focus({ preventScroll: true });
      if (reveal && p !== null) this.reveal(p);
      return;
    }
    td?.focus({ preventScroll: true });
    if (reveal) td?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  /** Moves the selection (Shift: its far end only). */
  private moveTo(p: Point, extend: boolean): void {
    this.focus = p;
    if (!extend) this.anchor = p;
    this.showSelection();
    this.focusActive();
  }

  /** The point beside the active cell in a direction, or null at the
   * grid's edge. */
  private beside(dr: number, dc: number): Point | null {
    const m = this.model;
    const c = this.activeCell();
    if (m === null || c === null) return null;
    const [r, col] = this.focus;
    if (dr > 0) return c.row + c.rows < m.rows ? [c.row + c.rows, col] : null;
    if (dr < 0) return c.row > 0 ? [c.row - 1, col] : null;
    if (dc > 0) return c.col + c.cols < m.columns.length ? [r, c.col + c.cols] : null;
    return c.col > 0 ? [r, c.col - 1] : null;
  }

  /** Tab and Shift-Tab: the next cell in reading order, or the one before;
   * Tab in the last makes a row. */
  private step(forward: boolean): void {
    const m = this.model;
    const c = this.activeCell();
    if (m === null || c === null) return;
    if (this.csv) {
      // (a CSV file's grid: by rows and columns, every cell one of each)
      const nc = m.columns.length;
      const [r, col] = [c.row, c.col];
      const next: Point | null = forward ? (col + 1 < nc ? [r, col + 1] : r + 1 < m.rows ? [r + 1, 0] : null) : col > 0 ? [r, col - 1] : r > 0 ? [r - 1, nc - 1] : null;
      if (next !== null) {
        this.moveTo(next, false);
        return;
      }
    } else {
      const i = m.cells.indexOf(c);
      const next = m.cells[i + (forward ? 1 : -1)];
      if (next !== undefined) {
        this.moveTo([next.row, next.col], false);
        return;
      }
    }
    // Shift-Tab from the first cell: the line (its last button, "⋯"; Tab
    // from there comes back to the cell)
    if (!forward) {
      this.buttons.get("more")?.focus();
      return;
    }
    // (the new row is the cell's row's next: its first cell)
    const below = c.row + c.rows;
    this.anchor = this.focus = [c.row, c.col];
    void this.enqueue(async () => {
      const view = this.view;
      if (view === null) return;
      this.busy++;
      let r;
      try {
        r = await ask(view, this.at, { do: "insert-row", below: true }, { flags: this.flags([c.row, c.col]), accept: (a) => this.accept(a) });
      } finally {
        this.busy--;
      }
      if (r === null || typeof r !== "object") {
        this.refocus();
        return;
      }
      this.took(r.answer, r.moved);
      this.anchor = this.focus = [below, 0];
      this.render();
      this.focusActive();
    });
  }

  // ---- a block of cells

  /** Whether the clipboard's keys are the grid's: the focus in the
   * editor's panel, not where something is typed (a text area or the
   * caption keeps the system's). */
  private onGrid(): boolean {
    const at = document.activeElement;
    return this.view !== null && at !== null && this.panel.contains(at) && !/^(INPUT|TEXTAREA|SELECT)$/.test(at.tagName);
  }

  /** What is on the clipboard put from the selection's first cell on: one
   * step of undo. */
  private paste(e: ClipboardEvent): void {
    if (e.clipboardData === null || this.editing !== null || this.activePoint() === null) return;
    let block = clipboardBlock(e.clipboardData);
    if (block === null || this.view === null || this.view.state.readOnly) return;
    const r = this.rect();
    const first = this.cellAt([r.r0, r.c0]);
    const [rows, cols] = [r.r1 - r.r0 + 1, r.c1 - r.c0 + 1];
    // (a selection that is one cell, merged or not, is not filled)
    if (first === null || first.rows !== rows || first.cols !== cols) {
      if (rows * cols > MOST_COPIED) {
        this.host.say(`A paste fills a selection of up to ${MOST_COPIED.toLocaleString("en")} cells: nothing was pasted.`);
        return;
      }
      block = fill(block, rows, cols);
    }
    this.operate({ do: "paste", cells: block }, [r.r0, r.c0], [block.length, block[0]!.length]);
  }

  /** The selected cells on the clipboard, as a spreadsheet has them. */
  private copy(e: ClipboardEvent): void {
    const m = this.model;
    const view = this.view;
    if (e.clipboardData === null || m === null || view === null || this.editing !== null || this.activePoint() === null) return;
    const r = this.rect();
    if ((r.r1 - r.r0 + 1) * (r.c1 - r.c0 + 1) > MOST_COPIED) {
      this.host.say(`Up to ${MOST_COPIED.toLocaleString("en")} cells are copied at once: nothing was copied.`);
      return;
    }
    // (a merged cell's value is at its first place)
    const values = (model: TableModel): Block => {
      const at = new Map(model.cells.map((c) => [`${c.row},${c.col}`, this.csv ? c.text : cellValue(c.text)]));
      return Array.from({ length: r.r1 - r.r0 + 1 }, (_, i) =>
        Array.from({ length: r.c1 - r.c0 + 1 }, (_, j) => at.get(`${r.r0 + i},${r.c0 + j}`) ?? ""),
      );
    };
    const w = m.window;
    const held = !this.csv || w === undefined || (r.c0 >= w.columns[0] && r.c1 < w.columns[1] && (r.r1 === 0 || (Math.max(1, r.r0) >= w.rows[0] && r.r1 < w.rows[1])));
    if (held) {
      const block = values(m);
      e.clipboardData.setData("text/plain", writeTsv(block));
      e.clipboardData.setData("text/html", writeHtml(block));
      return;
    }
    // (a windowed grid's cells that are not here: asked for, and the
    // clipboard given the promise of them while the key still counts)
    const ask = { row: Math.max(1, r.r0), rows: r.r1 - r.r0 + 1, columns: [r.c0, r.c1 + 1] as [number, number] };
    const text = readTable(view, () => Math.min(this.at, view.state.doc.length), undefined, undefined, () => ask).then((a) => {
      const table = a !== null && typeof a === "object" ? a.table : undefined;
      const got = table?.window;
      if (table === undefined || got === undefined || got.columns[1] <= r.c1 || got.rows[1] <= r.r1) throw new Error("not read");
      return new Blob([writeTsv(values(table))], { type: "text/plain" });
    });
    void Promise.resolve()
      .then(() => navigator.clipboard.write([new ClipboardItem({ "text/plain": text })]))
      .catch(() => this.host.say("The cells could not be copied: select fewer, those on the screen."));
  }

  // ---- editing a cell

  /** Edits the active cell: its text in a text area, the caret at its end
   * (`replace`: the text emptied, as typing over a cell does). */
  private edit(replace: boolean, initial = ""): void {
    const p = this.activePoint();
    const c = this.activeCell();
    const td = p === null ? null : this.tdOf(p);
    if (p === null || c === null || td === null || this.view === null) return;
    this.anchor = this.focus = p;
    this.showSelection();
    const area = el("textarea", { className: "te-area", spellcheck: true }, { "aria-label": `The text of the cell at row ${p[0] + 1}, column ${p[1] + 1}`, autocapitalize: "off" });
    area.value = replace ? initial : c.text;
    const typing: Typing = { cell: p, text: area.value, written: c.text, sending: false, first: true, unwritten: false };
    this.editing = { cell: p, area, typing };
    td.replaceChildren(area);
    td.classList.add("te-editing");
    const fit = () => {
      area.rows = Math.max(1, area.value.split("\n").length);
      area.cols = Math.max(4, ...area.value.split("\n").map((l) => [...l].length + 1));
    };
    fit();
    area.addEventListener("input", () => {
      fit();
      this.typed(typing, area.value);
      this.showMath();
    });
    area.addEventListener("keydown", (e) => this.areaKey(e));
    // (the caret moved: the formula at it)
    for (const name of ["keyup", "pointerup", "select"]) area.addEventListener(name, () => this.showMath());
    area.addEventListener("blur", () => {
      this.caret = [area.selectionStart, area.selectionEnd];
    });
    area.focus();
    area.setSelectionRange(area.value.length, area.value.length);
    this.refreshTools();
    this.lines = null;
    if (replace) this.typed(typing, area.value);
    else this.readLines(p);
  }

  /** Where the lines of the cell being edited are (the core's `read` of
   * it), for the formula at its caret, until its first edit says anew. */
  private readLines(p: Point): void {
    const view = this.view;
    if (view === null) return;
    void this.enqueue(async () => {
      if (this.view !== view || this.editing === null || !same(this.editing.cell, p)) return;
      const a = await readTable(view, () => Math.min(this.at, view.state.doc.length), p);
      if (a !== null && typeof a === "object" && this.view === view) this.tookLines(a);
    });
  }

  /** The formula at the caret of the cell being edited, drawn under the
   * cell as the text draws one being typed (drawing.ts); its place and
   * its definitions are the text's spans' (the core's), found by where
   * the cell's lines are. While the cell's text is ahead of the text's,
   * the drawing stays as it was. */
  private showMath(): void {
    const e = this.editing;
    const view = this.view;
    const l = this.lines;
    if (e === null || view === null) {
      this.drawn.dom.remove();
      return;
    }
    if (l === null || !same(l.cell, e.cell) || l.text !== e.area.value) return;
    const f = this.formulaAt(view, l.at, e.area);
    const td = this.tdOf(e.cell);
    if (f === null || td === null) {
      this.drawn.dom.remove();
      return;
    }
    this.drawn.show(f);
    if (this.drawn.dom.parentElement !== this.scroll) this.scroll.append(this.drawn.dom);
    // under the cell, in the grid's scrolled box
    const box = this.scroll.getBoundingClientRect();
    const r = td.getBoundingClientRect();
    this.drawn.dom.style.left = `${r.left - box.left + this.scroll.scrollLeft}px`;
    this.drawn.dom.style.top = `${r.bottom - box.top + this.scroll.scrollTop + 2}px`;
  }

  /** The formula of the text that holds the caret of `area`, by where its
   * lines are in the text (`at`). */
  private formulaAt(view: EditorView, at: [number, number][], area: HTMLTextAreaElement): Formula | null {
    const syn = syntaxOf(view.state);
    if (syn === null) return null;
    const lines = area.value.slice(0, area.selectionEnd).split("\n");
    const line = at[lines.length - 1];
    if (line === undefined) return null;
    const pos = line[0] + lines[lines.length - 1]!.length;
    for (const f of formulasOf(view.state.doc, syn.table, syn.names, syn).values()) {
      // (inside it, its delimiters included; on the cell's one line)
      if (f.from <= pos && pos <= f.to && f.from >= line[0] && f.to <= line[1]) return f;
    }
    return null;
  }

  /** A line in the cell being edited, at its caret (the toolbar's "Line",
   * for a keyboard without Option-Enter: a phone's). */
  private newLine(): void {
    const e = this.editing;
    if (e === null) return;
    const [a, b] = document.activeElement === e.area ? [e.area.selectionStart, e.area.selectionEnd] : this.caret;
    e.area.setRangeText("\n", a, b, "end");
    e.area.dispatchEvent(new Event("input"));
    e.area.focus();
  }

  /** Ends the cell's editing, its text kept (and written). */
  private endEdit(): void {
    const e = this.editing;
    if (e === null) return;
    this.typed(e.typing, e.area.value);
    // (the text area stays until its text is written, then the grid is
    // drawn again: shown as the core read it)
    const typing = e.typing;
    this.editing = null;
    this.lines = null;
    this.drawn.dom.remove();
    const td = this.tdOf(e.cell);
    const shown = el("span", { className: "te-text", textContent: e.area.value });
    if (td !== null) {
      td.classList.remove("te-editing");
      td.replaceChildren(shown);
    }
    this.refreshTools();
    void this.enqueue(async () => {
      if (this.editing === null && !typing.unwritten) this.render();
    });
  }

  private areaKey(e: KeyboardEvent): void {
    const plain = !e.ctrlKey && !e.metaKey && !e.altKey;
    if (e.isComposing) return;
    if (e.key === "Enter" && e.altKey && !e.ctrlKey && !e.metaKey) {
      // Option-Enter, Alt-Enter: a line in the cell
      const a = e.target as HTMLTextAreaElement;
      a.setRangeText("\n", a.selectionStart, a.selectionEnd, "end");
      a.dispatchEvent(new Event("input"));
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    if (e.key === "Enter" && plain) {
      e.preventDefault();
      e.stopPropagation();
      this.endEdit();
      const p = this.beside(e.shiftKey ? -1 : 1, 0);
      if (p !== null) this.moveTo(p, false);
      else this.focusActive();
      return;
    }
    if (e.key === "Tab" && plain) {
      e.preventDefault();
      e.stopPropagation();
      this.endEdit();
      this.step(!e.shiftKey);
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      this.endEdit();
      this.focusActive();
    }
    // every other key is the text area's (the system's text keys)
  }

  // ---- the grid's keys and taps

  private key(e: KeyboardEvent): void {
    if (this.editing !== null || e.isComposing) return;
    // (on a cell; or on the table, while a windowed grid's active cell is
    // not drawn)
    if (!(e.target instanceof HTMLElement) || (e.target !== this.table && e.target.closest("[data-row]") === null)) return;
    const plain = !e.ctrlKey && !e.metaKey && !e.altKey;
    const arrows: Record<string, [number, number]> = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] };
    const arrow = arrows[e.key];
    let done = true;
    if (arrow !== undefined && plain) {
      const p = this.beside(arrow[0], arrow[1]);
      if (p !== null) this.moveTo(p, e.shiftKey);
      // (down from the last row: the caption, under the grid)
      else if (arrow[0] > 0 && !e.shiftKey && !this.csv) this.captionField.focus();
    } else if ((e.key === "PageDown" || e.key === "PageUp") && plain) {
      // a screen of rows down or up (Shift: the selection grows)
      const m = this.model;
      if (m !== null) {
        const down = e.key === "PageDown";
        const r = Math.max(0, Math.min(m.rows - 1, this.focus[0] + (down ? 1 : -1) * this.pageRows()));
        this.moveTo([r, this.focus[1]], e.shiftKey);
      }
    } else if ((e.key === "Home" || e.key === "End") && !e.altKey) {
      // the row's first or last cell; with Ctrl or Cmd, the table's
      const m = this.model;
      if (m !== null) {
        const end = e.key === "End";
        const col = end ? m.columns.length - 1 : 0;
        const r = e.ctrlKey || e.metaKey ? (end ? m.rows - 1 : 0) : this.focus[0];
        // (the table's start: its top shown, not only its head row)
        if (r === 0 && (e.ctrlKey || e.metaKey)) this.scroll.scrollTop = 0;
        this.moveTo([r, col], e.shiftKey);
      }
    } else if (e.key === "Tab" && plain) this.step(!e.shiftKey);
    else if (this.model?.window !== undefined && this.activePoint() !== null && this.tdOf(this.activePoint()!) === null) {
      // (the active cell is not drawn yet: it is shown first)
      this.focusActive();
    } else if ((e.key === "Enter" || e.key === "F2") && plain && !e.shiftKey) this.edit(false);
    else if ((e.key === "Backspace" || e.key === "Delete") && plain) {
      // the cell's text emptied (the active cell's)
      this.edit(true);
      this.endEdit();
    } else if (!e.ctrlKey && !e.metaKey && [...e.key].length === 1) {
      // typing over the cell replaces its text (Option-letter types its
      // character on a Mac)
      this.edit(true, e.key);
    } else if ((e.key === "Dead" || e.key === "Process") && !e.ctrlKey && !e.metaKey) {
      // a dead key or an input method: their text goes to the text area
      this.edit(true);
      return;
    } else done = false;
    if (done) {
      e.preventDefault();
      e.stopPropagation();
    }
  }

  /** The rows a screen shows (Page Up and Down), at least one. */
  private pageRows(): number {
    const line = this.geo?.line ?? this.table.querySelector("tbody tr")?.getBoundingClientRect().height ?? 30;
    const head = this.geo?.head ?? this.table.querySelector("thead")?.getBoundingClientRect().height ?? 0;
    return Math.max(1, Math.floor((this.scroll.clientHeight - head) / Math.max(1, line)) - 1);
  }

  /** The cell's menu, by the pointer or a finger at (x, y): a cell outside
   * the selection is selected first. A menu asked for by the keyboard (no
   * place, or one outside the cell) goes under the cell. */
  private menuOn(p: Point, x: number, y: number): void {
    this.endEdit();
    const r = this.rect();
    if (p[0] < r.r0 || p[0] > r.r1 || p[1] < r.c0 || p[1] > r.c1) this.moveTo(p, false);
    const c = this.activeCell();
    const td = c === null ? null : this.tdOf([c.row, c.col]);
    if (td === null) return;
    const box = td.getBoundingClientRect();
    const inside = x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
    this.openMenu(inside ? { x, y } : td);
  }

  private cancelPress(): void {
    if (this.press !== null) clearTimeout(this.press.timer);
    this.press = null;
  }

  private click(e: MouseEvent): void {
    // (the tap that ends a long press: the menu is open)
    if (this.pressed) {
      this.pressed = false;
      return;
    }
    const p = this.cellOf(e.target);
    if (p === null) return;
    // (a tap in the text area being edited is the text area's)
    if (this.editing !== null && same(this.editing.cell, p)) return;
    this.dragging = false;
    if (e.shiftKey || this.extending) {
      this.endEdit();
      this.focus = p;
      this.showSelection();
      this.focusActive();
      return;
    }
    if (this.dragMoved) return;
    // a second tap on the cell selected edits it
    if (this.tapOnActive) {
      this.edit(false);
      return;
    }
    this.endEdit();
    this.moveTo(p, false);
  }

  /** A double click, or a double tap: the cell is edited. A mouse's
   * double click has edited it already (its second click, `click`); a
   * quick double tap on iOS can come as one click and this event, the
   * second tap taken by the double tap's gesture.
   * The focus is given here, in the gesture's own handler: iOS raises
   * the keyboard only then. */
  private doubleClick(e: MouseEvent): void {
    const p = this.cellOf(e.target);
    if (p === null || e.shiftKey || this.extending || (this.editing !== null && same(this.editing.cell, p))) return;
    this.dragging = false;
    this.endEdit();
    this.moveTo(p, false);
    this.edit(false);
  }
}

function same(a: Point, b: Point): boolean {
  return a[0] === b[0] && a[1] === b[1];
}

/** The small button at the table's top right corner in the text, shown
 * while the cursor is in a table (pipe or grid; after a tap in it on a
 * phone, which puts the cursor there): it opens the table editor. It is a
 * widget after the end of the table's first line, so that it covers no
 * text (a tooltip above flipped below a table on the note's first line,
 * over its second). `csv`: a CSV file shown as text, its button "Show as
 * table" after its first line, always. */
export function tableButton(open: (view: EditorView) => void, keys: () => string, csv = false): Extension {
  const words = csv ? "Show as table" : "Open the table editor";
  class Button extends WidgetType {
    override eq(): boolean {
      return true;
    }
    toDOM(view: EditorView): HTMLElement {
      const b = document.createElement("button");
      b.type = "button";
      b.className = csv ? "pd-table-open pd-csv-open" : "pd-table-open";
      // (its words drawn by the style sheet: the line's text, as read from
      // the page, stays the note's)
      const k = keys();
      b.title = k === "" ? words : `${words} (${k})`;
      b.setAttribute("aria-label", words);
      b.addEventListener("mousedown", (e) => e.preventDefault());
      b.addEventListener("click", (e) => {
        e.preventDefault();
        open(view);
      });
      return b;
    }
    override ignoreEvent(): boolean {
      return true;
    }
  }
  const place = (state: EditorState): number | null => {
    if (csv) return state.doc.line(1).to;
    // (a note shown as text: nothing drawn in it; the key still opens it)
    if (state.facet(shownAsText)) return null;
    const t = state.selection.ranges.length === 1 ? tableAt(state, state.selection.main.head) : null;
    return t === null ? null : state.doc.lineAt(Math.min(t.from, state.doc.length)).to;
  };
  return StateField.define<{ pos: number | null; deco: DecorationSet }>({
    create: (state) => {
      const pos = place(state);
      return { pos, deco: pos === null ? Decoration.none : Decoration.set([Decoration.widget({ widget: new Button(), side: 1 }).range(pos)]) };
    },
    update(value, tr) {
      const pos = place(tr.state);
      if (pos === value.pos && !tr.docChanged) return value;
      return { pos, deco: pos === null ? Decoration.none : Decoration.set([Decoration.widget({ widget: new Button(), side: 1 }).range(pos)]) };
    },
    provide: (f) => EditorView.decorations.from(f, (v) => v.deco),
  });
}
