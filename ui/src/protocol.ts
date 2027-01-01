// Protocol 0 (DESIGN.md, "The interface between ui/ and the core"), as
// TypeScript. panda-core's `protocol.rs` is the other half; keep the two
// alike.

import type { GroundSetting, LookSettings } from "./look";
import type { GitView, HostKey } from "./git";

/** CodeMirror's `ChangeSet.toJSON()`. */
export type ChangesJSON = unknown;

export interface UpdateJSON {
  client: string;
  changes: ChangesJSON;
}

/** A document's kind (DESIGN, "Kinds, and files of text"): the core's,
 * by the file's name. Absent from an older core: Markdown. A notebook
 * (`.ipynb`, since 2026-11-27: DESIGN, "Notebooks in the editor") is its
 * text, Jupytext's Markdown. */
export type Kind = "markdown" | "text" | "taskpaper" | "notebook" | "csv";

/** What is shown under a notebook's code cell (`styled`'s `cells`): the
 * cell's place in the notebook, its execution count, its outputs by their
 * hashes (`outputs` gives each). */
export interface CellShown {
  n: number;
  count?: number;
  outputs?: string[];
  /** Power mode (added 2026-11-29): the connected kernel is running the
   * cell, or will. */
  run?: "running" | "queued";
}

/** A notebook's kernel's state (power mode, added 2026-11-29: DESIGN,
 * "Power mode: a Jupyter server"); `disconnected` is said once, and the
 * notebook then has no kernel. */
export type KernelState = "connecting" | "starting" | "idle" | "busy" | "restarting" | "dead" | "disconnected";

/** A notebook's kernel: its state, its name and the name it gives
 * itself, the server's address as typed (never the token), how many cells
 * it runs and has queued. */
export interface KernelInfo {
  state: KernelState;
  name: string;
  display: string;
  address: string;
  running?: number;
  queued?: number;
}

/** A kernel a Jupyter server offers. */
export interface KernelChoice {
  name: string;
  display: string;
  language?: string;
}

/** The answer to `kernel-connect`: the kernel started, or, when the
 * notebook's own is not on the server (or the server has no default),
 * the choice (`wanted`: the notebook's). */
export interface ConnectAnswer {
  kernel?: KernelInfo;
  kernels?: KernelChoice[];
  default?: string;
  wanted?: string;
}

/** One output of a code cell, as the page shows it (never run): its
 * kind (`stream`, `error`, `result`, `display`, `other`), a stream's or
 * an unknown type's name, an error's name and value, its place among the
 * cell's outputs, and its representations. */
export interface ShownOutput {
  hash: string;
  kind: string;
  name?: string;
  ename?: string;
  evalue?: string;
  index: number;
  items: ShownItem[];
  /** It brings its own scripts: its cell can be opened live, in a
   * trusted library only (live.ts). */
  scripts?: boolean;
}

/** One representation: `text` (cut for the editor: `more` when the whole
 * is longer), `image` (by its address), `figure` (a plotly figure: its
 * JSON by its address, drawn here: figures.ts), `html` (the preview's
 * only), `large` (too large to show), `none` (a type Panda does not
 * show). */
export interface ShownItem {
  mime: string;
  how: "text" | "image" | "figure" | "html" | "large" | "none";
  text?: string;
  more?: boolean;
  size?: number;
  /** A figure's picture's size, in pixels. */
  width?: number;
  height?: number;
}

export interface FileEntry {
  path: string;
  size: number;
  modified: number;
  kind?: Kind;
  /** Its content is not on this device yet (iCloud Drive has not
   * downloaded it): opening it waits while it is fetched. Only where the
   * application says so. */
  remote?: boolean;
}

/** The names of a kind (`hello`'s `kinds`): extensions and whole names,
 * in lower case. */
export interface KindNames {
  kind: Kind;
  extensions: string[];
  names?: string[];
}

