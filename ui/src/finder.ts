// Finding a file by typing: the sidebar's filter (the tree gives way to
// the files whose path holds every word typed) and the quick-open
// (Ctrl-P or Cmd-P: a dialog that ranks the files by the characters
// typed; when no file matches, its one entry makes a note of the name
// typed). Both are WAI-ARIA comboboxes: the focus stays in the text field,
// the arrows move through the list, Enter opens, Escape leaves.

import { filterPaths, rankPaths } from "./match";
import { dirOf } from "./paths";
import { shownName } from "./tree";

/** How many files a list shows: enough to choose from, few enough to be
 * drawn at once. */
const SHOWN = 200;

/** An entry of a list that is not a file: what it says, and what choosing
 * it does. */
interface Offer {
  text: string;
  run: () => void;
}

/** A text field and the list it drives. */
class Combobox {
  private paths: string[] = [];
  private offer: Offer | null = null;
  private active = -1;
  /** The query and the paths drawn, to draw again only what changed. */
  private query = "";
  private drawn = "";
  private static count = 0;
  private readonly prefix = `option-${++Combobox.count}-`;

  constructor(
    private readonly input: HTMLInputElement,
    private readonly list: HTMLElement,
    private readonly summary: HTMLElement,
    private readonly choose: (path: string) => void,
  ) {
    input.setAttribute("role", "combobox");
    input.setAttribute("aria-autocomplete", "list");
    input.setAttribute("aria-controls", list.id);
    input.setAttribute("aria-expanded", "false");
    input.autocomplete = "off";
    input.spellcheck = false;
    list.setAttribute("role", "listbox");
    input.addEventListener("keydown", (e) => this.key(e));
    list.addEventListener("mousedown", (e) => e.preventDefault()); // keep the focus in the field
    list.addEventListener("click", (e) => {
      const li = (e.target as Element).closest<HTMLElement>('[role="option"]');
      if (li === null) return;
      if (li.dataset["offer"] !== undefined) this.offer?.run();
      else this.choose(li.dataset["path"] ?? "");
    });
  }

  /** Shows `offer` as the list's one entry (no file matches). */
  showOffer(offer: Offer, query: string): void {
    // (files made elsewhere redraw the list: the same offer stays as it
    // is, with what was said about it)
    if (this.offer !== null && query === this.query) {
      this.offer = offer;
      return;
    }
    this.paths = [];
    this.offer = offer;
    this.query = query;
    this.drawn = "";
    this.summary.textContent = "No file matches.";
    const li = document.createElement("li");
    li.id = `${this.prefix}offer`;
    li.setAttribute("role", "option");
    li.dataset["offer"] = "";
    li.className = "offer";
    li.textContent = offer.text;
    this.list.replaceChildren(li);
    this.input.setAttribute("aria-expanded", "true");
    this.active = -1;
    this.setActive(0);
  }

  /** Says something about the list (a note that could not be made). */
  say(text: string): void {
    this.summary.textContent = text;
  }

  show(paths: string[], total: number, query: string): void {
    this.offer = null;
    const shown = paths.slice(0, SHOWN);
    const sameQuery = query === this.query;
    const before = this.paths[this.active];
    this.paths = paths;
    this.query = query;
    this.summarize(paths.length, total, query);
    // Files made or removed by another program change the list while it
    // is shown: what did not change is not drawn again (a click in it
    // would be lost), and the active one stays.
    const key = shown.join("\n");
    if (key === this.drawn) return;
    this.drawn = key;
    this.list.replaceChildren(
      ...shown.map((p, i) => {
        const li = document.createElement("li");
        li.id = this.prefix + i;
        li.setAttribute("role", "option");
        li.setAttribute("aria-selected", "false");
        li.dataset["path"] = p;
        const name = document.createElement("span");
        name.className = "name";
        name.textContent = shownName(p);
        const dir = document.createElement("span");
        dir.className = "dir";
        dir.textContent = dirOf(p);
        li.append(name, dir);
        li.title = p;
        return li;
      }),
    );
    this.input.setAttribute("aria-expanded", String(shown.length > 0));
    this.active = -1;
    const kept = sameQuery && before !== undefined ? shown.indexOf(before) : -1;
    this.setActive(kept >= 0 ? kept : shown.length > 0 ? 0 : -1);
  }

  private summarize(count: number, total: number, query: string): void {
    const more = count > SHOWN ? ` (the first ${SHOWN} shown)` : "";
    this.summary.textContent =
      query === "" ? "" : count === 0 ? "No file matches." : `${count} of ${total} files${more}.`;
  }

