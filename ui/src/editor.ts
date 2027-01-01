// The editor of one document: CodeMirror with its collaboration extension,
// against the core's versions (DESIGN.md, protocol 0). Typing becomes
// local updates; they are pushed against the version this page knows; the
// core's `updates` events (ours among them) confirm them or rebase them.
// Unconfirmed updates stay in the editor's state, so typing done while the
// connection is down is pushed when it comes back. A restart of the server
// is a dropped connection: its versions survive it (the journal). When they
// do not (a new history database, or a page so far behind that the core no
// longer has the updates after its version), the page starts over from the
// core's text and sends its own to be merged, never dropping it.

import {
  collab,
  getSyncedVersion,
  receiveUpdates,
  sendableUpdates,
  type Update,
} from "./collab";
import { history, isolateHistory } from "@codemirror/commands";
import { search } from "@codemirror/search";
import { type ChangeDesc, ChangeSet, Compartment, EditorState, type Extension, Prec, StateEffect, StateField, Text, Transaction } from "@codemirror/state";
import { Decoration, drawSelection, EditorView, highlightSpecialChars, tooltips, type ViewUpdate } from "@codemirror/view";

import { serverAddress } from "./address";
import { codeColours } from "./codeblocks";
import { closePairs, htmlPaste, killBuffer, linkOnPaste, noteComments, plainPaste, sayFacet, severalCursors, wrapSelection } from "./commands";
import type { Connection } from "./connection";
import { imageBase } from "./drawing";
import { editsNow } from "./formatdoc";
import { findPanelLook } from "./findpanel";
import { isApple } from "./keymap";
import { cursorGap, keptGap } from "./margin";
import { type GitBase, gitBaseEffects, gitGutter } from "./gitgutter";
import { kernelConnected, notebookOutputs, outputsArrived } from "./notebook";
import { type OutlineHost, outlineMode } from "./outline";
import {
  ConnectionLost,
  type FormatAnswer,
  type HelloAnswer,
  type Kind,
  type OpenAnswer,
  ProtocolError,
  type RunFrom,
  type ShownOutput,
  type Style,
  type UpdateJSON,
} from "./protocol";
import type { SpanTable } from "./spans";
import { hideMarkup, showSpans, styling } from "./styling";
import { type TableHost, tableHelpers, tableHost } from "./tables";
import { TextMode, whitespaceShown } from "./textmode";
import { specialChars } from "./whitespace";

/** How long after a key the spans that come keep the cursor in view
 * (`show`): the core answers a key in a few milliseconds here and in
 * tens over a network; a second covers a slow one. */
const TYPING_MS = 1000;

/** What a page could not send, kept for the page loaded after it (the
 * tab's storage: main.ts): the version it had reached, the text at that
 * version and at its last save, and its unconfirmed updates, by its
 * client. */
export interface Kept {
  path: string;
  instance: string;
  version: number;
  confirmed: string;
  saved: string;
  client: string;
  updates: unknown[];
}

/** Sends what a page loaded before this one typed in a note this page has
 * not opened (`Session.adopt` takes it over when it does): its text,
 * merged by the core from the text it had confirmed (rule 6's merge; what
 * cannot be merged is kept in a second file, whose path is returned).
 * Nothing is sent when the core's text is that already. */
/** The text a page before had: what it had confirmed with its
 * unconfirmed updates. */
export function keptText(kept: Kept): string {
  let doc = Text.of(kept.confirmed.split("\n"));
  for (const changes of kept.updates) doc = ChangeSet.fromJSON(changes).apply(doc);
  return doc.toString();
}

/** Where a second file that keeps a text whole went, in words: a path of
 * this library, or, for a file opened alone, a name in another folder (the
 * application's Drafts), which is not this library's to open. */
export function keptIn(copy: string, folder?: string | undefined): string {
  return folder === undefined ? copy : `${folder}, as ${copy}`;
}

export async function sendKept(
  conn: Connection,
  kept: Kept,
  /** Whether the page opened the note meanwhile (then it stays open). */
  opened: () => boolean,
): Promise<{ clean: boolean; copy: string | null; folder?: string | undefined }> {
  const text = keptText(kept);
  const now = await conn.request({ t: "open", path: kept.path });
  try {
    if (now.text === text) return { clean: true, copy: null };
    // When all the core has after that version is that page's own (the
    // first of its updates, which it never heard confirmed), the rest is
    // pushed after them: nothing doubled, nothing to merge.
    try {
      const after = await conn.request({ t: "pull", path: kept.path, version: kept.version });
      if (after.updates.length <= kept.updates.length && after.updates.every((u) => u.client === kept.client || u.client === `${kept.client}-kept`)) {
        // (under a client of their own: a session of this page on the note
        // would take its own client's updates for confirmations of its
        // own typing, and leave them out of its text)
        const rest = kept.updates.slice(after.updates.length).map((changes) => ({ client: `${kept.client}-kept`, changes }));
        const pushed = await conn.request({ t: "push", path: kept.path, version: kept.version + after.updates.length, updates: rest as UpdateJSON[] });
        if (pushed.accepted) return { clean: true, copy: null };
      }
    } catch (e) {
      // (a version the core no longer has: merged below)
      if (!(e instanceof ProtocolError && e.code === "bad-version")) throw e;
    }
    const a = await conn.request({ t: "merge", path: kept.path, base: kept.confirmed, text });
    return { clean: a.clean, copy: a.copy, folder: a.folder };
  } finally {
    if (!opened()) conn.request({ t: "close", path: kept.path }).catch(() => {});
  }
}