export type Request =
  | { t: "hello"; protocol: 0; client: string }
  | { t: "list" }
  | { t: "open"; path: string }
  | { t: "push"; path: string; version: number; updates: UpdateJSON[] }
  | { t: "pull"; path: string; version: number }
  | { t: "close"; path: string }
  /** The whole rendering again, as a `rendered` event: for a page that got
   * a patch of a rendering it does not have. `fresh`: made again, with the
   * files it includes read again, and sent as after a key. */
  | { t: "render"; path: string; fresh?: boolean }
  /** All the tokens of the text's styling again, as a `styled` event: for a
   * page that got a patch of tokens it does not have. */
  | { t: "style"; path: string }
  | { t: "versions"; path: string }
  | { t: "fetch"; path: string; n: number }
  /** Git (added 2026-12-03; DESIGN, "Git in Panda", "Reading a repository"):
   * the note's text in the last commit; its commits, a page at a time;
   * its text in a commit and that commit's parent. */
  | { t: "git-base"; path: string }
  | { t: "git-log"; path: string; from?: GitCursor }
  | { t: "git-show"; path: string; commit: string }
  /** Added 2026-12-04 (DESIGN, "Git in Panda", "Commit
   * and discard"): what Commit… shows; a commit of `paths` (those listed and
   * still changed); a note's changes discarded. The last two only where
   * the server may write to the repository (`--git`, or an application's). */
  | { t: "git-changes" }
  | { t: "git-commit"; message: string; paths: string[] }
  | { t: "git-discard"; path: string }
  /** Sync now (sync.ts): no fields; only where the server syncs
   * (`--git`). */
  | { t: "git-sync" }
  /** Every sync asked and not ended stopped by the person (its own
   * answer says so). */
  | { t: "git-sync-stop" }
  /** A notice of the conflict rule dismissed, by the copy's path or the
   * note's. */
  | { t: "git-sync-dismiss"; path: string }
  /** Added 2026-12-08 (DESIGN, "Panda's own SSH"): Panda's
   * own SSH key's place, the host the last sync met for the first time,
   * that host trusted (by the fingerprint shown), a known host forgotten.
   * Only where the server syncs with Panda's own SSH (the applications). */
  | { t: "git-key" }
  | { t: "git-host" }
  | { t: "git-host-trust"; host: string; port: number; fingerprint: string }
  | { t: "git-host-forget"; name: string }
  | { t: "restore"; path: string; n: number }
  | { t: "merge"; path: string; base: string; text: string }
  /** A file where nothing is (`.md` added, a note, when its name has no
   * extension that says a kind; its folders made). */
  | { t: "create"; path: string; text?: string }
  | { t: "create-folder"; path: string }
  /** A copy of the file beside it (`a copy.md`), as it is on disk. */
  | { t: "duplicate"; path: string }
  /** A file or a folder renamed or moved (a note keeps a Markdown
   * extension, a file of text its own unless the name says a kind). `links`: what becomes of the links to what moves (and the
   * relative links of the notes it moves): left (`keep`, as when not
   * given), changed, or, with `ask`, the rename made only when no link
   * would change, and otherwise the notes that would change listed. */
  | { t: "rename"; from: string; to: string; links?: "ask" | "change" | "keep" }
  /** The renames that changed links and are not undone, newest first. */
  | { t: "renames" }
  /** Undoes one: its item back at its old path, the notes' text there
   * back (the lines changed since keep their newer text). */
  | { t: "undo-rename"; n: number }
  /** A note or a folder moved to the library's trash. */
  | { t: "remove"; path: string }
  /** The notes removed, newest first. */
  | { t: "removals" }
  /** The lines of the notes that hold `query` (one phrase, case ignored). */
  | { t: "search"; query: string; fetch?: boolean }
  /** An operation on the table at `at` of the text at `version` (added
   * 2026-11-27): the edit it makes, for the page to apply as its own;
   * `bad-version` at another version, `table` (in words) when it cannot
   * be done. The table editor's (2026-11-28) names the cell, keeps a pipe
   * table one where it fits (`keep-pipe`) and has the table read after the
   * edit (`read-after`). */
  | ({ t: "table"; path: string; version: number; at: number; op: TableOp } & TableFlags)
  /** An outliner's operation on a TaskPaper document's text at `version`
   * (added 2026-11-27; outline.ts): the edits it makes, for the page to
   * apply as its own, as `table`; `taskpaper` (in words) when it cannot be
   * done. `at` is the selection (anchor, head); `today` the person's
   * date, `YYYY-MM-DD`. */
  | { t: "taskpaper"; path: string; version: number; op: OutlineOp; at: [number, number]; today?: string }
  /** Format Document on a document's text at `version` (added
   * 2026-12-12; DESIGN, "Formatting"): the edits that format it, for the
   * page to apply as one transaction of its own; `format` (in words,
   * naming the line) when the result would read differently,
   * `format-refused` (in words) when the file cannot be formatted. */
  | { t: "format"; path: string; version: number }
  /** The lines a filter by a TaskPaper 3 query shows of the text at
   * `version` (added 2026-11-27): `query` (in words, with its place) when
   * it cannot be read or costs too much. `now` is `YYYY-MM-DDTHH:MM`, the
   * person's clock; `keep` lines (from 1) shown whatever the query, with
   * their ancestors (lines typed in while filtered). */
  | { t: "taskpaper-query"; path: string; version: number; query: string; now: string; keep?: number[] }
  /** One value of what the page remembers, kept by the core (added
   * 2026-11-28; memory.ts): only the keys and values the core allows
   * (`bad-request` otherwise). */
  | { t: "remember"; key: string; value: string }
  /** The text's size or light and dark, written in the person's settings
   * file (added 2026-12-23): every page is told (`settings`). */
  | { t: "look"; look: "larger" | "smaller" | { ground: GroundSetting } }
  /** The settings file, opened by the application (added 2026-12-23):
   * offered when `hello` says `settings-file`. */
  | { t: "settings-file" }
  /** Trusts this library on this device, or restricts it again (added
   * 2026-11-28; trust.ts): kept by the core in the data folder; every page
   * of the library hears `trust`. */
  | { t: "trust"; trusted: boolean }
  /** The library's plugins (added 2026-12-26; plugins.ts), where `hello`
   * says `plugins`: those it has, those there are to add, and what the
   * person does with them. */
  | { t: "plugins" }
  | { t: "plugins-offered" }
  | { t: "plugin-add"; name: string }
  | { t: "plugin-remove"; name: string }
  | { t: "plugins-update" }
  | { t: "plugin-allow"; sha256: string; allowed: boolean }
  /** Power mode (added 2026-11-29): the open notebook connected to a
   * Jupyter server, a kernel started there (`kernel`: by name; without
   * it, the notebook's own or the server's default). The token is sent
   * here and nowhere else, never kept by the page. */
  | { t: "kernel-connect"; path: string; address: string; token: string; kernel?: string }
  /** The code cell holding `at` (UTF-16, in the text at `version`), or
   * every code cell (`all`), queued to run. */
  | { t: "kernel-run"; path: string; version: number; at: number; from?: RunFrom }
  | { t: "kernel-run"; path: string; version: number; all: true }
  | { t: "kernel-interrupt"; path: string }
  | { t: "kernel-restart"; path: string }
  /** The core lets go of the kernel (it keeps running on the server). */
  | { t: "kernel-disconnect"; path: string }
  /** The kernel stopped on the server, then let go of. */
  | { t: "kernel-shutdown"; path: string }
  /** The library switcher (added 2026-12-01; switcher.ts): the person's
   * libraries as the application around the server lists them, each by a
   * token made for this run; a switch, the folder picker (at a library
   * that could not be reached: "Pick it again…"), a library forgotten.
   * `no-libraries` from a server with no application around it. */
  | { t: "libraries" }
  | { t: "switch"; library: string }
  | { t: "open-folder"; library?: string; remote?: boolean }
  | { t: "forget"; library: string }
  /** Panda's manual, shown by the application (added 2026-12-02; DESIGN,
   * "The manual"): offered when `hello` says `manual`. */
  | { t: "manual" }
  /** The note or the folder `path` shown in the file manager, and its path
   * copied (added 2026-12-25; places.ts): the application does both,
   * where `places` names its file manager. */
  | { t: "reveal"; path: string }
  | { t: "copy-path"; path: string; relative?: boolean }
  /** What the menus say now (added 2026-12-02; DESIGN, "Menus that say
   * their state"; menustate.ts): the menu bar's commands that cannot act
   * and its switches that are on, sent when it changes, where `hello` says
   * `menus`. */
  | { t: "menus"; off: string[]; on: string[] }
  /** The Site view of an open note (added 2026-12-10; DESIGN, "The Site
   * view"): its pages come as `site-page` events until `on` is false,
   * another note's view starts, or the note is closed. A notebook's (since
   * 2026-12-25) come after the site's builds, never for typing. */
  | { t: "site"; path: string; on?: boolean }
  /** Where a link of the Site view's page leads: `url` from the view's
   * `frame`; the answer names the note, or "". */
  | { t: "site-link"; url: string };

