// The page: the files (a tree, a filter, a quick-open), the editor and the
// preview, wired to the connection. The open file is the address's
// `#path` (with `#fragment` after it for a place in it), so that reload,
// back and forward work and an address can be opened on another device.

import { EditorView } from "@codemirror/view";

import { serverAddress } from "./address";
import "./style.css";
import "./drawn.css";

import { availableIn, commandsOf, notebookOnly, outlineOnly, TITLES } from "./commands";
import { Connection } from "./connection";
import { Contents } from "./contents";
import { type Kept, keptIn, keptText, Session, sendKept } from "./editor";
import { type EditorLink, followLinks, linkAtPos, noteCompletion } from "./editorlinks";
import { askOutline } from "./outline";
import { markdownNames } from "./outlinetext";
import { cellRunner, copyNames, type LiveHooks, liveAtCursor, liveHooks, newCodeCell } from "./notebook";
import { LivePanel } from "./live";
import { Power } from "./power";
import { LibraryTrust } from "./trust";
import { FileActions, nearest } from "./fileops";
import { Filter, QuickOpen } from "./finder";
import { followFocus } from "./focus";
import { Follow } from "./follow";
import { TableEditor, tableButton } from "./grid";
import { GroupView } from "./groupview";
import { History } from "./history";
import { icon, iconButton } from "./icons";
import { type ImageHooks, images, keepPageOnDrop } from "./images";
import {
  type AppCommands,
  aroundCommands,
  defaults,
  editorCommandOf,
  editorKeys,
  isApple,
  type Keys,
  keysOf,
  listenForKeys,
  offerCommands,
  resolve,
  runCommandNamed,
} from "./keymap";
import { shownKeys } from "./keys";
import { Layout, type Pane } from "./layout";
import { onCodeLoading, retryCode } from "./code";
import { onMathLoading, retryMath } from "./mathload";
import { DEFAULT_LOOK, Look } from "./look";
import { connect as connectMemory, hello as memoryHello, recall, remember, watch } from "./memory";
import { type Panel, PreviewSwitch, RightSidebar } from "./panels";
import { hrefOf, type LinkTarget, placeOfHash, resolveLink, resolveWikilink } from "./paths";
import { closeMenu, type MenuItems, showMenu } from "./menu";
import { type LinkClick, Preview } from "./preview";
import { ConnectionLost, type FileEntry, type HelloAnswer, type Kind, ProtocolError, type SearchHit, type Settings, type Style } from "./protocol";
import { besideName, setKindNames } from "./kinds";
import { alias, record, recording, report, setRecording, whenRecording } from "./record";
import { ReportDialog } from "./report";
import { tableOf } from "./spans";
import { onCodeTooLong, PREVIEW_CODE_MAX } from "./codepreview";
import { StatusLine } from "./status";
import { Tab } from "./tab";
import { Tabs } from "./tabs";
import { FileTree } from "./tree";

function element<T extends HTMLElement>(id: string): T {
  const e = document.getElementById(id);
  if (e === null) throw new Error(`#${id} is missing`);
  return e as T;
}

// after a command run from a control, the focus back where the person
// was (focus.ts)
followFocus();
/** The open notes (tabs.ts; DESIGN, "Tabs inside one page"): one tab for
 * now, whose note an opening replaces. */
const tabs = new Tabs<Tab>();
/** The note every command and helper acts on: the focused group's current
 * tab (the one way to it: there is no page-wide note). */
function current(): Tab | null {
  return tabs.current();
}
/** Where the group shows its current tab's editor (`groupView`). */
const editorBox = element("editor");
const libraryHeading = element("library");
const fileName = element("file");
const status = new StatusLine(element("status"), element("notice"), element("alert"));
// (an icon alone: "Files" its name, DESIGN, "Icons")
const filesToggle = element<HTMLButtonElement>("files-toggle");
iconButton(filesToggle, "layout-sidebar", "Files", "Show or hide the files");
const layout = new Layout(
  document.body,
  element("panes"),
  filesToggle,
  element("sidebar"),
  element("right-sidebar"),
  element("scrim"),
  () => current()?.session.keepCursorInView(),
  { leaving: (p) => following.leaving(p), shown: (p) => following.shown(p) },
);
const tree = new FileTree(
  element("tree"),
  (p) => go(p),
  (t) => actions?.setTarget(t),
  (a) => actions?.run(a),
  (at) => actions?.openMenu(at),
);
const filter = new Filter(
  element<HTMLInputElement>("filter"),
  element("matches"),
  element("filter-summary"),
  element("tree"),
  (p) => go(p),
);
const quickOpen = new QuickOpen(
  element<HTMLDialogElement>("quick-open"),
  element<HTMLInputElement>("quick-input"),
  element("quick-list"),
  element("quick-summary"),
  element<HTMLButtonElement>("quick-text"),
  {
    open: (p) => go(p),
    openAt: (hit) => openAt(hit),
    make: (name) => makeNote(name),
    search: (query) => conn.request({ t: "search", query }),
    commands: () => listedCommands(),
    run: (name) => runCommand(name),
  },
);
const preview = new Preview(
  element<HTMLIFrameElement>("preview"),
  follow,
  () => following.previewChanged(),
  () => following.previewMoved(),
);
const following = new Follow(preview, element<HTMLIFrameElement>("preview"));
const look = new Look(layout, preview, {
  bar: element("bar"),
  mark: element("mark"),
  menu: element("sidebar"),
  aside: element("right-sidebar"),
  reading: element("preview-pane"),
});
/** The person's settings file, for Panda's menu's last line. */
let settingsPath = "";
/** Whether markup is hidden away from the cursor: a switch, on until the
 * person turns it off (remembered: memory.ts). */
let hidesMarkup = recall("markup") !== "shown";
function setMarkup(hide: boolean): void {
  hidesMarkup = hide;
  // (on the page, as the sides are: `data-sidebar`, `data-preview`,
  // `data-right`)
  document.body.dataset["markup"] = hide ? "hidden" : "shown";
  for (const t of tabs.all()) t.session.hideMarkup(hidesMarkup);
}
setMarkup(hidesMarkup);
function switchMarkup(): void {
  setMarkup(!hidesMarkup);
  remember("markup", hidesMarkup ? "hidden" : "shown");
}
// (the core's value, once it answers)
watch("markup", (v) => setMarkup(v !== "shown"));

const scheme = location.protocol === "https:" ? "wss:" : "ws:";
const socket = serverAddress("ws");
socket.protocol = scheme;
const conn = new Connection(socket.href);
// what the page remembers is told to the core (memory.ts)
connectMemory((key, value) =>
  conn.request({ t: "remember", key, value }).then(
    () => true,
    (e: unknown) => {
      if (e instanceof ConnectionLost) throw e;
      return false;
    },
  ),
);
/** The notes removed and the renames that changed links (the library's: a
 * dialog of the files' menu). */
const history = new History(
  element<HTMLDialogElement>("history"),
  conn,
  (t) => status.say(t),
  (p) => {
    if (current()?.path !== p) go(p);
  },
);
/** This note's versions: a panel of the right sidebar. */
const noteHistory = new History(element("history-pane"), conn, (t) => status.say(t));
let actions: FileActions | null = null;
actions = new FileActions(
  element("file-actions"),
  element<HTMLButtonElement>("file-more"),
  element("file-error"),
  tree,
  conn,
  (p) => openMade(p),
  (path, trash) =>
    status.say(`${path} was moved to the trash (${trash}). Its versions stay in the history: “Removed, renamed…” in the files’ menu lists removed notes.`),
  () => void history.showRemoved(),
  element<HTMLDialogElement>("links"),
  (t) => status.say(t),
);
const reportDialog = new ReportDialog(element<HTMLDialogElement>("report"), (t) => status.say(t));
// (the record on stays on across a reload, so that what goes wrong at a
// page's start can be recorded too)
if (recall("record") === "on") setRecording(true);
watch("record", (v) => setRecording(v === "on"));

