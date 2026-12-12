// What the macOS application tells the page (DESIGN, "Tabs inside one
// page"; "The menu bar"): File > New Tab and Close Tab chosen with the
// pointer, a command of the page its menus name (menus.json), and a
// note of this library asked for from outside the page (the Finder, the
// Dock, File > Open…, New Note). The application evaluates one fixed line
// in the page (crates/panda-server/src/shell.rs, `to_page`): an event,
// `panda-app`, on the window, its `detail` JSON the application made from
// a fixed vocabulary, and nothing else. The page calls nothing back: the
// line's value, whether the event was left (no listener prevented its
// default), is all the application reads, and it acts on it only for Close
// Tab (left on the last tab: the window closes, as Cmd-W's key does when
// the page leaves it).
//
// The page listens wherever it runs: only a script of the page's own
// origin can dispatch an event on its window (the preview is a sandboxed
// frame of another origin, which cannot reach it), and such a script can
// already do all of this and more; what the event asks is what the
// command list and an address (`#path`) do.

import table from "./menus.json" with { type: "json" };

/** An item of the menu bar's table (menus.json: DESIGN, "The menu bar"),
 * as far as the page reads it. */
interface TableItem {
  command?: string;
  items?: TableItem[];
}

/** The page's commands the menu bar's table names, in its order. */
export function menuCommands(items: readonly (TableItem | string)[] = table.menus.flatMap((m) => m.items as (TableItem | string)[])): string[] {
  return items.flatMap((i) => (typeof i === "string" ? [] : [...(i.command === undefined ? [] : [i.command]), ...menuCommands(i.items ?? [])]));
}

/** The commands the application asks for as their keys would (left when
 * they do nothing): File > New Tab and Close Tab, and Ctrl-Tab and
 * Ctrl-Shift-Tab, which the application takes before the web view (left
 * with one file tab: macOS's next tab, the next library); and File > Save
 * (`note.save`: it formats the note when `format_on_save` is on, DESIGN,
 * "Formatting"). */
export const KEY_COMMANDS: ReadonlySet<string> = new Set(["tab.new", "tab.close", "tab.next", "tab.previous", "note.save"]);

/** The page's commands the application may ask for: `KEY_COMMANDS`, and
 * every command its menus name (menus.json, the one table Rust's menus
 * are built from too). */
export const APP_COMMANDS: ReadonlySet<string> = new Set([...KEY_COMMANDS, ...menuCommands()]);

/** A path's longest, in bytes (the core's rule for `last`, tabs.ts's). */
const PATH_MAX = 4096;

export interface AppAnswers {
  /** Runs the page's command `name` (one of `APP_COMMANDS`): whether it
   * did something. */
  command: (name: string) => boolean;
  /** Opens the note `path` of the library in a new tab, the cursor in
   * it (a note open already: its tab shows). */
  open: (path: string) => void;
}

/** Does what `detail` asks, if it is one of the vocabulary's: exactly
 * `{command: NAME}` with NAME in `APP_COMMANDS`, or `{open: PATH}` with a
 * PATH of 1 to 4,096 bytes and no control character (only a name: the
 * core confines it as every path). Whether it was done; anything else is
 * left alone. */
export function answerApp(detail: unknown, answers: AppAnswers): boolean {
  if (typeof detail !== "object" || detail === null || Array.isArray(detail)) return false;
  const d = detail as Record<string, unknown>;
  if (Object.keys(d).length !== 1) return false;
  const { command, open } = d;
  if (typeof command === "string") return APP_COMMANDS.has(command) && answers.command(command);
  if (typeof open !== "string" || open === "" || /[\u0000-\u001f\u007f]/.test(open)) return false;
  if (new TextEncoder().encode(open).length > PATH_MAX) return false;
  answers.open(open);
  return true;
}

/** Listens on `target` for the application's event: what is done has its
 * default prevented, so the line's value tells the application so. */
export function listenToApp(target: EventTarget, answers: AppAnswers): void {
  target.addEventListener("panda-app", (e) => {
    if (e instanceof CustomEvent && answerApp(e.detail as unknown, answers)) e.preventDefault();
  });
}
