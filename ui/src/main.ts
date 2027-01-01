// The page: the files (a tree, a filter, a quick-open), the editor and the
// preview, wired to the connection. The open file is the address's
// `#path` (with `#fragment` after it for a place in it), so that reload,
// back and forward work and an address can be opened on another device.

import { redoDepth, undoDepth } from "@codemirror/commands";
import { EditorView } from "@codemirror/view";

import { serverAddress } from "./address";
import "./style.css";
import "./drawn.css";

import { ALL_EDITOR_COMMANDS, availableIn, commandsOf, indentOf, notebookOnly, outlineOnly, pasteSetting, TITLES } from "./commands";
import { Connection } from "./connection";
import { Contents } from "./contents";
import { foldsOf, movedFolds, openFolds, withFolds } from "./folds";
import { type Kept, keptIn, keptText, Session, sendKept, setLibraryReadOnly } from "./editor";
import { type EditorLink, followLinks, linkAtPos, noteCompletion } from "./editorlinks";
import { askOutline } from "./outline";
import { markdownNames } from "./outlinetext";
import { cellRunner, copyNames, type LiveHooks, liveAtCursor, liveHooks, newCodeCell } from "./notebook";
import { LivePanel } from "./live";
import { Power } from "./power";
import { LibraryPlugins } from "./plugins";
import { LibraryTrust } from "./trust";
import { RemoteConnection } from "./remote";
import { LibrarySwitcher } from "./switcher";
import { FileActions, nearest } from "./fileops";
import { FilePlaces } from "./places";
import { Filter, QuickOpen } from "./finder";
import { focusBack, followFocus, here } from "./focus";
import { Filtering } from "./filtering";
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
import { KEY_COMMANDS, listenToApp } from "./appevent";
import { Layout, type Pane } from "./layout";
import { DEFAULT_INDENT, type Indent } from "./lists";
import { onCodeLoading, retryCode } from "./code";
import { onMathLoading, retryMath, setMathFont } from "./mathload";
import { DEFAULT_LOOK, type GroundSetting, Look, SIZES } from "./look";
import { connect as connectMemory, hello as memoryHello, recall, remember, watch } from "./memory";
import { type Panel, PreviewSwitch, RightSidebar } from "./panels";
import { hrefOf, type LinkTarget, placeOfHash, resolveLink, resolveWikilink } from "./paths";
import { closeMenu, type MenuItem, type MenuItems, menuOpen, showMenu } from "./menu";
import { canAct, menuState, type MenuState, sentence, type Situation, titleNow } from "./menustate";
import { formatsOnSave } from "./formatdoc";
import { type LinkClick, Preview } from "./preview";
import { opened, StartScreen } from "./start";
import { SiteView } from "./siteview";
import {
  ConnectionLost,
  type FileEntry,
  type HelloAnswer,
  type Kind,
  type OpenAnswer,
  ProtocolError,
  type SearchHit,
  type Settings,
  type Style,
} from "./protocol";
import { besideName, setKindNames } from "./kinds";
import { alias, record, recording, report, setRecording, whenRecording } from "./record";
import { ReportDialog } from "./report";
import { tableOf } from "./spans";
import { tableAt } from "./tables";
import { onCodeTooLong, PREVIEW_CODE_MAX } from "./codepreview";
import { StatusLine } from "./status";
import { Strip } from "./strip";
import { Tab } from "./tab";
import { NUMBERS, rememberedTabs, rememberedTabsOf, savedTabsOf, Tabs } from "./tabs";
import { FileTree } from "./tree";
import { Git } from "./git";
import { Commit } from "./commit";
import { Sync } from "./sync";
import { SshKey } from "./sshkey";
import "./commit.css";

function element<T extends HTMLElement>(id: string): T {
  const e = document.getElementById(id);
  if (e === null) throw new Error(`#${id} is missing`);
  return e as T;
}

// after a command run from a control, the focus back where the person
// was (focus.ts)
followFocus();
/** The open notes (tabs.ts; DESIGN, "Tabs inside one page"): as many tabs
 * as the person opens, in one group; a plain click opens a note in the
 * temporary tab, other ways in a new ordinary tab beside the current one;
 * none open at all when the person closed every tab. */
const tabs = new Tabs<Tab>();
/** The note every command and helper acts on: the focused group's current
 * tab (the one way to it: there is no page-wide note). */
function current(): Tab | null {
  return tabs.current();
}
/** Where the group shows its current tab's editor (`groupView`). */
const editorBox = element("editor");
/** The group's tab strip (strip.ts): from two tabs, on a wider screen
 * than a phone's. */
const strip = new Strip(element("strip"), element("work"), tabs.focused, {
  show: (t) => switchTo(t),
  close: (t) => closeByPerson(t),
  keep: (t) => keepTab(t),
  moved: (t) => {
    keepTab(t);
    saveTabs();
  },
  text: () => current()?.view.contentDOM ?? null,
});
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
  {
    leaving: (p) => {
      following.leaving(p);
      siteView.leaving(p);
    },
    shown: (p) => {
      following.shown(p);
      siteView.shown(p);
    },
  },
);
const tree = new FileTree(
  element("tree"),
  (p) => go(p),
  (t) => actions?.setTarget(t),
  (a) => actions?.run(a),
  (at) => actions?.openMenu(at),
  (p) => openNew(p),
  (p) => keepPath(p),
);
/** Git (git.ts; DESIGN, "Git in Panda"): the branch in the status line,
 * the files' marks, as the core reads them. */