/** A library of the switcher's list (`libraries`): never its address or
 * path, only what the person reads and the token it is asked by. */
export interface LibraryRow {
  token: string;
  name: string;
  /** Where it is, in the application's words; absent when it does not say. */
  place?: string;
  /** A folder, Panda's own folder (the Mac's Drafts), a file opened alone,
   * a folder of another computer. */
  kind: "folder" | "panda" | "file" | "remote";
  /** The library this page shows. */
  current?: boolean;
  /** A window of the application shows it. */
  open?: boolean;
  /** It may be forgotten. */
  forget?: boolean;
}

/** An outliner's operation (the core's `outline.rs`). */
export type OutlineOp = "done" | "cancelled" | "note" | "sort-due" | "archive" | "format" | "indent" | "outdent" | "up" | "down" | "markdown";

/** Its answer: edits of the text asked about (in its order, apart), the
 * selection after them when they do not carry it (an item moved), or the
 * text as Markdown. */
/** `format`'s answer: the version the edits were worked out on, the edits
 * (in the text's order, apart; none when formatted already), and a
 * sentence when there is one to say (the profile reads the note otherwise
 * than the library does). */
export interface FormatAnswer {
  version: number;
  edits: { from: number; to: number; insert: string }[];
  notice?: string;
}

export interface OutlineAnswer {
  edits: { from: number; to: number; insert: string }[];
  selection?: [number, number];
  markdown?: string;
}

/** The lines a filter shows (from 1): the matches, and their ancestors
 * shown for context. */
export interface QueryAnswer {
  matches: number[];
  context: number[];
}

/** What the table editor asks besides an operation (the core's
 * `table::Request`). */
export interface TableFlags {
  cell?: [number, number];
  "keep-pipe"?: boolean;
  "read-after"?: boolean;
  /** A CSV file's grid: the part of the table the answer is to hold. */
  window?: TableWindowAsk;
}