/** The preview's pane (panels.ts): shown or hidden on a wide window. */
const previewSwitch = new PreviewSwitch(document.body, () => following.previewChanged());
/** The right sidebar (panels.ts): this note's contents, its history. */
/** The contents' button that folds all or unfolds all, in the sidebar's
 * header while they show (an icon, its words saying what it will do). */
const foldAll = document.createElement("button");
foldAll.type = "button";
foldAll.className = "fold-all icon-only";
const contents = new Contents(
  element("contents-pane"),
  foldAll,
  (pos, focus) => goToHeading(pos, focus),
  () => {
    if (layout.narrow) rightSidebar.close();
    else current()?.view.focus();
  },
);
const contentsPanel: Panel = {
  name: "contents",
  title: "Contents",
  element: element("contents-pane"),
  mount: (focus) => contents.mount(focus),
  unmount: () => contents.unmount(),
};
const historyPanel: Panel = {
  name: "history",
  title: "History",
  element: element("history-pane"),
  mount: (focus) => showNoteHistory(focus),
  unmount: () => {},
};
/** The history panel follows the note open. */
function showNoteHistory(focus = false): void {
  if (historyPanel.element.hidden) return;
  const tab = current();
  if (tab === null) noteHistory.empty();
  else void noteHistory.show(tab.path, focus);
}
const rightSidebar = new RightSidebar(document.body, element("right-head"), [contentsPanel, historyPanel], layout.narrow);
element("right-head").append(foldAll);
/** An entry of the contents chosen: the editor's cursor at its heading,
 * in view, the preview following as for any move of the cursor; on a
 * narrow screen the drawer closes and the pane that shows shows the
 * heading. It never changes the text. */
function goToHeading(pos: number, focus: boolean): void {
  const s = current();
  if (s === null) return;
  following.cursorPlaced();
  s.view.dispatch({
    selection: { anchor: pos },
    effects: EditorView.scrollIntoView(pos, { y: "start", yMargin: 24 }),
    userEvent: "select.contents",
  });
  if (layout.narrow) {
    rightSidebar.close();
    if (layout.pane === "preview") following.showLine(s.view.state.doc.lineAt(pos).number);
    return;
  }
  if (focus) s.view.focus();
}
const previewToggle = element<HTMLButtonElement>("preview-toggle");
// (icons alone: their words are their names and tooltips, DESIGN "Icons")
iconButton(previewToggle, "eye", "Preview", "Show or hide the preview");
previewToggle.addEventListener("click", () => previewSwitch.toggle());
const rightToggle = element<HTMLButtonElement>("right-toggle");
// (its name is the panel it shows or would show, showRight)
rightToggle.replaceChildren(icon("layout-sidebar-right"));
rightToggle.classList.add("icon-only");
rightToggle.addEventListener("click", () => rightSidebar.toggle());
const panes = element("panes");
/** Panda's menu (the mark's, menu.ts): the preview, the right sidebar's
 * panels, the view's switches, every command, where the settings file
 * is. */
const mark = element<HTMLButtonElement>("mark");
let markMenu = false;
/** A command's first key, as the keyboard says it ("" for none). */
function keyOf(name: string): string {
  return (keysOf(keys).get(name) ?? []).map((k) => shownKeys(k, apple))[0] ?? "";
}
function pandaMenu(): MenuItems {
  const open = rightSidebar.current?.name ?? "closed";
  const narrow = layout.narrow;
  // (restricted: the shield's choice, the only place for it on a phone)
  const trust = library.menuItem();
  return [
    ...(trust === null ? [] : [{ ...trust, keys: "" }, null]),
    // (a phone's Write / Read is its preview's switch)
    ...(narrow || previewSwitch.isAbsent
      ? []
      : [{ label: "Preview", keys: keyOf("view.preview"), checked: previewSwitch.isOn, toggle: true, run: () => previewSwitch.toggle() }]),
    // chosen again, each closes the sidebar;
    // on a phone each opens its drawer
    ...rightSidebar.panels
      .filter((p) => !rightSidebar.isAbsent(p.name))
      .map((p) => ({
        label: p.title,
        keys: keyOf(`view.${p.name}`),
        checked: open === p.name,
        run: () => rightSidebar.toggleWith(p.name),
      })),
    // (chosen again when it is closed, it opens the sidebar with its last
    // panel)
    ...(narrow ? [] : [{ label: "Right sidebar closed", keys: "", checked: open === "closed", run: () => rightSidebar.toggle() }]),
    null,
    { label: "Hide markup", keys: keyOf("view.hide_markup"), checked: hidesMarkup, toggle: true, run: switchMarkup },
    { label: "Reading follows writing", keys: keyOf("view.follow"), checked: following.isOn, toggle: true, run: () => following.switch() },
    null,
    { label: "Every command…", keys: keyOf("commands.show"), run: () => runCommand("commands.show") },
    ...(settingsPath === "" ? [] : [null, { label: `Settings: ${settingsPath}`, keys: "", disabled: true, run: () => {} }]),
  ];
}
mark.setAttribute("aria-expanded", "false");
mark.addEventListener("click", () => {
  if (markMenu) return closeMenu();
  markMenu = true;
  mark.setAttribute("aria-expanded", "true");
  showMenu(pandaMenu(), mark, "Panda", {
    opener: mark,
    closed: () => {
      markMenu = false;
      mark.setAttribute("aria-expanded", "false");
    },
  });
});
/** What shows the preview's and the right sidebar's state: the bar's two
 * buttons; on a narrow screen, the switch Write / Read (gone for a
 * document with no preview) and the drawer's scrim. */
function showRight(): void {
  const open = rightSidebar.current;
  rightToggle.setAttribute("aria-label", rightSidebar.next.title);
  rightToggle.setAttribute("aria-pressed", String(open !== null));
  rightToggle.setAttribute("aria-expanded", String(open !== null));
  foldAll.hidden = open !== contentsPanel;
  previewToggle.setAttribute("aria-pressed", String(previewSwitch.isOn));
  previewToggle.hidden = previewSwitch.isAbsent;
  panes.hidden = previewSwitch.isAbsent;
  if (previewSwitch.isAbsent && layout.narrow && layout.pane === "preview") layout.show("editor");
  layout.rightChanged();
}
rightSidebar.onChange = showRight;
previewSwitch.onChange = () => {
  showRight();
  // (the live panel is over the preview's pane: it goes with it)
  if (!previewSwitch.shown && !layout.narrow) live.close();
};
layout.rightOpen = () => rightSidebar.current !== null;
layout.closeRight = () => rightSidebar.close();
layout.onNarrow = (narrow) => rightSidebar.setNarrow(narrow);
showRight();
/** The preview's command: on a wide window its pane shown or hidden; on a
 * narrow one, Write or Read. */
function togglePreview(): boolean {
  if (previewSwitch.isAbsent) return false;
  if (layout.narrow) layout.show(layout.pane === "preview" ? "editor" : "preview");
  else previewSwitch.toggle();
  return true;
}
/** The table editor (grid.ts): a panel over the editor's pane. */
const tableEditor = new TableEditor(element("table-editor"), {
  keys: (name) => (keysOf(keys).get(name) ?? []).map((k) => shownKeys(k, apple)).join(", "),
  say: (t) => status.say(t),
  event: (t) => status.event(t),
  commandOf: (e) => editorCommandOf(keys, e),
  narrow: () => layout.narrow,
});
/** The table editor's commands that only it does: in the text they say
 * where they act. */
function inTableEditor(name: string): () => boolean {
  return () => {
    if (tableEditor.isOpen()) return tableEditor.run(name);
    status.say(`“${TITLES[name] ?? name}” acts in the table editor: put the cursor in a table and open it (“Table: open the table editor”).`);
    return true;
  };
}
/** Restricted mode (trust.ts): whether this library is trusted on this
 * device, the one place the page asks before code of it would run. */
const library = new LibraryTrust(
  {
    conn,
    say: (t) => status.say(t),
    event: (t) => status.event(t),
    // (what can be opened live says what the trust allows; a cell's own
    // scripts close when it is restricted again)
    changed: () => {
      live.trustChanged();
      preview.trustChanged();
      for (const t of tabs.all()) t.session.addOutputs([]);
    },
  },
  element<HTMLDialogElement>("trust-choice"),
  element<HTMLButtonElement>("trust"),
);
/** What the live panel showed to be seen (the preview's pane on a wide
 * window, the Read pane on a phone), undone when it closes. */
