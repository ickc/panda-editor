#!/usr/bin/env node
// The manual's page of keys and menus (DESIGN, "The manual"), made from
// Panda's own tables so that it cannot fall behind the program: every
// command's title (`TITLES`, ui/src/commands.ts), its default keys on an
// Apple keyboard and on any other (ui/src/keymap.ts's `defaults`, read as
// the page reads them), the keys the applications add
// (crates/panda-server/src/shell.rs's `keys`), and the menus
// (ui/src/menus.json). Written into manual/keys.md, which is committed.
//
//     node scripts/manual-keys.mjs           # writes manual/keys.md
//     node scripts/manual-keys.mjs --check   # fails if it is not up to date
//
// The interface's modules are bundled by esbuild (ui/'s, so `npm ci` in ui
// first) and imported whole: their own imports name no extensions, which
// Node does not resolve.

import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const root = new URL("..", import.meta.url);
const at = (path) => fileURLToPath(new URL(path, root));
const PAGE = at("manual/keys.md");

const esbuild = createRequire(at("ui/package.json"))("esbuild");
const bundle = await esbuild.build({
  stdin: {
    contents: `
      export { TITLES } from "./commands";
      export { defaults, resolve, keysOf } from "./keymap";
      export { parseKeys, shownKeys } from "./keys";
    `,
    resolveDir: at("ui/src"),
    loader: "ts",
  },
  bundle: true,
  format: "esm",
  platform: "node",
  write: false,
  logLevel: "error",
});
const code = bundle.outputFiles[0].text;
const { TITLES, defaults, resolve, keysOf, parseKeys, shownKeys } = await import(`data:text/javascript;base64,${Buffer.from(code).toString("base64")}`);

/** The applications' own block of keys, read out of shell.rs's `keys`
 * (the one place it is written): each `bind("KEY", …)`. Fails on a line it
 * does not understand, so that a change there is not missed. */
function shellBlock() {
  const rust = readFileSync(at("crates/panda-server/src/shell.rs"), "utf8");
  const body = rust.match(/pub fn keys\(lone: bool\) -> Vec<KeyBlock> \{([\s\S]*?)\n\}/);
  if (body === null) throw new Error("shell.rs: `pub fn keys(lone: bool)` not found");
  const bindings = {};
  for (const line of body[1].split("\n").filter((l) => l.includes('bind("'))) {
    const m = line.match(/bind\("([^"]+)",\s*(?:None|Some\("([^"]+)"\)|\(!lone\)\.then_some\("([^"]+)"\))\)/);
    if (m === null) throw new Error(`shell.rs: a binding not understood: ${line.trim()}`);
    bindings[m[1]] = m[2] ?? m[3] ?? null;
  }
  if (Object.keys(bindings).length === 0) throw new Error("shell.rs: no binding found in `keys`");
  return { bindings };
}

/** The applications' keys of a file's place on a system, out of shell.rs's
 * `place_keys`, as `shellBlock`: `manager` is its file manager's name
 * there. */
