// A tab (DESIGN, "Tabs inside one page"): one open document's state in
// the page, apart from where it is shown (a group shows it: tabs.ts, and
// groupview.ts puts it on screen). Its sync with the core and its editor
// (`Session`, editor.ts); what the core sent of it last, kept whole for
// the next patch and for when it shows again: its rendering and its
// styling's tokens; and what the page shows of it that it keeps while it
// is not shown: Contents' folds, its notebook's kernel, its notices, and
// (following off) where its preview was.
//
// A tab not shown has its editor out of the page (groupview.ts takes it
// out), not hidden in it: an editor hidden in the page
// (`display: none`) did not draw a notebook's outputs that arrived
// meanwhile, and the tests find the text by `.cm-content` alone. Out of
// the page, it behaves as one left shown only if its scroll place is
// moved through every change made meanwhile (without that, Firefox and
// WebKit put it back at the top and Chromium off by the lines inserted
// above): `leave` and `back`.

import type { StateEffect } from "@codemirror/state";
import { EditorView, type ViewUpdate } from "@codemirror/view";

import type { Session } from "./editor";
import type { Filtered } from "./filtering";
import { Folds } from "./folds";
import { Notices } from "./notices";
import { KernelState } from "./power";
import type { Kind } from "./protocol";
import { Renderings } from "./rendering";
import { Stylings } from "./spans";

export class Tab {
  /** The preview's HTML, as the core's patches make it. */
  readonly renderings = new Renderings();
  /** What the note's filters made of the last of them shown. */
  filtered: Filtered | null = null;
  /** The text's styling's tokens, likewise. */
  readonly stylings = new Stylings();
  /** Contents' folded headings. */
  readonly folds = new Folds();
  /** Its notebook's kernel, as the core said it last (power.ts). */
  readonly kernel = new KernelState();
  /** The notices about its note (removed on disk, too large to show...). */
  readonly notices = new Notices();
  /** With following off: where its preview was when it was hidden (a line
   * of its text at the preview's top); null: not known. With following
   * on, the place comes from its editor. */
  previewLine: number | null = null;
  /** What had the focus in its editor when it was hidden (its text, its
   * find panel's field), for the focus to go back there; null: none. */
  focused: HTMLElement | null = null;
  /** Whether it is the window's temporary tab (VS Code's preview editor;
   * DESIGN, "Tabs inside one page", the second round): opened by a plain
   * click, replaced by the next one, its name in italics; ordinary (kept)
   * once the person changes its note, double-clicks it or moves it. At
   * most one tab of a group is (main.ts's `setTemporary`). */
  temporary = false;
  /** A CSV file's: whether its grid showed when it was hidden (its main
   * view: shown again with it, unless the person had turned to its text). */
  grid = true;
  /** Where its editor was scrolled while it is out of the page:
   * CodeMirror's snapshot, moved through each change since, and the text's
   * length it holds for. */
  private place: { snapshot: StateEffect<unknown>; length: number } | null = null;
  /** Where its caret's bottom was in its editor's box when it was hidden
   * (pixels from the box's top), if the caret was in view: in view again
   * when it shows, though the editor is shorter by then (the tab strip
   * came when a second tab opened, strip.ts; the window was resized). */
  private caretBottom: number | null = null;

  constructor(readonly session: Session) {}

  /** Its editor is taken out of the page: its scroll place kept, and
   * moved through every change that comes meanwhile (its own typing sent,
   * another page's, another program's). */
  leave(): void {
    const view = this.session.view;
    this.place = { snapshot: view.scrollSnapshot(), length: view.state.doc.length };
    const caret = view.coordsAtPos(view.state.selection.main.head);
    const box = view.scrollDOM.getBoundingClientRect();
    this.caretBottom = caret !== null && caret.top >= box.top && caret.bottom <= box.bottom ? caret.bottom - box.top : null;
    this.session.onUpdate = (u) => this.follow(u);
  }

  private follow(u: ViewUpdate): void {
    const p = this.place;
    if (p === null || !u.docChanged) return;
    // (a state made again, a reconnection's, is no change to move it
    // through: the place is lost, and the editor shows its top)
    const moved = u.startState.doc.length === p.length ? p.snapshot.map(u.changes) : undefined;
    this.place = moved === undefined ? null : { snapshot: moved, length: u.state.doc.length };
  }

  /** Its editor is back in the page: put where it was. */
  back(): void {
    const p = this.place;
    this.place = null;
    const view = this.session.view;
    const below = this.caretBottom !== null && this.caretBottom > view.scrollDOM.clientHeight;
    this.caretBottom = null;
    if (p === null || p.length !== view.state.doc.length) return;
    // (put where it was; but its caret, in view then and below the box's
    // end now, at the end)
    view.dispatch({ effects: below ? EditorView.scrollIntoView(view.state.selection.main.head, { y: "end", yMargin: 4 }) : p.snapshot });
  }

  /** Its document's path (a rename changes it). */
  get path(): string {
    return this.session.path;
  }

  get kind(): Kind {
    return this.session.kind;
  }

  get view(): EditorView {
    return this.session.view;
  }

  /** Stops following its document; its editor goes. */
  close(): void {
    this.session.close();
  }
}