  clear(): void {
    this.paths = [];
    this.offer = null;
    this.drawn = "";
    this.query = "";
    this.list.replaceChildren();
    this.summary.textContent = "";
    this.input.setAttribute("aria-expanded", "false");
    this.setActive(-1);
  }

  private setActive(i: number): void {
    const items = this.list.children;
    items[this.active]?.setAttribute("aria-selected", "false");
    this.active = i;
    const li = items[i];
    if (li === undefined) {
      this.input.removeAttribute("aria-activedescendant");
      return;
    }
    li.setAttribute("aria-selected", "true");
    this.input.setAttribute("aria-activedescendant", li.id);
    li.scrollIntoView({ block: "nearest" });
  }

  private key(e: KeyboardEvent): void {
    if (this.offer !== null && e.key === "Enter") {
      this.offer.run();
      e.preventDefault();
      return;
    }
    const n = Math.min(this.paths.length, SHOWN);
    switch (e.key) {
      case "ArrowDown":
        if (n > 0) this.setActive((this.active + 1) % n);
        break;
      case "ArrowUp":
        if (n > 0) this.setActive((this.active - 1 + n) % n);
        break;
      case "Enter": {
        const p = this.paths[this.active];
        if (p !== undefined) this.choose(p);
        break;
      }
      default:
        return;
    }
    e.preventDefault();
  }
}

/** The sidebar's filter: while it holds text, the list of matches takes
 * the tree's place. */
export class Filter {
  private files: string[] = [];
  private readonly box: Combobox;

  constructor(
    private readonly input: HTMLInputElement,
    list: HTMLElement,
    summary: HTMLElement,
    private readonly tree: HTMLElement,
    open: (path: string) => void,
  ) {
    this.box = new Combobox(input, list, summary, (p) => open(p));
    input.addEventListener("input", () => this.update());
    input.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && input.value !== "") {
        input.value = "";
        this.update();
        e.preventDefault();
        e.stopPropagation();
      }
    });
  }

  setFiles(files: string[]): void {
    this.files = files;
    this.update();
  }

  private update(): void {
    const q = this.input.value.trim();
    this.tree.hidden = q !== "";
    if (q === "") this.box.clear();
    else this.box.show(filterPaths(this.files, q), this.files.length, q);
  }
}

/** The quick-open dialog. */
export class QuickOpen {
  private files: string[] = [];
  private readonly box: Combobox;
  /** Where the focus was, to go back to when the dialog closes without
   * opening anything. */
  private returnTo: HTMLElement | null = null;

  constructor(
    private readonly dialog: HTMLDialogElement,
    private readonly input: HTMLInputElement,
    list: HTMLElement,
    summary: HTMLElement,
    private readonly open: (path: string) => void,
    /** Makes a note of the name typed; an error to show, or null when it
     * is made (and opened). */
    private readonly make: (name: string) => Promise<string | null> = async () => "not offered",
  ) {
    this.box = new Combobox(input, list, summary, (p) => this.choose(p));
    input.addEventListener("input", () => this.update());
    dialog.addEventListener("close", () => {
      this.returnTo?.focus();
      this.returnTo = null;
    });
    // a click on the backdrop closes it
    dialog.addEventListener("click", (e) => {
      if (e.target === dialog) dialog.close();
    });
  }

  setFiles(files: string[]): void {
    this.files = files;
    if (this.dialog.open) this.update();
  }

  show(): void {
    if (this.dialog.open) return;
    this.returnTo = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    this.input.value = "";
    this.box.clear();
    this.dialog.showModal();
    this.input.focus();
    this.update();
  }

  private choose(path: string): void {
    this.returnTo = null;
    this.dialog.close();
    this.open(path);
  }

  private update(): void {
    const q = this.input.value;
    // with nothing typed, the files in the order the vault lists them
    const ranked = q.trim() === "" ? this.files : rankPaths(this.files, q, this.files.length);
    const name = q.trim();
    if (ranked.length === 0 && name !== "") {
      const note = /\.(md|markdown)$/i.test(name) ? name : `${name}.md`;
      this.box.showOffer({ text: `Make the note ${note}`, run: () => void this.makeNote(name) }, name);
      return;
    }
    this.box.show(ranked, this.files.length, name);
  }

  private async makeNote(name: string): Promise<void> {
    const why = await this.make(name);
    if (why === null) {
      this.returnTo = null;
      this.dialog.close();
    } else if (this.dialog.open && this.input.value.trim() === name) {
      this.box.say(`Not made: ${why}`);
    }
  }
}