function placeBlock(manager) {
  const rust = readFileSync(at("crates/panda-server/src/shell.rs"), "utf8");
  const body = rust.match(/pub fn place_keys\(manager: Option<FileManager>\) -> Vec<KeyBlock> \{([\s\S]*?)\n\}/);
  if (body === null) throw new Error("shell.rs: `pub fn place_keys` not found");
  const arm = body[1].split(/\n\s*Some\(/).find((a) => a.split("=>")[0].includes(`FileManager::${manager}`));
  const bindings = Object.fromEntries([...(arm ?? "").split("],")[0].matchAll(/\("([^"]+)", "([^"]+)"\)/g)].map((m) => [m[1], m[2]]));
  if (Object.keys(bindings).length === 0) throw new Error(`shell.rs: no binding found in \`place_keys\` for ${manager}`);
  return { bindings };
}

// every command is accepted by the resolver (the page's own are given by
// main.ts, which cannot be imported here: they are TITLES' names)
const app = Object.fromEntries(Object.keys(TITLES).map((n) => [n, () => true]));
const shell = shellBlock();
// (Cmd is no key to press with on the other keyboards: Windows's own)
const shellElsewhere = { bindings: Object.fromEntries(Object.entries(shell.bindings).filter(([k]) => !/\bcmd-/.test(k))) };
const [finder, explorer, otherManager] = ["Finder", "Explorer", "Other"].map(placeBlock);
for (const [key, command] of [shell, finder, explorer, otherManager].flatMap((b) => Object.entries(b.bindings))) {
  if (command !== null && !(command in TITLES)) throw new Error(`shell.rs binds ${key} to ${command}, which has no title`);
}

/** Each command's keys, as the command list shows them. */
function keysFor(apple, blocks) {
  const keys = resolve(blocks, apple, app);
  if (keys.problems.length > 0) throw new Error(keys.problems.join("\n"));
  const out = new Map();
  for (const [name, list] of keysOf(keys)) out.set(name, list.map((k) => shownKeys(k, apple)));
  return out;
}
const mac = keysFor(true, defaults(true));
const other = keysFor(false, defaults(false));
const macApp = keysFor(true, [...defaults(true), shell, finder]);
const windowsApp = keysFor(false, [...defaults(false), shellElsewhere, explorer]);
const linuxApp = keysFor(false, [...defaults(false), shellElsewhere, otherManager]);

/** The keys of `name` in a cell: those of every page, then those only the
 * applications add, marked (and by the system, where it is one's). */
function cell(name, page, inApp, inOther = inApp) {
  const everywhere = page.get(name) ?? [];
  const [one, two] = [inApp, inOther].map((app) => (app.get(name) ?? []).filter((k) => !everywhere.includes(k)));
  const shown = [
    ...everywhere,
    ...one.map((k) => (two.includes(k) ? `${k} (app)` : `${k} (app, on Windows)`)),
    ...two.filter((k) => !one.includes(k)).map((k) => `${k} (app, on Linux)`),
  ];
  return shown.length === 0 ? "" : shown.join(", ");
}

/** The groups of the list, by the commands' names. */
const GROUPS = {
  cursor: "The cursor, and several cursors",
  select: "Selecting",
  delete: "Deleting",
  edit: "Editing",
  line: "Lines",
  list: "Lists",
  format: "Formatting",
  table: "Tables",
  csv: "Table files",
  view: "The view",
  find: "Finding in a note",
  editor: "The editor",
  note: "Notes and files",
  link: "Links",
  outline: "Outlines (TaskPaper)",
  notebook: "Notebooks",
  library: "Libraries",
  git: "Git",
  commands: "The command list",
  settings: "Settings",
  tab: "Tabs",
  debug: "Telling us about a problem",
  files: "The files",
};

const groups = new Map();
for (const name of Object.keys(TITLES)) {
  const space = name.split(".")[0];
  if (!(space in GROUPS)) throw new Error(`no group for the command ${name}: add its namespace to GROUPS`);
  const list = groups.get(space) ?? [];
  list.push(name);
  groups.set(space, list);
}

/** A table cell's text: a `|` would end the cell. */
const esc = (s) => s.replaceAll("|", "\\|");

/** macOS's own items of the menus, by their names in menus.json. */
const SYSTEM = {
  about: "About Panda",
  services: "Services",
  hide: "Hide Panda",
  hide_others: "Hide Others",
  show_all: "Show All",
  quit: "Quit Panda",
  open_recent: "Open Recent",
  undo: "Undo",
  redo: "Redo",
  cut: "Cut",
  copy: "Copy",
  paste: "Paste",
  select_all: "Select All",
  fullscreen: "Toggle Full Screen",
  minimize: "Minimize",
  zoom: "Zoom",
  bring_all_to_front: "Bring All to Front",
};

/** A key of menus.json as a Mac (`apple`) shows it, or another system. */
function menuKey(text, apple) {
  const strokes = parseKeys(text, apple);
  if (typeof strokes === "string") throw new Error(`menus.json: the key ${text}: ${strokes}`);
  return shownKeys(strokes, apple);
}

/** Whether a menu or an item is one of `system`'s (menus.json's `for`). */
const isFor = (item, system) => item.for === undefined || item.for.includes(system);

/** The lines of one menu's items on a Mac, nested for a submenu. */
function menuLines(items, depth) {
  const out = [];
  const pad = "    ".repeat(depth);
  for (const item of items) {
    if (item === "-" || item.separator) continue;
    if (item.hidden || !isFor(item, "mac")) continue;
    if ("submenu" in item) {
      out.push(`${pad}- ${item.submenu}`);
      out.push(...menuLines(item.items, depth + 1));
      continue;
    }
    let title = item.title;
    if ("system" in item && title === undefined) {
      title = SYSTEM[item.system];
      if (title === undefined) throw new Error(`menus.json: macOS's item ${item.system} has no words here: add it to SYSTEM`);
    }
    if (title === undefined) throw new Error(`menus.json: an item without a title: ${JSON.stringify(item)}`);
    const key = item.key === undefined ? "" : ` (${menuKey(item.key, true)})`;
    // a switch whose words say its state: both words (DESIGN, "Menus that
    // say their state")
    const words = item.on === undefined ? title : `${title} / ${item.on}`;
    out.push(`${pad}- ${words}${key}`);
  }
  return out;
}

const menus = JSON.parse(readFileSync(at("ui/src/menus.json"), "utf8")).menus;

/** The items Windows and Linux have and a Mac has not, a line each. */
function elsewhereLines() {
  const out = [];
  const walk = (items, path) => {
    for (const item of items) {
      if (typeof item === "string" || item.separator || item.hidden) continue;
      if (item.items !== undefined) walk(item.items, `${path} > ${item.submenu}`);
      if (isFor(item, "mac")) continue;
      const key = item.key === undefined ? "" : ` (${menuKey(item.key, false)})`;
      const only = isFor(item, "windows") && isFor(item, "linux") ? "" : isFor(item, "windows") ? ", on Windows" : ", on Linux";
      out.push(`- ${path} > ${item.title}${key}${only}`);
    }
  };
  for (const menu of menus) walk(menu.items, menu.title);
  return out;
}

const lines = [];
lines.push("---");
lines.push("title: Keys and menus");
lines.push("---");
lines.push("");
lines.push("<!-- Made by scripts/manual-keys.mjs from Panda's own tables: do not edit it by hand. -->");
lines.push("");
lines.push(
  "Every command Panda has, with the keys it comes with, and the menus of the desktop applications.",
  "This page is made from Panda's own lists, so it says what the program does.",
);
lines.push("");
lines.push(
  "To find a command by its name, open the command list (Shift-Cmd-P on a Mac, Ctrl-Shift-P or F1 elsewhere) and type a few of its words.",
  "The list shows each command's keys beside it.",
  "A command is offered only where it can act: a table's commands in a table, a notebook's in a notebook.",
);
lines.push("");
lines.push("## How keys are written");
lines.push("");
lines.push(
  "Cmd is the Command key (⌘), Option the Option key (⌥), Ctrl the Control key and Shift the Shift key.",
  "Cmd-B means: hold Cmd and press B.",
  "Two keys with a space between them are pressed one after the other.",
);
lines.push("");
lines.push(
  "The **Apple keyboard** column is for a Mac, an iPad with a keyboard, and any keyboard on an Apple device.",
  "The **other keyboard** column is for Linux and Windows.",
  "A key marked “(app)” works in Panda's applications, and not in a web browser, which keeps that key for itself or cannot do the thing.",
);
lines.push("");
lines.push(
  "Keys you do not see here are left to the system.",
  "On a Mac, the text keys every Mac application has keep their meaning: Ctrl-A and Ctrl-E go to the start and the end of the line, Ctrl-K deletes to its end and Ctrl-Y puts back what was deleted.",
  "You can change any key in your own keymap file, `keymap.json`, beside your [settings file](settings.md): it names each command by the name in the last column.",
);
lines.push("");
lines.push("## The menus of the Mac application");
lines.push("");
lines.push(
  "macOS adds a few items of its own (in Edit and in Window) that are not listed here.",
  "An item that cannot act where you are is greyed: Show Whitespace in a note drawn as a document, a note's commands with no note open, Insert Table in a table.",
  "A switch that is on has a tick beside it, or its words say what choosing it does: Show Sidebar / Hide Sidebar.",
);
lines.push("");
for (const menu of menus.filter((m) => isFor(m, "mac"))) {
  lines.push(`### ${menu.title}`);
  lines.push("");
  lines.push(...menuLines(menu.items, 0));
  if (lines.at(-1) !== "") lines.push("");
}
lines.push("## The menus on Windows and Linux");
lines.push("");
lines.push(
  "Each window has its own: the Mac's File, Edit, Format, View and Help, their items' keys those of the other keyboard below.",
  "Alt with the letter underlined in a menu's title opens it, and so do F10 and the arrows.",
  "There is no Panda menu and no Window menu; these items are only there:",
);
lines.push("");
lines.push(...elsewhereLines());
lines.push("");
lines.push("## Every command");
lines.push("");
for (const [space, names] of groups) {
  lines.push(`### ${GROUPS[space]}`);
  lines.push("");
  lines.push("| Command | Apple keyboard | Other keyboard | Name |");
  lines.push("|---|---|---|---|");
  for (const name of names) {
    lines.push(`| ${esc(TITLES[name])} | ${esc(cell(name, mac, macApp))} | ${esc(cell(name, other, windowsApp, linuxApp))} | \`${name}\` |`);
  }
  lines.push("");
}
while (lines.at(-1) === "") lines.pop();
const page = lines.join("\n") + "\n";

if (process.argv.includes("--check")) {
  let was = "";
  try {
    was = readFileSync(PAGE, "utf8");
  } catch {}
  if (was !== page) {
    console.error("manual/keys.md is not what scripts/manual-keys.mjs makes from Panda's tables: run `node scripts/manual-keys.mjs` and commit it.");
    process.exit(1);
  }
} else {
  writeFileSync(PAGE, page);
}