/** Which cells a `kernel-run` takes, of the cell at `at`. */
export type RunFrom = "above" | "below" | "here";

/** An operation on a table (the core's `table.rs`). */
export type TableOp =
  | { do: "read" }
  | { do: "replace"; from: number; to: number; text: string; cursor?: number }
  | { do: "next" }
  | { do: "previous" }
  | { do: "realign" }
  | { do: "insert-row"; below: boolean }
  | { do: "delete-row" }
  | { do: "delete-rows"; rows: number }
  | { do: "move-row"; down: boolean }
  | { do: "insert-column"; right: boolean }
  | { do: "delete-column" }
  | { do: "move-column"; right: boolean }
  | { do: "align"; align: "default" | "left" | "center" | "right" }
  | { do: "to-grid" }
  | { do: "set-text"; text: string }
  | { do: "paste"; cells: string[][] }
  | { do: "merge"; rows: number; cols: number }
  | { do: "split" }
  | { do: "new" }
  | { do: "part"; part: "head" | "body" | "foot" }
  | { do: "caption"; text: string };

/** A table as cells (`read`, or `read-after`). */
export interface TableModel {
  kind: "grid" | "pipe" | "csv";
  columns: { align: "default" | "left" | "center" | "right"; width: number }[];
  parts: { kind: "head" | "body" | "foot"; rows: number }[];
  rows: number;
  cells: { row: number; col: number; rows: number; cols: number; text: string }[];
  from: number;
  to: number;
  caption?: { text: string; before: boolean };
  /** A CSV file's (DESIGN, "A windowed grid"): the cells are the head
   * row's and those of the body rows `rows[0]..rows[1]`, in the columns
   * `columns[0]..columns[1]`; `before` is the lines of the body rows
   * before `rows[0]`, `lines` of all of them; a column's `width` is its
   * widest line's characters (at most 40). The core answers a note's table
   * whole: the page gives a large one its window (grid.ts's `hold`). */
  window?: TableWindow;
}

/** The part of a CSV file's table an answer holds (`TableModel`). */
export interface TableWindow {
  rows: [number, number];
  columns: [number, number];
  before: number;
  lines: number;
  /** The lines of each of its body rows. */
  heights: number[];
}

/** The part of a CSV file's table a request asks for: `rows` rows from
 * the row `row`, or from the body's row that holds the body's line `line`
 * (from 0), or around the answer's cell; the columns `columns[0]` to
 * `columns[1]`. The core moves it to hold the answer's cell and makes it
 * smaller to hold at most 20,000 cells. */
export interface TableWindowAsk {
  row?: number;
  line?: number;
  rows: number;
  columns: [number, number];
}

/** A table operation's answer: the edit (one range of the text at the
 * version asked, and what replaces it) and the cursor after it (in the
 * text after the edit; with no edit, in the text as it is), the cell it
 * is in; or the table as cells (`read`). */
export interface TableAnswer {
  edit?: { from: number; to: number; insert: string };
  cursor: [number, number] | null;
  cell?: [number, number];
  table?: TableModel;
  /** A pipe table written as a grid table (`keep-pipe`): what it could
   * not hold, in words. */
  "became-grid"?: string;
  /** Then the cells whose text may read otherwise in a grid table. */
  misfits?: [number, number][];
  /** With the table: where the lines of the answer's cell are in the text
   * (after the edit), when its text is exactly theirs. */
  "cell-lines"?: [number, number][];
}

/** A style of the text: its name (the class `ps-` and the name, in the
 * style sheet), and what it is shown on: each line its span has a part of,
 * the span's characters, or its characters as syntax that is not content
 * (a marker). */
export interface Style {
  name: string;
  shape: "line" | "text" | "marker";
}

