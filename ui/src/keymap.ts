// The keys (DESIGN, "Commands and keys"): a table from keystrokes to the
// names of commands, in blocks, as a person's keymap file will be. A block
// with the context `editor` holds while the text has the focus; one with
// none holds anywhere in the page. Later blocks win; a key bound to null
// is bound to nothing (the browser, or the system, then does what it does
// with it). The defaults below are the first blocks; a person's follow.
//
// What guided the defaults:
// - a key the system's text boxes give a meaning keeps that meaning (on
//   an Apple keyboard: the arrows with Option and Command, and Ctrl with
//   a, e, b, f, n, p, d, h, k, o, t, v, y);
// - no bare Option-letter is bound on an Apple keyboard (they type
//   characters), nor a Ctrl-letter beyond those the system has;
// - the rest is VS Code's where it has a key for the thing (quick open,
//   find, a line moved or copied, indenting, F12 to follow a link), and
//   what writing programs agree on where it has none (strong, emphasis, a
//   link; Option-Enter or Alt-Enter follows one: F12 asks for fn on a
//   Mac's own keyboard).

import { type Extension, Prec } from "@codemirror/state";
import { EditorView, type KeyBinding, keymap } from "@codemirror/view";
import { base, keyName } from "w3c-keyname";

import { ALL_EDITOR_COMMANDS, availableIn, commandsOf, outlineOnly } from "./commands";
import type { Kind } from "./protocol";
import { inTurn } from "./tables";
import { canonical, canonicalKeys, nameOfKey, parseKeys, type Stroke, toCodeMirror } from "./keys";
import type { KeyBlock } from "./protocol";

/** A block of a keymap: where its keys hold (`context`: in the text,
 * `editor`, or, with none, anywhere in the page), and each keystroke
 * (keys.ts) with a command's name, or null. */
export type Block = KeyBlock;