let liveShowed: { preview: boolean; pane: Pane | null } | null = null;
/** The live panel (live.ts; DESIGN, "Live outputs"): one output at a time,
 * live, over the preview's pane, at the person's act. */
const live = new LivePanel({
  // over the preview's pane, shown for it if it was hidden (on a phone,
  // the Read pane), and as it was again when the panel closes; the right
  // sidebar untouched
  place: () => {
    if (previewSwitch.isAbsent) return null;
    liveShowed ??= { preview: false, pane: null };
    if (layout.narrow) {
      if (layout.pane !== "preview") {
        liveShowed.pane ??= layout.pane;
        layout.show("preview");
      }
    } else if (!previewSwitch.isOn) {
      liveShowed.preview = true;
      // (not remembered: a reload finds the pane as the person left it)
      previewSwitch.set(true, false);
    }
    return element("preview-pane");
  },
  closed: () => {
    const showed = liveShowed;
    liveShowed = null;
    if (showed === null) return;
    if (showed.preview && previewSwitch.isOn && !layout.narrow) previewSwitch.set(false, false);
    if (showed.pane !== null && layout.narrow && layout.pane === "preview") layout.show(showed.pane);
  },
  trusted: () => library.trusted,
  askTrust: () => {
    if (library.changeable) library.openChoice();
    else status.say(library.heldBack());
  },
  say: (t) => status.say(t),
});
preview.onLive = (t) => live.show(t);
preview.trusted = () => library.trusted;
/** What the editor's outputs open live with (one object: the outputs'
 * widgets compare it). */
const liveForEditor: LiveHooks = { open: (t) => live.show(t), trusted: () => library.trusted };
/** Power mode (power.ts): a notebook's cells run through a Jupyter
 * server, only ever at the person's act, in a trusted library. */
const power = new Power(
  {
    conn,
    tab: () => current(),
    tabs: () => tabs.all(),
    say: (t) => status.say(t),
    event: (t) => status.event(t),
    trusted: () => library.trusted,
    heldBack: () => library.heldBack(),
  },
  element<HTMLDialogElement>("kernel-connect"),
  element("kernel"),
);
/** What shows the focused group's current tab (groupview.ts): the one
 * place a tab is put on screen, and taken off it again. */
const groupView = new GroupView(tabs.focused, {
  editor: editorBox,
  preview,
  following,
  contents,
  power,
  line: status,
  kind: (k) => showKind(k),
  label: (t) => label(t),
  updated: (u) => tableEditor.editorUpdated(u),
});
// (its commands are there only while they can act: keymap.ts lets
// Jupyter's keys fall through to the text's otherwise)
offerCommands((name) => power.offers(name) && library.offers(name));
conn.onStatus((s) => {
  if (s !== "open") power.lost();
});
/** The page's commands that are not the text's, by name (the text's are
 * in commands.ts). */
const app: AppCommands = {
  ...power.commands(),
  ...library.commands(),
  "notebook.live": () => {
    const tab = current();
    if (tab === null || tab.kind !== "notebook") return false;
    const t = liveAtCursor(tab.view.state);
    if (typeof t === "string") status.say(t);
    else live.show(t);
    return true;
  },
  "table.open_editor": () => {
    const tab = current();
    if (tab === null) return false;
    void tableEditor.open(tab.view, tab.kind === "csv");
    return true;
  },
  // a CSV file's two views (DESIGN, "CSV files in the table editor")
  "csv.show_table": () => {
    const s = current();
    if (s === null || s.kind !== "csv") return false;
    void tableEditor.open(s.view, true);
    return true;
  },
  "csv.show_text": () => {
    if (!tableEditor.isCsv()) return false;
    void tableEditor.close();
    return true;
  },
  "table.merge": inTableEditor("table.merge"),
  "table.split": inTableEditor("table.split"),
  "table.row_head": inTableEditor("table.row_head"),
  "table.row_body": inTableEditor("table.row_body"),
  "table.row_foot": inTableEditor("table.row_foot"),
  // (in the text the key is the browser's: its own menu)
  "table.menu": () => tableEditor.isOpen() && tableEditor.run("table.menu"),
  "commands.show": () => {
    quickOpen.show("commands");
    return true;
  },
  "note.quick_open": () => {
    quickOpen.show("names");
    return true;
  },
  // the quick-open searching the notes' text, with the text's selection
  // when it is a few words of one line (as VS Code's search does)
  "note.search": () => {
    const state = current()?.view.state;
    const sel = state?.sliceDoc(state.selection.main.from, state.selection.main.to) ?? "";
    quickOpen.show("text", sel.includes("\n") || sel.length > 200 ? "" : sel.trim());
    return true;
  },
  // Typing is saved as it is typed: the key is taken so that the browser
  // does not offer to save the page.
  "note.save": () => true,
  // the link the cursor is in, followed as a click in the preview would
  "link.follow": () => {
    const view = current()?.view;
    const at = view === undefined ? null : linkAtPos(view.state, view.state.selection.main.head);
    if (at === null) return false;
    follow(at.link);
    return true;
  },
  // a TaskPaper outline's copy as Markdown, beside it (DESIGN, "TaskPaper")
  "outline.copy_markdown": () => {
    const s = current();
    if (s === null || s.kind !== "taskpaper") return false;
    void copyAsMarkdown(s.view, s.path);
    return true;
  },
  // a notebook's (DESIGN, "Notebooks in the editor"): a code cell below
  // the cursor's cell, and its text as a note; a note as a notebook
  "notebook.new_cell": () => {
    const s = current();
    if (s === null || s.kind !== "notebook") return false;
    return newCodeCell(s.view);
  },
  "notebook.copy_markdown": () => {
    const s = current();
    if (s === null || s.kind !== "notebook") return false;
    void saveCopy(s.path, s.view.state.doc.toString(), "md", "Markdown");
    return true;
  },
  "note.copy_notebook": () => {
    const s = current();
    if (s === null || s.kind !== "markdown") return false;
    void saveCopy(s.path, s.view.state.doc.toString(), "ipynb", "a notebook");
    return true;
  },
  // the event record (record.ts): off until turned on here
  "debug.record": () => {
    setRecording(!recording());
    remember("record", recording() ? "on" : "off");
    status.say(
      recording()
        ? "The event record is on, in this page's memory only (no note's text): do again what went wrong, then “Save a report”."
        : "The event record is off, and what it held is forgotten.",
    );
    return true;
  },
  "debug.report": () => {
    reportDialog.show(report({ agent: navigator.userAgent, width: innerWidth, height: innerHeight, narrow: layout.narrow }));
    return true;
  },
  // the sides (panels.ts, layout.ts) and the view's switches
  ...rightSidebar.commands(),
  "view.preview": togglePreview,
  "view.files": () => {
    layout.toggleFiles();
    return true;
  },
  "view.hide_markup": () => {
    switchMarkup();
    return true;
  },
  "view.follow": () => {
    following.switch();
    return true;
  },
  // the files' menu, on the tree's item with the focus (the note open,
  // unless the person moved in the tree): the files are shown first
  ...Object.fromEntries(
    (
      [
        ["files.new_note", "note"],
        ["files.new_folder", "folder"],
        ["files.rename", "rename"],
        ["files.move", "move"],
        ["files.remove", "remove"],
        ["files.removed", "removed"],
      ] as const
    ).map(([name, action]) => [
      name,
      () => {
        if (action !== "removed" && !layout.menuShown) layout.openMenu();
        actions?.run(action);
        return true;
      },
    ]),
  ),
};
/** "Save a copy as Markdown": the outline's text as the core writes it in
 * Markdown (pandadown's `taskpaper::to_markdown`), in a new note beside
 * it (`name.md`, else `name 2.md`…: never over a file, `create` refuses
 * one), which is then opened. */