export interface HelloAnswer {
  protocol: 0;
  library: string;
  /** The library's identifier: another one at a reconnection means that
   * this address now serves another folder (connection.ts). */
  "library-id"?: string;
  /** The history database's identifier: versions mean something only
   * within one. */
  instance: string;
  /** What the person should know about the library or its history. */
  notes?: string[];
  /** What the person's settings file holds that was not used. */
  "settings-notes"?: string[];
  /** The styles that `styled` events' tokens number. */
  styles?: Style[];
  /** The person's settings (their settings file, read by the core). */
  settings?: Settings;
  /** What the page remembers on this device and for this library (added
   * 2026-11-28; memory.ts); not there when the server keeps none. */
  memory?: Record<string, string>;
  /** The names of each kind of document (added 2026-11-27). */
  kinds?: KindNames[];
  /** This build can run a notebook's cells through a Jupyter server
   * (added 2026-11-29); absent, the page offers none of it. */
  power?: boolean;
  /** Whether this library is trusted on this device (added 2026-11-28;
   * trust.ts); absent, it is not. */
  trust?: Trust;
  /** The library's plugins can be shown and changed (added 2026-12-26). */
  plugins?: boolean;
  /** An application around the server switches libraries (added
   * 2026-12-01; switcher.ts); absent, the page shows the name only. */
  libraries?: boolean;
  /** It opens folders of other computers too (`open-folder`'s `remote`). */
  remote?: boolean;
  /** This library is another computer's, and the page shows what its lost
   * connection asks (added 2026-12-26; remote.ts). */
  "asks-here"?: boolean;
  /** The application opens Panda's manual (added 2026-12-02): the page
   * offers its command. */
  manual?: boolean;
  /** The application opens the settings file (added 2026-12-23). */
  "settings-file"?: boolean;
  /** What can be done with a file's place on the computer (added
   * 2026-12-25; places.ts); absent, nothing. */
  places?: Places;
  /** The application has menus that say the page's state (added
   * 2026-12-02): the page tells it (`menus`) when it changes. */
  menus?: boolean;
  /** Nothing in this library can be changed (added 2026-12-02; DESIGN,
   * "The manual"): the server refuses every write (`read-only`), and the
   * text takes no typing. */
  "read-only"?: boolean;
  /** This build has the Site view (added 2026-12-10; siteview.ts): a
   * note or a notebook in a para site (`open`'s `site`) can be shown as
   * para builds it.
   * Absent, it has none. */
  site?: boolean;
  /** The library's own `format_on_save` (added 2026-12-12), over the
   * person's; absent when the library does not say. */
  "format-on-save"?: "on" | "off";
}

/** What can be done with a file's place on the computer (DESIGN, "A file's
 * place on the computer"): `file-manager`, the one the application shows a
 * file in (it copies paths too); absent, a browser's page. `separator`: what
 * is between the names of a path on the library's computer. */
export interface Places {
  "file-manager"?: FileManager;
  separator: string;
}

/** macOS's, Windows', a Linux desktop's. */
export type FileManager = "finder" | "explorer" | "other";

/** Whether the library is trusted on this device (DESIGN, "Trusting a
 * library"). `fixed`: why the person cannot change it here (a file opened
 * alone, Drafts, a library started trusted). */
export interface Trust {
  trusted: boolean;
  fixed?: string;
}

/** A library's plugins (plugins.ts), in the order they run in; `note`: why
 * none does; `fixed`: why Panda does not change them. */
export interface Plugins {
  plugins: Plugin[];
  note?: string;
  fixed?: string;
}
export interface Plugin {
  name: string;
  version: string;
  /** Its package's digest, which is what is allowed. */
  sha256: string;
  /** The address it is fetched from. */
  from: string;
  state: "on" | "not-allowed" | "missing" | "unusable";
  /** Why it cannot run (`unusable`). */
  why?: string;
  summary?: string;
  home?: string;
  licence?: string;
}
export interface PluginOffer {
  name: string;
  version: string;
  summary?: string;
}

/** The person's settings (DESIGN, "The person's settings file"): the
 * file they come from ("" when there is none), the look's values, and
 * their keys (the blocks of the `keymap.json` beside that file: DESIGN,
 * "Commands and keys"). */
export interface Settings extends LookSettings {
  file: string;
  /** A level of indentation (added 2026-12-04):
   * a number of spaces, or "tab". */
  indent?: number | "tab";
  /** What a paste of formatted text writes in a note (added 2026-12-04):
   * Markdown, or its plain text. */
  paste?: "markdown" | "plain";
  /** Whether Save formats the note (added 2026-12-12; DESIGN,
   * "Formatting"): off by default. */
  format_on_save?: "on" | "off";
  keymap?: KeyBlock[];
}
/** A block of a keymap: keystrokes to commands' names (null: to nothing),
 * in the text (`context: "editor"`) or anywhere. */
export interface KeyBlock {
  context?: string;
  bindings: Record<string, string | null>;
}
export interface ListAnswer {
  files: FileEntry[];
  /** Every folder, an empty one too. */
  folders: string[];
  /** The listing is still under way (added 2026-12-02): `files` and
   * `folders` are what is listed so far, the rest comes in `listing`
   * events, the last `whole`. */
  arriving?: boolean;
}
export interface OpenAnswer {
  path: string;
  version: number;
  text: string;
  /** Added 2026-11-27; absent from an older core: Markdown. */
  kind?: Kind;
  /** The para site the note is in (added 2026-12-10, where `hello` says
   * `site`): its folder in the library ("": the library's root); absent,
   * none. */
  site?: string;
  /** Why Format Document cannot act on it (added 2026-12-12): no
   * formatter for its kind, or a `.panblack.yaml` it cannot honour, in
   * words; absent: it can. */
  "format-refused"?: string;
}
export interface PushAnswer {
  accepted: boolean;
}
export interface PullAnswer {
  version: number;
  updates: UpdateJSON[];
}

/** A file of Commit…'s list: its name in the library and git's letter
 * (`D`: removed). */