/** The keys of every keyboard. */
const COMMON: Block[] = [
  {
    bindings: {
      "secondary-p": "note.quick_open",
      // the command list: VS Code's two keys (Firefox keeps Ctrl-Shift-P
      // for a private window on Linux and Windows; F1 is there for it)
      "secondary-shift-p": "commands.show",
      f1: "commands.show",
      // the right sidebar shown or closed: VS Code's key for its second
      // side bar (Option-Command-B on a Mac; no text key of the system's)
      "secondary-alt-b": "view.right",
      // the preview shown or hidden: VS Code's key for Markdown's preview
      // (Command-Shift-V on a Mac: no text key of the system's, nor
      // Safari's; elsewhere the browsers' paste as plain text, which in
      // Panda's text of plain text is Ctrl-V's paste)
      "secondary-shift-v": "view.preview",
      "secondary-shift-f": "note.search",
      "secondary-s": "note.save",
      "secondary-f": "find.open",
      "secondary-g": "find.next",
      "secondary-shift-g": "find.previous",
      f3: "find.next",
      "shift-f3": "find.previous",
    },
  },
  {
    context: "editor",
    bindings: {
      left: "cursor.left",
      right: "cursor.right",
      up: "cursor.up",
      down: "cursor.down",
      home: "cursor.line_start",
      end: "cursor.line_end",
      pageup: "cursor.page_up",
      pagedown: "cursor.page_down",
      "secondary-home": "cursor.document_start",
      "secondary-end": "cursor.document_end",
      "shift-left": "select.left",
      "shift-right": "select.right",
      "shift-up": "select.up",
      "shift-down": "select.down",
      "shift-home": "select.line_start",
      "shift-end": "select.line_end",
      "shift-pageup": "select.page_up",
      "shift-pagedown": "select.page_down",
      "secondary-shift-home": "select.document_start",
      "secondary-shift-end": "select.document_end",
      "secondary-a": "select.all",
      backspace: "delete.left",
      "shift-backspace": "delete.left",
      delete: "delete.right",
      "secondary-shift-k": "delete.line",
      "secondary-z": "edit.undo",
      // Paste and Match Style: macOS's name and key (Option-Shift-Cmd-V;
      // Ctrl-Alt-Shift-V elsewhere): Shift-Cmd-V, Obsidian's and
      // Typora's plain paste, is the preview's here
      "secondary-alt-shift-v": "edit.paste_plain",
      "secondary-u": "edit.undo_selection",
      enter: "line.new",
      "shift-enter": "line.new_plain",
      "secondary-enter": "line.new_below",
      "secondary-shift-enter": "table.insert_row_above",
      "shift-alt-f": "table.realign",
      "secondary-alt-enter": "table.open_editor",
      // the table editor's menu of a cell (Windows' and the web's key for
      // a context menu; macOS's text keys do not use it)
      "shift-f10": "table.menu",
      "alt-up": "line.move_up",
      "alt-down": "line.move_down",
      "shift-alt-up": "line.copy_up",
      "shift-alt-down": "line.copy_down",
      "secondary-]": "line.indent",
      "secondary-[": "line.outdent",
      tab: "edit.indent",
      "shift-tab": "edit.outdent",
      "secondary-b": "format.strong",
      "secondary-i": "format.emphasis",
      "secondary-k": "format.link",
      f12: "link.follow",
      "alt-enter": "link.follow",
      escape: "editor.escape",
      // several cursors and the line keys: VS Code's (DESIGN, "Several
      // cursors"); a TaskPaper outline keeps Command-D (below)
      "secondary-d": "select.next_occurrence",
      "secondary-shift-l": "select.all_occurrences",
      "shift-alt-i": "cursor.line_ends",
      "secondary-l": "select.line",
      "secondary-/": "edit.toggle_comment",
      // (VS Code's on a Mac, and on Linux and Windows; on a Mac no text
      // key of the system's; elsewhere F3 and Enter in the panel still
      // find the next, and Ctrl-G does where the text has no focus)
      "ctrl-g": "line.go_to",
    },
  },
  // a notebook's with a kernel connected (DESIGN, "Power mode: a Jupyter
  // server"): Jupyter's own keys. They fall through: with no kernel (and
  // in any other document) the key does what it did before (a new line, a
  // line below; in a grid table, a row)
  {
    context: "editor",
    bindings: {
      "shift-enter": "notebook.run_next",
      "secondary-enter": "notebook.run",
    },
  },
];

/** A TaskPaper outline's keys (DESIGN, "TaskPaper"): TaskPaper's own key
 * for done (Command-D), and a filter by a query. Bound after every other
 * block: in any other document the key is what it was before them (Cmd-D
 * the next occurrence, Cmd-Option-F replace: `under`). */
const OUTLINE: Block[] = [
  {
    context: "editor",
    bindings: {
      "secondary-d": "outline.toggle_done",
      "secondary-alt-f": "outline.filter",
    },
  },
];

/** The commands that, bound over a key that had another, fall through to
 * it when they do nothing or are not offered (power.ts says which are):
 * Jupyter's keys over the text's. */
const FALL_THROUGH: ReadonlySet<string> = new Set(["notebook.run_next", "notebook.run"]);

/** Whether a command is offered now (main.ts sets it: power mode's
 * commands only while a kernel is connected). */
let offered: (name: string) => boolean = () => true;

export function offerCommands(f: (name: string) => boolean): void {
  offered = f;
}

