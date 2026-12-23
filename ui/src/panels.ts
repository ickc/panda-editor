// The preview's pane and the right sidebar (DESIGN, "The sides by
// purpose"): the right sidebar is as the left one, on the other side, and
// the preview's pane as the editor's.
//
// - The preview is a pane of its own, beside the editor's, shown or
//   hidden (`PreviewSwitch`); hidden on a wide window, the editor takes
//   the room with a measure to read.
// - The right sidebar holds what is about this note besides its text, one
//   panel at a time (Contents, History), or is closed (`RightSidebar`). A
//   panel is a module of its own with one interface: a name, a title, its
//   element, and what it does when it is shown and hidden. The sidebar
//   knows nothing of what a panel holds: a new one is one more entry in
//   the list main.ts gives.
//
// On a wide screen the sidebar is the last column, its header a switch
// between the panels. On a narrow one it is a drawer from the right, as
// the files are a drawer from the left (layout.ts draws the scrim), and
// what it does there is not remembered: the wide window's state is.

import { backIfLost } from "./focus";
import { icon, type IconName } from "./icons";
import { type Key, recall, remember, watch } from "./memory";

export interface Panel {
  /** Its name in the page's memory and in its command (`view.NAME`). */
  readonly name: string;
  /** Its name for people: the header's switch, the menus. */
  readonly title: string;
  /** Its icon, in the header's switch. */
  readonly icon: IconName;
  /** Its element, in the right sidebar. */
  readonly element: HTMLElement;
  /** It is shown (the person asked for it, or the page starts with it):
   * `focus` when the person asked, from a key or a menu. */
  mount(focus: boolean): void;
  /** It is hidden (another panel, or the sidebar closed). */
  unmount(): void;
}

const KEY: Key = "panel";

export class RightSidebar {
  private shown: Panel | null = null;
  /** The panel the sidebar opens with: the last shown. */
  private last: Panel;
  /** Called after the sidebar changed (layout.ts and main.ts follow). */
  onChange: () => void = () => {};
  /** The panels the open document has none of (a file of text has no
   * contents: DESIGN, "Kinds, and files of text"). While there are some,
   * what the sidebar does is not remembered: the page's memory stays the
   * notes'. */
  private absent = new Set<string>();
  /** On a narrow screen the sidebar is a drawer, opened for a moment:
   * nothing it does is remembered, and it starts closed. */
  private passing: boolean;

  constructor(
    private readonly body: HTMLElement,
    /** The sidebar's header: a switch with a button for each panel. */
    private readonly head: HTMLElement,
    readonly panels: readonly Panel[],
    narrow: boolean,
  ) {
    this.last = panels[0]!;
    this.passing = narrow;
    for (const p of panels) {
      p.element.hidden = true;
      const b = document.createElement("button");
      b.type = "button";
      b.dataset["panel"] = p.name;
      // (its icon; the one shown has its words beside it, the others keep
      // theirs for a screen reader and as the tooltip: the style sheet)
      const words = document.createElement("span");
      words.className = "words";
      words.textContent = p.title;
      b.append(icon(p.icon), words);
      b.title = p.title;
      // (chosen with the keys, the focus goes into the panel; with the
      // pointer it stays where the person was: focus.ts)
      b.addEventListener("click", (e) => this.show(p.name, e.detail === 0));
      head.append(b);
    }
    this.start(narrow ? "closed" : recall(KEY));
    watch(KEY, (v) => {
      if (this.absent.size === 0 && !this.passing) this.start(v);
    });
  }

  /** The sidebar as the page remembers it; a new device's is closed. */
  private start(v: string | null): void {
    if (v === null || v === "closed") this.close(false);
    else this.show(this.find(v) !== null ? v : this.last.name, false, false);
  }

  /** The screen became narrow (the sidebar a drawer, closed) or wide (as
   * remembered). */
  setNarrow(narrow: boolean): void {
    if (narrow === this.passing) return;
    this.passing = narrow;
    if (narrow) this.close(false);
    else if (this.absent.size === 0) this.start(recall(KEY));
  }

  /** The panels the open document has none of (`[]`: all). Their
   * buttons go; the sidebar closes rather than show one of them;
   * with none absent again,
   * it is as the page remembers it. */
  setAbsent(names: readonly string[]): void {
    const before = this.absent.size;
    this.absent = new Set(names);
    for (const b of this.head.querySelectorAll<HTMLElement>("button[data-panel]")) {
      b.hidden = this.absent.has(b.dataset["panel"] ?? "");
    }
    if (this.absent.size > 0) {
      if (this.shown !== null && this.absent.has(this.shown.name)) this.close(false);
      else this.update();
    } else if (before > 0 && !this.passing) this.start(recall(KEY));
    else this.update();
  }