async function copyAsMarkdown(view: EditorView, path: string): Promise<void> {
  const a = await askOutline(view, "markdown");
  if (a === null || a.markdown === undefined) return;
  for (const name of markdownNames(path)) {
    try {
      const made = await conn.request({ t: "create", path: name, text: a.markdown });
      status.say(`A copy of ${path} as Markdown: ${made.path}.`);
      go(made.path);
      return;
    } catch (e) {
      if (e instanceof ProtocolError && e.code === "exists") continue;
      status.say(e instanceof ProtocolError ? e.message : "The copy could not be made: the server is not reachable.");
      return;
    }
  }
  status.say(`No free name for a copy of ${path} as Markdown beside it.`);
}

/** "Save a copy as Markdown" of a notebook (its text, a note) and "Save a
 * copy as a notebook" of a note (the core makes a notebook of the text, as
 * Jupytext does): a new file beside it (`name.md`, else `name 2.md`…:
 * never over a file, `create` refuses one), which is then opened. */
async function saveCopy(path: string, text: string, ext: string, what: string): Promise<void> {
  for (const name of copyNames(path, ext)) {
    try {
      const made = await conn.request({ t: "create", path: name, text });
      status.say(`A copy of ${path} as ${what}: ${made.path}.`);
      go(made.path);
      return;
    } catch (e) {
      if (e instanceof ProtocolError && e.code === "exists") continue;
      status.say(e instanceof ProtocolError ? e.message : "The copy could not be made: the server is not reachable.");
      return;
    }
  }
  status.say(`No free name for a copy of ${path} as ${what} beside it.`);
}

/** Every command for the command list: the text's, then the page's, each
 * by its name for people with its keys beside it. */
function listedCommands(): { name: string; title: string; keys: string }[] {
  const bound = keysOf(keys);
  // (a file of text: without the commands only a note has)
  const kind = current()?.kind ?? "markdown";
  // (a CSV file's table commands while its grid is open; its view's
  // switch, the other view)
  const csvNow = (n: string) =>
    kind !== "csv" || n === "table.open_editor" || (n === "csv.show_text" ? tableEditor.isOpen() : n === "csv.show_table" ? !tableEditor.isOpen() : !n.startsWith("table.") || tableEditor.isOpen());
  const names = [...new Set([...Object.keys(commandsOf(kind)), ...Object.keys(app)])].filter((n) => availableIn(n, kind) && power.offers(n) && library.offers(n) && csvNow(n));
  return names.map((name) => ({
    name,
    title: TITLES[name] ?? name,
    keys: (bound.get(name) ?? []).map((k) => shownKeys(k, apple)).join(", "),
  }));
}

/** Runs a command chosen in the command list: the table editor's while it
 * is open and the command is one of its own, else the text's or the
 * page's; one that does nothing there says so. */
function runCommand(name: string): void {
  runCommandNamed(name, () => {
    if (tableEditor.isOpen() && tableEditor.run(name)) return true;
    const title = TITLES[name] ?? name;
    const kind = current()?.kind ?? "markdown";
    if (!availableIn(name, kind)) {
      status.say(
        outlineOnly(name)
          ? `“${title}” is a TaskPaper outline’s: this file is not one.`
          : notebookOnly(name)
            ? `“${title}” is a notebook’s: this file is not one.`
            : `“${title}” is a note’s: this file is ${kind === "taskpaper" ? "a TaskPaper outline" : kind === "notebook" ? "a notebook" : kind === "csv" ? "a CSV file" : "code or plain text"}.`,
      );
      return false;
    }
    if (!library.offers(name)) {
      status.say(library.changeable ? (name === "library.trust" ? "This library is trusted on this device already." : "This library is restricted already.") : library.heldBack());
      return false;
    }
    if (!power.offers(name)) {
      status.say(
        name === "notebook.connect"
          ? `“${title}”: this build of Panda cannot run code, or a kernel is connected already.`
          : `“${title}” needs a kernel: connect one first (“${TITLES["notebook.connect"]}”).`,
      );
      return false;
    }
    const ours = commandsOf(kind)[name];
    if (ours !== undefined) {
      const view = current()?.view;
      if (view === undefined) {
        status.say(`“${title}” acts in a note: open one first.`);
        return false;
      }
      if (ours.run(view)) return true;
      status.say(`“${title}” does nothing where the cursor is.`);
      return false;
    }
    const page = app[name];
    if (page === undefined || page()) return true;
    status.say(`“${title}” does nothing here.`);
    return false;
  });
}

/** Commands that move the cursor or type (an arrow, Backspace, Enter,
 * Tab): typing, not a command given, for the answer before (it stays its
 * few seconds) and for the record (which would fill with them). */
function typing(name: string): boolean {
  return /^(cursor|select|delete)\./.test(name) || ["line.new", "line.new_plain", "edit.indent", "edit.outdent"].includes(name);
}
aroundCommands((name, run) => {
  if (typing(name)) return run();
  status.commandStarts();
  const done = run();
  record("command", { name, done });
  return done;
});

/** Whether `secondary` is Command (an Apple keyboard) or Ctrl. */
const apple = isApple();
document.documentElement.dataset["keyboard"] = apple ? "apple" : "other";
/** The keys: Panda's own, then the person's (`applySettings`). */
let keys: Keys = resolve(defaults(apple), apple, app);
let instance = "";
let libraryName = "";
/** The library's id and the last `hello`: what kept typing is matched
 * against, and resumed with. */
let libraryId = "";
let lastHello: HelloAnswer | null = null;

// Typing this tab's page had not sent when it was left (a reload, a
// phone's browser that drops a page in the background and loads it again
// when shown): kept in the tab's own storage when the page is hidden or
// left, taken back when this page opens the note (DESIGN, "A page loaded
// again"). Storage refused, it is lost with the page, as before.
const KEPT = "panda:kept";
let kept: (Kept & { library: string; name: string })[] = (() => {
  try {
    const s = sessionStorage.getItem(KEPT);
    sessionStorage.removeItem(KEPT);
    if (s === null) return [];
    // (`vault`: what a page kept before 2026-11-30, when a library was
    // called a vault; its identifier is the same)
    const all = JSON.parse(s) as (Kept & { library?: string; vault?: string; name: string })[];
    return all.map(({ vault, ...k }) => ({ ...k, library: k.library ?? vault ?? "" }));
  } catch {
    return [];
  }
})();
function keepUnsentTyping(): void {
  const mine = tabs.all().flatMap((t) => t.session.kept() ?? []);
  const all = kept.filter((k) => !(k.library === libraryId && mine.some((m) => m.path === k.path)));
  for (const m of mine) all.push({ ...m, library: libraryId, name: libraryName });
  try {
    if (all.length > 0) sessionStorage.setItem(KEPT, JSON.stringify(all));
    else sessionStorage.removeItem(KEPT);
  } catch {
    // not kept: lost if the page is
  }
}
/** Sends what was kept for notes of this library other than the one the
 * address names (that one takes it over as it opens: `adopt`), so that it
 * does not wait for the person to open them. Lost with the connection, it
 * is sent at the next. */
function sendKeptElsewhere(): void {
  const here = placeOfHash(location.hash).path;
  // typing of another folder: kept, and said (it is sent when that folder
  // is served here again: this page, holding nothing of its own unsent,
  // then loads itself again as a page of it)
  const away = kept.filter((x) => x.library !== libraryId);
  if (away.length > 0) {
    const where = [...new Set(away.map((x) => `${x.path} (in the folder ${x.name})`))].join(", ");
    status.raise(
      "elsewhere",
      `This tab holds typing that never reached its server, in ${where}: another folder than the one served here now. Keep this tab: it is sent when that folder is served here again.`,
    );
  } else status.clear("elsewhere");
  for (const k of kept.filter((x) => x.library === libraryId && x.path !== here && tabs.find(x.path) === null)) {
    kept = kept.filter((x) => x !== k);
    sendKept(conn, k, () => tabs.find(k.path) !== null)
      .then((a) => {
        status.clear(`unsent:${k.path}`);
        if (a.copy !== null) {
          status.event(
            `${k.path} changed while this page could not reach the server, and some of your typing changed the same lines: your text is kept whole in ${keptIn(a.copy, a.folder)}.`,
          );
        } else if (!a.clean) status.event(`${k.path}: some of your typing could not be merged or kept beside it; the server's log says why.`);
      })
      .catch((e) => {
        if (e instanceof ConnectionLost) kept.push(k);
        else void keepBeside(k, e instanceof Error ? e.message : String(e));
      });
  }
}
/** Typing the core refused for its note (the note was removed meanwhile,
 * say): its whole text is kept in a note of its own beside it, and said.
 * When that cannot be made either, it stays in this tab, sent again at
 * the next connection. */
