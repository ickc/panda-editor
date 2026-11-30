// A tab (DESIGN, "Tabs inside one page"): one open document's state in
// the page, apart from where it is shown (a group shows it: tabs.ts, and
// groupview.ts puts it on screen). Its sync with the core and its editor
// (`Session`, editor.ts); what the core sent of it last, kept whole for
// the next patch and for when it shows again: its rendering and its
// styling's tokens; and what the page shows of it that it keeps while it
// is not shown: Contents' folds, its notebook's kernel, its notices, and
// (following off) where its preview was.

import type { EditorView } from "@codemirror/view";

import type { Session } from "./editor";
import { Folds } from "./folds";
import { Notices } from "./notices";
import { KernelState } from "./power";
import type { Kind } from "./protocol";
import { Renderings } from "./rendering";
import { Stylings } from "./spans";

export class Tab {
  /** The preview's HTML, as the core's patches make it. */
  readonly renderings = new Renderings();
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

  constructor(readonly session: Session) {}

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