/** An Apple keyboard's own. */
const APPLE: Block[] = [
  {
    context: "editor",
    bindings: {
      "alt-left": "cursor.word_left",
      "alt-right": "cursor.word_right",
      "cmd-left": "cursor.line_left",
      "cmd-right": "cursor.line_right",
      "cmd-up": "cursor.document_start",
      "cmd-down": "cursor.document_end",
      "ctrl-up": "cursor.page_up",
      "ctrl-down": "cursor.page_down",
      "shift-alt-left": "select.word_left",
      "shift-alt-right": "select.word_right",
      "shift-cmd-left": "select.line_left",
      "shift-cmd-right": "select.line_right",
      "shift-cmd-up": "select.document_start",
      "shift-cmd-down": "select.document_end",
      "shift-ctrl-up": "select.page_up",
      "shift-ctrl-down": "select.page_down",
      "alt-backspace": "delete.word_left",
      "alt-delete": "delete.word_right",
      "cmd-backspace": "delete.to_line_start",
      "cmd-delete": "delete.to_line_end",
      "cmd-shift-z": "edit.redo",
      "cmd-shift-u": "edit.redo_selection",
      "shift-alt-m": "editor.toggle_tab_focus",
      // several cursors and replace: VS Code's on a Mac
      "cmd-alt-up": "cursor.add_above",
      "cmd-alt-down": "cursor.add_below",
      "cmd-alt-f": "find.replace",
      // the system's text keys
      "ctrl-b": "cursor.left",
      "ctrl-f": "cursor.right",
      "ctrl-p": "cursor.up",
      "ctrl-n": "cursor.down",
      "ctrl-a": "cursor.logical_line_start",
      "ctrl-e": "cursor.logical_line_end",
      "ctrl-v": "cursor.page_down",
      "shift-ctrl-b": "select.left",
      "shift-ctrl-f": "select.right",
      "shift-ctrl-p": "select.up",
      "shift-ctrl-n": "select.down",
      "shift-ctrl-a": "select.logical_line_start",
      "shift-ctrl-e": "select.logical_line_end",
      "ctrl-d": "delete.right",
      "ctrl-h": "delete.left",
      "ctrl-k": "delete.to_logical_line_end",
      "ctrl-alt-h": "delete.word_left",
      "ctrl-o": "edit.split_line",
      "ctrl-t": "edit.transpose",
      "ctrl-y": "edit.yank",
    },
  },
  // the tab of a number: VS Code's keys on a Mac (Ctrl-1 to Ctrl-9, the
  // ninth tab with 9), which no Apple browser keeps (theirs are Command's;
  // in Panda's applications Cmd-1 to Cmd-9 are the page's too, Cmd-9 the
  // last tab: shell.rs's `keys`). Elsewhere VS
  // Code's are Alt-1 to Alt-9, Firefox's and Chrome's own tabs on Linux:
  // none (decision 9), the command list and keymap.json
  {
    bindings: {
      "ctrl-1": "tab.show_1",
      "ctrl-2": "tab.show_2",
      "ctrl-3": "tab.show_3",
      "ctrl-4": "tab.show_4",
      "ctrl-5": "tab.show_5",
      "ctrl-6": "tab.show_6",
      "ctrl-7": "tab.show_7",
      "ctrl-8": "tab.show_8",
      "ctrl-9": "tab.show_9",
    },
  },
];

/** Any other keyboard's. */
const OTHER: Block[] = [
  {
    context: "editor",
    bindings: {
      "ctrl-left": "cursor.word_left",
      "ctrl-right": "cursor.word_right",
      "shift-ctrl-left": "select.word_left",
      "shift-ctrl-right": "select.word_right",
      "ctrl-backspace": "delete.word_left",
      "ctrl-delete": "delete.word_right",
      "ctrl-y": "edit.redo",
      "ctrl-shift-z": "edit.redo",
      "alt-u": "edit.redo_selection",
      "ctrl-m": "editor.toggle_tab_focus",
      // several cursors and replace: VS Code's on Windows (on Linux its
      // Shift-Alt-Up and Down, which copy a line here, as on Windows)
      "ctrl-alt-up": "cursor.add_above",
      "ctrl-alt-down": "cursor.add_below",
      "ctrl-h": "find.replace",
    },
  },
];

/** The default keymap of a keyboard. */
export function defaults(apple: boolean): Block[] {
  return [...COMMON, ...(apple ? APPLE : OTHER), ...OUTLINE];
}

/** Whether this is an Apple keyboard, as far as a page can tell (a Mac,
 * an iPhone, an iPad): `secondary` is Command there and Ctrl elsewhere. */