export interface GitChange {
  path: string;
  mark: "M" | "A" | "U" | "T" | "!" | "D";
  /** A link: Panda commits and discards none. */
  link?: boolean;
  /** Its changes are git's to discard (a file Panda does not open, a
   * link, staged or conflicted). */
  no_discard?: boolean;
}

/** What Commit… shows (`git-changes`). */
export interface GitChanges {
  files: GitChange[];
  /** More changed than are listed (the core's bound). */
  too_many?: boolean;
  /** The branch a commit goes on. */
  branch?: string;
  /** "Name <email>", as git reads them, or the person's settings' where
   * git names no one; absent: none. */
  author?: string;
  /** `author` is from the person's settings file (`git`), git naming no one. */
  from_settings?: boolean;
  /** Why nothing can be committed or discarded now, in words. */
  refused?: string;
}

/** A commit made (`git-commit`). */
export interface GitCommitted {
  id: string;
  count: number;
  branch: string;
}

/** A note kept beside another by the conflict rule (sync.ts). */
export interface SyncCopy {
  /** The note as it came: it keeps its name. */
  path: string;
  /** This device's text, beside it. */
  copy: string;
  /** The merge commit that holds both (Compare reads them from it);
   * empty for a copy of the person's text saved while the sync wrote
   * (in no commit: no Compare). */
  commit: string;
}

/** A note removed on one side and changed on the other: kept, changed. */
export interface SyncKept {
  path: string;
  removed_here: boolean;
}

/** What a sync did (`git-sync`). */
export interface GitSynced {
  brought: number;
  written: string[];
  sent: number;
  copies: SyncCopy[];
  kept: SyncKept[];
  resumed?: boolean;
  counts: { ahead: number; behind: number };
}

/** Panda's own SSH key, its public half (`git-key`). */
export interface GitKey {
  /** OpenSSH's one line: `ssh-ed25519 AAAA… Panda`. */
  public: string;
  fingerprint: string;
  /** Where the private half is kept, in words. */
  place: string;
  /** The line for `authorized_keys` on a computer of the person's own. */
  authorized: string;
  hosts: KnownHost[];
}

/** A host Panda's own SSH knows. */
export interface KnownHost {
  /** `host`, or `[host]:port`. */
  name: string;
  kind: string;
  fingerprint: string;
  /** GitHub's, built into Panda: not forgotten. */
  built_in?: boolean;
}

/** A commit that changed a note (`git-log`). */
export interface CommitInfo {
  id: string;
  /** Its author's time, in milliseconds since 1970. */
  time: number;
  author: string;
  summary: string;
  /** The note's name at that commit. */
  path: string;
}
/** Where a note's commits go on. */
export interface GitCursor {
  after: string;
  path: string;
}

/** A version of a file in the history. */
export interface VersionInfo {
  n: number;
  /** The file's path at that version (another before a rename). */
  path: string;
  /** Milliseconds since 1970. */
  time: number;
  origin: "opened" | "saved" | "disk" | "merged" | "restored" | "removed" | "renamed";
  size: number;
}
export interface VersionsAnswer {
  versions: VersionInfo[];
}
export interface FetchAnswer {
  n: number;
  text: string;
}
export interface MergeAnswer {
  clean: boolean;
  /** The second file that keeps the text whole, when it did not merge. */
  copy: string | null;
  /** For a file opened alone: the folder `copy` is in (the application's
   * Drafts); `copy` is then a name there, not a path of this library. */
  folder?: string;
}

/** The answer to `create`, `create-folder`, `duplicate`, `rename` and `undo-rename`:
 * the path made. */
export interface MadeAnswer {
  path: string;
  /** `rename` with `links: "ask"` when links would change: nothing was
   * renamed (`path` is where it would go); the notes whose links would
   * change. */
  links?: LinkCount[];
  /** A rename that changed links, or an undo: what it did. */
  changed?: LinksChanged;
}
export interface LinkCount {
  path: string;
  links: number;
}
export interface LinksChanged {
  notes: number;
  links: number;
  /** The rename's number, to undo it (not there for an undo). */
  n?: number;
  /** An undo: the notes whose lines around a link changed since, which
   * kept their newer text. */
  kept?: number;
  /** Notes that could not be changed (gone, not UTF-8, too large). */
  skipped?: number;
}
/** A rename that changed links and is not undone. */
export interface RenameInfo {
  n: number;
  from: string;
  to: string;
  time: number;
  notes: number;
  links: number;
}
/** Where a removal put the note or folder (a path of the library). */
export interface TrashedAnswer {
  trash: string;
}
export interface Removal {
  path: string;
  /** The removal's version: its text is the note's when removed. */
  n: number;
  time: number;
  size: number;
}
export interface RemovalsAnswer {
  removals: Removal[];
}
/** A line `search` found. Places are UTF-16 code units (a string's
 * indices). */