/** Whether the library takes no typing (`hello`'s `read-only`: Panda's
 * manual; DESIGN, "The manual"): set before any note opens. */
let libraryReadOnly = false;

/** The library takes no typing, or does (`hello`). */
export function setLibraryReadOnly(on: boolean): void {
  libraryReadOnly = on;
}

/** A read-only library's text: CodeMirror's read-only state (typing,
 * pasting, dropping and the commands that ask it change nothing; the
 * cursor, the selection, Find and copying still work), and no change of
 * the text at all but the server's (a command that does not ask). The
 * server refuses every write too: this is the page's half. */
const readOnlyText: Extension = [
  EditorState.readOnly.of(true),
  EditorState.transactionFilter.of((tr) => (tr.docChanged && tr.annotation(Transaction.remote) !== true ? [] : tr)),
];

/** For a frame, every character of the text inside one mark: CodeMirror
 * takes the lines' text nodes out and puts them into it, and back, and
 * the spelling's marks WebKit kept on them go (`checkSpelling`). */
const freshText = StateEffect.define<boolean>();
const freshTextField = StateField.define<boolean>({
  create: () => false,
  update: (on, tr) => tr.effects.reduce((v, e) => (e.is(freshText) ? e.value : v), on),
  provide: (f) =>
    EditorView.decorations.compute([f, "doc"], (s) =>
      s.field(f) && s.doc.length > 0 ? Decoration.set(Decoration.mark({ class: "pd-fresh" }).range(0, s.doc.length)) : Decoration.none,
    ),
});


/** WebKit's own undo (Edit > Undo in a field, the system's undo
 * elsewhere) undoes the text too when its list holds typing the text's
 * history undid already: it asks the text by a `beforeinput` of
 * `historyUndo`, which CodeMirror's history takes as its undo, though the
 * focus is in the find panel's field or a dialog's (seen on the Mac,
 * 2026-12-07, before and after Edit > Undo became
 * the page's). Taken and dropped while the text has no focus: the text
 * is undone only where the person is. */
const notOthersUndo = Prec.highest(
  EditorView.domEventHandlers({
    beforeinput: (e, view) => {
      if ((e.inputType !== "historyUndo" && e.inputType !== "historyRedo") || view.hasFocus) return false;
      e.preventDefault();
      return true;
    },
  }),
);

export class Session {
  readonly view: EditorView;
  /** The text at the synced version: the core's, as far as this page
   * knows. */
  private confirmed: Text;
  /** Whether the core counts this connection as following the document
   * (false from a dropped connection until `resume` has opened it again). */
  private following = true;
  private pushing = false;
  private saved: number;
  /** The text this page last knew to be on disk (at version `saved`),
   * and the confirmed changes after it, each with the version it starts
   * from: the base of a merge when the core's history is another. */
  private savedText: Text;
  private afterSaved: { version: number; changes: ChangeSet }[] = [];
  /** Texts to merge that could not be sent yet: sent at the next
   * connection. */
  private unmerged: { base: string; text: string }[] = [];
  /** The clients whose updates are this page's own: a page loaded before
   * it, whose unsent typing it took over (`adopt`). */
  private readonly own = new Set<string>();
  private readonly unwatch: () => void;
  /** The text's label, which names the file (a rename changes it). */
  private readonly label = new Compartment();
  /** The newest spans of the text (`style`), until they are shown: when
   * this page reaches their version, or at CodeMirror's next measure. */
  private unshown: { version: number; table: SpanTable } | null = null;
  /** A change that is not this page's own came from the core, and
   * CodeMirror has not measured since (`showLater`). */
  private unsettled = false;
  /** Whether showing the spans is asked of the next measure. */
  private showing = false;
  /** When the person last typed here (`show`). */
  private typedAt = -Infinity;
  /** The text's styling, which another server may number otherwise. */
  private readonly look = new Compartment();
  /** Whether markup is hidden away from the cursor (a switch). */
  private readonly hiding = new Compartment();
  /** Whether the system checks the spelling (a switch; a note's, an
   * outline's and a notebook's text only: DESIGN, "Spelling"). */
  private readonly spelling = new Compartment();
  /** The text's keys (a person's keymap may change them). */
  private readonly keys = new Compartment();
  /** Called after every update of the editor (the preview follows it). */
  onUpdate: (u: ViewUpdate) => void = () => {};
  /** Called when the person changed the text here (typing, a command, the
   * table editor, an outline's edit, a paste): any change that did not
   * come from the core's updates (a change of another page or program).
   * A temporary tab becomes an ordinary one (main.ts). */
  edited: () => void = () => {};
  /** Who waits for everything typed to be confirmed (the tables'
   * helpers: `synced`). */
  private syncWaiters: (() => void)[] = [];
  /** The document's kind (the core's, in `open`'s answer): a note, or a
   * file of code or plain text, which has no Markdown (textmode.ts). */
  readonly kind: Kind;
  /** The para site the note is in (`open`'s `site`: its folder, "" the
   * library's root), as the core said at its last opening; null: none
   * (siteview.ts). */
  site: string | null;
  /** A file of text's language and gutter. */
  private readonly text: TextMode | null;
  /** A note's or an outline's text view (DESIGN, "Kinds and views"): its
   * gutter and colours when it is shown as text; null for the other
   * kinds. */
  private readonly textView: TextMode | null;
  /** Whether a note or an outline is shown as text (`showAsText`). */
  private asText = false;
  /** Whitespace shown in the text view (a device's switch: main.ts). */
  private spaces = false;
  private readonly whitespace = new Compartment();
  /** A notebook's outputs this page was sent (`outputs`), by hash. */
  private readonly outputs = new Map<string, ShownOutput>();
  /** Power mode: whether the notebook has a kernel connected (kept for a
   * state made again: a reconnection). */
  private kernel = false;
  /** Places followed through the text's changes until a request that
   * names them is sent (`kernelRun`). */
  private readonly tracking = new Set<{ since: ChangeSet | null }>();