export function isApple(nav: { platform: string; userAgent: string } = navigator): boolean {
  return /Mac|iPhone|iPad|iPod/.test(nav.platform) || (/AppleWebKit/.test(nav.userAgent) && /Mobile\/\w+/.test(nav.userAgent));
}

/** Whether a click or Enter asks for a new tab (DESIGN, "Tabs inside one
 * page"), as on a browser's link: with Command held on an Apple keyboard
 * (Ctrl-click is the menu's there), with Ctrl on any other. */
export function newTabHeld(e: { metaKey: boolean; ctrlKey: boolean; altKey: boolean }, apple = isApple()): boolean {
  return !e.altKey && (apple ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey);
}

/** The page's commands that are not the text's (main.ts gives them). */
export type AppCommands = Readonly<Record<string, () => boolean>>;

/** A keymap made ready: for each context, what each key does. */
export interface Keys {
  /** In the text: a sequence of keys (canonical) to a command, or null;
   * `under`, the command the key had before one that falls through to it
   * (`FALL_THROUGH`). */
  editor: Map<string, { strokes: Stroke[]; command: string | null; under?: string }>;
  /** Anywhere: one key (canonical) to a command, or null. */
  page: Map<string, string | null>;
  /** What was not understood, a sentence each, for the person. */
  problems: string[];
}

/** Reads `blocks` (the defaults, then a person's), later ones winning. */
export function resolve(blocks: readonly Block[], apple: boolean, app: AppCommands): Keys {
  const keys: Keys = { editor: new Map(), page: new Map(), problems: [] };
  for (const block of blocks) {
    if (block.context !== undefined && block.context !== "editor") {
      keys.problems.push(`The keymap's context "${block.context}" is not known (there is "editor", or none): its keys are not used.`);
      continue;
    }
    for (const [text, command] of Object.entries(block.bindings)) {
      const strokes = parseKeys(text, apple);
      if (typeof strokes === "string") {
        keys.problems.push(`The keymap's key ${strokes}.`);
        continue;
      }
      if (command !== null && !(command in ALL_EDITOR_COMMANDS) && !(command in app)) {
        keys.problems.push(`The keymap binds ${text} to "${command}", which is no command.`);
        continue;
      }
      if (block.context === "editor") {
        const key = canonicalKeys(strokes);
        const was = keys.editor.get(key);
        // (a command that falls through keeps what the key did before)
        // (and an outline's command, elsewhere: what the key did before)
        const keepsUnder = command !== null && (FALL_THROUGH.has(command) || outlineOnly(command));
        const under = keepsUnder && was !== undefined ? (was.command !== null && (FALL_THROUGH.has(was.command) || outlineOnly(was.command)) ? was.under : (was.command ?? undefined)) : undefined;
        keys.editor.set(key, under === undefined ? { strokes, command } : { strokes, command, under });
      }
      else if (strokes.length > 1) {
        keys.problems.push(`The keymap's ${text} is a sequence of keys, which only the context "editor" takes yet.`);
      } else keys.page.set(canonical(strokes[0]!), command);
    }
  }
  // A key that begins a sequence cannot also be a key by itself (which of
  // the two was meant could only be told by waiting): the sequence has it.
  for (const { strokes, command } of [...keys.editor.values()]) {
    for (let n = 1; command !== null && n < strokes.length; n++) {
      const prefix = canonicalKeys(strokes.slice(0, n));
      const alone = keys.editor.get(prefix);
      if (alone === undefined) continue;
      keys.editor.delete(prefix);
      if (alone.command !== null) {
        keys.problems.push(`The keymap's ${prefix} begins ${canonicalKeys(strokes)}, so by itself it is ${alone.command} no more.`);
      }
    }
  }
  return keys;
}

/** What every command given by a key or by the command list runs in
 * (main.ts sets it: the answer to the command before goes, and the event
 * record hears it). `run` is the command; its result is the command's. */
let around: (name: string, run: () => boolean) => boolean = (_, run) => run();

export function aroundCommands(f: (name: string, run: () => boolean) => boolean): void {
  around = f;
}