export interface SearchHit {
  path: string;
  /** From 1. */
  line: number;
  /** Where the match begins in its line. */
  col: number;
  /** The line around the match (`…` where it was cut). */
  text: string;
  /** Where the match is in `text`. */
  at: number;
  len: number;
}
export interface SearchAnswer {
  hits: SearchHit[];
  /** More lines were found than those given. */
  more: boolean;
  /** Files not searched: not UTF-8, or too large. */
  skipped?: number;
  /** Notes not searched because their content is not on this device
   * (`fetch` not asked). */
  remote?: number;
}

/** The answer to each request. */
export interface Answers {
  hello: HelloAnswer;
  list: ListAnswer;
  open: OpenAnswer;
  push: PushAnswer;
  pull: PullAnswer;
  close: Record<string, never>;
  render: Record<string, never>;
  style: Record<string, never>;
  versions: VersionsAnswer;
  fetch: FetchAnswer;
  /** `git-commit`: the last commit's 8 digits ("" with none yet); `text`
   * absent: the note is not in it. */
  "git-base": { "git-commit": string; text?: string };
  "git-log": { commits: CommitInfo[]; next?: GitCursor };
  /** `text`, `before`: absent where the note is not. */
  "git-show": { "git-shown": true; text?: string; before?: string };
  "git-changes": { "git-changes": GitChanges };
  "git-commit": { "git-committed": GitCommitted };
  "git-discard": Record<string, never>;
  "git-sync": { "git-synced": GitSynced };
  "git-sync-stop": Record<string, never>;
  "git-sync-dismiss": Record<string, never>;
  "git-key": { "git-key": GitKey };
  "git-host": { "git-host": { host?: HostKey } };
  "git-host-trust": Record<string, never>;
  "git-host-forget": Record<string, never>;
  restore: Record<string, never>;
  merge: MergeAnswer;
  create: MadeAnswer;
  "create-folder": MadeAnswer;
  duplicate: MadeAnswer;
  rename: MadeAnswer;
  renames: { renames: RenameInfo[] };
  "undo-rename": MadeAnswer;
  remove: TrashedAnswer;
  removals: RemovalsAnswer;
  search: SearchAnswer;
  table: TableAnswer;
  taskpaper: OutlineAnswer;
  format: FormatAnswer;
  "taskpaper-query": QueryAnswer;
  remember: Record<string, never>;
  look: Record<string, never>;
  "settings-file": Record<string, never>;
  trust: Record<string, never>;
  plugins: Plugins;
  "plugins-offered": { offered: PluginOffer[] };
  "plugin-add": Plugins;
  "plugin-remove": Plugins;
  "plugins-update": Plugins;
  "plugin-allow": Plugins;
  "kernel-connect": ConnectAnswer;
  "kernel-run": { queued: number };
  "kernel-interrupt": Record<string, never>;
  "kernel-restart": Record<string, never>;
  "kernel-disconnect": Record<string, never>;
  "kernel-shutdown": Record<string, never>;
  libraries: { libraries: LibraryRow[] };
  switch: Record<string, never>;
  "open-folder": Record<string, never>;
  forget: { libraries: LibraryRow[] };
  manual: Record<string, never>;
  reveal: Record<string, never>;
  "copy-path": Record<string, never>;
  menus: Record<string, never>;
  /** `site`: the site's folder ("" its root); with `on` false, nothing. */
  site: { site?: string };
  "site-link": { note: string; page?: boolean; building?: boolean };
}

export type LineEnding = "lf" | "crlf" | "cr";