  private find(name: string): Panel | null {
    return this.panels.find((p) => p.name === name) ?? null;
  }

  /** Whether the open document has no panel `name` (`setAbsent`). */
  isAbsent(name: string): boolean {
    return this.absent.has(name);
  }

  /** The panel shown, or null when the sidebar is closed. */
  get current(): Panel | null {
    return this.shown;
  }

  /** The panel the sidebar shows when it opens. */
  get next(): Panel {
    if (this.shown !== null) return this.shown;
    if (!this.absent.has(this.last.name)) return this.last;
    return this.panels.find((p) => !this.absent.has(p.name)) ?? this.last;
  }

  /** Shows the panel `name`. */
  show(name: string, focus = false, keep = true): void {
    const p = this.find(name);
    if (p === null || this.absent.has(name)) return;
    keep &&= this.absent.size === 0 && !this.passing;
    if (this.shown !== p) {
      this.shown?.unmount();
      if (this.shown !== null) this.shown.element.hidden = true;
      this.shown = p;
      // (the sidebar's panel for the notes is not changed by a document
      // that has fewer)
      if (this.absent.size === 0) this.last = p;
      p.element.hidden = false;
      // (shown before it is filled: a panel measures what it draws)
      this.update();
      p.mount(focus);
    } else if (focus) p.mount(true);
    if (keep) remember(KEY, p.name);
    this.update();
    // (the panel hidden held the focus)
    backIfLost();
  }

  /** Closes the sidebar. */
  close(keep = true): void {
    keep &&= this.absent.size === 0 && !this.passing;
    if (this.shown !== null) {
      this.shown.unmount();
      this.shown.element.hidden = true;
      this.shown = null;
    }
    if (keep) remember(KEY, "closed");
    this.update();
    backIfLost();
  }

  /** Opens the sidebar with its last panel, or closes it. */
  toggle(focus = false): void {
    if (this.shown === null) this.show(this.next.name, focus);
    else this.close();
  }

  /** Shows the panel `name`, or closes the sidebar if it shows it
   * already: the panel's command, and its item in Panda's menu ("chosen
   * again, it toggles"). */
  toggleWith(name: string, focus = true): void {
    if (this.shown?.name === name) this.close();
    else this.show(name, focus);
  }

  /** The panels' commands (`view.NAME`) and the sidebar's (`view.right`). */
  commands(): Record<string, () => boolean> {
    const out: Record<string, () => boolean> = {
      "view.right": () => {
        this.toggle(true);
        return true;
      },
    };
    for (const p of this.panels) {
      out[`view.${p.name}`] = () => {
        this.toggleWith(p.name);
        return true;
      };
    }
    return out;
  }

  private update(): void {
    this.body.dataset["right"] = this.shown?.name ?? "closed";
    for (const b of this.head.querySelectorAll<HTMLElement>("button[data-panel]")) {
      b.setAttribute("aria-pressed", String(b.dataset["panel"] === this.shown?.name));
    }
    this.onChange();
  }
}

/** The preview's pane shown or hidden on a wide window (`view.preview`;
 * remembered). On a narrow screen the switch Write / Read shows it,
 * whatever this says. A document with no preview (a file of text, a CSV
 * file) has it hidden, and that is not remembered. */
export class PreviewSwitch {
  private on: boolean;
  private absent = false;
  /** Called after it changed (main.ts: the bar's button, the menu). */
  onChange: () => void = () => {};

  constructor(
    private readonly body: HTMLElement,
    /** Called when the pane is shown again: the preview is placed. */
    private readonly mounted: () => void,
  ) {
    this.on = recall("preview") !== "hidden";
    watch("preview", (v) => this.set(v !== "hidden", false));
    this.update(false);
  }

  /** Whether the person has the preview on (its button pressed). */
  get isOn(): boolean {
    return this.on;
  }

  /** Whether the open document has a preview. */
  get isAbsent(): boolean {
    return this.absent;
  }

  /** Whether the pane shows on a wide window. */
  get shown(): boolean {
    return this.on && !this.absent;
  }

  setAbsent(absent: boolean): void {
    if (absent === this.absent) return;
    const was = this.shown;
    this.absent = absent;
    this.update(was);
  }

  /** Shows or hides it, and remembers. */
  set(on: boolean, keep = true): void {
    const was = this.shown;
    this.on = on;
    if (keep) remember("preview", on ? "shown" : "hidden");
    this.update(was);
    backIfLost();
  }

  toggle(): void {
    this.set(!this.on);
  }

  private update(was: boolean): void {
    this.body.dataset["preview"] = this.shown ? "shown" : "hidden";
    if (this.shown && !was) this.mounted();
    this.onChange();
  }
}