  constructor(
    /** Where its editor is made; null: out of the page (a tab opened
     * behind the one shown: groupview.ts puts it in when it shows). */
    parent: HTMLElement | null,
    private readonly conn: Connection,
    /** The document's path; a rename by any page changes it (`rename`). */
    public path: string,
    opened: OpenAnswer,
    private instance: string,
    /** Called when the text or its saved state changes. */
    private readonly changed: () => void,
    /** Called with a sentence for the person, when something they should
     * know happens: an answer to what they did, or (`event`) something
     * that happened to their text (status.ts, the kinds of message). */
    private readonly notice: (text: string, kind: "answer" | "event") => void,
    /** The styles of the text (`hello`'s). */
    private styles: readonly Style[],
    /** Whether markup is hidden away from the cursor. */
    private hidesMarkup: boolean,
    /** Whether the system checks the spelling (the switch). */
    private checksSpelling: boolean,
    /** The text's keys (keymap.ts). */
    private keymap: Extension,
    /** What else the text does that is the page's (links: editorlinks.ts). */
    private readonly extra: Extension = [],
  ) {
    this.confirmed = Text.of(opened.text.split("\n"));
    this.savedText = this.confirmed;
    this.saved = opened.version;
    this.kind = opened.kind ?? "markdown";
    this.site = opened.site ?? null;
    this.formatRefused = opened["format-refused"] ?? null;
    // (a CSV file's text view is a file of text's, uncoloured; its grid
    // asks the core through the tables' host)
    this.text = this.kind === "text" || this.kind === "csv" ? new TextMode(path) : null;
    // (a note's text is coloured as Markdown whatever its extension; an
    // outline's has no language)
    this.textView = this.kind === "markdown" ? new TextMode("note.md", false) : this.kind === "taskpaper" ? new TextMode(path, false) : null;
    const state = this.makeState(opened.text, opened.version);
    this.view = parent === null ? new EditorView({ state }) : new EditorView({ parent, state });
    this.unwatch = conn.onStatus((s) => {
      if (s !== "open") this.following = false;
    });
  }

