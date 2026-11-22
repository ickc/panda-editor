// The editor of one document: CodeMirror with its collaboration extension,
// against the core's versions (DESIGN.md, protocol 0). Typing becomes
// local updates; they are pushed against the version this page knows; the
// core's `updates` events (ours among them) confirm them or rebase them.
// Unconfirmed updates stay in the editor's state, so typing done while the
// connection is down is pushed when it comes back.

import {
  collab,
  getSyncedVersion,
  receiveUpdates,
  sendableUpdates,
  type Update,
} from "@codemirror/collab";
import { ChangeSet, EditorState, Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { minimalSetup } from "codemirror";

import type { Connection } from "./connection";
import type { HelloAnswer, OpenAnswer, UpdateJSON } from "./protocol";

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
  private readonly unwatch: () => void;

  constructor(
    parent: HTMLElement,
    private readonly conn: Connection,
    readonly path: string,
    opened: OpenAnswer,
    private instance: string,
    /** Called when the text or its saved state changes. */
    private readonly changed: () => void,
    /** Called with a sentence for the person, when something they should
     * know happens. */
    private readonly notice: (text: string) => void,
  ) {
    this.confirmed = Text.of(opened.text.split("\n"));
    this.saved = opened.version;
    this.view = new EditorView({ parent, state: this.makeState(opened.text, opened.version) });
    this.unwatch = conn.onStatus((s) => {
      if (s !== "open") this.following = false;
    });
  }

  private makeState(doc: string, version: number): EditorState {
    return EditorState.create({
      doc,
      extensions: [
        minimalSetup,
        EditorView.lineWrapping,
        EditorView.contentAttributes.of({ "aria-label": `Text of ${this.path}` }),
        collab({ startVersion: version, clientID: this.conn.client }),
        EditorView.updateListener.of((u) => {
          if (u.docChanged) {
            this.push();
            this.changed();
          }
        }),
      ],
    });
  }

  /** Scrolls the cursor into view (the visible area changed: the
   * on-screen keyboard came). */
  keepCursorInView(): void {
    const head = this.view.state.selection.main.head;
    this.view.dispatch({ effects: EditorView.scrollIntoView(head, { y: "nearest", yMargin: 24 }) });
  }

  /** Whether everything typed is on disk. */
  isSaved(): boolean {
    const state = this.view.state;
    return sendableUpdates(state).length === 0 && getSyncedVersion(state) === this.saved;
  }

  /** Sends the unconfirmed updates, one push at a time. */
  push(): void {
    if (this.pushing || !this.following) return;
    const updates = sendableUpdates(this.view.state);
    if (updates.length === 0) return;
    this.pushing = true;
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
        if (refused) this.push();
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
      clientID: u.client,
    }));
    if (fresh.length === 0) return;
    for (const u of fresh) this.confirmed = u.changes.apply(this.confirmed);
    this.view.dispatch(receiveUpdates(this.view.state, fresh));
    this.push();
  }

  savedVersion(version: number): void {
    this.saved = Math.max(this.saved, version);
    this.changed();
  }

  /** After a reconnection: follow the document again and catch up. */
  async resume(hello: HelloAnswer): Promise<void> {
    const opened = await this.conn.request({ t: "open", path: this.path });
    this.following = true;
    if (hello.instance === this.instance) {
      await this.pull();
      this.push();
      return;
    }
    // Another run of the server: its versions start again, so ours mean
    // nothing to it. If its text is the one this page last had confirmed,
    // the unsent typing is carried over; otherwise the file changed while
    // the server was away, and merging (integrity rule 6) is not built
    // yet: the server's text is shown and the person is told.
    this.instance = hello.instance;
    const pending = sendableUpdates(this.view.state);
    let state = this.makeState(opened.text, opened.version);
    if (opened.text === this.confirmed.toString()) {
      for (const u of pending) state = state.update({ changes: u.changes }).state;
    } else if (pending.length > 0) {
      this.notice(
        `${this.path} changed while the server was away; ${pending.length} unsent edits were not applied.`,
      );
    }
    this.confirmed = Text.of(opened.text.split("\n"));
    this.saved = opened.version;
    this.view.setState(state);
    this.push();
    this.changed();
  }

  /** Stops following the document. */
  close(): void {
    this.following = false;
    this.unwatch();
    this.view.destroy();
    this.conn.request({ t: "close", path: this.path }).catch(() => {});
  }
}