/** Runs the command `name` (`run`) as every command is run. */
export function runCommandNamed(name: string, run: () => boolean): boolean {
  return around(name, run);
}

/** The text's keys, for CodeMirror.
 *
 * On an Apple keyboard, Option with a character key types another
 * character (Option-b is `∫`), and CodeMirror reads such a key by what it
 * types. A keymap means the key: those bindings are matched here, by the
 * key pressed, before CodeMirror's. */
export function editorKeys(keys: Keys, app: AppCommands, apple: boolean, kind: Kind = "markdown"): Extension {
  const bindings: KeyBinding[] = [];
  const byKey = new Map<string, { run: (view: EditorView) => boolean; prevent: boolean }>();
  const commands = commandsOf(kind);
  for (const [name, { strokes, command, under }] of keys.editor) {
    if (command === null) continue;
    if (FALL_THROUGH.has(command)) {
      // tried first while it is offered (not counted as a command when it
      // is not: the key is the other's), then what the key did before
      const appRun = app[command];
      if (availableIn(command, kind) && appRun !== undefined) {
        bindings.push({ key: toCodeMirror(strokes), run: () => offered(command) && around(command, appRun), preventDefault: false });
      }
      if (under === undefined || !availableIn(under, kind)) continue;
      const ours = commands[under];
      const other = app[under];
      const run = ours?.run ?? (other === undefined ? undefined : () => other());
      if (run === undefined) continue;
      bindings.push({ key: toCodeMirror(strokes), run: (view) => around(under, () => inTurn(view, run)), preventDefault: ours === undefined || ours.prevent === true });
      continue;
    }
    // an outline's command elsewhere: what the key did before it (Cmd-D
    // the next occurrence), or, with nothing before, the key is not taken
    const meant = outlineOnly(command) && !availableIn(command, kind) ? under : command;
    if (meant !== undefined) bind(name, strokes, meant);
  }
  function bind(name: string, strokes: Stroke[], command: string): void {
    // a command only a note has, in a file of text: the key does nothing
    // (no message: the command is not there)
    const absent = !availableIn(command, kind);
    if (absent && outlineOnly(command)) return;
    const ours = absent ? { run: () => true, prevent: true } : commands[command];
    const appRun = absent ? undefined : app[command];
    const own = ours?.run ?? (appRun === undefined ? undefined : () => appRun());
    if (own === undefined) return;
    // (while the table's helpers wait for the core, keys wait in order)
    const run = (view: EditorView) => around(command, () => inTurn(view, own));
    const prevent = ours === undefined || ours.prevent === true;
    const s = strokes[0]!;
    if (apple && strokes.length === 1 && s.alt && !s.ctrl && !s.cmd && [...s.key].length === 1) {
      byKey.set(name, { run, prevent });
      return;
    }
    bindings.push({ key: toCodeMirror(strokes), run, preventDefault: prevent, ...(ours?.inFind ? { scope: "editor search-panel" } : {}) });
  }
  if (byKey.size === 0) return keymap.of(bindings);
  const optionKeys = EditorView.domEventHandlers({
    keydown(e, view) {
      if (!e.altKey || e.ctrlKey || e.metaKey || e.isComposing) return false;
      const key = base[e.keyCode];
      const bound = key === undefined ? undefined : byKey.get(canonical({ ctrl: false, alt: true, shift: e.shiftKey, cmd: false, key }));
      if (bound === undefined) return false;
      const done = bound.run(view);
      if (done || bound.prevent) e.preventDefault();
      return done;
    },
  });
  return [Prec.high(optionKeys), keymap.of(bindings)];
}

/** The names a keymap may give the key of `e`: what it types, and, with
 * a modifier held, the key itself (Option-b types another character on
 * an Apple keyboard; the key is still b). */
