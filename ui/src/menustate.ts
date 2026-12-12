// What the menus say of each item now (DESIGN, "Menus that say their
// state"): an item that cannot act is greyed in the
// Mac's menu bar and absent from the command list; a switch that is on is
// ticked, or its words say so ("Hide Preview"). One table says it,
// menus.json: each command's `when` (what it needs to act), and how a
// switch shows its state, `tick` or `on` (the words when on). The page
// knows the situation (main.ts, `situation`); this file turns it into the
// state, which the page tells the macOS application when it changes
// (`menus`, through its server) and which the command list and Panda's
// menu read too. Nothing here knows the page: Node tests it as it is.

import table from "./menus.json" with { type: "json" };

/** What an item may need to act, each a yes or no of the page's now. */
export const NEEDS = [
  // a note (a file) open in the window
  "note",
  // a note open whose text takes typing (not Panda's manual)
  "editable",
  // a library whose files can be made, renamed and removed
  "writable-library",
  // the cursor outside a table (a new table goes after its block)
  "outside-table",
  // the file has a formatter and its style can be honoured (Format
  // Document: DESIGN, "Formatting")
  "formattable",
  // the note drawn as a document (markup hidden, spelling checked)
  "document-view",
  // the note shown as text (whitespace marked)
  "text-view",
  // the file has a preview (a file of text or CSV has none)
  "preview",
  // the note is in a para site and this build shows its Site view
  "site",
  // the right sidebar's panels the file has
  "contents",
  "history",
  // the tab shown is the temporary one (its name in italics)
  "temporary-tab",
  // a tab closed in this window whose file is still there
  "closed-tab",
  // a note or a folder chosen in the files (the note open, unless the
  // person moved in the tree)
  "file-chosen",
  // a step to undo, or to redo, where Undo and Redo act now (the text's,
  // the table editor's; a field's own list, which the page cannot see,
  // always)
  "undoable",
  "redoable",
] as const;

export type Need = (typeof NEEDS)[number];

/** The page's now: each need met or not. */
export type Situation = Readonly<Record<Need, boolean>>;

/** An item of the page's commands in the menus, as the table says it. */
export interface Rule {
  name: string;
  /** Its words; a switch with `on`: its words when off. */
  title: string;
  /** A switch whose words say its state: its words when on ("Hide
   * Preview"; Apple's Show/Hide for what is shown and hidden). */
  on?: string;
  /** A switch whose tick says its state (an attribute in effect, one
   * choice of several). */
  tick: boolean;
  when: readonly Need[];
}

interface TableItem {
  command?: string;
  title?: string;
  on?: string;
  tick?: boolean;
  when?: string[];
  items?: (TableItem | string)[];
}

/** Every page's command of the menus, in the table's order. */
export function rulesOf(items: readonly (TableItem | string)[]): Rule[] {
  return items.flatMap((i): Rule[] => {
    if (typeof i === "string") return [];
    const own: Rule[] =
      i.command === undefined
        ? []
        : [{ name: i.command, title: i.title ?? i.command, ...(i.on === undefined ? {} : { on: i.on }), tick: i.tick === true, when: (i.when ?? []) as Need[] }];
    return [...own, ...rulesOf(i.items ?? [])];
  });
}

/** The table's rules, by command. */
export const RULES: ReadonlyMap<string, Rule> = new Map(rulesOf(table.menus.flatMap((m) => m.items as (TableItem | string)[])).map((r) => [r.name, r]));

/** Whether the command `name` can act now, as far as the table says
 * (a command not in the menus: always). */
export function canAct(name: string, s: Situation): boolean {
  return RULES.get(name)?.when.every((n) => s[n]) ?? true;
}

/** Whether the command `name` is a switch of the menus (a tick or
 * words). */
export function isSwitch(name: string): boolean {
  const r = RULES.get(name);
  return r !== undefined && (r.tick || r.on !== undefined);
}

/** What the menus say: the commands that cannot act (greyed), and the
 * switches that are on (ticked, or in their `on` words), each in the
 * table's order. */
export interface MenuState {
  off: string[];
  on: string[];
}

/** The menus' state now: `offered` says whether the page has the command
 * here at all (a kind of file's, a build's, the application's); `isOn`
 * whether a switch is on. */
export function menuState(s: Situation, offered: (name: string) => boolean, isOn: (name: string) => boolean): MenuState {
  const off: string[] = [];
  const on: string[] = [];
  for (const name of RULES.keys()) {
    if (!offered(name) || !canAct(name, s)) off.push(name);
    if (isSwitch(name) && isOn(name)) on.push(name);
  }
  return { off, on };
}

/** The words of the item `name` now: its `on` words when it is on. */
export function titleNow(name: string, on: boolean): string {
  const r = RULES.get(name);
  if (r === undefined) return name;
  return on && r.on !== undefined ? r.on : r.title;
}

/** A menu's title case as the page's own menus write theirs: the first
 * word as it is, the others small ("Hide Preview": "Hide preview"). */
export function sentence(title: string): string {
  const [first = "", ...rest] = title.split(" ");
  return [first, ...rest.map((w) => w.toLowerCase())].join(" ");
}