  private makeState(doc: string, version: number): EditorState {
    // What only a note has: the core's styling, markup hidden, code
    // blocks coloured, tables, a selection wrapped in `*` or `_`. A file
    // of text has its language and its line numbers instead.
    // A TaskPaper outline has the core's styling and markup hidden as a
    // note has, and an outliner's keys, box and filter (outline.ts).
    const kindOwn: Extension =
      this.text !== null
        ? [this.text.extension(), this.kind === "csv" ? tableHost.of(this.tables()) : []]
        : this.kind === "taskpaper"
          ? [this.look.of(this.looks()), this.hiding.of(hideMarkup.of(this.hidesMarkup)), outlineMode(this.outline(), isApple())]
          : [
              wrapSelection,
              noteComments,
              // a paste: plain after Paste and Match Style's key; an
              // address pasted over words, a link; HTML, Markdown (in
              // that order: DESIGN, "HTML pasted as Markdown")
              plainPaste,
              linkOnPaste,
              htmlPaste,
              tableHelpers,
              tableHost.of(this.tables()),
              this.look.of(this.looks()),
              this.hiding.of(hideMarkup.of(this.hidesMarkup)),
              // a notebook is a note whose code cells have their outputs
              // under them (notebook.ts)
              this.kind === "notebook"
                ? notebookOutputs({ get: (hash) => this.outputs.get(hash), path: () => this.path }, this.kernel)
                : [],
            ];
    return EditorState.create({
      doc,
      extensions: [
        // (every key is the keymap's: nothing is bound here)
        // (CodeMirror's, and two spaces of no width it misses: whitespace.ts)
        highlightSpecialChars(specialChars),
        notOthersUndo,
        history(),
        drawSelection(),
        // several cursors, as VS Code (DESIGN, "Several cursors")
        severalCursors,
        sayFacet.of((text) => this.notice(text, "answer")),
        search({ top: true }),
        findPanelLook,
        kindOwn,
        this.whitespace.of(this.spacesShown()),
        closePairs,
        killBuffer,
        this.keys.of(this.keymap),
        this.spelling.of(this.spellAttributes()),
        freshTextField,
        this.extra,
        libraryReadOnly ? readOnlyText : [],
        // the changes since the last commit, beside the text (gitgutter.ts;
        // a notebook's text is not its file's: none)
        this.kind === "notebook" ? [] : gitGutter,
        // a tooltip (a formula being typed, the notes `[[` offers, the
        // button at a link) stays in the text's pane: not under the bar
        tooltips({ tooltipSpace: (view) => view.scrollDOM.getBoundingClientRect() }),
        EditorView.lineWrapping,
        // the gap kept around the cursor (margin.ts)
        keptGap,
        this.label.of(this.named(this.path)),
        collab({ startVersion: version, clientID: this.conn.client }),
        EditorView.updateListener.of((u) => {
          // (a state made again, a reconnection's, breaks the chain: lost)
          if (u.docChanged) {
            for (const t of this.tracking) t.since = t.since !== null && t.since.newLength === u.startState.doc.length ? t.since.compose(u.changes) : null;
          }
          if (u.docChanged) this.push();
          if (u.transactions.some((tr) => tr.docChanged && tr.annotation(Transaction.remote) !== true)) this.edited();
          if (u.transactions.some((tr) => tr.isUserEvent("input") || tr.isUserEvent("delete"))) this.typedAt = performance.now();
          if (this.syncWaiters.length > 0 && sendableUpdates(u.state).length === 0) {
            const waiting = this.syncWaiters;
            this.syncWaiters = [];
            for (const f of waiting) f();
          }
          // (after every transaction, not only a change of the text: one
          // that only confirms this page's updates changes whether all
          // is saved too, and the status must not be left stale)
          if (u.transactions.length > 0) this.changed();
          this.onUpdate(u);
        }),
      ],
    });
  }

  /** Resolves when everything typed is confirmed by the core. */
  synced(): Promise<void> {
    if (sendableUpdates(this.view.state).length === 0) return Promise.resolve();
    if (!this.following || this.conn.status !== "open") return Promise.reject(new ConnectionLost());
    return new Promise((resolve, reject) => {
      // (a push that is not confirmed soon: the server is away)
      const late = setTimeout(() => {
        this.syncWaiters = this.syncWaiters.filter((f) => f !== done);
        reject(new ConnectionLost());
      }, 5000);
      const done = () => {
        clearTimeout(late);
        resolve();
      };
      this.syncWaiters.push(done);
    });
  }

  /** What the tables' helpers ask of the page (tables.ts): the core's
   * edits of a table, and whether all typed is confirmed. */
  private tables(): TableHost {
    return {
      view: () => this.view ?? null,
      ask: (version, at, op, flags) => this.conn.request({ t: "table", path: this.path, version, at, op, ...flags }),
      synced: () => this.synced(),
      say: (text) => this.notice(text, "answer"),
    };
  }

  /** What an outline asks of the page (outline.ts): the core's edits, its
   * filter's rows. */
  private outline(): OutlineHost {
    return {
      ask: (version, op, at, today) =>
        this.conn.request({ t: "taskpaper", path: this.path, version, op, at, ...(today === undefined ? {} : { today }) }),
      query: (version, query, now, keep) =>
        this.conn.request({ t: "taskpaper-query", path: this.path, version, query, now, ...(keep.length === 0 ? {} : { keep }) }),
      synced: () => this.synced(),
      say: (text) => this.notice(text, "answer"),
    };
  }

  /** What depends on the document's name: the editor's label, and where
   * its images are (relative to its folder, among the library's files). */
  private named(path: string): Extension {
    const dir = path.split("/").slice(0, -1).map(encodeURIComponent);
    return [
      EditorView.contentAttributes.of({ "aria-label": `Text of ${path}` }),
      imageBase.of(serverAddress(["library", ...dir, ""].join("/")).href),
    ];
  }

  /** The note's text in the last commit (`git-base`; `null`: git not
   * read for it, nothing of git in the editor; `text` null: not in the
   * last commit): its changes since are marked beside the text. */
  setGitBase(base: GitBase): void {
    if (this.kind === "notebook" || (base === null ? this.gitBase === null : base.text === this.gitBase?.text)) return;
    this.gitBase = base;
    this.view.dispatch({ effects: gitBaseEffects(base) });
  }
  private gitBase: GitBase = null;

  /** A notebook's outputs arrived (`outputs`): drawn where the cells name
   * them. */
  addOutputs(outputs: readonly ShownOutput[]): void {
    for (const o of outputs) this.outputs.set(o.hash, o);
    this.view.dispatch({ effects: outputsArrived.of(null) });
  }