async function keepBeside(k: Kept & { library: string; name: string }, why: string): Promise<void> {
  const text = keptText(k);
  for (const n of ["", " 2", " 3", " 4", " 5"]) {
    try {
      // (of the file's own kind: a file of code's text stays code)
      const made = await conn.request({ t: "create", path: besideName(k.path, `kept typing${n}`), text });
      status.clear(`unsent:${k.path}`);
      status.event(`What you typed in ${k.path} could not be sent to it (${why}): its text is kept whole in ${made.path}.`);
      return;
    } catch (e) {
      if (e instanceof ProtocolError && e.code === "exists") continue;
      break;
    }
  }
  kept.push(k);
  status.raise(
    `unsent:${k.path}`,
    `What you typed in ${k.path} could not be sent (${why}). Keep this tab: it holds the text and tries again when the server is back.`,
  );
}
window.addEventListener("pagehide", keepUnsentTyping);
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "hidden") keepUnsentTyping();
  else {
    // (alive: kept again when hidden or left; a tab duplicated meanwhile
    // does not take it as well)
    try {
      if (kept.length > 0) sessionStorage.setItem(KEPT, JSON.stringify(kept));
      else sessionStorage.removeItem(KEPT);
    } catch {
      // nothing was kept
    }
  }
});

/** The styles of the text, as the core numbers them. */
let styles: Style[] = [];
/** The library's files, as last listed (every kind), its notes (Markdown's:
 * what `[[` offers), and its folders. */
let files: string[] = [];
let fileSet = new Set<string>();
let notes: string[] = [];
let folders = new Set<string>();
/** Each file's kind, as the core said it (the list, `files`). */
const kindOf = new Map<string, Kind>();
/** A note just made, to give the editor the focus when it opens. */
let focusNext = "";
/** Whether a note has opened in this page yet: the first, if it is empty
 * (a new draft the macOS application made, an empty note's address), is
 * for typing, and gets the focus where there is a keyboard. */
let openedOnce = false;
/** The open note was removed: the nearest note opens when the list
 * follows. */
let afterRemoval: string | null = null;
/** Whether the connection has been open once (else it is connecting, not
 * reconnecting). */
let connected = false;

function showStatus(): void {
  if (conn.status !== "open") {
    if (!connected) status.set("connecting");
    else status.set(navigator.onLine === false ? "offline" : "reconnecting");
  } else if (status.failed) status.set("failed");
  else if (tabs.isEmpty) status.set("idle");
  // (Saving… while any open note holds typing not yet on disk)
  else status.set(tabs.all().every((t) => t.session.isSaved()) ? "saved" : "saving");
}

/** Opens `path` (at `fragment`) through the address, so that it is in
 * the history. */
function go(path: string, fragment = ""): void {
  const href = hrefOf(path, fragment);
  if (location.hash === href) void openFromHash();
  else location.hash = href;
}

/** A line found in the notes' text, to go to when its note is open. */
let placeNext: SearchHit | null = null;

/** Opens the note of `hit` with its match selected in the editor (the
 * address names the note only: a line is not a place worth keeping). */
function openAt(hit: SearchHit): void {
  placeNext = hit;
  go(hit.path);
}

/** The note `path` is open: the line found in it, if one waits, is
 * selected and in view, in the editor (the pane that shows on a narrow
 * screen), which has the focus where there is a keyboard to type with. */
function goToPlace(path: string): void {
  const p = placeNext;
  const tab = current();
  if (p === null || p.path !== path || tab === null) return;
  placeNext = null;
  if (layout.narrow) layout.show("editor");
  tab.session.select(p.line, p.col, p.len);
  if (!layout.narrow) tab.view.focus();
}

function setFiles(paths: string[]): void {
  files = paths;
  fileSet = new Set(files);
  notes = files.filter((p) => (kindOf.get(p) ?? "markdown") === "markdown");
  tree.setFiles(files, [...folders]);
  filter.setFiles(files);
  quickOpen.setFiles(files);
}

async function refreshList(): Promise<void> {
  const list = await conn.request({ t: "list" });
  folders = new Set(list.folders);
  kindOf.clear();
  for (const f of list.files) kindOf.set(f.path, f.kind ?? "markdown");
  setFiles(list.files.map((f) => f.path));
  openNearest();
}

/** Files made, changed, removed or renamed (by a page or another
 * program): the lists follow (only when a path came or went). */
function filesChanged(present: FileEntry[], gone: string[], made: string[]): void {
  const next = new Set(fileSet);
  const under = (p: string, g: string) => p === g || p.startsWith(`${g}/`);
  const before = folders.size;
  for (const g of gone) {
    for (const f of files) if (under(f, g)) next.delete(f);
    for (const d of [...folders]) if (under(d, g)) folders.delete(d);
  }
  for (const d of made) folders.add(d);
  for (const p of present) {
    next.add(p.path);
    kindOf.set(p.path, p.kind ?? "markdown");
  }
  const same = next.size === fileSet.size && [...next].every((f) => fileSet.has(f));
  if (same && folders.size === before && made.length === 0 && gone.length === 0) return;
  setFiles([...next].sort());
}

/** Makes a note of the name typed in the quick-open, and opens it; an
 * error to show, or null. */
async function makeNote(name: string): Promise<string | null> {
  try {
    const a = await conn.request({ t: "create", path: name, text: "" });
    openMade(a.path);
    return null;
  } catch (e) {
    return e instanceof Error ? e.message : String(e);
  }
}

/** Opens a note just made, with the editor's focus. */
function openMade(path: string): void {
  focusNext = path;
  go(path);
}

/** The open note was removed (by this page or another; `trash` is where
 * it went, or "" when it went while this page was offline): the editor is
 * emptied, the person told, and the nearest note opens once the list has
 * followed. Typing that never reached the server is kept in a new note
 * beside it, which opens instead. */
function closeRemoved(tab: Tab, trash: string): void {
  const path = tab.path;
  const unsent = tab.session.unsent();
  const shown = tab === groupView.shown;
  if (shown) {
    tableEditor.dismiss(undefined, "its note was removed");
    groupView.hide();
  }
  closeTab(tab);
  if (recall("last") === path) remember("last", "");
  if (shown) {
    live.close();
    // (the tab the group shows now, or none)
    groupView.show(tabs.focused.current);
  }
  const what =
    trash === ""
      ? `${path} is not there any more (removed or renamed while this page was offline).`
      : `${path} was moved to the trash (${trash}). Its versions stay in the history: “Removed, renamed…” in the files’ menu lists removed notes.`;
  record("note", { closed: alias(path), why: trash === "" ? "gone while offline" : "removed" });
  status.event(what, `removed:${path}`);
  if (unsent === null) {
    afterRemoval = path;
    // (gone while offline: the list is the server's already)
    if (trash === "") openNearest();
    return;
  }
  void keepUnsent(path, unsent).then((copy) => {
    if (copy === null) {
      status.event(`${what} What you typed last could not be kept in a new note: it is lost.`, `removed:${path}`);
      afterRemoval = path;
      return;
    }
    status.event(`${what} You were typing in it: your text is kept in ${copy}.`, `removed:${path}`);
    openMade(copy);
  });
}

/** Takes `tab` out of the page: out of its group and the registry, its
 * document no longer followed, its editor gone. Where it was in its
 * group, for the note that takes its place. */
function closeTab(tab: Tab): number {
  const at = tabs.close(tab);
  tab.close();
  return at;
}

