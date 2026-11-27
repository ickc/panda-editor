// The right side (DESIGN, "The sides by purpose"): what is about this note,
// one panel at a time (the preview, the history; an outline later), or
// closed. A panel is a module of its own with one interface: a name, a
// title, its command, its element, and what it does when it is shown and
// hidden. The side knows nothing of what a panel holds: a new one is one
// more entry in the list main.ts gives, nothing else changes.
//
// On a wide screen the side is the third column, its header a switch
// between the panels; closed, the editor takes the room. On a narrow one
// the side is the second pane of the switch Write / Read (layout.ts), and
// "Read" shows its panel.

import { backIfLost } from "./focus";
import { type Key, recall, remember, watch } from "./memory";

export interface Panel {
  /** Its name in the page's memory and in its command (`view.NAME`). */
  readonly name: string;
  /** Its name for people: the header's switch, the menus. */
  readonly title: string;
  /** Its element, in the right side (`#work`'s second column). */
  readonly element: HTMLElement;
  /** It is shown (the person asked for it, or the page starts with it):
   * `focus` when the person asked, from a key or a menu. */
  mount(focus: boolean): void;
  /** It is hidden (another panel, or the side closed). */
  unmount(): void;
}

const KEY: Key = "right";

export class RightSide {
  private shown: Panel | null = null;
  /** The panel the side opens with: the last shown. */
  private last: Panel;
  /** Called after the side changed (layout.ts and look.ts follow). */
  onChange: () => void = () => {};
  /** The panels the open document has none of (a file of text has no
   * preview: DESIGN, "Kinds, and files of text"). While there are some,
   * what the side does is not remembered: the page's memory stays the
   * notes'. */
  private absent = new Set<string>();

  constructor(
    private readonly body: HTMLElement,
    /** The side's header: a switch with a button for each panel. */
    private readonly head: HTMLElement,
    readonly panels: readonly Panel[],
  ) {
    this.last = panels[0]!;
    for (const p of panels) {
      p.element.hidden = true;
      const b = document.createElement("button");
      b.type = "button";
      b.dataset["panel"] = p.name;
      b.textContent = p.title;
      // (chosen with the keys, the focus goes into the panel; with the
      // pointer it stays where the person was: focus.ts)
      b.addEventListener("click", (e) => this.show(p.name, e.detail === 0));
      head.append(b);
    }
    this.start(recall(KEY));
    watch(KEY, (v) => {
      if (this.absent.size === 0) this.start(v);
    });
  }

  /** The side as the page remembers it (the notes'). */
  private start(v: string | null): void {
    if (v === "closed") this.close(false);
    else this.show(v !== null && this.find(v) !== null ? v : this.last.name, false, false);
  }

  /** The panels the open document has none of (`[]`: all). Their
   * buttons go; the side closes rather than show one of them;
   * with none absent again,
   * the side is as the page remembers it. */
  setAbsent(names: readonly string[]): void {
    const before = this.absent.size;
    this.absent = new Set(names);
    for (const b of this.head.querySelectorAll<HTMLElement>("button[data-panel]")) {
      b.hidden = this.absent.has(b.dataset["panel"] ?? "");
    }
    if (this.absent.size > 0) {
      if (this.shown !== null && this.absent.has(this.shown.name)) this.close(false);
      else this.update();
    } else if (before > 0) this.start(recall(KEY));
  }

  private find(name: string): Panel | null {
    return this.panels.find((p) => p.name === name) ?? null;
  }

  /** Whether the open document has no panel `name` (`setAbsent`). */
  isAbsent(name: string): boolean {
    return this.absent.has(name);
  }

  /** The panel shown, or null when the side is closed. */
  get current(): Panel | null {
    return this.shown;
  }

  /** The panel the side shows when it opens. */
  get next(): Panel {
    if (this.shown !== null) return this.shown;
    if (!this.absent.has(this.last.name)) return this.last;
    return this.panels.find((p) => !this.absent.has(p.name)) ?? this.last;
  }

  /** Shows the panel `name`. */
  show(name: string, focus = false, keep = true): void {
    const p = this.find(name);
    if (p === null || this.absent.has(name)) return;
    keep &&= this.absent.size === 0;
    if (this.shown !== p) {
      this.shown?.unmount();
      if (this.shown !== null) this.shown.element.hidden = true;
      this.shown = p;
      // (the side's panel for the notes is not changed by a document
      // that has fewer)
      if (this.absent.size === 0) this.last = p;
      p.element.hidden = false;
      p.mount(focus);
    } else if (focus) p.mount(true);
    if (keep) remember(KEY, p.name);
    this.update();
    // (the panel hidden held the focus)
    backIfLost();
  }

  /** Closes the side (the editor takes the room). */
  close(keep = true): void {
    keep &&= this.absent.size === 0;
    if (this.shown !== null) {
      this.shown.unmount();
      this.shown.element.hidden = true;
      this.shown = null;
    }
    if (keep) remember(KEY, "closed");
    this.update();
    backIfLost();
  }

  /** Opens the side with its last panel, or closes it. */
  toggle(focus = false): void {
    if (this.shown === null) this.show(this.next.name, focus);
    else this.close();
  }

  /** Shows the panel `name`, or closes the side if it shows it already:
   * the panel's command. */
  toggleWith(name: string): void {
    if (this.shown?.name === name) this.close();
    else this.show(name, true);
  }

  /** The panels' commands (`view.NAME`) and the side's (`view.right`). */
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