  /** Power mode: whether a kernel is connected to this notebook (its
   * cells' controls show while one is, with markup hidden). */
  setKernel(on: boolean): void {
    if (this.kernel === on) return;
    this.kernel = on;
    if (this.kind === "notebook") this.view.dispatch({ effects: kernelConnected.of(on) });
  }

  /** Power mode: queues the code cell at `at` (a place in the text as it
   * is now), the code cells `from` there, or every code cell (`"all"`),
   * to run; how many were queued.
   * The core is asked at the version this page has confirmed: what was
   * typed is confirmed first, and `at` follows the text meanwhile; asked
   * again once when the text moved on under the request (`bad-version`). */
  async kernelRun(at: number | "all", from?: RunFrom): Promise<number> {
    const track: { since: ChangeSet | null } = { since: ChangeSet.empty(this.view.state.doc.length) };
    this.tracking.add(track);
    try {
      for (let attempt = 0; ; attempt++) {
        await this.synced();
        const version = getSyncedVersion(this.view.state);
        const path = this.path;
        const since = track.since;
        if (since === null || since.newLength !== this.view.state.doc.length) throw new ConnectionLost();
        try {
          const a =
            at === "all"
              ? await this.conn.request({ t: "kernel-run", path, version, all: true })
              : await this.conn.request({ t: "kernel-run", path, version, at: since.mapPos(at, 1), ...(from === undefined ? {} : { from }) });
          return a.queued;
        } catch (e) {
          if (e instanceof ProtocolError && e.code === "bad-version" && attempt < 1) continue;
          throw e;
        }
      }
    } finally {
      this.tracking.delete(track);
    }
  }

  /** Why Format Document cannot act on this file (`open`'s
   * `format-refused`, and each answer to `format` since), in words; null
   * when it can (DESIGN, "Formatting"). The menus grey the command. */
  formatRefused: string | null = null;

  /** Format Document (DESIGN, "Formatting"): the core formats the text at
   * the version this page has confirmed and answers the edits, applied
   * here as one transaction of its own (one Undo takes it back; the
   * selections move with the text, the scroll stays), which then goes to
   * the core and the other pages as typing does. What was typed while the
   * request was in flight is kept: the edits are moved over it, and one
   * that touches it is dropped. What it did, and the sentence to say
   * (null: nothing, as when it formatted). */
  async format(): Promise<{ did: "formatted" | "unchanged" | "rejected" | "refused" | "lost"; say: string | null }> {
    const track: { since: ChangeSet | null } = { since: ChangeSet.empty(this.view.state.doc.length) };
    this.tracking.add(track);
    try {
      for (let attempt = 0; ; attempt++) {
        await this.synced();
        // (typed since it resolved, not yet sent: the core's text is not
        // this page's; confirmed first)
        if (sendableUpdates(this.view.state).length > 0) {
          if (attempt < 10) continue;
          return { did: "lost", say: null };
        }
        track.since = ChangeSet.empty(this.view.state.doc.length);
        const version = getSyncedVersion(this.view.state);
        let a: FormatAnswer;
        try {
          a = await this.conn.request({ t: "format", path: this.path, version });
        } catch (e) {
          if (e instanceof ProtocolError && e.code === "bad-version" && attempt < 10) continue;
          if (e instanceof ProtocolError && e.code === "format") return { did: "rejected", say: e.message };
          if (e instanceof ProtocolError && e.code === "format-refused") {
            this.formatRefused = e.message;
            return { did: "refused", say: e.message };
          }
          throw e;
        }
        this.formatRefused = null;
        const since = track.since;
        if (since === null || since.newLength !== this.view.state.doc.length || !this.view.dom.isConnected) return { did: "lost", say: null };
        const notice = a.notice ?? null;
        if (a.edits.length === 0) return { did: "unchanged", say: notice };
        const { changes } = editsNow(a.edits, since);
        if (changes.length > 0) {
          // (not "input": the table helpers and the outline's filter take
          // typing; this is the whole text's own step)
          this.view.dispatch({ changes, userEvent: "format", annotations: isolateHistory.of("full") });
        }
        return { did: "formatted", say: notice };
      }
    } finally {
      this.tracking.delete(track);
    }
  }

  /** How a note or an outline is drawn: as a document (styled, markup
   * hidden, drawn in place, code blocks coloured), or as text (its spans
   * kept for its commands, nothing of them drawn; line numbers, one
   * font, coloured as Markdown). */
  private looks(): Extension {
    return this.asText && this.textView !== null
      ? [styling(this.styles, false), this.textView.extension()]
      : [styling(this.styles), codeColours()];
  }

  /** Whether the editor shows the text as text: a file of text, a CSV
   * file's text (its grid is a panel over it), a note or an outline
   * shown as text. What is off in the text view asks it (the state's
   * facet `shownAsText`, textmode.ts, says the same). */
  get shownAsText(): boolean {
    return this.text !== null || this.asText;
  }

