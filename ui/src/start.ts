// The start screen (DESIGN, "The start screen"): in the editor's and the
// preview's place while no note is open, a library just opened or its last
// tab closed. The mark, what one can do here with its key (a new note, a
// file by its name, the manual), and the files opened last.
//
// It shows once the page has nothing to open, never while a note is on its
// way: an opening replaces it when the note is there. The files opened last
// are remembered with the library (memory.ts, `recent`); only those still
// in its list show.

import { keyHints } from "./hints";
import { icon, type IconName } from "./icons";
import { recall, remember } from "./memory";

/** The most files remembered, and shown. */
const RECENT = 6;

/** What the start screen asks of the rest of the page (main.ts gives it). */
export interface StartHost {
  /** The command's key, as the keyboard says it ("" for none). */
  key(command: string): string;
  /** Whether notes can be made here (not in the manual, read only). */
  writable(): boolean;
  /** Whether the library has the file. */
  has(path: string): boolean;
  newNote(): void;
  openByName(): void;
  manual(): void;
  open(path: string): void;
}

/** The files opened last, the last first. */
function recent(): string[] {
  try {
    const list: unknown = JSON.parse(recall("recent") ?? "[]");
    return Array.isArray(list) ? list.filter((p) => typeof p === "string") : [];
  } catch {
    return [];
  }
}

/** The file `path` is shown: the first of those opened last. */
export function opened(path: string): void {
  const before = recent();
  if (before[0] === path) return;
  remember("recent", JSON.stringify([path, ...before.filter((p) => p !== path)].slice(0, RECENT)));
}

export class StartScreen {
  constructor(
    private readonly host: StartHost,
    private readonly place: HTMLElement,
  ) {}

  get shown(): boolean {
    return !this.place.hidden;
  }

  show(): void {
    this.place.hidden = false;
    document.body.dataset["start"] = "";
    this.draw();
  }

  hide(): void {
    if (!this.shown) return;
    this.place.hidden = true;
    delete document.body.dataset["start"];
    this.place.replaceChildren();
  }

  /** Drawn again when what it shows may have changed (the list of files,
   * the keys). */
  changed(): void {
    if (this.shown) this.draw();
  }

  private draw(): void {
    const h = this.host;
    // (the focus stays on the same line when the list is drawn again)
    const had = this.place.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset["line"] : undefined;
    const mark = document.createElement("img");
    mark.src = "mark.svg";
    mark.alt = "";
    const actions = document.createElement("ul");
    if (h.writable()) actions.append(line("new", "file-plus", "New note", "", () => h.newNote()));
    actions.append(line("name", "file-text", "Open a file by name…", h.key("note.quick_open"), () => h.openByName()));
    actions.append(line("manual", "book", "Read the manual", "", () => h.manual()));
    const drawn = document.createElement("div");
    drawn.append(mark, actions);
    const files = recent().filter((p) => h.has(p));
    if (files.length > 0) {
      const title = document.createElement("h2");
      title.textContent = "Opened last";
      const list = document.createElement("ul");
      for (const p of files) list.append(line(`file:${p}`, null, p, "", () => h.open(p)));
      drawn.append(title, list);
    }
    // (left as it is when it says the same: a button replaced between the
    // press and the release loses the click, and a list of files changes as
    // often as they are saved)
    const same = drawn.childNodes.length === this.place.childNodes.length && [...drawn.childNodes].every((n, i) => n.isEqualNode(this.place.childNodes[i] ?? null));
    if (same) return;
    this.place.replaceChildren(...drawn.childNodes);
    if (had !== undefined) [...this.place.querySelectorAll<HTMLElement>("button")].find((b) => b.dataset["line"] === had)?.focus();
  }
}

/** A line: its icon, its words (a file's folder quieter than its name) and
 * its key. */
function line(id: string, image: IconName | null, words: string, key: string, run: () => void): HTMLElement {
  const b = document.createElement("button");
  b.type = "button";
  b.dataset["line"] = id;
  if (image !== null) b.append(icon(image));
  const label = document.createElement("span");
  label.className = "label";
  if (image === null) {
    const name = words.lastIndexOf("/") + 1;
    const dir = document.createElement("span");
    dir.className = "dir";
    dir.textContent = words.slice(0, name);
    label.append(dir, words.slice(name).replace(/\.md$/i, ""));
    b.title = words;
  } else label.textContent = words;
  b.append(label);
  if (key !== "" && keyHints()) {
    const k = document.createElement("span");
    k.className = "keys";
    k.textContent = key;
    b.append(k);
  }
  b.addEventListener("click", run);
  const li = document.createElement("li");
  li.append(b);
  return li;
}