/** Writes `text` to a new note beside `path`; its path, or null. */
async function keepUnsent(path: string, text: string): Promise<string | null> {
  for (let i = 1; i <= 9; i++) {
    const name = besideName(path, `typed after its removal${i > 1 ? ` ${i}` : ""}`);
    try {
      return (await conn.request({ t: "create", path: name, text })).path;
    } catch (e) {
      if (!(e instanceof ProtocolError && e.code === "exists")) return null;
    }
  }
  return null;
}

/** After the list followed a removal of the open note: the nearest note,
 * or the files when there is none. */
function openNearest(): void {
  const removed = afterRemoval;
  if (removed === null || !tabs.isEmpty) return;
  afterRemoval = null;
  const next = nearest(files, removed);
  if (next !== null) {
    location.replace(hrefOf(next));
  } else {
    window.history.replaceState(null, "", location.pathname + location.search);
    if (layout.narrow) layout.openMenu();
  }
}

/** The note's name in the bar (the button that opens quick open): its
 * folders, its name and its extension apart, for the style sheet to show
 * what fits; marked when its file was removed on disk. */
function showName(path: string, removed = false): void {
  const part = (cls: string, text: string) => {
    const s = document.createElement("span");
    s.className = cls;
    s.textContent = text;
    return s;
  };
  const slash = path.lastIndexOf("/") + 1;
  const ext = /\.md$/i.test(path) ? path.length - 3 : path.length;
  fileName.replaceChildren();
  if (path !== "") {
    fileName.append(part("dir", path.slice(0, slash)), part("name", path.slice(slash, ext)), part("ext", path.slice(ext)));
  }
  if (removed) fileName.append(part("flag", " (removed on disk)"));
  if (removed) fileName.dataset["removed"] = "";
  else delete fileName.dataset["removed"];
  fileName.setAttribute("aria-label", path === "" ? "Open a file by name" : `Open a file by name (${fileName.textContent})`);
}

/** Marks the file's name in the bar when its file was removed on disk,
 * and says so while it is (a state: its file back, or another note open,
 * it goes). */
function markRemoved(tab: Tab, removed: boolean): void {
  groupView.notice(
    tab,
    "removed-on-disk",
    removed ? `${tab.path} was removed on disk by another program. It stays open here, and your next edit writes it again.` : "",
  );
  // (the bar's: the tab shown's)
  if (tab === groupView.shown) showName(tab.path, removed);
}

/** What the page shows for the open document's kind: a file of text has
 * no preview and no contents. */
function showKind(kind: Kind): void {
  document.body.dataset["kind"] = kind;
  // a file of text has no preview: its pane is hidden rather than show
  // nothing, nor contents: the sidebar closes if it
  // showed them; History still opens (nor a CSV file: its grid is its
  // view)
  const plain = kind === "text" || kind === "csv";
  previewSwitch.setAbsent(plain);
  rightSidebar.setAbsent(plain ? ["contents"] : []);
}

/** What the window says of the note shown (`groupView`), or of none: the
 * bar's name, the title, the tree's row, the note remembered as last, the
 * address and the history panel. */
function label(tab: Tab | null): void {
  if (tab === null) {
    // (the tree's row goes with its file; the address is the opening's)
    showName("");
    document.title = "Panda";
    showNoteHistory();
    return;
  }
  showName(tab.path, tab.notices.has("removed-on-disk"));
  showNoteHistory();
  document.title = `${tab.path} · Panda`;
  tree.setCurrent(tab.path);
  if (recall("last") !== tab.path) remember("last", tab.path);
  // the address names the note shown: when it names another (a rename),
  // it follows without a step of Back and without opening anything
  if (placeOfHash(location.hash).path !== tab.path) window.history.replaceState(null, "", hrefOf(tab.path));
}

/** Opens the file the address names, if it is not open (or, `again`, even
 * if it is: its kind changed with a rename); with no file named, the one
 * this browser had open last. */
async function openFromHash(again = false): Promise<void> {
  const { path, fragment } = placeOfHash(location.hash);
  const open = current();
  if (conn.status !== "open") {
    // (it opens when the connection is back: `onReady`)
    if (path !== "" && path !== open?.path) {
      layout.closeMenu();
      status.raise("opening", `${path} opens when the connection to the server is back.`);
    }
    return;
  }
  if (path === "") {
    const last = recall("last");
    if (last) location.replace(hrefOf(last));
    else if (layout.narrow) layout.openMenu();
    return;
  }
  // (a file chosen in the drawer: it closes)
  layout.closeMenu();
  if (path === open?.path && !again) {
    if (fragment && !preview.scrollTo(fragment)) preview.scrollLater(fragment);
    goToPlace(path);
    return;
  }
  // What the note left holds unsent (a push waiting for its answer, or a
  // connection that looks open and carries nothing) is not dropped with
  // its editor: sent as kept typing is (found by the soak, seed 303).
  const left = open?.session.kept() ?? null;
  // (a close the person did not ask for is an event: it stays)
  // (a CSV file's grid is its view: it goes with the file, unsaid)
  if (tableEditor.isCsv()) tableEditor.dismiss(undefined, "another file opened");
  else tableEditor.dismiss("another note opened (what was done in the table is in its note)");
  if (open !== null) record("note", { closed: alias(open.path), why: "another opened" });
  // (the note opens in this tab, in the place of the one it showed; what
  // the window says of that one stays until the new one shows)
  groupView.hide();
  const at = open === null ? undefined : closeTab(open);
  live.close();
  if (left !== null) {
    kept.push({ ...left, library: libraryId, name: libraryName });
    sendKeptElsewhere();
  }
  // (the answer was about the note left; states and what happened to
  // the notes stay)
  status.say("");
  try {
    asking(path);
    const opened = await conn.request({ t: "open", path });
    if (placeOfHash(location.hash).path !== path) {
      // another file was asked for meanwhile
      conn.request({ t: "close", path }).catch(() => {});
      return;
    }
    // (another opening of it finished first: that one shows)
    if (tabs.find(path) !== null) return;
    const kind = opened.kind ?? "markdown";
    // (the kind's layout before its editor is made in it)
    showKind(kind);
    // (the tab, for what its text asks of the page once it is made)
    let made: Tab | null = null;
    const session = new Session(
      editorBox,
      conn,
      path,
      opened,
      instance,
      showStatus,
      (t, kind) => (kind === "event" ? status.event(t) : status.say(t)),
      styles,
      hidesMarkup,
      editorKeys(keys, app, apple, kind),
      // links, `[[`, images and tables are a note's (and a notebook's:
      // its Markdown cells are Markdown)
      kind === "markdown" || kind === "notebook"
        ? [
            followLinks(follow, apple),
            noteCompletion(() => notes, () => made?.path ?? path),
            images(imageHooks(() => made)),
            tableButton(
              (view) => void tableEditor.open(view),
              () => (keysOf(keys).get("table.open_editor") ?? []).map((k) => shownKeys(k, apple)).join(", "),
            ),
            // a code cell's run control (power mode)
            kind === "notebook" ? [cellRunner.of((at) => power.runAt(at)), liveHooks.of(liveForEditor)] : [],
          ]
        : kind === "csv"
          ? [
              tableButton(
                (view) => void tableEditor.open(view, true),
                () => (keysOf(keys).get("table.open_editor") ?? []).map((k) => shownKeys(k, apple)).join(", "),
                true,
              ),
            ]
          : [],
    );
    const tab = new Tab(session);
    made = tab;
    tabs.open(tab, at);
    // what this tab's page before had typed in it and not sent
    const k = kept.find((x) => x.library === libraryId && x.path === path);
    if (k !== undefined && lastHello !== null) {
      kept = kept.filter((x) => x !== k);
      // (lost again with the connection: sent as after any drop)
      session.adopt(k, lastHello).catch(() => {});
    }
    // (its kernel, if one is connected, comes in a `kernel` event)
    groupView.show(tab);
    const first = !openedOnce;
    openedOnce = true;
    if (focusNext === path || (first && !layout.narrow && session.view.state.doc.length === 0)) session.view.focus();
    goToPlace(path);
    focusNext = "";
    status.clear("opening");
    record("note", { opened: alias(path) });
    if (fragment) preview.scrollLater(fragment);
    // a CSV file opens in the table editor's grid, its main view (a file
    // too large for it stays text, saying why)
    if (kind === "csv") void tableEditor.open(session.view, true);
  } catch (e) {
    if (e instanceof ConnectionLost) {
      // the connection dropped while it was asked for: it is asked for
      // again when the connection is back (`onReady`)
      status.raise("opening", `${path} opens when the connection to the server is back.`);
      showStatus();
      return;
    }
    if (placeNext?.path === path) placeNext = null;
    const why = e instanceof ProtocolError ? e.message : String(e);
    status.clear("opening");
    status.say(`${path} could not be opened: ${why}`);
    if (recall("last") === path) remember("last", "");
  }
  showStatus();
}