  /** Shows a note or an outline as text, or as a document again (DESIGN,
   * "Kinds and views"): the same editor, its state reconfigured, so that
   * nothing typed, undone or not yet sent changes. False for a kind that
   * has no other view here. */
  showAsText(on: boolean): boolean {
    if (this.textView === null) return false;
    if (this.asText === on) return true;
    this.asText = on;
    // (nothing shown as text is checked for spelling)
    this.view.dispatch({
      effects: [this.look.reconfigure(this.looks()), this.whitespace.reconfigure(this.spacesShown()), this.spelling.reconfigure(this.spellAttributes())],
    });
    return true;
  }

  private spacesShown(): Extension {
    return this.spaces && this.shownAsText ? whitespaceShown : [];
  }

  /** Shows whitespace in the text view, or not (the device's switch). */
  showWhitespace(on: boolean): void {
    if (this.spaces === on) return;
    this.spaces = on;
    this.view.dispatch({ effects: this.whitespace.reconfigure(this.spacesShown()) });
  }

  /** Hides markup away from the cursor, or shows all of it (the switch). */
  hideMarkup(on: boolean): void {
    this.hidesMarkup = on;
    if (this.text !== null) return;
    this.view.dispatch({ effects: this.hiding.reconfigure(hideMarkup.of(on)) });
  }

  /** The text's attributes for the system's spelling checker: on in a
   * note, an outline and a notebook while the switch is; never in a file
   * of code or plain text, nor a CSV file's text, nor a note or an
   * outline shown as text (`shownAsText`). What is not words in a
   * note is left out by its styles (styling.ts, `NOT_SPELLED`). Nothing
   * rewrites what is typed: CodeMirror's own `autocorrect`,
   * `autocapitalize` and `writingsuggestions` stay off. */
  private spellAttributes(): Extension {
    return this.checksSpelling && !this.shownAsText ? EditorView.contentAttributes.of({ spellcheck: "true" }) : [];
  }

  /** Turns the system's spelling checker on or off (the switch). Off,
   * the text's nodes are made again: WebKit keeps the marks it put on a
   * misspelled word's text node after `spellcheck` is off, while the node
   * stays in the document (seen on the Mac: DESIGN, "Spelling"). */
  checkSpelling(on: boolean): void {
    if (this.checksSpelling === on) return;
    this.checksSpelling = on;
    this.view.dispatch({ effects: [this.spelling.reconfigure(this.spellAttributes()), ...(on ? [] : [freshText.of(true)])] });
    if (!on) requestAnimationFrame(() => this.view.dispatch({ effects: freshText.of(false) }));
  }

  /** Gives the text other keys (the keymap changed). */
  setKeys(keymap: Extension): void {
    this.keymap = keymap;
    this.view.dispatch({ effects: this.keys.reconfigure(keymap) });
  }

  /** Scrolls the cursor into view, with the gap a key keeps (margin.ts:
   * the visible area changed, the on-screen keyboard came). */
  keepCursorInView(): void {
    const head = this.view.state.selection.main.head;
    this.view.dispatch({ effects: EditorView.scrollIntoView(head, { y: "nearest", yMargin: cursorGap(this.view) }) });
  }

  /** Selects `len` characters at `col` of line `line` (from 1; both kept
   * within the text, which may have changed since they were found) and
   * scrolls them to the middle of the editor. */
  select(line: number, col: number, len: number): void {
    const doc = this.view.state.doc;
    const l = doc.line(Math.min(Math.max(1, line), doc.lines));
    const from = l.from + Math.min(Math.max(0, col), l.length);
    const to = Math.min(from + Math.max(0, len), l.to);
    this.view.dispatch({
      selection: { anchor: from, head: to },
      effects: EditorView.scrollIntoView(from, { y: "center" }),
    });
  }

  /** The whole text, when some of it never reached the core (typed
   * while the document was being removed, or while offline); null when
   * the core has it all. */
  unsent(): string | null {
    return sendableUpdates(this.view.state).length > 0 ? this.view.state.doc.toString() : null;
  }

  /** What this page could not send, for the page loaded after it; null
   * when the core has it all. */
  kept(): Kept | null {
    const updates = sendableUpdates(this.view.state);
    if (updates.length === 0) return null;
    return {
      path: this.path,
      instance: this.instance,
      version: getSyncedVersion(this.view.state),
      confirmed: this.confirmed.toString(),
      saved: this.savedText.toString(),
      client: this.conn.client,
      updates: updates.map((u) => u.changes.toJSON()),
    };
  }

  /** Takes over what a page loaded before this one could not send (this
   * session just opened its note): its text at the version it had
   * reached, its updates after it typed again, as this page's own, and
   * then caught up as after a reconnection. Updates of that page the core
   * did get come back from it as this page's, and confirm as many of
   * these; a core that cannot go back to that version merges the text. */
  async adopt(kept: Kept, hello: HelloAnswer): Promise<void> {
    let state = this.makeState(kept.confirmed, kept.version);
    for (const changes of kept.updates) state = state.update({ changes: ChangeSet.fromJSON(changes) }).state;
    this.own.add(kept.client);
    this.confirmed = Text.of(kept.confirmed.split("\n"));
    this.savedText = Text.of(kept.saved.split("\n"));
    this.afterSaved = [];
    this.unshown = null;
    this.instance = kept.instance;
    this.view.setState(state);
    // (the last commit's text, kept across a state made again)
    if (this.gitBase !== null) this.view.dispatch({ effects: gitBaseEffects(this.gitBase) });
    this.changed();
    await this.resume(hello);
  }