const git = new Git(element("git"), tree);
const filter = new Filter(
  element<HTMLInputElement>("filter"),
  element("matches"),
  element("filter-summary"),
  element("tree"),
  (p, newTab) => (newTab ? openNew(p) : go(p)),
);
const quickOpen = new QuickOpen(
  element<HTMLDialogElement>("quick-open"),
  element<HTMLInputElement>("quick-input"),
  element("quick-list"),
  element("quick-summary"),
  element<HTMLButtonElement>("quick-text"),
  {
    // (a plain Enter too: an ordinary tab, VS Code's default,
    // `workbench.editor.enablePreviewFromQuickOpen` false; a search's line
    // likewise, since the search is quick open's)
    open: (p) => openNew(p),
    openAt: (hit) => openAt(hit, true),
    make: (name) => makeNote(name),
    openTabs: () => tabs.focused.tabs.map((t) => t.path),
    temporaryTab: () => temporaryTab()?.path ?? "",
    closeTab: (p) => closeByPerson(tabs.find(p)),
    text: () => current()?.view.contentDOM ?? null,
    search: (query, fetch) => conn.request(fetch ? { t: "search", query, fetch } : { t: "search", query }),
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
/** The notes that filters go over before they are shown. */
const filtering = new Filtering(preview, (tab, words) => groupView.notice(tab as Tab, "filters", words));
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
/** Whether the application around the server opens it (`hello`). */
let opensSettings = false;
/** Their level of indentation (DESIGN, "The person's settings file"). */
let indent: Indent = DEFAULT_INDENT;
/** Whether a paste of HTML writes Markdown (their `paste`). */
let pasteMarkdown = true;
/** The menus' state (menustate.ts; DESIGN, "Menus that say their state"):
 * whether the application around the server has menus that follow it
 * (`hello`'s `menus`), what it was told last, and the moment it is looked
 * at again. */
let menusHosted = false;
let menusTold = "";
let menusTimer = 0;
/** How long after a change the menus are looked at again: once for a
 * burst of keys, and still before a person's hand reaches the menu bar. */
const MENUS_AFTER = 100;
/** Something may have changed what the menus say: looked at again a
 * moment later (once for a burst of keys: `MENUS_AFTER`), and told to
 * the application when it differs from what it was told last. */
function menusChanged(): void {
  if (menusTimer !== 0) return;
  menusTimer = window.setTimeout(tellMenus, MENUS_AFTER);
}
/** Whether markup is hidden away from the cursor: a switch, on until the
 * person turns it off (remembered: memory.ts). */
let hidesMarkup = recall("markup") !== "shown";
function setMarkup(hide: boolean): void {
  hidesMarkup = hide;
  menusChanged();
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
/** Whether whitespace shows in the text view (DESIGN, "Kinds and views"):
 * off until the person turns it on, remembered on the device. */
let showsSpaces = recall("whitespace") === "shown";
function setSpaces(on: boolean): void {
  showsSpaces = on;
  menusChanged();
  for (const t of tabs.all()) t.session.showWhitespace(on);
}
watch("whitespace", (v) => setSpaces(v === "shown"));
/** Whether the system checks the spelling of a note's text: a switch, on
 * until the person turns it off (DESIGN, "Spelling"; remembered on the
 * device: memory.ts). */
let checksSpelling = recall("spelling") !== "off";
function setSpelling(on: boolean): void {
  checksSpelling = on;
  menusChanged();
  document.body.dataset["spelling"] = on ? "on" : "off";
  for (const t of tabs.all()) t.session.checkSpelling(on);
}
setSpelling(checksSpelling);
function switchSpelling(): void {
  setSpelling(!checksSpelling);
  remember("spelling", checksSpelling ? "on" : "off");
}
watch("spelling", (v) => setSpelling(v !== "off"));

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
const noteHistory = new History(
  element("history-pane"),
  conn,
  (t) => status.say(t),
  () => {},
  () => git.current.state === "repository",
);
/** Each open note's text in the last commit, for its changes beside the
 * text (gitgutter.ts): asked when the note opens and whenever git's view
 * changes (a commit, a checkout, trust); none where git is not read. */
function gitBaseOf(tab: Tab): void {
  if (tab.kind === "notebook") return;
  if (git.current.state !== "repository") {
    tab.session.setGitBase(null);
    return;
  }
  const path = tab.path;
  conn
    .request({ t: "git-base", path })
    .then((a) => {
      if (tab.path === path) tab.session.setGitBase({ text: a.text ?? null });
    })
    // (refused: git not read for it after all, or its text in the last
    // commit too large or not UTF-8: no marks, the layer kept while the
    // library is a read repository, so that nothing moves)
    .catch(() => {
      if (tab.path === path) tab.session.setGitBase(git.current.state === "repository" ? { text: null } : null);
    });
}
/** The commit the History and the bases were last read at. */
let gitSeen = "";
/** The removals this page asked of the core and not yet heard answered
 * (fileops.ts): the notes open under them that the core says were trashed
 * meanwhile went at the person's command (`closeRemoved`). */
const removingHere: string[] = [];
let actions: FileActions | null = null;
/** What can be done with a file's place on the computer (places.ts;
 * DESIGN, "A file's place on the computer"). */
const places = new FilePlaces({
  conn,
  say: (t) => status.say(t),
  target: () => actions?.chosen ?? null,
  key: (name) => keyOf(name),
});
actions = new FileActions(
  places,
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
  (p) => openNew(p),
  (p, on) => {
    if (on) removingHere.push(p);
    else removingHere.splice(removingHere.indexOf(p), 1);
  },
  (p) => tabs.find(p)?.session.synced() ?? Promise.resolve(),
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
  icon: "list-tree",
  element: element("contents-pane"),
  mount: (focus) => contents.mount(focus),
  unmount: () => contents.unmount(),
};
const historyPanel: Panel = {
  name: "history",
  title: "History",
  icon: "history",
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
for (const [pane, drawn, words] of [["editor", "pencil", "Write"], ["preview", "eye", "Read"]] as const) {
  iconButton(panes.querySelector<HTMLElement>(`button[data-pane="${pane}"]`)!, drawn, words);
}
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
  // what cannot act now greyed, as in the Mac's menus (menustate.ts);
  // what the open file has none of (a preview, contents) left out, as its
  // own buttons are
  const s = situation();
  const off = (name: string) => !canAct(name, s);
  // (the branch, or why git is not read: the status line's, which has no
  // room on a phone)
  const gitLine = narrow ? git.menuLine() : null;
  const syncLine = narrow ? sync.menuLine() : null;
  return [
    ...(trust === null ? [] : [{ ...trust, keys: "" }, null]),
    // (where Panda may write: Commit…, as the branch in the status line)
    ...(gitLine === null ? [] : [{ label: git.writes ? `${gitLine}: commit…` : gitLine, keys: "", disabled: !git.writes, run: () => commit.open() }, null]),
    // (where this Panda syncs: Sync now, as the sync in the status line)
    ...(syncLine === null ? [] : [{ ...syncLine, keys: "", run: () => void sync.press() }, null]),
    // (a phone's Write / Read is its preview's switch; its words say what
    // it does, Show or Hide, as the Mac's View menu)
    ...(narrow || previewSwitch.isAbsent
      ? []
      : [{ label: sentence(titleNow("view.preview", previewSwitch.shown)), keys: keyOf("view.preview"), run: () => previewSwitch.toggle() }]),
    // (a note or a notebook of a para site: the Site view in the preview's place)
    ...(siteOffered() ? [{ label: "Site view", keys: keyOf("view.site"), checked: siteChosen, toggle: true, run: switchSite }] : []),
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
    ...(narrow ? [] : [{ label: "Right sidebar", keys: "", checked: open !== "closed", toggle: true, run: () => rightSidebar.toggle() }]),
    null,
    { label: "Hide markup", keys: keyOf("view.hide_markup"), checked: hidesMarkup, toggle: true, disabled: off("view.hide_markup"), run: switchMarkup },
    { label: "Reading follows writing", keys: keyOf("view.follow"), checked: following.isOn, toggle: true, disabled: off("view.follow"), run: () => following.switch() },
    { label: "Check spelling", keys: keyOf("view.spelling"), checked: checksSpelling, toggle: true, disabled: off("view.spelling"), run: switchSpelling },
    null,
    ...(plugins.offers("library.plugins") ? [{ label: "Plugins…", keys: keyOf("library.plugins"), run: () => plugins.open() }] : []),
    { label: "Every command…", keys: keyOf("commands.show"), run: () => runCommand("commands.show") },
    { label: "Settings…", keys: keyOf("settings.show"), run: () => showSettings() },
  ];
}
/** The settings' own menu, in the place of Panda's (`settings.show`): the
 * two things most would change, chosen here and written in the person's
 * settings file, which has the rest; and the file. Its size's items leave
 * it open, for another step. */
function showSettings(again?: "larger" | "smaller"): boolean {
  const { write, read } = look.settings;
  const choose = (choice: "larger" | "smaller" | { ground: GroundSetting }) => () => {
    conn.request({ t: "look", look: choice }).then(
      // (the new values came first, to every page: `settings`)
      () => typeof choice === "string" && showSettings(choice),
      (e: unknown) => status.say(e instanceof ProtocolError ? e.message : "The settings were not changed: Panda’s server is not reachable."),
    );
  };
  const sizes = `Writing ${write.size}, reading ${read.size}`;
  const larger: MenuItem = { label: "Larger text", keys: "", detail: sizes, disabled: Math.min(write.size, read.size) >= SIZES.max, run: choose("larger") };
  const smaller: MenuItem = { label: "Smaller text", keys: "", disabled: Math.max(write.size, read.size) <= SIZES.min, run: choose("smaller") };
  const grounds: [GroundSetting, string][] = [
    ["auto", "Write on dark, read on light"],
    ["system", "Light or dark as the system"],
    ["paper", "Light"],
    ["ink", "Dark"],
  ];
  // (a path is of no use on a phone or a tablet, which cannot go to it)
  const file: MenuItem = opensSettings
    ? { label: "Open the settings file", keys: "", run: () => void conn.request({ t: "settings-file" }).catch((e: unknown) => status.say(e instanceof Error ? e.message : String(e))) }
    : {
        label: "Copy the settings file’s path",
        keys: "",
        detail: settingsPath,
        run: () =>
          void navigator.clipboard.writeText(settingsPath).then(
            () => status.say(`Copied: ${settingsPath}. Panda follows the file as it is saved.`),
            () => status.say(`The settings file is ${settingsPath}.`),
          ),
      };
  const reached = opensSettings || !matchMedia("(pointer: coarse)").matches;
  if (settingsPath === "") {
    status.say("No settings file is known here: start Panda with --settings FILE.");
    return true;
  }
  showMenu(
    [
      larger,
      smaller,
      null,
      ...grounds.map(([ground, label]) => ({ label, keys: "", checked: write.ground === ground && read.ground === ground, run: choose({ ground }) })),
      ...(reached ? [null, file] : []),
    ],
    mark,
    "Settings",
    { opener: mark, focus: again === "larger" ? larger : again === "smaller" ? smaller : undefined },
  );
  return true;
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
  menusChanged();
}
rightSidebar.onChange = showRight;
previewSwitch.onChange = () => {
  showRight();
  updateSite();
  // (the live panel is over the preview's pane: it goes with it)
  if (!previewSwitch.shown && !layout.narrow) live.close();
};
layout.rightOpen = () => rightSidebar.current !== null;
layout.closeRight = () => rightSidebar.close();
layout.onNarrow = (narrow) => {
  rightSidebar.setNarrow(narrow);
  updateSite();
};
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
const tableEditorPanel = element("table-editor");
const tableEditor = new TableEditor(tableEditorPanel, {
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
      siteView.trustChanged();
      for (const t of tabs.all()) t.session.addOutputs([]);
    },
  },
  element<HTMLDialogElement>("trust-choice"),
  element<HTMLButtonElement>("trust"),
);
/** The library's plugins (plugins.ts; DESIGN, "Plugins"). */
const plugins = new LibraryPlugins(
  {
    conn,
    say: (t) => status.say(t),
    raise: (t, dismiss, action) => status.raise("plugins", t, dismiss, action),
    openTab: (url) => openTab(url),
  },
  element<HTMLDialogElement>("plugins"),
);
/** Commit… and a note's changes discarded (commit.ts; DESIGN, "Git in
 * Panda", "Commit and discard"): only where Panda may write to the
 * repository. */
const commit = new Commit(
  {
    conn,
    say: (t) => status.say(t),
    currentPath: () => current()?.path ?? null,
  },
  element<HTMLDialogElement>("commit"),
  git,
);
/** Panda's own SSH key and a new host's question (sshkey.ts; DESIGN,
 * "Panda's own SSH"): only where this Panda syncs with its own SSH
 * (the applications). */
const sshKey = new SshKey(
  { conn, say: (t) => status.say(t), openTab: (url) => openTab(url) },
  git,
  element<HTMLDialogElement>("ssh-key"),
  element<HTMLDialogElement>("new-host"),
);
/** Sync now (sync.ts; DESIGN, "Git in Panda", "Sync"):
 * only where this Panda syncs (`--git`, the applications). */
const sync = new Sync(
  {
    conn,
    say: (t) => status.say(t),
    raise: (k, t, d, a) => status.raise(k, t, d, a),
    clear: (k) => status.clear(k),
    askNewHost: () => sshKey.askNewHost(),
  },
  element("git-sync"),
  git,
  element<HTMLDialogElement>("compare"),
);
/** The library switcher (switcher.ts; DESIGN, "The library switcher"):
 * the library's name at the top of the files, a menu of the person's
 * libraries when an application around the server switches them. */
const switcher = new LibrarySwitcher(
  {
    conn,
    say: (t) => status.say(t),
    // (every tab's typing the server has not confirmed, and what a page
    // before kept unsent: a switch waits for it; the connection down, so
    // does what is typed meanwhile)
    unconfirmed: () => [...new Set([...tabs.all().filter((t) => t.session.unsent() !== null).map((t) => t.path), ...heldBack().map((k) => k.path)])],
    narrow: () => layout.narrow,
    reveal: () => {
      if (layout.narrow && !layout.menuShown) layout.openMenu();
    },
    key: () => keyOf("library.switch"),
  },
  libraryHeading,
  element<HTMLButtonElement>("library-switch"),
  element("sidebar"),
);
/** Another computer's library, its connection lost, in an application with
 * one window (remote.ts). */
const remoteConnection = new RemoteConnection(
  {
    conn,
    unconfirmed: () => switcher.unconfirmed(),
    raise: (k, t, d, a) => status.raise(k, t, d, a),
    clear: (k) => status.clear(k),
  },
  element<HTMLDialogElement>("remote-lost"),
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
/** The Site view (siteview.ts; DESIGN, "The Site view's page"): a note of
 * a para site as para builds it, in the preview's place, when chosen. */
const siteBack = element<HTMLButtonElement>("site-back");
iconButton(siteBack, "arrow-left", "Back", "Back to the page before");
const siteView = new SiteView(element<HTMLIFrameElement>("site-frame"), { bar: element("site-walk"), back: siteBack, address: element("site-address") }, {
  start: async (path) => {
    await conn.request({ t: "site", path });
  },
  stop: (path) => void conn.request({ t: "site", path, on: false }).catch(() => {}),
  link: (url) => conn.request({ t: "site-link", url }),
  // (a link between notes, as the preview's: the note it is in kept open)
  openNote: (path, fragment) => {
    keepTab(current());
    go(path, fragment);
  },
  openTab: (url) => openTab(url),
  say: (t) => status.say(t),
  notice: (path, key, text, action) => {
    const tab = tabs.find(path);
    if (tab !== null) groupView.notice(tab, key, text, action);
  },
  following: () => following.isOn,
  trusted: () => library.trusted,
});
/** This server's build has the Site view (`hello`'s `site`). */
let siteBuild = false;
/** Whether the Site view is chosen in place of the preview, for this
 * library's notes in a para site (remembered for the library on the
 * device: memory.ts; read again at `hello`, when the library is known). */
let siteChosen = recall("site") === "on";
watch("site", (v) => {
  siteChosen = v === "on";
  updateSite();
});
const siteToggle = element<HTMLButtonElement>("site-toggle");
iconButton(siteToggle, "world-www", "Site view");
siteToggle.addEventListener("click", () => switchSite());
/** Whether the note shown can have a Site view: a note or a notebook in a
 * para site, where this build has it. */
function siteOffered(): boolean {
  const tab = current();
  return siteBuild && tab !== null && (tab.kind === "markdown" || tab.kind === "notebook") && tab.session.site !== null;
}
/** The Site view shown or not, as the note, the choice and the preview's
 * pane say: on a wide window where the preview's pane shows, on a narrow
 * one in Read's place. Nothing of it shows for a note it cannot have. */
function updateSite(): void {
  const tab = current();
  const offered = siteOffered();
  const on = offered && siteChosen && (layout.narrow || previewSwitch.shown);
  siteToggle.hidden = !offered || previewSwitch.isAbsent;
  siteToggle.setAttribute("aria-pressed", String(offered && siteChosen));
  // (a notebook's page is the built one, which typing does not change)
  const notebook = tab?.kind === "notebook";
  siteToggle.title = notebook
    ? "Show this notebook’s page, as last saved, as its para site builds it, in the preview’s place"
    : "Show this note’s page as its para site builds it, in the preview’s place";
  const was = siteView.showing;
  siteView.show(on && tab !== null ? tab.path : null, notebook);
  if (was !== null && siteView.showing === null && tab !== null) {
    // the preview again, from the note's last rendering (not filled while
    // the Site view showed)
    const r = tab.renderings.current;
    if (r !== null) filtering.show(tab, r);
    following.previewChanged();
  }
  menusChanged();
}
/** The Site view chosen or not (`view.site`, the bar's button, Panda's
 * menu); chosen while the preview's pane is hidden, the pane shows. */
function switchSite(): void {
  siteChosen = !siteChosen;
  remember("site", siteChosen ? "on" : "off");
  if (siteChosen && !layout.narrow && !previewSwitch.shown && !previewSwitch.isAbsent) previewSwitch.set(true);
  updateSite();
}
/** Power mode (power.ts): a notebook's cells run through a Jupyter
 * server, only ever at the person's act, in a trusted library. */
const power = new Power(
  {
    conn,
    tab: () => current(),
    tabs: () => tabs.all(),
    // (a cell run is a change of the note's: its tab is kept)
    ran: (t) => keepTab(tabs.find(t.path)),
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
  preview: filtering,
  following,
  contents,
  power,
  line: status,
  kind: (k) => showKind(k),
  label: (t) => label(t),
  updated: (u) => {
    tableEditor.editorUpdated(u);
    siteView.editorUpdated(u);
    if (u.selectionSet || u.docChanged || u.focusChanged || u.transactions.some((t) => t.reconfigured)) menusChanged();
  },
});
// (its commands are there only while they can act: keymap.ts lets
// Jupyter's keys fall through to the text's otherwise)
offerCommands((name) => power.offers(name) && library.offers(name) && switcher.offers(name));
conn.onStatus((s) => {
  if (s !== "open") {
    power.lost();
    // (the server's Site view went with the connection: asked again once
    // the note is resumed)
    siteView.lost();
  }
});
/** The page's commands that are not the text's, by name (the text's are
 * in commands.ts). */
const app: AppCommands = {
  ...power.commands(),
  ...library.commands(),
  ...plugins.commands(),
  ...switcher.commands(),
  ...commit.commands(),
  ...sync.commands(),
  ...sshKey.commands(),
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
  // a note's and an outline's two views (DESIGN, "Kinds and views")
  "view.show_text": () => showAsText(true),
  "view.show_document": () => showAsText(false),
  "view.whitespace": () => {
    setSpaces(!showsSpaces);
    remember("whitespace", showsSpaces ? "shown" : "hidden");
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
  "settings.show": () => showSettings(),
  // the tabs (DESIGN, "Tabs inside one page"): no key of a browser's (its
  // own tabs' keys are its own); bound in keymap.json, or the
  // application's. One that does nothing leaves its key to the browser or
  // the application's menu (keymap.ts): the last tab's close is the
  // window's, the tab keys with one tab the system's.
  "tab.new": () => {
    quickOpen.show("names", "", true);
    return true;
  },
  "tab.close": () => closeByPerson(current()),
  "tab.keep": () => keepTab(current()),
  "tab.next": () => step(1),
  "tab.previous": () => step(-1),
  "tab.move_left": () => moveTab(-1),
  "tab.move_right": () => moveTab(1),
  "tab.reopen": () => reopenClosed(),
  ...Object.fromEntries(NUMBERS.map((_, i) => [`tab.show_${i + 1}`, () => showNumber(i + 1)])),
  "tab.show_last": () => showNumber(0),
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
  // does not offer to save the page. With `format_on_save` on, it formats
  // the note (DESIGN, "Formatting"; Zed's and VS Code's: an explicit
  // save formats, the save while typing never does).
  "note.save": () => {
    const tab = current();
    if (tab !== null && formatsOnSave(libraryFormatsOnSave, personFormatsOnSave)) void formatTab(tab, false);
    return true;
  },
  // Format Document (VS Code's name): no key of its own by default
  "note.format": () => {
    const tab = current();
    if (tab === null) return false;
    void formatTab(tab, true);
    return true;
  },
  // the link the cursor is in, followed as a click in the preview would
  "link.follow": () => followAtCursor(false),
  "link.follow_new_tab": () => followAtCursor(true),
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
        ? "The event record is on, in this page’s memory only (no note’s text): do again what went wrong, then “Save a report”."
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
  "view.refresh": () => {
    const tab = current();
    if (tab === null || previewSwitch.isAbsent) return false;
    if (siteView.showing !== null) siteView.refresh();
    else conn.request({ t: "render", path: tab.path, fresh: true }).catch((e: unknown) => status.say(e instanceof Error ? e.message : String(e)));
    return true;
  },
  "view.site": () => {
    if (!siteOffered()) return false;
    switchSite();
    return true;
  },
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
  "view.spelling": () => {
    switchSpelling();
    return true;
  },
  // a file's place, of the same item, the files shown or not
  ...places.commands(),
  // the files' menu, on the tree's item with the focus (the note open,
  // unless the person moved in the tree): the files are shown first
  ...Object.fromEntries(
    (
      [
        ["files.new_note", "note"],
        ["files.new_folder", "folder"],
        ["files.rename", "rename"],
        ["files.move", "move"],
        ["files.duplicate", "duplicate"],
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
/** Shows the current note or outline as text, or as a document again:
 * kept for its tab and across a reload (`saveTabs`), not once it is
 * closed. */
function showAsText(on: boolean): boolean {
  const tab = current();
  if (tab === null || !tab.session.showAsText(on)) return false;
  saveTabs();
  return true;
}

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
      openNew(made.path);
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
      openNew(made.path);
      return;
    } catch (e) {
      if (e instanceof ProtocolError && e.code === "exists") continue;
      status.say(e instanceof ProtocolError ? e.message : "The copy could not be made: the server is not reachable.");
      return;
    }
  }
  status.say(`No free name for a copy of ${path} as ${what} beside it.`);
}

/** Whether the page has the command `name` here at all: a kind of
 * file's, a build's (power mode), the library's trust, the application's
 * (the switcher, the manual); a CSV file's table commands while its grid
 * is open, its view's switch the other view. */
function offeredNow(): (name: string) => boolean {
  const kind = current()?.kind ?? "markdown";
  const csvNow = (n: string) =>
    kind !== "csv" || n === "table.open_editor" || (n === "csv.show_text" ? tableEditor.isOpen() : n === "csv.show_table" ? !tableEditor.isOpen() : !n.startsWith("table.") || tableEditor.isOpen());
  return (n) => availableIn(n, kind) && power.offers(n) && library.offers(n) && plugins.offers(n) && switcher.offers(n) && places.offers(n) && commit.offers(n) && sync.offers(n) && sshKey.offers(n) && csvNow(n);
}

/** The page's now, as the menus' table asks it (menustate.ts, `NEEDS`):
 * cheap enough for every move of the cursor (the table under the cursor
 * is the spans' lookup, `tableAt`). */
function situation(): Situation {
  const tab = current();
  const state = tab?.view.state;
  // (Undo and Redo: a field's own list always, the page cannot see it;
  // else the table editor's steps, or the text's)
  const field = undoIsTheFields();
  const steps = (back: boolean) =>
    field ||
    (tableEditor.isOpen() ? tableEditor.canStep(back) : state !== undefined && !state.readOnly && (back ? undoDepth(state) : redoDepth(state)) > 0);
  const asText = tab?.session.shownAsText ?? false;
  const markdown = tab !== null && (tab.kind === "markdown" || tab.kind === "notebook");
  return {
    note: tab !== null,
    editable: state !== undefined && !state.readOnly,
    "writable-library": !readOnly,
    "outside-table": !(markdown && state !== undefined && tableAt(state, state.selection.main.head) !== null),
    formattable: tab !== null && tab.session.formatRefused === null,
    "document-view": tab !== null && !asText,
    "text-view": tab !== null && asText,
    preview: !previewSwitch.isAbsent,
    site: siteOffered(),
    contents: !rightSidebar.isAbsent("contents"),
    history: !rightSidebar.isAbsent("history"),
    "temporary-tab": tab?.temporary === true,
    "closed-tab": closedTabs.some((c) => tabs.find(c.path) === null && fileSet.has(c.path)),
    "file-chosen": (actions?.chosen ?? null) !== null,
    undoable: steps(true),
    redoable: steps(false),
  };
}

/** Whether Undo and Redo are the web view's own where the focus is, as
 * Cmd-Z there is (the page takes it only in the text and the table
 * editor's cells): a field (the find panel's, a dialog's, a cell being
 * written), something else editable that is not the text, or the
 * preview's frame. VS Code's rule (`EditorOrNativeTextInputCommand`:
 * the editor focused, its own undo; an input or a textarea, the
 * document's; elsewhere, the editor's). */
function undoIsTheFields(): boolean {
  const at = document.activeElement;
  if (!(at instanceof HTMLElement)) return false;
  if (/^(INPUT|TEXTAREA|IFRAME)$/.test(at.tagName)) return true;
  return at.isContentEditable && at.closest(".cm-content") === null;
}

/** Whether each switch of the menus is on (menus.json's `tick` and `on`). */
const SWITCHES: Readonly<Record<string, () => boolean>> = {
  "view.files": () => layout.menuShown,
  "view.preview": () => (layout.narrow ? layout.pane === "preview" : previewSwitch.shown),
  "view.right": () => rightSidebar.current !== null,
  "view.contents": () => rightSidebar.current?.name === "contents",
  "view.history": () => rightSidebar.current?.name === "history",
  "view.hide_markup": () => hidesMarkup,
  "view.follow": () => following.isOn,
  "view.site": () => siteChosen && siteOffered(),
  "view.show_text": () => current()?.session.shownAsText === true,
  "view.show_document": () => current() !== null && current()?.session.shownAsText === false,
  "view.whitespace": () => showsSpaces,
  "view.spelling": () => checksSpelling,
};

/** What the menus say now: the Mac's menu bar's state. */
function menusNow(): MenuState {
  return menuState(situation(), offeredNow(), (n) => SWITCHES[n]?.() ?? false);
}

/** The menus looked at again (`menusChanged`): told to the application
 * when it has menus and they say something else now. */
function tellMenus(): void {
  menusTimer = 0;
  if (!menusHosted || conn.status !== "open") return;
  const now = menusNow();
  const said = JSON.stringify(now);
  if (said === menusTold) return;
  menusTold = said;
  // (not heard: told again at the next change, or the next connection)
  conn.request({ t: "menus", off: now.off, on: now.on }).catch(() => {
    if (menusTold === said) menusTold = "";
  });
}
// what a person does may change them: a key, a click, the focus moved,
// the page's sides and views (the body's attributes say them)
for (const e of ["keydown", "click", "focusin"]) document.addEventListener(e, menusChanged, { capture: true, passive: true });
new MutationObserver(menusChanged).observe(document.body, { attributes: true });

/** Every command for the command list: the text's, then the page's, each
 * by its name for people with its keys beside it. One that cannot act now
 * is not listed (VS Code's command palette lists only what is enabled),
 * by the menus' rule (menustate.ts): what a Mac's menu greys, the list
 * leaves out; and a view of a note not when it shows already. */
function listedCommands(): { name: string; title: string; keys: string }[] {
  const bound = keysOf(keys);
  // (a file of text: without the commands only a note has)
  const kind = current()?.kind ?? "markdown";
  const offered = offeredNow();
  const s = situation();
  const asText = current()?.session.shownAsText ?? false;
  const held = (n: string) => (n === "view.show_text" ? asText : n === "view.show_document" ? !asText : false);
  const names = [...new Set([...Object.keys(commandsOf(kind)), ...Object.keys(app)])].filter((n) => offered(n) && canAct(n, s) && !held(n));
  return names.map((name) => ({
    name,
    title: places.title(name) ?? TITLES[name] ?? name,
    keys: (bound.get(name) ?? []).map((k) => shownKeys(k, apple)).join(", "),
  }));
}

/** Runs a command chosen in the command list: the table editor's while it
 * is open and the command is one of its own, else the text's or the
 * page's; one that does nothing there says so. */
function runCommand(name: string): boolean {
  return runCommandNamed(name, () => {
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
    if (!plugins.offers(name)) {
      status.say(plugins.notOffered());
      return false;
    }
    if (!commit.offers(name)) {
      status.say(commit.notOffered());
      return false;
    }
    if (!sync.offers(name)) {
      status.say(sync.notOffered());
      return false;
    }
    if (!sshKey.offers(name)) {
      status.say(sshKey.notOffered());
      return false;
    }
    if (!switcher.offers(name)) {
      status.say(name === "library.manual" ? "Panda’s manual opens from the desktop application’s Help menu." : "This page serves one library: there is no other to switch to here.");
      return false;
    }
    if (!places.offers(name)) {
      status.say(places.notOffered());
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
    status.say(NOT_DONE[name]?.() ?? (current() === null ? `“${title}” acts on an open file: none is open.` : `“${title}” does nothing here.`));
    return false;
  });
}

/** Why a tab's command did nothing, from the command list. */
const NO_TAB = "There is no tab: every tab is closed. A file opens with a click in the files or with quick open.";
const ONE_TAB = "There is one tab. A file opens in a new tab with “Tab: open a file in a new tab…”.";
const NOT_DONE: Record<string, () => string> = {
  "tab.close": () => NO_TAB,
  "tab.keep": () => (tabs.isEmpty ? NO_TAB : "This tab is kept open already: only the temporary tab, its name in italics, is replaced by the next file clicked."),
  "tab.next": () => (tabs.isEmpty ? NO_TAB : ONE_TAB),
  "tab.previous": () => (tabs.isEmpty ? NO_TAB : ONE_TAB),
  "tab.move_left": () => (tabs.isEmpty ? NO_TAB : tabs.size < 2 ? "There is one tab." : "This tab is the first already."),
  "tab.move_right": () => (tabs.isEmpty ? NO_TAB : tabs.size < 2 ? "There is one tab." : "This tab is the last already."),
  "tab.reopen": () => "No tab to reopen: none closed in this window is still closed with its file there.",
  ...Object.fromEntries(
    NUMBERS.map((nth, i) => [
      `tab.show_${i + 1}`,
      () => (tabs.isEmpty ? NO_TAB : `There is no ${nth} tab: ${tabs.size === 1 ? "one tab is" : `${tabs.size} tabs are`} open.`),
    ]),
  ),
  "tab.show_last": () => NO_TAB,
};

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
  // (what the menus say may have changed: a view, a switch)
  menusChanged();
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
/** Kept typing being sent (`sendKeptElsewhere`, `keepBeside`): still the
 * page's until the core has it, so kept with the rest when the page is
 * left meanwhile (found by the soak, seed 111: a note left with typing
 * not confirmed, its hand-over waiting on a connection that carried
 * nothing, then the page loaded again; sent again, nothing is doubled:
 * `sendKept` pushes only what the core does not have). */
const sending = new Set<Kept & { library: string; name: string }>();
/** Everything kept that the core may not have yet. */
function heldBack(): (Kept & { library: string; name: string })[] {
  return [...kept, ...[...sending].filter((k) => !kept.includes(k))];
}
function keepUnsentTyping(): void {
  saveTabs();
  const mine = tabs.all().flatMap((t) => t.session.kept() ?? []);
  const all = heldBack().filter((k) => !(k.library === libraryId && mine.some((m) => m.path === k.path)));
  for (const m of mine) all.push({ ...m, library: libraryId, name: libraryName });
  try {
    if (all.length > 0) sessionStorage.setItem(KEPT, JSON.stringify(all));
    else sessionStorage.removeItem(KEPT);
  } catch {
    // not kept: lost if the page is
  }
}
// The tabs this browser tab had open (DESIGN, "Tabs inside one page"): a
// reload brings them back, in their order, the same one shown. Kept where
// unsent typing is (the tab's own storage), written when the page is hidden
// or left and when a tab shows, closes or moves; read once, checked as
// everything read from storage is (`savedTabsOf`). The same list is the
// library's in the core (`tabs`, memory.ts), for a fresh page (a relaunch,
// a new window or browser tab): with nothing in the tab's own storage, the
// core's list is restored the same way.
const TABS = "panda:tabs";
const savedTabs = (() => {
  try {
    const s = sessionStorage.getItem(TABS);
    return s === null ? null : savedTabsOf(JSON.parse(s) as unknown);
  } catch {
    return null;
  }
})();
/** The notes and outlines shown as text before a reload, until their tabs
 * are made again (`makeTab`). */
const textOnReload = new Set<string>();
/** Whether the saved tabs were looked at (at the first `hello`). */
let restored = false;
/** The note a fresh page shows first from the core's list: when it is gone
 * meanwhile, nothing is said (the files gone are left out in silence). */
let quietStart: string | null = null;
/** Whether the person closed every tab (and opened none since): the
 * window stays empty, a reload too (no note remembered as last is
 * opened). */
let closedAll = false;
function saveTabs(): void {
  if (libraryId === "") return;
  const paths = tabs.focused.tabs.map((t) => t.path);
  // (those still to open behind: in their places)
  // (and those waiting for the list)
  for (const b of [...behind, ...awaiting]) if (!paths.includes(b.path)) paths.splice(Math.min(b.at(), paths.length), 0, b.path);
  // (no tab and not the person's doing, a page still on its way: what was
  // kept stays)
  if (paths.length === 0 && !closedAll) return;
  const temporary = temporaryTab()?.path ?? [...behind, ...awaiting].find((b) => b.temporary)?.path ?? "";
  const shown = groupView.shown?.path ?? "";
  // (shown as text: for a reload only, not the core's list)
  const text = [...tabs.focused.tabs.filter((t) => t.session.shownAsText && t.kind !== "text" && t.kind !== "csv").map((t) => t.path), ...textOnReload];
  try {
    sessionStorage.setItem(TABS, JSON.stringify({ library: libraryId, paths, current: shown, temporary, text }));
  } catch {
    // not kept: a reload opens the address's note alone
  }
  // (a note closed: what was folded in it is forgotten; the address's may
  // still be on its way)
  const folds = openFolds(recall("folds"), [...paths, placeOfHash(location.hash).path]);
  if (folds !== null) remember("folds", folds);
  // (the library's, for a fresh page: two pages of one library write the
  // same list, the last to change its tabs wins)
  const remembered = rememberedTabs(paths, shown, temporary);
  if (recall("tabs") !== remembered) remember("tabs", remembered);
}

/** A note renamed keeps what was folded in it. */
function renameFolds(from: string, to: string): void {
  const folds = movedFolds(recall("folds"), from, to);
  if (folds !== null) remember("folds", folds);
}

/** The group's temporary tab, if any (VS Code's preview editor: opened by
 * a plain click, replaced by the next one, its name in italics). */
function temporaryTab(): Tab | null {
  return tabs.focused.tabs.find((t) => t.temporary) ?? null;
}

/** Makes `tab` the group's temporary tab, or (`on` false) an ordinary
 * one; at most one tab is temporary. */
function setTemporary(tab: Tab, on: boolean): void {
  if (on) for (const t of tabs.focused.tabs) if (t !== tab) t.temporary = false;
  if (tab.temporary === on) return;
  tab.temporary = on;
  strip.update();
  saveTabs();
}

/** The temporary tab `tab` made an ordinary one (kept open): the person
 * changed its note, double-clicked it, moved it, or asked by the command
 * `tab.keep`. Whether it was temporary. */
function keepTab(tab: Tab | null): boolean {
  if (tab === null || !tab.temporary) return false;
  setTemporary(tab, false);
  record("note", { kept: alias(tab.path) });
  return true;
}

/** A note whose opening is on its way, to be kept open when it is there
 * (a double click on the tree's file: its first click began opening it in
 * the temporary tab; a reload's ordinary tab named by the address). */
let keepNext: string | null = null;
/** A file double-clicked in the tree: its tab kept open, or, still on its
 * way, kept when it is there. */
function keepPath(path: string): void {
  const tab = tabs.find(path);
  if (tab !== null) keepTab(tab);
  else keepNext = path;
}

/** Files to open behind the tab shown, one after another, each where it
 * goes in the group: the tabs a reload brings back, a tab of another kind
 * now (a rename), a note of kept typing. Their kept typing waits for them
 * (`sendKeptElsewhere` leaves it): each tab takes over its own. One at a
 * time, and never while an opening or a reconnection's resumes wait for
 * their answers (which come first; and a file whose opening drops the
 * connection is then known: `asked`). */
let behind: { path: string; at: () => number; temporary?: boolean }[] = [];
/** A tab asked for by its number (0: the last) while tabs are still to
 * open behind (a fresh page's remembered tabs arriving one after another)
 * and the connection is open: shown when they have all arrived, not the
 * one at that place just then. A later wish
 * replaces it; a tab shown otherwise meanwhile (`switchTo`, a note opened)
 * drops it; the connection lost, it acts on the tabs there are. */
let numberWanted: number | null = null;
let opensBehind = false;
async function openBehind(): Promise<void> {
  if (opensBehind) return;
  opensBehind = true;
  try {
    while (behind.length > 0 && conn.status === "open" && opening === 0 && !resumingNow) {
      const next = behind[0]!;
      if (tabs.find(next.path) !== null || refused(next.path)) {
        if (refused(next.path)) sayRefused(next.path);
        behind.shift();
        continue;
      }
      let opened: OpenAnswer;
      try {
        asking(next.path);
        opened = await conn.request({ t: "open", path: next.path });
        answered(next.path);
      } catch (e) {
        // (tried again after the next connection's resumes)
        if (e instanceof ConnectionLost) return;
        behind.shift();
        // not there, while the list is still arriving: kept, and opened
        // when its note is listed (iCloud Drive may not have its folder on
        // this device yet)
        if (!listWhole && e instanceof ProtocolError && e.code === "not-found" && !fileSet.has(next.path)) {
          awaiting.push(next);
          continue;
        }
        // gone meanwhile: what was kept for it is sent (or kept beside it),
        // and it is left out of the list kept (in silence)
        sendKeptElsewhere();
        saveTabs();
        continue;
      }
      behind.shift();
      // (opened meanwhile, shown: that tab follows it)
      if (tabs.find(next.path) !== null) continue;
      const tab = makeTab(next.path, opened, null);
      tabs.open(tab, next.at(), false);
      // (the temporary one, unless one is there already: an opening since)
      if (next.temporary === true && temporaryTab() === null) setTemporary(tab, true);
      adoptKept(tab);
      // (nothing shown: the address's note could not be opened; a number
      // asked for stays waited for)
      if (groupView.shown === null && opening === 0) {
        const wanted = numberWanted;
        switchTo(tab);
        numberWanted = wanted;
      }
      record("note", { opened: alias(next.path), behind: true });
    }
  } finally {
    opensBehind = false;
  }
  // (all there: the tab of a number asked for meanwhile)
  showWanted();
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
  const waits = (p: string) => behind.some((b) => b.path === p) || awaiting.some((b) => b.path === p);
  for (const k of kept.filter((x) => x.library === libraryId && x.path !== here && tabs.find(x.path) === null && !waits(x.path))) {
    kept = kept.filter((x) => x !== k);
    sending.add(k);
    sendKept(conn, k, () => tabs.find(k.path) !== null)
      .then((a) => {
        sending.delete(k);
        status.clear(`unsent:${k.path}`);
        if (a.copy !== null) {
          status.event(
            `${k.path} changed while this page could not reach the server, and some of your typing changed the same lines: your text is kept whole in ${keptIn(a.copy, a.folder)}.`,
          );
        } else if (!a.clean) status.event(`${k.path}: some of your typing could not be merged or kept beside it; the server’s log says why.`);
      })
      .catch((e) => {
        if (e instanceof ConnectionLost) {
          sending.delete(k);
          kept.push(k);
        } else void keepBeside(k, e instanceof Error ? e.message : String(e)).finally(() => sending.delete(k));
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
      const held = heldBack();
      if (held.length > 0) sessionStorage.setItem(KEPT, JSON.stringify(held));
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
/** The files whose content is not on this device (the list's `remote`:
 * iCloud Drive has not downloaded them; DESIGN, "Coordinated reads and
 * saves"): marked in the tree; an opening of one says it is being fetched
 * when its answer has not come within [`FETCH_SAY_MS`]. */
const remoteFiles = new Set<string>();
/** How long an opening of a file not on the device waits before the page
 * says it is being fetched. Measured: a note on the device opens within
 * tens of milliseconds, a fetch from iCloud takes 1.0 to 1.4 s;
 * a quarter of a second says nothing of the first and most of the
 * second (DESIGN, "Coordinated reads and saves"). */
const FETCH_SAY_MS = 250;
let notes: string[] = [];
let folders = new Set<string>();
/** Whether the library's list is whole (DESIGN, "The first opening of a
 * library, shown as it happens"): false from each connection's `list`
 * until its answer says so, or the last part of a listing under way
 * (`listing`'s `whole`). Meanwhile what needs the whole list says it is
 * still arriving instead of answering from a part: quick open's "no file
 * matches", a link's "no such file", a remembered tab not found. */
let listWhole = false;
/** When the list now arriving was asked for (0: none arriving): the
 * status line says "Reading folders: N so far…" once it has taken
 * [`LISTING_SAY_MS`]. */
let arrivingSince = 0;
/** How long a list may take before the status line says it is still
 * arriving: VS Code's Explorer's delay before it shows its progress (800
 * ms, `explorerView.ts`; DESIGN, "The first opening of a library, shown
 * as it happens"). */
const LISTING_SAY_MS = 800;
/** The asking (its `arrivingSince`) whose timer has come: the timer's own
 * word that the list has taken long. A browser's timer may come before
 * its clock says the time is up (Firefox's, by a millisecond): the clock
 * alone then said "not yet", and nothing asked again until the next
 * message. */
let arrivingLong = 0;
/** Whether the status line says the list is still arriving. */
function listingSaid(): boolean {
  return !listWhole && arrivingSince > 0 && (arrivingLong === arrivingSince || Date.now() - arrivingSince >= LISTING_SAY_MS);
}
/** Remembered tabs whose note was not found while the list was not whole:
 * kept (in the tabs remembered too), and opened behind when the note is
 * listed; dropped in silence, as a note gone is, when the list is whole
 * without it (`listFollowed`). */
let awaiting: { path: string; at: () => number; temporary?: boolean }[] = [];
/** The place of the note a fresh page shows first (`quietStart`) among
 * the remembered tabs, for when it waits for the list. */
let quietPlace: { at: () => number; temporary: boolean } | null = null;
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
/** The nearest note is opening after a removal: what was said of the
 * removal (an answer, when the person made it here) stays. */
let openingNearest = false;
/** Whether the connection has been open once (else it is connecting, not
 * reconnecting). */
let connected = false;
/** Whether nothing in this library can be changed (`hello`'s `read-only`:
 * Panda's manual). */
let readOnly = false;
/** `format_on_save` (DESIGN, "Formatting"): the person's (`settings`) and
 * the library's own (`hello`), the library's over the person's. */
let personFormatsOnSave: "on" | "off" | undefined;
let libraryFormatsOnSave: "on" | "off" | undefined;
/** The sentences Format Document said once on this page (that the
 * profile reads a note otherwise than the library does). */
const saidOnce = new Set<string>();

/** Format Document on the tab `tab` (DESIGN, "Formatting"): `asked`,
 * the command itself; else Save with `format_on_save` on, which says
 * nothing for a file that has no formatter. Says what is to be said:
 * nothing when it formatted or the note was formatted already. */
async function formatTab(tab: Tab, asked: boolean): Promise<void> {
  const s = tab.session;
  if (s.view.state.readOnly) {
    if (asked) status.say("This note cannot be changed here: it is not formatted.");
    return;
  }
  if (s.formatRefused !== null) {
    if (asked || tab.kind === "markdown") status.say(s.formatRefused);
    return;
  }
  try {
    const r = await s.format();
    if (r.say !== null && (r.did === "rejected" || r.did === "refused" || !saidOnce.has(r.say))) {
      saidOnce.add(r.say);
      status.say(r.say);
    }
  } catch {
    status.say("Not formatted: the server is not reachable.");
  } finally {
    menusChanged();
  }
}

function showStatus(): void {
  // (and the strip's dots and names: a tab's typing on disk or not, a
  // rename)
  strip.update();
  if (conn.status !== "open") {
    if (!connected) status.set("connecting");
    else status.set(navigator.onLine === false ? "offline" : "reconnecting");
  } else if (status.failed) status.set("failed");
  else {
    // (Saving… while any open note holds typing not yet on disk, shown
    // or not; its tooltip names them; the list still arriving after
    // that, its count the folders read)
    const unsaved = readOnly ? [] : tabs.all().filter((t) => !t.session.isSaved());
    if (unsaved.length > 0) status.set("saving", "", `What was typed in ${unsaved.map((t) => t.path).join(", ")} is on its way to disk`);
    else if (listingSaid()) status.set("listing", `${folders.size.toLocaleString("en")} so far…`);
    else if (readOnly) status.set("readonly");
    else if (tabs.isEmpty) status.set("idle");
    else status.set("saved");
  }
}

/** Opens `path` (at `fragment`) through the address, so that it is in
 * the history, in the temporary tab (a plain click: the tree, the files'
 * filter, a link followed, the history's list); a file open in another
 * tab: that tab shows, the address following it without a step of Back
 * (a switch). */
function go(path: string, fragment = ""): void {
  const open = tabs.find(path);
  if (open !== null && open !== current()) {
    switchTo(open, fragment);
    return;
  }
  const href = hrefOf(path, fragment);
  if (location.hash === href) void openFromHash();
  else location.hash = href;
}

/** A file asked for in a new tab (`openNew`): the opening of that path,
 * through the address, makes an ordinary tab beside the current one
 * instead of using the temporary tab. */
let newTabNext: string | null = null;

/** Opens `path` in a new ordinary tab beside the current one (Command-
 * click, a middle click, quick open, "Open in a new tab", a note made); a
 * file open already: its tab shows (a note is open once in a
 * page), kept open if it was the temporary one (asked for on purpose). */
function openNew(path: string, fragment = ""): void {
  const open = tabs.find(path);
  if (open === null) newTabNext = path;
  else keepTab(open);
  go(path, fragment);
}

/** Whether the person was in the text (the editor shown, or a CSV file's
 * grid over it): where they were, even when a clicked control took the
 * focus away (Safari's rule: focus.ts). */
function focusInText(): boolean {
  const at = here();
  return at !== null && (editorBox.contains(at) || tableEditorPanel.contains(at));
}

/** The tab shown is taken off the screen, not closed (another shows):
 * where its focus was and whether its grid showed are kept by it; the
 * live panel and the table editor are the window's, and close (decision
 * 10: what was done in a table is in its note). */
function hideShown(why: string): void {
  const tab = groupView.shown;
  if (tab === null) return;
  const at = here();
  tab.focused = at !== null && tab.view.dom.contains(at) ? at : null;
  if (tab.kind === "csv") tab.grid = tableEditor.isCsv();
  // (a CSV file's grid is its view: it goes with it, unsaid)
  if (tableEditor.isCsv()) tableEditor.dismiss(undefined, why);
  else tableEditor.dismiss(`${why} (what was done in the table is in its note)`);
  live.close();
  groupView.hide();
}

/** A tab shown again: the focus in its text if the person was in the text
 * (where it was in it: its text, its find panel's field), else where it
 * is; a CSV file's grid again, its view. */
function shownAgain(tab: Tab, inText: boolean): void {
  if (inText) {
    const f = tab.focused;
    focusBack(f !== null && f.isConnected && tab.view.dom.contains(f) ? f : tab.view.contentDOM);
  }
  tab.focused = null;
  if (tab.kind === "csv" && tab.grid) void tableEditor.open(tab.view, true);
}

/** Shows `tab`, open already (a switch): the address names it without a
 * step of Back; then `fragment` and a line found in it, if one waits. */
function switchTo(tab: Tab, fragment = ""): void {
  // (a file chosen in the drawer: it closes)
  layout.closeMenu();
  // (a tab shown: a number asked for while tabs arrive is not waited for)
  numberWanted = null;
  if (tab !== groupView.shown) {
    const inText = focusInText();
    hideShown("another tab shown");
    groupView.show(tab);
    shownAgain(tab, inText);
    record("note", { shown: alias(tab.path) });
  }
  if (fragment && !preview.scrollTo(fragment)) preview.scrollLater(fragment);
  goToPlace(tab.path);
  if (focusNext === tab.path) {
    focusNext = "";
    tab.view.focus();
  }
  showStatus();
}

/** `tab.next` and `tab.previous`: the group's order, wrapping (decision
 * 11); with one tab, nothing (the key goes on). */
function step(by: number): boolean {
  const next = tabs.focused.beside(by);
  if (next === null) return false;
  switchTo(next);
  return true;
}

/** `tab.move_left` and `tab.move_right`: the tab shown, a place in the
 * order, not past either end. */
function moveTab(by: number): boolean {
  const tab = current();
  if (tab === null || !tabs.focused.move(tab, by)) return false;
  // (moved on purpose: kept open, as a tab dragged)
  keepTab(tab);
  saveTabs();
  return true;
}

/** Closes `tab` at the person's asking (`tab.close`): nothing is asked;
 * its typing not yet confirmed is handed over as when another note opens
 * (sent as kept typing: the soak's seed 303); the current tab closed, the
 * one on its right shows (`TabGroup.remove`). The last tab closes too:
 * the window is left as a library just opened, no
 * note shown ("Open a note…"), the address naming none, no note
 * remembered as last. With no tab, nothing: in the application the key
 * goes on to File > Close Tab, which closes the window. */
function closeByPerson(tab: Tab | null): boolean {
  if (tab === null) return false;
  const shown = tab === groupView.shown;
  const inText = shown && focusInText();
  const left = tab.session.kept();
  if (shown) {
    if (tableEditor.isCsv()) tableEditor.dismiss(undefined, "its tab closed");
    else tableEditor.dismiss("its tab closed (what was done in the table is in its note)");
    live.close();
    groupView.hide();
  }
  record("note", { closed: alias(tab.path), why: "tab closed" });
  const at = closeTab(tab);
  closedTabs = [...closedTabs.filter((c) => c.path !== tab.path), { path: tab.path, at }];
  if (shown) {
    const next = tabs.focused.current;
    groupView.show(next);
    if (next !== null) shownAgain(next, inText);
  }
  if (tabs.isEmpty) leaveEmpty(inText);
  if (left !== null) {
    kept.push({ ...left, library: libraryId, name: libraryName });
    sendKeptElsewhere();
  }
  saveTabs();
  showStatus();
  return true;
}

/** The tabs the person closed in this window, the last closed last, each
 * with its place in the order then: `tab.reopen` takes them back, one
 * after another (VS Code's Reopen Closed Editor). For the page's life (not
 * kept for a reload); a path once (its latest closing). */
let closedTabs: { path: string; at: number }[] = [];
/** A tab being reopened, to go back to its place when it is there. */
let reopening: { path: string; at: number } | null = null;

/** `tab.reopen`: the tab closed last that is not open again and whose file
 * is still there, reopened as an ordinary tab in its place (as near as the
 * order now allows); whether there was one. */
function reopenClosed(): boolean {
  while (closedTabs.length > 0) {
    const c = closedTabs.pop()!;
    if (tabs.find(c.path) !== null || !fileSet.has(c.path)) continue;
    reopening = c;
    openNew(c.path);
    return true;
  }
  return false;
}

/** `tab.show_N`: the tab of that number in the order shows; whether there
 * is one (with none, the key goes on). `tab.show_last`: 0. While tabs are
 * still arriving behind, the wish waits for them (`numberWanted`). */
function showNumber(n: number): boolean {
  if (behind.length > 0 && conn.status === "open") {
    numberWanted = n;
    return true;
  }
  numberWanted = null;
  const list = tabs.focused.tabs;
  const tab = list[n === 0 ? list.length - 1 : n - 1];
  if (tab === undefined) return false;
  if (tab !== groupView.shown) switchTo(tab);
  return true;
}
/** The tab waited for (`numberWanted`), now that the tabs are there or
 * the connection is away. */
function showWanted(): void {
  if (numberWanted !== null && (behind.length === 0 || conn.status !== "open")) {
    const n = numberWanted;
    numberWanted = null;
    showNumber(n);
  }
}
conn.onStatus((s) => {
  if (s !== "open") showWanted();
});

/** The start screen (start.ts), while no note is open. */
const start = new StartScreen(
  {
    key: keyOf,
    writable: () => !readOnly,
    has: (path) => fileSet.has(path),
    newNote: () => {
      // (its name is typed in the files)
      if (layout.narrow && !layout.menuShown) layout.openMenu();
      if (!layout.narrow && document.body.dataset["sidebar"] === "hidden") runCommand("view.files");
      actions.run("note");
    },
    openByName: () => quickOpen.show("names"),
    manual: () => {
      if (switcher.offers("library.manual")) runCommand("library.manual");
      else openTab(MANUAL);
    },
    open: (path) => go(path),
  },
  element("start"),
);
/** The manual on the web, where no application has it. */
const MANUAL = "https://ickc.github.io/panda-editor/";

/** Every tab closed by the person: the window as a library just opened,
 * with no note shown (the bar says "Open a note…"): the address names
 * none, no note is remembered as last (a reload and a relaunch find the
 * window as it was left), the layout a note's. The focus, if it was in
 * the text, goes to the bar's "Open a note…". */
function leaveEmpty(inText: boolean): void {
  closedAll = true;
  showKind("markdown");
  tree.setCurrent("");
  if (location.hash !== "") window.history.replaceState(null, "", location.pathname + location.search);
  if (recall("last") !== "") remember("last", "");
  start.show();
  if (inText) focusBack(fileName);
}

/** The link at the cursor, followed (in a new tab: `newTab`). */
function followAtCursor(newTab: boolean): boolean {
  const view = current()?.view;
  const at = view === undefined ? null : linkAtPos(view.state, view.state.selection.main.head);
  if (at === null) return false;
  follow(at.link, newTab);
  return true;
}

/** A line found in the notes' text, to go to when its note is open. */
let placeNext: SearchHit | null = null;

/** Opens the note of `hit` with its match selected in the editor (the
 * address names the note only: a line is not a place worth keeping); in a
 * new ordinary tab, or (`newTab` false) the temporary one. */
function openAt(hit: SearchHit, newTab = false): void {
  placeNext = hit;
  if (newTab) openNew(hit.path);
  else go(hit.path);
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
  for (const p of [...remoteFiles]) if (!fileSet.has(p)) remoteFiles.delete(p);
  tree.setFiles(files, [...folders], new Set(remoteFiles));
  filter.setFiles(files, !listWhole);
  quickOpen.setFiles(files, !listWhole);
  start.changed();
}

async function refreshList(): Promise<void> {
  listWhole = false;
  const asked = Date.now();
  const list = await conn.request({ t: "list" });
  listWhole = list.arriving !== true;
  arrivingSince = listWhole ? 0 : asked;
  // (the status line says it is still arriving once it has taken long)
  if (!listWhole)
    setTimeout(
      () => {
        arrivingLong = asked;
        showStatus();
      },
      Math.max(0, asked + LISTING_SAY_MS - Date.now()),
    );
  folders = new Set(list.folders);
  kindOf.clear();
  remoteFiles.clear();
  for (const f of list.files) {
    kindOf.set(f.path, f.kind ?? "markdown");
    if (f.remote === true) remoteFiles.add(f.path);
  }
  setFiles(list.files.map((f) => f.path));
  listFollowed();
  openNearest();
  showStatus();
}

/** The next part of a listing under way (`listing`): the lists follow;
 * the last, the list is whole. */
function listingCame(e: { files: FileEntry[]; folders?: string[]; whole?: boolean }): void {
  if (e.whole === true) {
    listWhole = true;
    arrivingSince = 0;
  }
  const before = fileSet.size + folders.size;
  filesChanged(e.files, [], e.folders ?? []);
  // (whole, nothing new: what said "so far" says it no more)
  if (e.whole === true && fileSet.size + folders.size === before) setFiles(files);
  listFollowed();
  openNearest();
  showStatus();
}

/** The remembered tabs that wait for the list (`awaiting`): those listed
 * now open behind, in their places; once the list is whole, those still
 * not in it are left out in silence, as a note gone is. */
function listFollowed(): void {
  if (awaiting.length === 0) return;
  const listed = awaiting.filter((a) => fileSet.has(a.path));
  const gone = listWhole ? awaiting.filter((a) => !fileSet.has(a.path)) : [];
  if (listed.length === 0 && gone.length === 0) return;
  awaiting = awaiting.filter((a) => !listed.includes(a) && !gone.includes(a));
  behind.push(...listed);
  if (gone.length > 0) {
    sendKeptElsewhere();
    saveTabs();
  }
  void openBehind();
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
  let marks = false;
  for (const p of present) {
    next.add(p.path);
    kindOf.set(p.path, p.kind ?? "markdown");
    if ((p.remote === true) !== remoteFiles.has(p.path)) {
      marks = true;
      if (p.remote === true) remoteFiles.add(p.path);
      else remoteFiles.delete(p.path);
    }
  }
  const same = next.size === fileSet.size && [...next].every((f) => fileSet.has(f));
  if (same && !marks && folders.size === before && made.length === 0 && gone.length === 0) return;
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

/** Opens a note just made, with the editor's focus, in a new ordinary tab
 * (made to be typed in: VS Code's New File is never a preview). */
function openMade(path: string): void {
  focusNext = path;
  openNew(path);
}

/** An open note was removed (by this page or another; `trash` is where
 * it went, or "" when it went while this page was offline): its tab
 * closes, the person told; the tab shown, the group's next shows, and when
 * none is left the nearest note opens once the list has followed. A tab
 * not shown closes without disturbing the one shown. Typing that never
 * reached the server is kept in a new note beside it, which opens instead
 * (behind the one shown, in the closed tab's place, when it was not
 * shown). */
function closeRemoved(tab: Tab, trash: string): void {
  const path = tab.path;
  const unsent = tab.session.unsent();
  const shown = tab === groupView.shown;
  const inText = shown && focusInText();
  if (shown) {
    tableEditor.dismiss(undefined, "its note was removed");
    groupView.hide();
  }
  const at = closeTab(tab);
  if (recall("last") === path) remember("last", "");
  if (shown) {
    live.close();
    // (the tab the group shows now, or none)
    const next = tabs.focused.current;
    groupView.show(next);
    if (next !== null) shownAgain(next, inText);
  }
  saveTabs();
  const what =
    trash === ""
      ? `${path} is not there any more (removed or renamed while this page was offline).`
      : `${path} was moved to the trash (${trash}). Its versions stay in the history: “Removed, renamed…” in the files’ menu lists removed notes.`;
  record("note", { closed: alias(path), why: trash === "" ? "gone while offline" : "removed" });
  // A removal the person made here is the answer to their command: it
  // fades. It stays when it says what they
  // did not ask for: removed from elsewhere, or typing in it kept or lost.
  const ours = trash !== "" && removingHere.some((p) => path === p || path.startsWith(`${p}/`));
  if (ours && unsent === null) status.say(what);
  else status.event(what, `removed:${path}`);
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
    // (in a tab of its own: the tab shown now is another note's)
    if (shown || groupView.shown === null) openMade(copy);
    else {
      behind.push({ path: copy, at: () => at });
      void openBehind();
    }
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
    openingNearest = true;
    location.replace(hrefOf(next));
  } else {
    window.history.replaceState(null, "", location.pathname + location.search);
    start.show();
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
  // (its name is the words it shows, so that saying what one sees finds
  // it; what it does is its tooltip, which a screen reader reads after.
  // With no note open its words are the style sheet's.)
  if (path === "") fileName.setAttribute("aria-label", "Open a note…");
  else fileName.removeAttribute("aria-label");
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
  // (the Site view follows the note shown)
  if (tab === null) siteView.detach();
  else siteView.attach(tab.view);
  updateSite();
  if (tab === null) {
    // (the tree's row goes with its file; the address is the opening's, or
    // the person's who closed every tab: `leaveEmpty`)
    showName("");
    document.title = "Panda";
    showNoteHistory();
    return;
  }
  start.hide();
  opened(tab.path);
  showName(tab.path, tab.notices.has("removed-on-disk"));
  showNoteHistory();
  document.title = `${tab.path} · Panda`;
  tree.setCurrent(tab.path);
  if (recall("last") !== tab.path) remember("last", tab.path);
  // the address names the note shown: when it names another (a rename, a
  // switch of tabs), it follows without a step of Back and without
  // opening anything
  if (placeOfHash(location.hash).path !== tab.path) window.history.replaceState(null, "", hrefOf(tab.path));
  saveTabs();
}

/** Openings asked of the core whose answer has not come. */
let opening = 0;
/** Where the note closed by an opening in the current tab was in its
 * group: the new one goes there. */
let vacancy: number | undefined;

/** Opens the file the address names, if it is not open (or, `again`, even
 * if it is: its kind changed with a rename); with no file named, the one
 * this browser had open last (none when the person closed every tab). A
 * file open in another tab: that tab shows. Otherwise it opens in the
 * temporary tab (VS Code's preview editor; DESIGN, "Tabs inside one
 * page"): in the place of the temporary tab, which is closed at once (the
 * window says nothing of a note until the new one is there, when it was
 * the one shown), or, with none, in a new temporary tab beside the
 * current one; or in a new ordinary tab beside it when one was asked for
 * (`openNew`). An ordinary tab is never replaced. Opened in a new tab,
 * the note shown stays until the new one is there. */
async function openFromHash(again = false): Promise<void> {
  const { path, fragment } = placeOfHash(location.hash);
  const nearestAfterRemoval = openingNearest;
  openingNearest = false;
  const open = current();
  // (a new tab, or a tab kept, was asked for another file: not this
  // opening's)
  if (newTabNext !== path) newTabNext = null;
  if (keepNext !== path) keepNext = null;
  // a file open in another tab (Back to it, an address typed): its tab,
  // the connection there or not
  const there = path === "" ? null : tabs.find(path);
  if (there !== null && there !== open && !again) {
    layout.closeMenu();
    newTabNext = null;
    switchTo(there, fragment);
    return;
  }
  if (conn.status !== "open") {
    // (it opens when the connection is back: `onReady`)
    if (path !== "" && path !== open?.path) {
      layout.closeMenu();
      status.raise("opening", `${path} opens when the connection to the server is back.`);
    }
    return;
  }
  if (path === "") {
    const last = closedAll ? "" : recall("last");
    if (last) location.replace(hrefOf(last));
    else {
      if (tabs.isEmpty) start.show();
      if (layout.narrow) layout.openMenu();
    }
    return;
  }
  // (a file chosen in the drawer: it closes)
  layout.closeMenu();
  if (path === open?.path && !again) {
    if (fragment && !preview.scrollTo(fragment)) preview.scrollLater(fragment);
    goToPlace(path);
    return;
  }
  // In the temporary tab: it is closed at once, its typing not yet
  // confirmed handed over (sent as kept typing: the soak's seed 303; typing
  // makes a tab ordinary, so there is none but in a race), and the new
  // note goes in its place; shown, none shows until the new one is there.
  // Opened again as another kind (a rename): the same, of whatever kind
  // the tab was (a page follows a document once).
  const inNew = newTabNext === path && !again;
  const leaving = again ? there : inNew ? null : temporaryTab();
  /** Whether the new tab is the temporary one. */
  const temporary = again ? there?.temporary === true : !inNew;
  if (leaving !== null) {
    const wasShown = leaving === groupView.shown;
    vacancy = retire(leaving, again ? "opened again as another kind" : "another opened");
    if (wasShown) tabs.focused.showNone();
    sendKeptElsewhere();
  }
  // (the answer was about the note left; states and what happened to
  // the notes stay; and the answer that the note left was removed)
  if (!nearestAfterRemoval) status.say("");
  opening++;
  /** The connection dropped meanwhile: asked for again when it is back. */
  let waits = false;
  const fetching = remoteFiles.has(path)
    ? setTimeout(() => {
        status.raise("opening", `Fetching ${path}: it is not downloaded on this device yet.`);
        showStatus();
      }, FETCH_SAY_MS)
    : undefined;
  try {
    asking(path);
    const opened = await conn.request({ t: "open", path });
    answered(path);
    clearTimeout(fetching);
    if (remoteFiles.delete(path)) {
      // (read whole: on the device now)
      status.clear("opening");
      tree.setFiles(files, [...folders], new Set(remoteFiles));
    }
    if (placeOfHash(location.hash).path !== path) {
      // another file was asked for meanwhile
      conn.request({ t: "close", path }).catch(() => {});
      return;
    }
    // (another opening of it finished first, or it opened behind
    // meanwhile: that one shows)
    const made = tabs.find(path);
    if (made !== null) {
      if (made !== groupView.shown) switchTo(made);
      return;
    }
    newTabNext = null;
    const inText = focusInText();
    // (a new tab: the one shown is hidden, what the window says of it
    // staying until the new one shows; in the current tab: in the place of
    // the one closed)
    hideShown("another tab shown");
    const place = inNew ? (reopening?.path === path ? reopening.at : undefined) : vacancy;
    vacancy = undefined;
    reopening = null;
    const kind = opened.kind ?? "markdown";
    // (the kind's layout before its editor is made in it)
    showKind(kind);
    const tab = makeTab(path, opened, editorBox);
    tabs.open(tab, place);
    closedAll = false;
    // (double-clicked meanwhile, or an ordinary tab a reload brings back:
    // kept open)
    const keep = keepNext === path;
    keepNext = null;
    if (temporary && !keep) setTemporary(tab, true);
    // (typing a page before had not sent: taken over, the tab is kept)
    adoptKept(tab);
    // (its kernel, if one is connected, comes in a `kernel` event)
    groupView.show(tab);
    // (a note opened and shown: a number asked for before is not waited for)
    numberWanted = null;
    const first = !openedOnce;
    openedOnce = true;
    const session = tab.session;
    if (focusNext === path || (first && !layout.narrow && session.view.state.doc.length === 0)) session.view.focus();
    // (a new tab: the focus in its text if the person was in the text)
    else if (inNew && inText) focusBack(session.view.contentDOM);
    goToPlace(path);
    focusNext = "";
    status.clear("opening");
    record("note", { opened: alias(path), ...(inNew ? { tab: "new" } : {}) });
    if (fragment) preview.scrollLater(fragment);
    // a CSV file opens in the table editor's grid, its main view (a file
    // too large for it stays text, saying why)
    if (kind === "csv") void tableEditor.open(session.view, true);
  } catch (e) {
    if (e instanceof ConnectionLost) {
      // the connection dropped while it was asked for: it is asked for
      // again when the connection is back (`onReady`)
      waits = true;
      status.raise("opening", `${path} opens when the connection to the server is back.`);
      showStatus();
      return;
    }
    if (placeNext?.path === path) placeNext = null;
    newTabNext = null;
    const why = e instanceof ProtocolError ? e.message : String(e);
    status.clear("opening");
    // (a fresh page's note remembered as shown, gone meanwhile: left out
    // in silence, the next remembered shown, or none)
    const gone = quietStart === path && e instanceof ProtocolError && e.code === "not-found";
    // (not listed yet, while the list arrives: it waits for it, as the
    // tabs behind do, and opens behind when it is listed)
    const waitsForList = gone && !listWhole && !fileSet.has(path);
    if (waitsForList) awaiting.unshift({ path, at: quietPlace?.at ?? (() => 0), temporary: quietPlace?.temporary === true });
    if (!gone) status.say(`${path} could not be opened: ${why}`);
    // (the address still its own: a note chosen while this one was asked
    // for keeps the address, or its answer would find another note named
    // and be dropped: the window stayed empty, seen 2026-12-02 on a link
    // followed just after the server's start)
    else if (groupView.shown === null && tabs.isEmpty && behind.length === 0 && placeOfHash(location.hash).path === path)
      window.history.replaceState(null, "", location.pathname + location.search);
    if (recall("last") === path && !waitsForList) remember("last", "");
    // (the note shown stays: the address names it again)
    const shown = groupView.shown;
    if (shown !== null) label(shown);
  } finally {
    clearTimeout(fetching);
    if (!waits && quietStart === path) quietStart = null;
    opening--;
    // (nothing shown, no other opening on its way, and none to ask for
    // again: the tab beside the place of the one closed, as a close shows)
    if (!waits && opening === 0 && groupView.shown === null && tabs.size > 0) {
      const list = tabs.focused.tabs;
      const next = tabs.focused.current ?? list[Math.min(vacancy ?? 0, list.length - 1)]!;
      vacancy = undefined;
      switchTo(next);
    }
    // (what waits to open behind, now that the answer came)
    if (opening === 0) void openBehind();
  }
  showStatus();
}

/** Takes `tab` away for good, a note opening in its place (or none): its
 * typing not yet confirmed is kept, to be sent as kept typing is (the
 * soak, seed 303: a push waiting for its answer, or a connection that
 * looks open and carries nothing); shown, the table editor and the live
 * panel close with it. Where it was in its group. */
function retire(tab: Tab, why: string): number {
  const left = tab.session.kept();
  if (tab === groupView.shown) {
    // (a close the person did not ask for is an event: it stays)
    // (a CSV file's grid is its view: it goes with the file, unsaid)
    if (tableEditor.isCsv()) tableEditor.dismiss(undefined, "another file opened");
    else tableEditor.dismiss("another note opened (what was done in the table is in its note)");
    groupView.hide();
    live.close();
  }
  record("note", { closed: alias(tab.path), why });
  const at = closeTab(tab);
  if (left !== null) kept.push({ ...left, library: libraryId, name: libraryName });
  return at;
}

/** A tab for `path`, as the core opened it (`opened`), its editor made in
 * `parent` (null: out of the page, for a tab opened behind). */
function makeTab(path: string, opened: OpenAnswer, parent: HTMLElement | null): Tab {
  const kind = opened.kind ?? "markdown";
  // (the tab, for what its text asks of the page once it is made)
  let made: Tab | null = null;
  const session = new Session(
    parent,
    conn,
    path,
    opened,
    instance,
    showStatus,
    (t, kind) => (kind === "event" ? status.event(t) : status.say(t)),
    styles,
    hidesMarkup,
    checksSpelling,
    [editorKeys(keys, app, apple, kind), indentOf(indent, kind), pasteSetting.of(pasteMarkdown)],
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
          kind === "notebook" ? [cellRunner.of((at, what) => power.runAt(at, what)), liveHooks.of(liveForEditor)] : [],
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
  made = new Tab(session);
  const tab = made;
  // (folded as it was before a reload; a rename moves them, `renameFolds`)
  tab.folds.load(foldsOf(recall("folds"), path), (keys) => remember("folds", withFolds(recall("folds"), tab.path, keys)));
  gitBaseOf(made);
  // (the person changed its note: a temporary tab is kept open)
  session.edited = () => keepTab(made);
  session.showWhitespace(showsSpaces);
  // (shown as text before a reload)
  if (textOnReload.delete(path)) session.showAsText(true);
  return made;
}

/** What this browser tab's page before had typed in `tab`'s note and not
 * sent: taken over by its editor. */
function adoptKept(tab: Tab): void {
  const k = kept.find((x) => x.library === libraryId && x.path === tab.path);
  if (k === undefined || lastHello === null) return;
  kept = kept.filter((x) => x !== k);
  keepTab(tab);
  // (lost again with the connection: sent as after any drop)
  tab.session.adopt(k, lastHello).catch(() => {});
}

/** A click on a link of the preview (the frame is never navigated), or a
 * link of the text followed (editorlinks.ts): one rule for both. A file
 * opens in the temporary tab, or (`newTab`: a link of the text, followed
 * with Shift or by its command) in a new ordinary one; a link of the
 * preview always in the temporary tab (WebKit tells the page of no key
 * held there). The tab it is followed from is kept open (VS Code's
 * default: `workbench.editor.enablePreviewFromCodeNavigation` false), so
 * that following a link never replaces the note it was in. */
function follow(link: LinkClick | EditorLink, newTab = false): void {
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
      keepTab(current());
      if (newTab) openNew(target.path, target.fragment);
      else go(target.path, target.fragment);
      break;
    case "asset":
      openTab(serverAddress("library/" + hrefOf(target.path).slice(1)).href);
      break;
    case "external":
      openTab(target.url);
      break;
    case "none":
      // (not listed yet, while the list arrives: not said to be missing)
      if (target.missing !== undefined && !listWhole) status.say(`Not followed: ${target.missing} is not listed yet, the library’s list is still arriving.`);
      else status.say(`Not followed: ${target.why}.`);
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
  setMathFont(settings?.math.font ?? "tex");
  keys = resolve([...defaults(apple), ...(settings?.keymap ?? [])], apple, app);
  indent = settings?.indent ?? DEFAULT_INDENT;
  pasteMarkdown = settings?.paste !== "plain";
  personFormatsOnSave = settings?.format_on_save;
  for (const t of tabs.all()) t.session.setKeys([editorKeys(keys, app, apple, t.kind), indentOf(indent, t.kind), pasteSetting.of(pasteMarkdown)]);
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
 * asked for last whose answer has not come (an opening, a tab resumed or
 * opened behind: one at a time), and when; and for each file, how many
 * times in a row the connection dropped within `DROP_MS` of asking for
 * it, unanswered. At `DROPS_MAX` the page stops opening that file again
 * at each reconnection, and says so; the other tabs go on. An answer
 * clears its file's count; a drop with no opening waiting, every count. */
const DROP_MS = 10_000;
const DROPS_MAX = 3;
let asked = { path: "", at: 0 };
const drops = new Map<string, number>();
function asking(path: string): void {
  asked = { path, at: Date.now() };
}
function answered(path: string): void {
  drops.delete(path);
  if (asked.path === path) asked = { path: "", at: 0 };
}
/** Whether `path` is not opened again (its opening dropped the
 * connection each time). */
function refused(path: string): boolean {
  return (drops.get(path) ?? 0) >= DROPS_MAX;
}
let wasOpen = false;
conn.onStatus((s) => {
  // (an open connection that dropped: not a reconnection that failed)
  const dropped = wasOpen && s !== "open";
  wasOpen = s === "open";
  if (!dropped) return;
  if (asked.path !== "" && Date.now() - asked.at < DROP_MS) drops.set(asked.path, (drops.get(asked.path) ?? 0) + 1);
  else drops.clear();
  asked = { path: "", at: 0 };
});
/** Says that `path` is not opened again. */
function sayRefused(path: string): void {
  record("refused", { mode: "open", why: "dropped after opening" });
  status.raise(
    path === (current()?.path ?? placeOfHash(location.hash).path) ? "opening" : `refused:${path}`,
    `${path} is not opened again: the connection to the server dropped each time just after it opened (${drops.get(path) ?? 0} times). Reload the page to try again, or open another file.`,
  );
}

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
  // (the Site view: this build's, the choice the library's; the server's
  // view itself is asked for again once the note is resumed)
  siteBuild = hello.site === true;
  siteChosen = recall("site") === "on";
  siteView.lost();
  // the tabs this browser tab had open, brought back by a reload (the
  // first `hello` only, and of the same library), or, at a fresh page, the
  // library's remembered by the core: the address's note first, as ever
  // (with none, the one shown when they were left), the others behind it,
  // one after another, in their places (DESIGN, "Tabs inside one page")
  if (!restored) {
    restored = true;
    const fresh = savedTabs === null || savedTabs.library !== libraryId;
    const saved = fresh ? rememberedTabsOf(recall("tabs"), libraryId) : savedTabs;
    if (!fresh) for (const p of savedTabs.text) textOnReload.add(p);
    let here = placeOfHash(location.hash).path;
    if (saved !== null && here === "" && saved.paths.length > 0) {
      here = saved.current !== "" ? saved.current : saved.paths[0]!;
      window.history.replaceState(null, "", hrefOf(here));
      // (gone meanwhile: left out in silence, as those behind are)
      if (fresh) quietStart = here;
    }
    if (saved !== null) {
      const rank = new Map(saved.paths.map((p, i) => [p, i]));
      const before = (p: string) => () => tabs.focused.tabs.filter((t) => (rank.get(t.path) ?? -1) < rank.get(p)!).length;
      if (quietStart !== null && rank.has(quietStart)) quietPlace = { at: before(quietStart), temporary: saved.temporary === quietStart };
      behind = saved.paths.filter((p) => p !== here).map((p) => ({ path: p, at: before(p), temporary: p === saved.temporary }));
      // (each tab of its kind again: the address's, ordinary, kept open)
      if (here !== "" && saved.paths.includes(here) && saved.temporary !== here) keepNext = here;
      // (every tab closed: the window stays empty)
      if (saved.paths.length === 0 && here === "") closedAll = true;
    }
  }
  libraryHeading.title = `The library: ${hello.library}`;
  const unknown = applySettings(hello.settings);
  opensSettings = hello["settings-file"] === true;
  // (after the settings: the switcher's key is the application's block's)
  switcher.hello(hello.library, hello.libraries === true, hello.manual === true, hello.remote === true);
  remoteConnection.hello(hello["asks-here"] === true);
  places.hello(hello.places);
  // (a read-only library, Panda's manual: the text takes no typing, and
  // the status line says so where it says Saved)
  readOnly = hello["read-only"] === true;
  setLibraryReadOnly(readOnly);
  libraryFormatsOnSave = hello["format-on-save"];
  // (the menus told again on every connection: the application may have
  // started this server anew)
  menusHosted = hello.menus === true;
  menusTold = "";
  menusChanged();
  // (a notice of the server's run before is not true of another run)
  if (hello.instance !== instance) status.clear("server");
  instance = hello.instance;
  styles = hello.styles ?? [];
  setKindNames(hello.kinds);
  // (the kernel, if any, is said again after `open`: resume, below)
  power.hello(hello.power === true);
  library.hello(hello.trust);
  plugins.hello(hello.plugins === true);
  // (the core says what git is after `hello`, if it is anything)
  git.hello();
  sync.changed();
  for (const t of tabs.all()) t.session.setGitBase(null);
  gitSeen = "";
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
  // again (DESIGN, "Security rules"); the tabs of others are
  const next = current()?.path ?? placeOfHash(location.hash).path;
  if (tabs.isEmpty && next !== "" && refused(next)) {
    sayRefused(next);
    showStatus();
    void openBehind();
    return;
  }
  if (tabs.isEmpty) {
    void openFromHash();
    // (the others a reload brings back, behind it)
    void openBehind();
  } else void resumeTabs(hello);
});

/** The connection's round of resuming the tabs (a newer one ends an
 * older), and whether one is under way. */
let resuming = 0;
let resumingNow = false;
/** After a reconnection: every open note follows its document again and
 * catches up, the current one first, then the others, one after another
 * (each `open` brings its whole rendering and styling). */
async function resumeTabs(hello: HelloAnswer): Promise<void> {
  const round = ++resuming;
  resumingNow = true;
  try {
    await resumeEach(round, hello);
  } finally {
    if (round === resuming) resumingNow = false;
  }
  // (then what waits to open behind: a reload's tabs not opened yet)
  if (round === resuming) void openBehind();
}
async function resumeEach(round: number, hello: HelloAnswer): Promise<void> {
  // (nothing shown: an opening in the current tab waited for its answer
  // when the connection dropped; it is asked for again first)
  if (groupView.shown === null) void openFromHash();
  for (const tab of tabs.all()) {
    if (round !== resuming) return;
    // (closed meanwhile)
    if (!tabs.has(tab)) continue;
    // (its opening dropped the connection each time: it stays as it is,
    // its typing kept by the page, and the others go on)
    if (refused(tab.path)) {
      sayRefused(tab.path);
      continue;
    }
    asking(tab.path);
    try {
      await tab.session.resume(hello);
      answered(tab.path);
      if (tab === groupView.shown) updateSite();
      // another note was asked for while the connection was away
      if (tab === groupView.shown && placeOfHash(location.hash).path !== tab.path) void openFromHash();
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
  "Code cannot be coloured yet: a language’s code did not arrive (the network?). Panda tries again by itself; reloading the page works too.";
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
    listFollowed();
    openNearest();
    return;
  }
  if (e.t === "listing") {
    listingCame(e);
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
  if (e.t === "plugins") {
    plugins.changed(e);
    return;
  }
  if (e.t === "git") {
    git.changed(e);
    commit.changed();
    sync.changed();
    for (const t of tabs.all()) gitBaseOf(t);
    // (a commit made or another checked out: the History's commits too)
    const seen = `${e.state} ${e.head?.commit ?? ""}`;
    if (seen !== gitSeen) {
      gitSeen = seen;
      showNoteHistory(false);
    }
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
      renameFolds(e.path, e.to);
      // (a tab not shown takes its new name; the bar, the address and the
      // last note are the current tab's)
      if (!shown) {
        session.rename(e.to);
        record("note", { renamed: alias(e.path), to: alias(e.to) });
        if (e.kind !== undefined && e.kind !== tab.kind) {
          // a name of another kind: opened again as that kind, behind the
          // tab shown, in its place, its typing not yet confirmed carried
          // over (taken over by the new tab, as at a reload)
          const at = retire(tab, "opened again as another kind");
          behind.unshift({ path: e.to, at: () => at, temporary: tab.temporary });
          void openBehind();
        }
        saveTabs();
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
        `${e.path} changed on disk while you were editing it, and some lines changed on both sides: your text is kept here, and the file’s text is kept whole in ${keptIn(e.copy, e.folder)}.`,
      );
      break;
    case "updates":
      session.receive(e.version, e.updates);
      break;
    case "rendered": {
      const r = tab.renderings.take(e);
      // a patch of a rendering this page does not have: the whole, then
      if (r === null) void conn.request({ t: "render", path: e.path }).catch(() => {});
      // (kept by the tab while the Site view is in the preview's place:
      // the preview is filled from it when it shows again)
      else if (shown && siteView.showing === null) filtering.show(tab, r, e);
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
        if (shown) filtering.clear();
      }
      groupView.notice(tab, "unshown", e.styling || e.preview ? e.message : "");
      break;
    case "site-page":
      siteView.event(e);
      break;
    case "site-built":
      siteView.built(e);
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
// Escape with nothing else to close dismisses the newest notice that stays
// and has a × (a tab's notice told elsewhere too), so that none needs the
// mouse: heard last, on the window, so that what Escape closes first
// has taken it (the text's find panel and its cursors, editor.escape; a
// dialog, a menu, a drawer, the table editor, the live panel, a field's
// own), each of which prevents its default.
window.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || e.defaultPrevented || e.isComposing || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
  if (document.querySelector("dialog[open]") !== null || menuOpen()) return;
  if (status.dismissNewest()) e.preventDefault();
});
// What the macOS application asks (appevent.ts): File > New Tab and Close
// Tab as their keys would, and a note asked for from outside the page in
// a new tab, the cursor in it (New Note's draft is typed in at once).
// A command of the menus (menus.json) runs as from the command list, and
// says why when it cannot act; it is taken (not left to the application)
// whenever the page has it, but for Undo and Redo in a field, which are
// the web view's own there (`undoIsTheFields`). New Tab, Close Tab and the tab keys are their
// keys' (left when they do nothing: Close Tab with no tab open, the
// window closes; Ctrl-Tab with one file tab, the next library shows).
listenToApp(window, {
  command: (name) => {
    if (KEY_COMMANDS.has(name)) return runCommandNamed(name, () => app[name]?.() ?? false);
    // Edit > Undo and Redo where the key is the web view's (a field):
    // left, and the application gives it to the web view's own list
    if ((name === "edit.undo" || name === "edit.redo") && undoIsTheFields()) return false;
    if (!(name in app) && !(name in ALL_EDITOR_COMMANDS)) return false;
    runCommand(name);
    return true;
  },
  open: (path) => openMade(path),
});
fileName.addEventListener("click", () => quickOpen.show("names"));
// the open note chosen again in the drawer: no address changes, but the
// drawer closes as for any note chosen; a note open in another tab: that
// tab shows, without a step of Back (a switch). (A double click on a file
// keeps its tab open: tree.ts, `keepPath`.)
element("tree").addEventListener("click", (e) => {
  const a = (e.target as Element).closest<HTMLAnchorElement>("a.row");
  if (a === null || e.defaultPrevented) return;
  if (a.hash === location.hash) layout.closeMenu();
  const open = tabs.find(placeOfHash(a.hash).path);
  if (open !== null && open !== current()) {
    e.preventDefault();
    switchTo(open);
  }
});
