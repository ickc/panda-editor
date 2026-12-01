// Where a group of tabs is shown (DESIGN, "Tabs inside one page"): the one
// place that puts a tab on screen and takes it away again without closing
// it. A tab (tab.ts) knows nothing of where it is shown and a group
// (tabs.ts) is only an order and a current tab; this is given the group
// and the window's parts it shows its current tab with:
//
// - the tab's editor in `#editor` (the only editor in the page: a tab
//   not shown has its editor out of the page, its scroll place kept and
//   moved through the changes made meanwhile, tab.ts);
// - the one preview frame (`#preview`) filled again from the tab's last
//   rendering, and, following off, put where it was when the tab was
//   hidden (following on, the editor gives the place, as always);
// - following and Contents (with the tab's folds) attached to its editor,
//   and its editor's updates passed on to them;
// - the bar's kernel line showing its kernel's state (power.ts);
// - its notices raised on the status line (notices.ts);
// - what the window says of it (main.ts's `label`): the bar's name and
//   kind, the title, the tree's row, the address, the history panel, the
//   note remembered as last.
//
// `hide` takes all of it away again; the tab keeps what is its own. What
// is the window's stays as it is: the sidebars, the preview shown or
// hidden, Hide markup, following on or off, trust, the live panel, the
// table editor (their callers close those two), the status line.
//
// Only erasable TypeScript and type imports, so that Node can run the
// tests on this file as it is, with stand-ins for the page's parts.

import type { ViewUpdate } from "@codemirror/view";

import type { Contents } from "./contents";
import type { Follow } from "./follow";
import type { NoticeLine } from "./notices";
import type { Power } from "./power";
import type { Preview } from "./preview";
import type { Kind } from "./protocol";
import type { Tab } from "./tab";
import type { TabGroup } from "./tabs";

/** The window's parts a group's tab is shown with (main.ts gives them). */
export interface GroupPlace {
  /** Where the tab's editor goes (`#editor`). */
  editor: HTMLElement;
  preview: Pick<Preview, "show" | "clear">;
  following: Pick<Follow, "attach" | "detach" | "isOn" | "editorUpdated" | "previewLine" | "restorePreview">;
  contents: Pick<Contents, "attach" | "editorUpdated">;
  power: Pick<Power, "show">;
  /** The status line's states. */
  line: NoticeLine;
  /** The page's layout for a kind of document (a file of text has no
   * preview and no Contents). */
  kind(kind: Kind): void;
  /** What the window says of the tab shown, or (null) of none. */
  label(tab: Tab | null): void;
  /** An update of the editor shown, for the window's other parts that
   * follow it (the table editor). */
  updated(u: ViewUpdate): void;
}

export class GroupView {
  private readonly group: TabGroup<Tab>;
  private readonly place: GroupPlace;
  private showing: Tab | null = null;

  constructor(group: TabGroup<Tab>, place: GroupPlace) {
    this.group = group;
    this.place = place;
  }

  /** The tab on screen, if any. */
  get shown(): Tab | null {
    return this.showing;
  }

  /** Shows `tab`, one of the group's, as its current tab (the one shown
   * before is hidden first); null: none, the window says so. */
  show(tab: Tab | null): void {
    if (tab === this.showing && tab !== null) return;
    // (one of the group's, or this throws before anything changed)
    if (tab !== null) this.group.show(tab);
    this.hide();
    if (tab === null) {
      this.place.label(null);
      return;
    }
    this.showing = tab;
    const p = this.place;
    p.kind(tab.kind);
    // (made in it, it is there already: moved, an editor loses its scroll)
    const dom = tab.view.dom;
    if (p.editor.firstChild !== dom || dom.nextSibling !== null) p.editor.replaceChildren(dom);
    tab.back();
    p.following.attach(tab.view);
    p.contents.attach(tab.view, tab.kind, tab.folds);
    tab.session.onUpdate = (u) => {
      p.following.editorUpdated(u);
      p.updated(u);
      p.contents.editorUpdated(u);
    };
    p.power.show(tab);
    const r = tab.renderings.current;
    if (r !== null) {
      p.preview.show(tab.path, r.html, r.blocks);
      if (!p.following.isOn && tab.previewLine !== null) p.following.restorePreview(tab.previewLine);
    }
    tab.notices.raiseOn(p.line);
    p.label(tab);
  }

  /** Takes the tab shown off the screen, without closing it: what it
   * keeps stays its own. What the window says of it stays until another
   * tab (or none) is shown. */
  hide(): void {
    const tab = this.showing;
    if (tab === null) return;
    const p = this.place;
    tab.previewLine = p.following.isOn ? null : (p.following.previewLine() ?? tab.previewLine);
    tab.leave();
    p.following.detach();
    p.contents.attach(null, "markdown");
    p.power.show(null);
    p.editor.replaceChildren();
    p.preview.clear();
    tab.notices.clearFrom(p.line);
    this.showing = null;
  }

  /** A notice about `tab`'s note (notices.ts), "" when it is no longer
   * true: kept by the tab, and on the status line while it is shown. */
  notice(tab: Tab, key: string, text: string): void {
    tab.notices.raise(key, text);
    if (tab !== this.showing) return;
    if (text === "") this.place.line.clear(key);
    else this.place.line.raise(key, text);
  }
}
