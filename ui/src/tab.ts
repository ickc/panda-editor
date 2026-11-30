// A tab (DESIGN, "Tabs inside one page"): one open document's state in
// the page, apart from where it is shown (a group shows it: tabs.ts). Its
// sync with the core and its editor (`Session`, editor.ts), and what the
// core sent of it last, kept whole for the next patch: its rendering and
// its styling's tokens.
//
// Not yet here (the next step's): its preview's place, Contents' folds,
// its notebook's kernel, its notices; they are the page's, for the one
// tab it has.

import type { EditorView } from "@codemirror/view";

import type { Session } from "./editor";
import type { Kind } from "./protocol";
import { Renderings } from "./rendering";
import { Stylings } from "./spans";

export class Tab {
  /** The preview's HTML, as the core's patches make it. */
  readonly renderings = new Renderings();
  /** The text's styling's tokens, likewise. */
  readonly stylings = new Stylings();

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