/** A click on a link of the preview (the frame is never navigated), or a
 * link of the text followed (editorlinks.ts): one rule for both. */
function follow(link: LinkClick | EditorLink): void {
  const from = current()?.path ?? "";
  const target: LinkTarget =
    "none" in link
      ? { kind: "none", why: link.none }
      : link.wikilink
        ? resolveWikilink(link.href, files)
        : resolveLink(link.href, from, fileSet);
  switch (target.kind) {
    case "fragment":
      if (!preview.scrollTo(target.fragment)) status.say(`There is no #${target.fragment} in ${from}.`);
      break;
    case "file":
      go(target.path, target.fragment);
      break;
    case "asset":
      openTab(serverAddress("library/" + hrefOf(target.path).slice(1)).href);
      break;
    case "external":
      openTab(target.url);
      break;
    case "none":
      status.say(`Not followed: ${target.why}.`);
      break;
  }
}

/** A new tab, from this page, that cannot reach back to it and is not
 * told where it came from. */
function openTab(url: string): void {
  window.open(url, "_blank", "noopener,noreferrer");
}

/** The person's settings, from the core: the look, their keys, and where
 * the file is (the menu's last line). What their keymap holds that is no
 * key or no command is returned, a sentence each. */
function applySettings(settings: Settings | undefined): string[] {
  look.set(settings ?? DEFAULT_LOOK);
  keys = resolve([...defaults(apple), ...(settings?.keymap ?? [])], apple, app);
  for (const t of tabs.all()) t.session.setKeys(editorKeys(keys, app, apple, t.kind));
  settingsPath = settings?.file ?? "";
  const rightKey = keyOf("view.right");
  rightToggle.title = `Show or close the right sidebar: Contents, History${rightKey === "" ? "" : ` (${rightKey})`}`;
  const previewKey = keyOf("view.preview");
  previewToggle.title = `Show or hide the preview${previewKey === "" ? "" : ` (${previewKey})`}`;
  return keys.problems;
}

conn.onStatus(showStatus);

// The event record (record.ts), while it is on: the connection's changes,
// the dialogs opened and closed (quick open, the command list, the
// history...), and the page's own errors (their kind and where, not their
// words).
let lastConn = "";
conn.onStatus((s) => {
  if (s !== lastConn) record("connection", { state: s });
  lastConn = s;
});
const dialogs = new MutationObserver((changes) => {
  for (const c of changes) {
    if (c.target instanceof HTMLDialogElement) record(c.target.open ? "opened" : "closed", { mode: c.target.id });
  }
});
const pageError = (e: ErrorEvent) =>
  record("error", { kind: e.error instanceof Error ? e.error.name : "error", where: `${e.filename.split("/").pop() ?? ""}:${e.lineno}:${e.colno}` });
const lostPromise = (e: PromiseRejectionEvent) =>
  record("error", { kind: e.reason instanceof Error ? e.reason.name : typeof e.reason, where: "a promise" });
whenRecording((on) => {
  if (on) {
    dialogs.observe(document.body, { subtree: true, attributes: true, attributeFilter: ["open"] });
    window.addEventListener("error", pageError);
    window.addEventListener("unhandledrejection", lostPromise);
  } else {
    dialogs.disconnect();
    window.removeEventListener("error", pageError);
    window.removeEventListener("unhandledrejection", lostPromise);
  }
});
// A net under the status line: "Saving…" is looked at again while it
// shows. Some change of what is saved reaches no call that draws it again
// (found by the soak, seeds 303 and 404; the cause not found), and a person must not be told for good that their text
// is on its way when it is on disk. How often the net caught it is kept
// on the page for the soak to report.
setInterval(() => {
  if (status.state !== "saving") return;
  showStatus();
  if (status.state !== "saving") {
    const root = document.documentElement;
    root.dataset["staleStatus"] = String(Number(root.dataset["staleStatus"] ?? "0") + 1);
  }
}, 2000);
window.addEventListener("online", showStatus);
window.addEventListener("offline", showStatus);

// The address began to serve another folder (connection.ts; one `panda
// open` stopped, another started on the same port). A page that holds
// nothing unsent starts again, on that folder. One that holds typing the
// first folder's server may never have had stays as it is, as when
// offline: nothing of it goes to the other folder, the person is told to
// copy it, and it is sent by itself if the first folder is served here
// again.
let otherLibrarySaid = false;
conn.onOtherLibrary((hello) => {
  const unsent = tabs.all().filter((t) => t.session.unsent() !== null);
  if (unsent.length === 0) {
    location.reload();
    return;
  }
  otherLibrarySaid = true;
  status.fail(
    `This address now serves another folder (${hello.library}). What you typed last in ${unsent.map((t) => t.path).join(", ")} may not have been saved: copy it from this page before you reload. It is saved by itself if the first folder is served here again.`,
  );
});

/** A file whose opening drops the connection (one too large to send,
 * which the server should refuse: DESIGN, "Security rules"): the file
 * asked for last and when, and how many times in a row the connection
 * dropped within `DROP_MS` of that. At `DROPS_MAX` the page stops
 * opening it again at each reconnection, and says so. */
const DROP_MS = 10_000;
const DROPS_MAX = 3;
let asked = { path: "", at: 0 };
let drops = 0;
function asking(path: string): void {
  if (path !== asked.path) drops = 0;
  asked = { path, at: Date.now() };
}
let wasOpen = false;
conn.onStatus((s) => {
  // (an open connection that dropped: not a reconnection that failed)
  const dropped = wasOpen && s !== "open";
  wasOpen = s === "open";
  if (!dropped) return;
  if (asked.path !== "" && Date.now() - asked.at < DROP_MS) drops++;
  else drops = 0;
});

// a code block too long to colour in the preview (codepreview.ts): said
// while its note is open
onCodeTooLong((chars) => {
  const tab = groupView.shown;
  if (tab === null) return;
  groupView.notice(
    tab,
    "code-plain",
    `A code block of ${chars.toLocaleString("en")} characters is not coloured in the preview (it colours blocks of up to ${PREVIEW_CODE_MAX.toLocaleString("en")}); the editor still colours it.`,
  );
});

conn.onReady((hello) => {
  connected = true;
  if (otherLibrarySaid) {
    otherLibrarySaid = false;
    status.fail("");
  }
  libraryName = hello.library;
  libraryId = hello["library-id"] ?? "";
  lastHello = hello;
  // what the page remembers: the core's, the first time (memory.ts)
  memoryHello(hello);
  libraryHeading.title = `The library: ${hello.library}`;
  const unknown = applySettings(hello.settings);
  // (a notice of the server's run before is not true of another run)
  if (hello.instance !== instance) status.clear("server");
  instance = hello.instance;
  styles = hello.styles ?? [];
  setKindNames(hello.kinds);
  // (the kernel, if any, is said again after `open`: resume, below)
  power.hello(hello.power === true);
  library.hello(hello.trust);
  status.raise("library", (hello.notes ?? []).join(" "));
  status.raise("settings", [...(hello["settings-notes"] ?? []), ...unknown].join(" "));
  // (a list lost with the connection says nothing: it is asked for again
  // at the next connection, here, and the status line already says the
  // connection is away; so does a lost `render`, since `open` again, in
  // `resume`, sends the whole rendering)
  refreshList().catch(() => {});
  retryMath();
  retryCode();
  sendKeptElsewhere();
  // a file whose opening dropped the connection each time is not opened
  // again (DESIGN, "Security rules")
  const next = current()?.path ?? placeOfHash(location.hash).path;
  if (drops >= DROPS_MAX && next !== "" && next === asked.path) {
    record("refused", { mode: "open", why: "dropped after opening" });
    status.raise(
      "opening",
      `${next} is not opened again: the connection to the server dropped each time just after it opened (${drops} times). Reload the page to try again, or open another file.`,
    );
    showStatus();
    return;
  }
  if (tabs.isEmpty) void openFromHash();
  else void resumeTabs(hello);
});