  /** Whether everything typed is on disk. */
  isSaved(): boolean {
    const state = this.view.state;
    return sendableUpdates(state).length === 0 && getSyncedVersion(state) === this.saved;
  }

  /** The document's file was renamed (by any page): it stays open, with
   * its text, its versions and what is not yet sent, under `path`. */
  rename(path: string): void {
    this.path = path;
    this.view.dispatch({ effects: this.label.reconfigure(this.named(path)) });
    // (its language is the new name's)
    this.text?.renamed(this.view, path);
    this.push();
  }

  /** Sends the unconfirmed updates, one push at a time. */
  push(): void {
    if (this.pushing || !this.following) return;
    const updates = sendableUpdates(this.view.state);
    if (updates.length === 0) return;
    this.pushing = true;
    // (a push under the old name of a document renamed meanwhile is
    // refused as not open: it is sent again under the new one)
    const sentAs = this.path;
    const version = getSyncedVersion(this.view.state);
    const sent = updates.map((u) => ({ client: u.clientID, changes: u.changes.toJSON() }));
    let refused = false;
    this.conn
      .request({ t: "push", path: this.path, version, updates: sent })
      .then(async (a) => {
        refused = !a.accepted;
        // Someone else was first: their updates come as events, usually
        // before this answer. If they have not, ask for them.
        if (refused && getSyncedVersion(this.view.state) === version) await this.pull();
      })
      .catch(() => {
        // offline: the updates stay unconfirmed; `resume` pushes them
      })
      .finally(() => {
        this.pushing = false;
        // Accepted: our updates come back as an event, which pushes what
        // was typed since. Refused: push again, rebased.
        if (refused || this.path !== sentAs) this.push();
      });
  }

  /** Asks for the updates after the synced version. */
  async pull(): Promise<void> {
    const version = getSyncedVersion(this.view.state);
    const a = await this.conn.request({ t: "pull", path: this.path, version });
    this.receive(a.version, a.updates);
  }

  /** Updates from the core, starting at version `from` (an event or a
   * pull's answer). */
  receive(from: number, updates: UpdateJSON[]): void {
    const synced = getSyncedVersion(this.view.state);
    if (from > synced) {
      // a gap: some updates never reached this page
      this.pull().catch(() => {});
      return;
    }
    const fresh: Update[] = updates.slice(synced - from).map((u) => ({
      changes: ChangeSet.fromJSON(u.changes),
      clientID: this.own.has(u.client) ? this.conn.client : u.client,
    }));
    if (fresh.length === 0) return;
    fresh.forEach((u, i) => {
      this.confirmed = u.changes.apply(this.confirmed);
      this.afterSaved.push({ version: synced + i, changes: u.changes });
    });
    const tr = receiveUpdates(this.view.state, fresh);
    this.view.dispatch(tr);
    // (spans that waited for this version; after a change that is not
    // this page's own, at the next measure: `showLater`)
    if (tr.docChanged) {
      this.unsettled = true;
      this.showLater();
    } else this.show();
    // (updates of this page's own confirm its typing and change no text:
    // whether all is saved is looked at again all the same; a pull's
    // answer is no event, after which the page would look; found by the
    // soak, seed 303)
    if (!tr.docChanged) this.changed();
    this.push();
  }

  /** The spans of the text at `version` (a `styled` event): shown, moved
   * through what changed since. Those of a version this page has not
   * reached wait for it; those of one it cannot move from are left, since
   * newer ones follow. */
  style(version: number, table: SpanTable): void {
    if (this.text !== null) return;
    this.unshown = { version, table };
    if (this.unsettled) this.showLater();
    else this.show();
  }

  private show(): void {
    const spans = this.unshown;
    if (spans === null) return;
    const since = this.since(spans.version);
    // (of a version not reached yet: they wait for its updates)
    if (spans.version <= getSyncedVersion(this.view.state)) this.unshown = null;
    if (since === null) return;
    // The spans come a moment after the key, and may change the height of
    // the cursor's line (a row more or less, markup hidden or shown): while
    // the person types, the cursor is kept in view in the same update, as
    // the key kept it, so that the text never moves twice for one key
    // (DESIGN, "Typing near the bottom"); not when
    // the person scrolled the cursor out of view meanwhile.
    const head = this.view.state.selection.main.head;
    const typing = this.view.hasFocus && performance.now() - this.typedAt < TYPING_MS && this.inView(head);
    showSpans(this.view, spans.table, since, typing ? [EditorView.scrollIntoView(head, { y: "nearest", yMargin: cursorGap(this.view) })] : []);
  }

  /** Whether the place `pos` is on screen in the editor. */
  private inView(pos: number): boolean {
    const at = this.view.coordsAtPos(pos);
    const box = this.view.scrollDOM.getBoundingClientRect();
    return at !== null && at.bottom > box.top && at.top < box.top + this.view.scrollDOM.clientHeight;
  }