export type ServerEvent =
  | { t: "updates"; path: string; version: number; updates: UpdateJSON[] }
  /** `blocks`: for each piece of `html`, its length (UTF-16 code units),
   * how far its first line is past the piece before's last, and its lines
   * after the first; `0, 0` for none (DESIGN, protocol 0; blocks.ts). */
  | {
      t: "rendered";
      path: string;
      version: number;
      html: string;
      blocks?: number[];
      /** Where the blocks inside each piece begin (added 2026-12-04):
       * for each piece a count, then one number a block, `gap << 3 |
       * kind`; absent when none has one (rendering.ts, blocks.ts). */
      inner?: number[];
      /** With `keep`, a patch of the `rendered` of version `base`: `keep[0]`
       * of its pieces, then `html` and `blocks` (the pieces between), then
       * its last `keep[1]` pieces, the first of those at the distance `gap`
       * (rendering.ts). Without `keep`, the whole rendering. */
      base?: number;
      keep?: [number, number];
      gap?: number;
      /** The filters the note goes through before it is shown, and its
       * metadata for them, as pandoc's JSON; in a patch, only when it
       * changed (added 2026-12-26; filtering.ts). */
      filter?: { run: string[]; meta: string };
      /** In such a note's patch, the blocks of the pieces between as
       * pandoc's JSON; absent when too large (`GET /tree/PATH`). */
      trees?: string[];
    }
  /** Where the text's syntax is, at `version`, as tokens (spans.ts): two
   * numbers each, how far past the token before (UTF-16 code units) and
   * what (0 ends the span opened last; `n + 1` opens one of `hello`'s
   * style `n`). With `keep`, a patch of the `styled` of version `base`:
   * `keep[0]` of its tokens, then `tokens`, then its last `keep[1]`. */
  | {
      t: "styled";
      path: string;
      version: number;
      tokens: number[];
      base?: number;
      keep?: [number, number];
      /** Each code block's language (DESIGN, "Code coloured"); in a patch,
       * only when they changed. */
      languages?: string[];
      /** A notebook's: what is shown under each `cell-code` span (null:
       * nothing); in a patch, only when they changed. */
      cells?: (CellShown | null)[];
      /** Each heading's words, for the contents (added 2026-11-28); in a
       * patch, only when they changed, and then with `headings-keep`:
       * those between the first and last of the base's kept. */
      headings?: string[];
      "headings-keep"?: [number, number];
    }
  /** A notebook's outputs (never run), each once, before the `styled`
   * that first names them. */
  | { t: "outputs"; path: string; outputs: ShownOutput[] }
  | { t: "saved"; path: string; version: number; endings?: LineEnding }
  /** Files made, changed, removed or renamed (`gone`: with everything
   * under them; `folders`: folders there now, an empty one too). */
  | { t: "files"; present: FileEntry[]; gone: string[]; folders?: string[] }
  /** The next part of a listing under way, to a page whose `list` was
   * answered `arriving` (added 2026-12-02): files and folders listed
   * since; `whole`, the last. */
  | { t: "listing"; files: FileEntry[]; folders?: string[]; whole?: boolean }
  /** A page renamed or moved an open document's file: it is now `to`. */
  | { t: "renamed"; path: string; to: string; kind?: Kind }
  /** A page removed an open document's file: it went to `trash`, and the
   * document is closed. */
  | { t: "trashed"; path: string; trash: string }
  /** An open document's file was removed by another program. */
  | { t: "removed"; path: string }
  /** A change on disk could not be merged; the file's text is in `copy`
   * (for a file opened alone, a name in `folder`). */
  | { t: "conflict"; path: string; copy: string; folder?: string }
  | { t: "notice"; message: string }
  /** The document's styling (and with it its preview), or its preview,
   * is too large to send to a page: not sent, and `message` says why;
   * both false, they are sent again. */
  | { t: "unshown"; path: string; version: number; styling: boolean; preview: boolean; message: string }
  /** The person's settings file changed: the settings in force, and what
   * in the file was not used. */
  | { t: "settings"; settings: Settings; notes?: string[] }
  /** A notebook's kernel changed (power mode, added 2026-11-29), or is
   * there after `open`; `message` (live events only): something the
   * person should know, once. */
  | ({ t: "kernel"; path: string; message?: string } & KernelInfo)
  /** This library's trust changed (added 2026-11-28; trust.ts): told to
   * every page of it; `message` when the person did not ask (the list
   * found damaged, another folder at the library's place). */
  | ({ t: "trust"; message?: string } & Trust)
  /** This library's plugins changed (added 2026-12-26; plugins.ts). */
  | ({ t: "plugins" } & Plugins)
  /** What git is to the library (added 2026-12-03; git.ts): after
   * `hello`, and whenever it changes. */
  | ({ t: "git" } & GitView)
  /** The Site view's page (added 2026-12-10; siteview.ts): the page para
   * made of `version` (`html`), loaded from `frame` + `url` (a
   * capability: it ends with the view); or the site opening, the Site
   * view being prepared (`preparing`, added 2026-12-11: libpandoc.wasm
   * compiled for this computer, once, for a restricted library), or why
   * there is no page (`failed`; `slow`: past the time limit, its page
   * still to come), the last page kept; para's `warnings` with the first
   * page of each opening of the site. */
  | {
      t: "site-page";
      path: string;
      version: number;
      frame: string;
      url?: string;
      html?: string;
      failed?: string;
      slow?: boolean;
      /** `failed` alone: no page of the site is shown. */
      alone?: boolean;
      /** With `failed`: asking for the Site view again (`site`) may mend
       * it, and nothing else tries (added 2027-01-01). */
      retry?: boolean;
      opening?: boolean;
      preparing?: boolean;
      /** With `preparing`: pandoc is being fetched, so many bytes (added
       * 2027-01-01; the App Store build's). */
      fetching?: number;
      warnings?: string[];
    }
  /** The whole site of the Site view's note was built (added 2026-12-23),
   * or (`building`) is being built for the first time since it was opened;
   * `changed`: something of it was written; `failed`: what could not be
   * built, the rest was. */
  | { t: "site-built"; path: string; building?: boolean; changed?: boolean; failed?: string }
  /** An error that answers no request (a save that failed). */
  | { t: "error"; code: string; message: string };

/** An `error` answer. */
export class ProtocolError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message);
  }
}

/** The connection went before the answer came. */
export class ConnectionLost extends Error {
  constructor() {
    super("the connection to the server was lost");
  }
}
