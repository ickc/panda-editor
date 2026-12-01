// CodeMirror's collaborative editing (`@codemirror/collab` 6.1.1), taken in
// to change one thing: where the page's typing goes when a change it
// receives inserts at the same place (DESIGN, "Typing and a change at one
// place"). Upstream always puts what is received first, so that a word
// whose start the core had confirmed, and whose rest was still unsent when
// another program appended a line there, ended split by that line (the
// soak, 2026-12-01). Here the page's typing goes first, unless the place
// is at the start of a line: typing stays with the text before it on its
// line, and at a line's start with the line it begins. Everything else is
// upstream's, less what Panda does not use (shared effects, the server's
// `rebaseUpdates`); and the collab state keeps the text at the confirmed
// version, which the rule reads.
//
// Upstream: Copyright (C) 2018-2021 by Marijn Haverbeke
// <marijn@haverbeke.berlin> and others, under the MIT licence:
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.

import {
  Annotation,
  ChangeSet,
  type ChangeSpec,
  type EditorState,
  type Extension,
  Facet,
  StateField,
  type Text,
  Transaction,
} from "@codemirror/state";

/** An update: changes, and the client that made them. */
export interface Update {
  changes: ChangeSet;
  clientID: string;
}

class LocalUpdate implements Update {
  readonly origin: Transaction;
  readonly changes: ChangeSet;
  readonly clientID: string;
  constructor(origin: Transaction, changes: ChangeSet, clientID: string) {
    this.origin = origin;
    this.changes = changes;
    this.clientID = clientID;
  }
}

class CollabState {
  /** The version up to which changes have been confirmed. */
  readonly version: number;
  /** The local updates not yet confirmed by the core. */
  readonly unconfirmed: readonly LocalUpdate[];
  /** The text at `version`: the core's, as far as this page knows. */
  readonly confirmed: Text;
  constructor(version: number, unconfirmed: readonly LocalUpdate[], confirmed: Text) {
    this.version = version;
    this.unconfirmed = unconfirmed;
    this.confirmed = confirmed;
  }
}

interface CollabConfig {
  /** The starting document version. Defaults to 0. */
  startVersion?: number;
  /** This client's identifying ID; generated when not given. */
  clientID?: string;
}

// (one configuration: a page's state has one collab extension)
const collabConfig = Facet.define<CollabConfig & { generatedID: string }, { startVersion: number; clientID: string }>({
  combine(configs) {
    const config = configs[0];
    return { startVersion: config?.startVersion ?? 0, clientID: config?.clientID ?? config?.generatedID ?? "" };
  },
});

const collabReceive = Annotation.define<CollabState>();

const collabField = StateField.define<CollabState>({
  create(state) {
    return new CollabState(state.facet(collabConfig).startVersion, [], state.doc);
  },
  update(collab, tr) {
    const isSync = tr.annotation(collabReceive);
    if (isSync) return isSync;
    if (tr.changes.empty) return collab;
    const { clientID } = tr.startState.facet(collabConfig);
    return new CollabState(collab.version, collab.unconfirmed.concat(new LocalUpdate(tr, tr.changes, clientID)), collab.confirmed);
  },
});

/** The collaborative editing extension. */
export function collab(config: CollabConfig = {}): Extension {
  return [collabField, collabConfig.of({ generatedID: Math.floor(Math.random() * 1e9).toString(36), ...config })];
}

/** Moves `unconfirmed` over `changes` (both made on one text), the
 * unconfirmed first where both insert at one place when `typingFirst`;
 * returns them moved, and `changes` moved over them. */
function rebase(
  unconfirmed: readonly LocalUpdate[],
  changes: ChangeSet,
  typingFirst: boolean,
): { unconfirmed: LocalUpdate[]; changes: ChangeSet } {
  const moved = unconfirmed.map((update) => {
    const updateChanges = update.changes.map(changes, typingFirst);
    changes = changes.map(update.changes, !typingFirst);
    return new LocalUpdate(update.origin, updateChanges, update.clientID);
  });
  return { unconfirmed: moved, changes };
}

/** Whether `pos` in `doc` is at the start of a line. */
function lineStart(doc: Text, pos: number): boolean {
  return pos === 0 || doc.sliceString(pos - 1, pos) === "\n";
}

/** The transaction that takes updates received from the core (in its
 * order, from the synced version on): this page's own confirm its
 * unconfirmed ones; the others change the text, and what is unconfirmed is
 * moved over them. Where both insert at one place, this page's typing goes
 * first, unless that place is at the start of a line. */
export function receiveUpdates(state: EditorState, updates: readonly Update[]): Transaction {
  const collab = state.field(collabField);
  let { unconfirmed } = collab;
  const version = collab.version + updates.length;
  let confirmed = collab.confirmed;
  for (const update of updates) confirmed = update.changes.apply(confirmed);
  let changes: ChangeSet | null = null;
  let own = 0;
  for (const update of updates) {
    const ours = own < unconfirmed.length ? unconfirmed[own]! : null;
    if (ours && ours.clientID === update.clientID) {
      if (changes) changes = changes.map(ours.changes, true);
      own++;
    } else {
      changes = changes ? changes.compose(update.changes) : update.changes;
    }
  }
  // the text the rest of the unconfirmed updates, and `changes`, are made on
  let base = collab.confirmed;
  for (const ours of unconfirmed.slice(0, own)) base = ours.changes.apply(base);
  if (own) unconfirmed = unconfirmed.slice(own);
  if (changes && unconfirmed.length) {
    // `changes` in two: its insertions the typing goes before (at a place
    // that is not a line's start), then the rest (CodeMirror's `map` puts
    // one side first at every place where both insert)
    const after: ChangeSpec[] = [];
    const rest: ChangeSpec[] = [];
    changes.iterChanges((fromA, toA, _fromB, _toB, inserted) => {
      const spec = { from: fromA, to: toA, insert: inserted };
      if (fromA === toA && !lineStart(base, fromA)) after.push(spec);
      else rest.push(spec);
    });
    if (after.length === 0) {
      ({ unconfirmed, changes } = rebase(unconfirmed, changes, false));
    } else {
      const first = ChangeSet.of(after, changes.length);
      const a = rebase(unconfirmed, first, true);
      const b = rebase(a.unconfirmed, ChangeSet.of(rest, changes.length).map(first), false);
      unconfirmed = b.unconfirmed;
      changes = a.changes.compose(b.changes);
    }
  }
  const next = new CollabState(version, unconfirmed, confirmed);
  if (!changes) return state.update({ annotations: [collabReceive.of(next)] });
  return state.update({
    changes,
    annotations: [Transaction.addToHistory.of(false), Transaction.remote.of(true), collabReceive.of(next)],
    filter: false,
  });
}

/** The local updates not yet confirmed by the core (each with the
 * transaction that made it), moved over what was received since. */
export function sendableUpdates(state: EditorState): readonly (Update & { origin: Transaction })[] {
  return state.field(collabField).unconfirmed;
}

/** The version up to which this page is synced with the core. */
export function getSyncedVersion(state: EditorState): number {
  return state.field(collabField).version;
}