function namesOf(e: KeyboardEvent): string[] {
  const out: string[] = [];
  const add = (key: string | undefined, shift: boolean) => {
    const name = key === undefined ? null : nameOfKey(key);
    if (name === null) return;
    const s = canonical({ ctrl: e.ctrlKey, alt: e.altKey, shift, cmd: e.metaKey, key: name });
    if (!out.includes(s)) out.push(s);
  };
  const typed = keyName(e);
  const char = [...typed].length === 1 && typed !== " ";
  // (a character typed with Shift is that character: `?`, not shift-/;
  // a letter is its key with shift)
  const letter = char && typed.toLowerCase() !== typed.toUpperCase();
  add(typed, e.shiftKey && (!char || letter));
  if (char && (e.ctrlKey || e.altKey || e.metaKey)) add(base[e.keyCode], e.shiftKey);
  return out;
}

/** The command the text's keymap gives the key of `e` (one keystroke),
 * if it gives one: the table editor's keys that are the text's (a row
 * moved, undo). */
export function editorCommandOf(keys: Keys, e: KeyboardEvent): string | null {
  for (const name of namesOf(e)) {
    const bound = keys.editor.get(name);
    // (Jupyter's keys are the text's alone: in the table editor, what the
    // key did before them)
    if (bound !== undefined) return bound.command !== null && FALL_THROUGH.has(bound.command) ? (bound.under ?? null) : bound.command;
  }
  return null;
}

/** The keystrokes bound to each command, in the text and in the page,
 * for the command list. */
export function keysOf(keys: Keys): Map<string, Stroke[][]> {
  const out = new Map<string, Stroke[][]>();
  const add = (command: string | null, strokes: Stroke[]) => {
    if (command === null) return;
    const list = out.get(command) ?? [];
    list.push(strokes);
    out.set(command, list);
  };
  for (const { strokes, command, under } of keys.editor.values()) {
    add(command, strokes);
    if (under !== undefined) add(under, strokes);
  }
  for (const [text, command] of keys.page) {
    const strokes = parseKeys(text, false);
    if (typeof strokes !== "string") add(command, strokes);
  }
  return out;
}

/** The page's keys: listens on `target` for the keys bound with no
 * context (after the text's own keys had theirs: a key the text is bound
 * to, even to nothing, is not the page's while the text has the focus).
 * `current` gives the keymap, `editor` the text's view, if any, and
 * `kind` the open document's kind (a command only a note has does
 * nothing in a file of text). A key whose command did nothing (returned
 * false) goes on to the browser, or the application's menu. */
export function listenForKeys(
  target: Window,
  current: () => Keys,
  app: AppCommands,
  editor: () => EditorView | null,
  kind: () => Kind = () => "markdown",
): void {
  target.addEventListener("keydown", (e) => {
    if (e.defaultPrevented || e.isComposing) return;
    const keys = current();
    const view = editor();
    const at = e.target instanceof HTMLElement ? e.target : null;
    const inText = view !== null && at !== null && view.contentDOM.contains(at);
    // Where something is typed (the text, a field), a key that types is
    // not the page's: only one with Ctrl, Option or Command, or a
    // function key.
    const typing = at !== null && (at.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(at.tagName));
    if (typing && !e.ctrlKey && !e.altKey && !e.metaKey && !/^F\d+$/.test(e.key)) return;
    for (const name of namesOf(e)) {
      if (inText && keys.editor.has(name)) return;
      const command = keys.page.get(name);
      if (command === undefined) continue;
      if (command === null) return;
      if (!availableIn(command, kind())) {
        // (absent for this kind: the key does nothing; an outline's key
        // is the browser's elsewhere)
        if (!outlineOnly(command)) e.preventDefault();
        return;
      }
      const ours = commandsOf(kind())[command];
      // (a command of the text's, with no text open: the key is not taken)
      if (ours !== undefined && view === null) return;
      const done = around(command, () => (ours !== undefined && view !== null ? ours.run(view) : (app[command]?.() ?? false)));
      // A page's command that did nothing leaves the key to the browser,
      // or to the application's menu (DESIGN, "Tabs inside one page": the
      // last tab's close is the window's; the tab keys with one tab are
      // the system's), as a text's command does unless it says otherwise.
      if (done || ours?.prevent === true) e.preventDefault();
      return;
    }
  });
}