  /** Shows the newest spans after CodeMirror's next measure, not now.
   * CodeMirror keeps the text's place on screen through a change above it
   * (another page's, another program's) by an anchor it takes at each
   * update and uses at the measure after; an update of ours between the
   * two (the spans come a moment after the change) would lose the place.
   * So after a change from the core, the spans wait for the measure. */
  private showLater(): void {
    if (this.showing) return;
    this.showing = true;
    this.view.requestMeasure({
      read: () => null,
      // (no update is allowed during a measure: right after it)
      write: () =>
        void Promise.resolve().then(() => {
          this.showing = false;
          this.unsettled = false;
          this.show();
        }),
    });
  }

  /** What turned the text of `version` into the editor's: the confirmed
   * changes after it and what is not confirmed yet; null when this page
   * has not reached that version, or no longer has the changes after it
   * (it keeps those after the last save). */
  private since(version: number): ChangeDesc | null {
    const state = this.view.state;
    const synced = getSyncedVersion(state);
    if (version > synced) return null;
    const first = this.afterSaved.findIndex((c) => c.version === version);
    if (version < synced && first < 0) return null;
    const changes = [
      ...(version < synced ? this.afterSaved.slice(first) : []).map((c) => c.changes.desc),
      ...sendableUpdates(state).map((u) => u.changes.desc),
    ];
    const none: ChangeDesc = ChangeSet.empty(state.doc.length).desc;
    return changes.length === 0 ? none : changes.reduce((a, b) => a.composeDesc(b));
  }

  savedVersion(version: number): void {
    this.saved = Math.max(this.saved, version);
    while (this.afterSaved.length > 0 && this.afterSaved[0]!.version < version) {
      this.savedText = this.afterSaved.shift()!.changes.apply(this.savedText);
    }
    this.changed();
  }

  /** After a reconnection: follow the document again and catch up. */
  async resume(hello: HelloAnswer): Promise<void> {
    // (a server started again may be a newer one, with other styles)
    const styles = hello.styles ?? [];
    if (this.text === null && JSON.stringify(styles) !== JSON.stringify(this.styles)) {
      this.styles = styles;
      this.view.dispatch({ effects: this.look.reconfigure(this.looks()) });
    }
    const opened = await this.conn.request({ t: "open", path: this.path });
    this.following = true;
    this.site = opened.site ?? null;
    if (hello.instance === this.instance) {
      try {
        await this.pull();
      } catch (e) {
        if (!(e instanceof ProtocolError && e.code === "bad-version")) throw e;
        // The core no longer has the updates after this page's version
        // (it keeps a bounded number): its text grew from the one this
        // page last had confirmed.
        this.startOver(opened, this.confirmed.toString());
        return;
      }
      this.push();
      this.sendUnmerged();
      return;
    }
    // Another history database (the old one was lost or replaced): its
    // versions are not this page's. The base of a merge is then the text
    // this page last knew to be on disk.
    this.instance = hello.instance;
    this.startOver(opened, this.savedText.toString());
  }

  /** Takes the core's text. This page's unsent typing is carried over if
   * the core's text is the one it last had confirmed, and otherwise sent
   * to the core to be merged from `base` (rule 6's merge: what cannot be
   * merged is kept in a second file, and the person told). */
  private startOver(opened: OpenAnswer, base: string): void {
    const pending = sendableUpdates(this.view.state);
    const local = this.view.state.doc.toString();
    let state = this.makeState(opened.text, opened.version);
    const carried = opened.text === this.confirmed.toString();
    if (carried) {
      for (const u of pending) state = state.update({ changes: u.changes }).state;
    } else if (pending.length > 0) {
      this.unmerged.push({ base, text: local });
    }
    this.confirmed = Text.of(opened.text.split("\n"));
    this.savedText = this.confirmed;
    this.afterSaved = [];
    this.saved = opened.version;
    this.unshown = null;
    this.view.setState(state);
    // (the last commit's text, kept across a state made again)
    if (this.gitBase !== null) this.view.dispatch({ effects: gitBaseEffects(this.gitBase) });
    this.push();
    this.sendUnmerged();
    this.changed();
  }

  private sendUnmerged(): void {
    const m = this.unmerged[0];
    if (m === undefined) return;
    this.conn
      .request({ t: "merge", path: this.path, ...m })
      .then((a) => {
        this.unmerged.shift();
        if (a.copy !== null) {
          this.notice(
            `${this.path} changed while this page could not reach the server, and some of your typing changed the same lines: your text is kept whole in ${keptIn(a.copy, a.folder)}.`,
            "event",
          );
        } else if (!a.clean) {
          this.notice(`${this.path}: some of your typing could not be merged or kept beside it; the server’s log says why.`, "event");
        }
        this.sendUnmerged();
      })
      .catch(() => {
        // offline again: sent at the next connection
      });
  }

  /** Stops following the document. */
  close(): void {
    this.following = false;
    this.unwatch();
    this.view.destroy();
    this.conn.request({ t: "close", path: this.path }).catch(() => {});
  }
}