/** The connection's round of resuming the tabs (a newer one ends an
 * older). */
let resuming = 0;
/** After a reconnection: every open note follows its document again and
 * catches up, the current one first, then the others, one after another
 * (each `open` brings its whole rendering and styling). */
async function resumeTabs(hello: HelloAnswer): Promise<void> {
  const round = ++resuming;
  for (const tab of tabs.all()) {
    if (round !== resuming) return;
    // (closed meanwhile)
    if (!tabs.has(tab)) continue;
    asking(tab.path);
    try {
      await tab.session.resume(hello);
      // another note was asked for while the connection was away
      if (tab === current() && placeOfHash(location.hash).path !== tab.path) void openFromHash();
    } catch (e) {
      // removed (or renamed) while this page was away
      if (e instanceof ProtocolError && e.code === "not-found" && tabs.has(tab)) closeRemoved(tab, "");
    }
  }
}

/** What images pasted or dropped into a tab's text need (images.ts):
 * `tab` gives it once it is made. */
function imageHooks(tab: () => Tab | null): ImageHooks {
  return {
    note: () => tab()?.path ?? "",
    current: (view) => {
      const t = tab();
      return t !== null && tabs.has(t) && t.view === view;
    },
    tell: (text) => status.say(text),
    clear: (text) => {
      if (status.answer === text) status.say("");
    },
  };
}
keepPageOnDrop();

// The formulas' code (mathload.ts): when it failed to arrive, the person
// is told, once, until it does; it is tried again when the network may be
// back.
const MATH_MISSING =
  "Formulas cannot be shown yet: their code did not arrive (the network?). Panda tries again by itself; reloading the page works too.";
onMathLoading((state) => {
  if (state === "failed") status.raise("math", MATH_MISSING);
  else if (state === "arrived") status.clear("math");
});
// The same for the code of a language (code.ts), told only when it stays
// failed after its quick tries: the code shows uncoloured meanwhile.
const CODE_MISSING =
  "Code cannot be coloured yet: a language's code did not arrive (the network?). Panda tries again by itself; reloading the page works too.";
onCodeLoading((state) => {
  if (state === "failed") status.raise("code", CODE_MISSING);
  else if (state === "arrived") status.clear("code");
});
window.addEventListener("online", () => {
  retryMath();
  retryCode();
});
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") {
    retryMath();
    retryCode();
  }
});

conn.onEvent((e) => {
  if (e.t === "error" && e.code === "notebook") {
    // what happened to a notebook's text when it was put into its file (a
    // header that could not be read, a save that could not be made): it
    // stays until the person has seen it
    status.event(e.message);
    showStatus();
    return;
  }
  if (e.t === "error") {
    // a save that failed (it is tried again): impossible to miss
    status.fail(`${e.message}. Panda tries again every few seconds: keep this page open until it says Saved.`);
    showStatus();
    return;
  }
  if (e.t === "files") {
    filesChanged(e.present, e.gone, e.folders ?? []);
    for (const t of tabs.all()) if (e.present.some((f) => f.path === t.path)) markRemoved(t, false);
    openNearest();
    return;
  }
  if (e.t === "notice") {
    // (true until the server runs again: a hello of another run clears it)
    status.raise("server", e.message);
    return;
  }
  if (e.t === "trust") {
    library.changed(e);
    return;
  }
  if (e.t === "settings") {
    // what the file holds that was not used; when it is put right, the
    // notice that said so goes
    const unknown = applySettings(e.settings);
    status.raise("settings", [...(e.notes ?? []), ...unknown].join(" "));
    return;
  }
  // the others are a document's: its tab's, if it is open in this page
  // (the preview, the bar and the notices show the tab shown's)
  const tab = tabs.find(e.path);
  if (tab === null) return;
  const shown = tab === groupView.shown;
  const session = tab.session;
  switch (e.t) {
    case "renamed":
      // (a tab not shown takes its new name; the bar, the address and the
      // last note are the current tab's)
      if (!shown) {
        session.rename(e.to);
        break;
      }
      if (e.kind !== undefined && e.kind !== tab.kind) {
        // a name of another kind (a note renamed `x.py`): opened again as
        // that kind, its typing not yet confirmed carried over as when
        // another note opens (DESIGN, "Kinds, and files of text")
        session.rename(e.to);
        window.history.replaceState(null, "", hrefOf(e.to));
        record("note", { renamed: alias(e.path), to: alias(e.to) });
        const said = `${e.path} was renamed to ${e.to}, and opened again as ${e.kind === "markdown" ? "a note" : e.kind === "taskpaper" ? "a TaskPaper outline" : e.kind === "notebook" ? "a notebook" : e.kind === "csv" ? "a CSV file" : "a file of code or plain text"}.`;
        void openFromHash(true).then(() => status.say(said));
        break;
      }
      // the same document, under its new name: nothing is reloaded (the
      // window says its new name; the address follows)
      session.rename(e.to);
      label(tab);
      record("note", { renamed: alias(e.path), to: alias(e.to) });
      status.say(`${e.path} was renamed to ${e.to}.`);
      break;
    case "trashed":
      closeRemoved(tab, e.trash);
      break;
    case "removed":
      markRemoved(tab, true);
      break;
    case "conflict":
      status.event(
        `${e.path} changed on disk while you were editing it, and some lines changed on both sides: your text is kept here, and the file's text is kept whole in ${keptIn(e.copy, e.folder)}.`,
      );
      break;
    case "updates":
      session.receive(e.version, e.updates);
      break;
    case "rendered": {
      const r = tab.renderings.take(e);
      // a patch of a rendering this page does not have: the whole, then
      if (r === null) void conn.request({ t: "render", path: e.path }).catch(() => {});
      else if (shown) preview.show(e.path, r.html, r.blocks, e.keep);
      break;
    }
    case "outputs":
      session.addOutputs(e.outputs);
      break;
    case "kernel":
      // (kept by its tab, shown or not; the bar's line is the tab shown's)
      power.kernelEvent(tab, e);
      break;
    case "styled": {
      const st = tab.stylings;
      const tokens = st.take(e);
      if (tokens !== null) session.style(e.version, tableOf(tokens, st.languages, st.cells, st.headings));
      // a patch of tokens this page does not have: all of them, then
      else void conn.request({ t: "style", path: e.path }).catch(() => {});
      break;
    }
    case "unshown":
      // too large to send (DESIGN, "Security rules"): no colours and no
      // preview, or no preview; the text is edited as ever
      if (e.styling) {
        tab.stylings.clear();
        session.style(e.version, tableOf([]));
      }
      if (e.preview) {
        tab.renderings.clear();
        if (shown) preview.clear();
      }
      groupView.notice(tab, "unshown", e.styling || e.preview ? e.message : "");
      break;
    case "saved":
      status.fail("");
      markRemoved(tab, false);
      if (e.endings) {
        status.event(`${e.path} had mixed line endings: it was saved with ${e.endings.toUpperCase()} throughout.`);
      }
      session.savedVersion(e.version);
      break;
  }
  showStatus();
});

window.addEventListener("hashchange", () => void openFromHash());

// The page's keys (keymap.ts): wherever the focus is in this page (in the
// preview's frame the browser's own keys apply: it runs no script).
listenForKeys(window, () => keys, app, () => current()?.view ?? null, () => current()?.kind ?? "markdown");
fileName.addEventListener("click", () => quickOpen.show("names"));
// the open note chosen again in the drawer: no address changes, but the
// drawer closes as for any note chosen
element("tree").addEventListener("click", (e) => {
  const a = (e.target as Element).closest<HTMLAnchorElement>("a.row");
  if (a !== null && a.hash === location.hash) layout.closeMenu();
});
