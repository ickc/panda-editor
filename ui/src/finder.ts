// Finding a file by typing: the sidebar's filter (the tree gives way to
// the files whose path holds every word typed) and the quick-open
// (Ctrl-P or Cmd-P: a dialog that ranks the files by the characters
// typed; when no file matches, its one entry makes a note of the name
// typed). Both are WAI-ARIA comboboxes: the focus stays in the text field,
// the arrows move through the list, Enter opens, Escape leaves.
//
// The quick-open also searches the notes' text (Ctrl-Shift-F or
// Cmd-Shift-F, or its "Text" switch): the files whose path holds the
// phrase, then the lines found by the core (`search`), each a choice of
// the same list, which opens the note at that line.
//
// With two notes or more open (DESIGN, "Tabs inside one page"), the open
// ones come first, marked; choosing one shows its tab, and each has a ×
// (or Shift-Delete on the one chosen) that closes its tab and leaves the
// list open: a phone's way to its tabs, where there is no strip, and the
// same on every screen. Command-Enter
// (Ctrl-Enter elsewhere), or a choice made after `tab.new`, opens the file
// in a new tab.
//
// And it lists the commands (Ctrl-Shift-P or Cmd-Shift-P, or F1: DESIGN,
// "The command list"): each by its name for people, its keys beside it,
// the list narrowed by the words typed, Enter running the one chosen.

import { fileIcon } from "./fileicons";
import { focusBack, here, present } from "./focus";
import { keyHints } from "./hints";
import { icon } from "./icons";
import { newTabHeld } from "./keymap";
import { kindOfName, madeName } from "./kinds";
import { filterPaths, rankPaths } from "./match";
import { dirOf } from "./paths";
import type { SearchAnswer, SearchHit } from "./protocol";
import { shownName } from "./tree";

/** How many files a list shows: enough to choose from, few enough to be
 * drawn at once. */
const SHOWN = 200;
/** How many files a search of the text shows above the lines found. */
const NAMES_WITH_TEXT = 5;
/** The pause in typing before the text is searched, and the shortest
 * query searched (in characters). */
const SEARCH_DELAY_MS = 150;
const SEARCH_MIN = 2;

/** An entry of a list that is not a file: what it says, and what choosing
 * it does. */
interface Offer {
  text: string;
  /** `newTab`: chosen with Command (Ctrl) held. */
  run: (newTab: boolean) => void;
}

/** A choice of a list: a file, a line found in one, or a command (its
 * name is the `path`). */
export interface Choice {
  path: string;
  hit?: SearchHit;
  command?: { title: string; keys: string };
  /** A file open in a tab of this page. */
  open?: boolean;
  /** Its tab is the temporary one (main.ts): its name in italics. */
  temporary?: boolean;
  /** Not a file: the row that searches the notes not on this device too
   * (this many: DESIGN, "Coordinated reads and saves"). */
  fetch?: number;
}

const keyOf = (c: Choice) =>
  c.fetch !== undefined ? `\nfetch ${c.fetch}` : c.hit === undefined ? c.path : `${c.path}\n${c.hit.line}\n${c.hit.text}`;

/** A text field and the list it drives. */
class Combobox {
  private choices: Choice[] = [];
  private offer: Offer | null = null;
  private active = -1;
  /** The query and the choices drawn, to draw again only what changed. */
  private query = "";
  private drawn = "";
  /** What `say` said of the list drawn, kept while it is drawn again the
   * same (files made elsewhere draw it again: the words stay). */
  private said: string | null = null;
  private static count = 0;
  private readonly prefix = `option-${++Combobox.count}-`;

  constructor(
    private readonly input: HTMLInputElement,
    private readonly list: HTMLElement,
    private readonly summary: HTMLElement,
    /** `newTab`: the choice was made with Command (Ctrl) held. */
    private readonly choose: (c: Choice, newTab: boolean) => void,
    /** Closes an open file's tab (its × or Shift-Delete); whether it
     * closed. The list is drawn again by then. */
    private readonly closeTab: ((c: Choice) => boolean) | null = null,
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
      if ((e.target as Element).closest(".close-tab") !== null) this.closeAt(Number(li.dataset["index"]));
      else if (li.dataset["offer"] !== undefined) this.offer?.run(newTabHeld(e));
      else {
        const c = this.choices[Number(li.dataset["index"])];
        if (c !== undefined) this.choose(c, newTabHeld(e));
      }
    });
  }

  /** The files' list is still arriving (a library's first opening):
   * "no file matches" is said to be so far only. */
  arriving = false;

  /** What is said when no file matches. */
  private none(): string {
    return this.arriving ? "No file matches so far: the library’s list is still arriving." : "No file matches.";
  }

  /** Shows `offer` as the list's one entry (no file matches). */
  showOffer(offer: Offer, query: string): void {
    // (files made elsewhere redraw the list: the same offer stays as it
    // is, with what was said about it)
    if (this.offer !== null && query === this.query) {
      this.offer = offer;
      // (the list whole now: "so far" goes)
      if (this.said === null) this.summary.textContent = this.none();
      return;
    }
    this.choices = [];
    this.offer = offer;
    this.query = query;
    this.drawn = "";
    this.said = null;
    this.summary.textContent = this.none();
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
    this.said = text;
  }

  /** Shows files, `total` of them in all; those of `open` marked open,
   * `temporary` marked the temporary tab. */
  show(paths: string[], total: number, query: string, open: ReadonlySet<string> = new Set(), temporary = ""): void {
    this.showChoices(
      paths.slice(0, SHOWN).map((path) => (open.has(path) ? { path, open: true, ...(path === temporary ? { temporary: true } : {}) } : { path })),
      query === ""
        ? ""
        : paths.length === 0
          ? this.none()
          : `${paths.length} of ${total} files${this.arriving ? " listed so far" : ""}${paths.length > SHOWN ? ` (the first ${SHOWN} shown)` : ""}.`,
      query,
    );
  }

  /** Shows `choices`, with `summary` above them. */
  showChoices(choices: Choice[], summary: string, query: string): void {
    this.offer = null;
    const sameQuery = query === this.query;
    const before = this.choices[this.active];
    const beforeKey = before === undefined ? null : keyOf(before);
    this.choices = choices;
    this.query = query;
    this.summary.textContent = summary;
    // Files made or removed by another program change the list while it
    // is shown: what did not change is not drawn again (a click in it
    // would be lost), and the active one stays.
    const keys = choices.map((c) => keyOf(c) + (c.open === true ? "\nopen" : "") + (c.temporary === true ? "\ntemporary" : ""));
    const key = keys.join("\n\n");
    if (key === this.drawn) {
      if (this.said !== null && sameQuery) this.summary.textContent = this.said;
      return;
    }
    this.drawn = key;
    this.said = null;
    let firstHit = true;
    this.list.replaceChildren(
      ...choices.map((c, i) => {
        const li = document.createElement("li");
        li.id = this.prefix + i;
        li.setAttribute("role", "option");
        li.setAttribute("aria-selected", "false");
        li.dataset["path"] = c.path;
        li.dataset["index"] = String(i);
        if (c.fetch !== undefined) {
          // (the notes iCloud Drive has not downloaded: searched only when
          // asked, since each is fetched first)
          const name = document.createElement("span");
          name.className = "name";
          name.append(icon("cloud-download"), `Search the ${c.fetch === 1 ? "note" : `${c.fetch} notes`} not downloaded too`);
          const dir = document.createElement("span");
          dir.className = "dir";
          dir.textContent = "fetched first: it takes a while";
          li.append(name, dir);
          li.classList.add("fetch");
        } else if (c.command !== undefined) {
          const name = document.createElement("span");
          name.className = "name";
          name.textContent = c.command.title;
          const keys = document.createElement("span");
          keys.className = "dir keys";
          // (none with no keyboard: hints.ts)
          keys.textContent = keyHints() ? c.command.keys : "";
          li.append(name, keys);
          li.classList.add("command");
        } else if (c.hit === undefined) {
          const name = document.createElement("span");
          name.className = "name";
          name.append(icon(fileIcon(c.path, kindOfName(c.path))), shownName(c.path));
          li.classList.add("file");
          const dir = document.createElement("span");
          dir.className = "dir";
          dir.textContent = dirOf(c.path);
          li.append(name, dir);
          li.title = c.path;
          if (c.open === true) {
            // (an open tab: its words say so, for the eyes and for a screen
            // reader alike)
            const mark = document.createElement("span");
            mark.className = "open-mark";
            // (the temporary tab: its name in italics, as in the strip, and
            // said)
            mark.textContent = c.temporary === true ? "open, temporary" : "open";
            name.append(mark);
            li.classList.add("open-tab");
            li.classList.toggle("temporary", c.temporary === true);
            li.title = `${c.path} (${mark.textContent})`;
            if (this.closeTab !== null) {
              // (the pointer's and a finger's; the keys' is Shift-Delete,
              // the option's own name says the rest)
              const close = document.createElement("span");
              close.className = "close-tab";
              close.setAttribute("aria-hidden", "true");
              close.title = `Close the tab of ${c.path} (Shift-Delete)`;
              close.append(icon("x"));
              li.append(close);
              li.title = `${c.path} (${mark.textContent}; Shift-Delete closes its tab)`;
            }
          }
        } else {
          const h = c.hit;
          li.dataset["line"] = String(h.line);
          li.classList.add("hit");
          if (firstHit && i > 0) li.classList.add("first-hit");
          firstHit = false;
          const text = document.createElement("span");
          text.className = "text";
          const mark = document.createElement("mark");
          mark.textContent = h.text.slice(h.at, h.at + h.len);
          text.append(h.text.slice(0, h.at), mark, h.text.slice(h.at + h.len));
          const where = document.createElement("span");
          where.className = "dir";
          where.textContent = `${c.path}, line ${h.line}`;
          li.append(text, where);
          li.title = `${c.path}, line ${h.line}`;
        }
        return li;
      }),
    );
    this.input.setAttribute("aria-expanded", String(choices.length > 0));
    this.active = -1;
    const kept = sameQuery && beforeKey !== null ? choices.map(keyOf).indexOf(beforeKey) : -1;
    this.setActive(kept >= 0 ? kept : choices.length > 0 ? 0 : -1);
  }

  clear(): void {
    this.choices = [];
    this.offer = null;
    this.drawn = "";
    this.said = null;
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

  /** Closes the tab of the open file at `i`; the one after it (or the
   * last) is then the one chosen. */
  private closeAt(i: number): void {
    const c = this.choices[i];
    if (c?.open !== true || this.closeTab === null || !this.closeTab(c)) return;
    if (this.choices.length > 0) this.setActive(Math.min(i, this.choices.length - 1));
  }

  private key(e: KeyboardEvent): void {
    if (e.key === "Delete" && e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey && this.choices[this.active]?.open === true) {
      this.closeAt(this.active);
      e.preventDefault();
      return;
    }
    if (this.offer !== null && e.key === "Enter") {
      this.offer.run(newTabHeld(e));
      e.preventDefault();
      return;
    }
    const n = this.choices.length;
    switch (e.key) {
      case "ArrowDown":
        if (n > 0) this.setActive((this.active + 1) % n);
        break;
      case "ArrowUp":
        if (n > 0) this.setActive((this.active - 1 + n) % n);
        break;
      case "Enter": {
        const c = this.choices[this.active];
        if (c !== undefined) this.choose(c, newTabHeld(e));
        break;
      }
      default:
        return;
    }
    e.preventDefault();
  }
}

/** `text` as it is looked for: no capitals, and an apostrophe as the
 * keyboard types it (the titles have the typographic one). */
function plain(text: string): string {
  return text.toLowerCase().replaceAll("’", "'");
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
    open: (path: string, newTab: boolean) => void,
  ) {
    this.box = new Combobox(input, list, summary, (c, newTab) => open(c.path, newTab));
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

  /** `arriving`: the list is still arriving (`Combobox.arriving`). */
  setFiles(files: string[], arriving = false): void {
    this.files = files;
    this.box.arriving = arriving;
    this.update();
  }

  private update(): void {
    const q = this.input.value.trim();
    this.tree.hidden = q !== "";
    if (q === "") this.box.clear();
    else this.box.show(filterPaths(this.files, q), this.files.length, q);
  }
}

/** What the quick-open finds: files by their names, the notes' text, or
 * the commands. */
export type Finding = "names" | "text" | "commands";

/** A command as the list shows it. */
export interface Listed {
  name: string;
  title: string;
  keys: string;
}

/** What the quick-open needs of the page. */
export interface QuickOpenActions {
  /** Opens a file: in the current tab, or (`newTab`) in a new one. */
  open: (path: string, newTab: boolean) => void;
  /** Opens a note at a line found. */
  openAt: (hit: SearchHit, newTab: boolean) => void;
  /** Makes a note of the name typed; an error to show, or null when it
   * is made (and opened). */
  make: (name: string, newTab: boolean) => Promise<string | null>;
  /** The files open in tabs, in their order. */
  openTabs: () => readonly string[];
  /** The file of the temporary tab ("" for none). */
  temporaryTab: () => string;
  /** Closes the tab of `path` (nothing is asked); whether it closed. */
  closeTab: (path: string) => boolean;
  /** The current tab's text: where the focus goes back to when the list
   * closes, if it was in the text of a tab closed meanwhile. */
  text: () => HTMLElement | null;
  /** Searches the notes' text (the core's `search`; `fetch`: the notes
   * not on this device too, fetched first). */
  search: (query: string, fetch: boolean) => Promise<SearchAnswer>;
  /** Every command, in the order listed. */
  commands: () => Listed[];
  /** Runs a command (the focus is back where it was). */
  run: (name: string) => void;
}

/** The quick-open dialog. */
export class QuickOpen {
  private files: string[] = [];
  private readonly box: Combobox;
  /** Where the focus was, to go back to when the dialog closes without
   * opening anything. */
  private returnTo: HTMLElement | null = null;
  private finding: Finding = "names";
  /** The commands, as listed when the list opened. */
  private listed: Listed[] = [];
  /** The search waiting for a pause in typing. */
  private timer: ReturnType<typeof setTimeout> | null = null;
  /** The newest search asked: an answer to an older one is dropped. */
  private asked = 0;
  /** The newest answer, and the query it answers. */
  private answer: { query: string; found: SearchAnswer } | null = null;
  /** The query whose search was asked to fetch the notes not on this
   * device too, while it runs. */
  private fetching: string | null = null;
  /** Whether what is chosen opens in a new tab (`tab.new`). */
  private newTab = false;
  /** The files' list is still arriving. */
  private arriving = false;

  constructor(
    private readonly dialog: HTMLDialogElement,
    private readonly input: HTMLInputElement,
    private readonly list: HTMLElement,
    summary: HTMLElement,
    private readonly textSwitch: HTMLButtonElement,
    private readonly actions: QuickOpenActions,
  ) {
    this.box = new Combobox(
      input,
      list,
      summary,
      (c, newTab) => this.choose(c, newTab),
      (c) => this.closeTab(c.path),
    );
    input.addEventListener("input", () => this.update());
    dialog.addEventListener("close", () => {
      this.stopSearch();
      this.back()?.focus();
      this.returnTo = null;
    });
    // a click on the backdrop closes it
    dialog.addEventListener("click", (e) => {
      if (e.target === dialog) dialog.close();
    });
    textSwitch.addEventListener("click", () => {
      this.setFinding(this.finding === "text" ? "names" : "text");
      this.input.focus();
    });
  }

  /** `arriving`: the list is still arriving (`Combobox.arriving`). */
  setFiles(files: string[], arriving = false): void {
    this.files = files;
    this.arriving = arriving;
    this.box.arriving = arriving;
    if (this.dialog.open) this.update();
  }

  /** Opens the dialog finding `finding`; when it is open, it switches to
   * it, keeping what was typed. `query` (the text's selection) is put in
   * the field, selected. `newTab`: the file chosen opens in a new tab
   * (`tab.new`); Escape opens nothing, so no tab is ever empty. */
  show(finding: Finding = "names", query = "", newTab = false): void {
    if (this.dialog.open) {
      this.newTab = newTab;
      if (finding === "commands") this.listed = this.actions.commands();
      this.setFinding(finding);
      if (query !== "") this.fill(query);
      return;
    }
    this.newTab = newTab;
    this.returnTo = here();
    this.input.value = "";
    if (finding === "commands") this.listed = this.actions.commands();
    this.box.clear();
    this.answer = null;
    this.dialog.showModal();
    this.input.focus();
    this.setFinding(finding);
    if (query !== "") this.fill(query);
  }

  private fill(query: string): void {
    this.input.value = query;
    this.input.select();
    this.update();
  }

  private setFinding(finding: Finding): void {
    this.finding = finding;
    const text = finding === "text";
    const commands = finding === "commands";
    this.textSwitch.setAttribute("aria-pressed", String(text));
    this.textSwitch.hidden = commands;
    const where = this.newTab ? " in a new tab" : "";
    this.dialog.setAttribute("aria-label", commands ? "Run a command" : text ? `Search the notes’ text${where}` : `Open a file${where}`);
    this.input.setAttribute("aria-label", commands ? "Words of a command’s name" : text ? "Words to find in the notes" : "File name or path");
    this.input.placeholder = commands ? "Type words of a command’s name" : text ? "Type words to find in every note" : "Type part of a file’s name or path";
    this.list.setAttribute("aria-label", commands ? "Commands" : "Files");
    this.update();
  }

  /** Where the focus goes back: where the person was when the list
   * opened (an item of the files' tree drawn again since: the item now). */
  private back(): HTMLElement | null {
    if (this.returnTo !== null) this.returnTo = present(this.returnTo);
    return this.returnTo;
  }

  /** Closes the tab of `path`, the list kept open and drawn again. */
  private closeTab(path: string): boolean {
    if (!this.actions.closeTab(path)) return false;
    // (the focus was in the text of the tab closed: the text shown now)
    if (this.back()?.isConnected === false) this.returnTo = this.actions.text();
    this.update();
    this.box.say(`The tab of ${path} is closed.`);
    return true;
  }

  private choose(c: Choice, held: boolean): void {
    if (c.fetch !== undefined) {
      // the same query again, the notes not on the device fetched first
      const q = this.input.value.trim();
      this.stopSearch();
      this.answer = null;
      this.fetching = q;
      this.drawText(q);
      void this.search(q, true);
      return;
    }
    const newTab = held || this.newTab;
    if (c.command !== undefined) {
      // (the focus back where it was first, for the command to act there)
      const back = this.back();
      this.returnTo = null;
      this.dialog.close();
      back?.focus();
      this.actions.run(c.path);
      return;
    }
    // (where the person was, as for a command: the browser gives the
    // focus to the bar's name clicked, or, in Safari, to nothing; a tab
    // shown then takes it in its text if they were in the text)
    const back = this.back();
    this.returnTo = null;
    this.dialog.close();
    if (back !== null && back.isConnected) focusBack(back);
    if (c.hit === undefined) this.actions.open(c.path, newTab);
    else this.actions.openAt(c.hit, newTab);
  }

  private update(): void {
    if (this.finding === "commands") {
      this.stopSearch();
      // every word typed in the name (or the command's own name)
      const words = plain(this.input.value).split(/\s+/).filter((w) => w !== "");
      const found = this.listed.filter((c) => words.every((w) => plain(`${c.title} ${c.name}`).includes(w)));
      const q = words.join(" ");
      this.box.showChoices(
        found.map((c) => ({ path: c.name, command: { title: c.title, keys: c.keys } })),
        found.length === 0 ? "No command’s name holds those words." : q === "" ? "" : `${found.length} of ${this.listed.length} commands.`,
        q,
      );
      return;
    }
    if (this.finding === "text") {
      this.updateText();
      return;
    }
    this.stopSearch();
    const q = this.input.value;
    // with nothing typed, the files in the order the library lists them;
    // with two open or more, the open ones first (in their tabs' order,
    // or as ranked), marked: the tabs' list where there is no strip
    const tabs = this.actions.openTabs();
    const open = new Set(tabs.length > 1 ? tabs : []);
    let ranked = q.trim() === "" ? this.files : rankPaths(this.files, q, this.files.length);
    if (open.size > 0) {
      const first = q.trim() === "" ? [...open] : ranked.filter((p) => open.has(p));
      ranked = [...first, ...ranked.filter((p) => !open.has(p))];
    }
    const name = q.trim();
    if (ranked.length === 0 && name !== "") {
      // (a name whose extension says a kind is made as it is: `x.py`)
      const made = madeName(name);
      const what = kindOfName(made) === "markdown" ? "note" : "file";
      this.box.showOffer({ text: `Make the ${what} ${made}`, run: (held) => void this.makeNote(name, held) }, name);
      return;
    }
    this.box.show(ranked, this.files.length, name, open, this.actions.temporaryTab());
  }

  /** The text's state: the files whose path holds the phrase at once,
   * then the lines found, after a pause in typing. */
  private updateText(): void {
    const q = this.input.value.trim();
    if ([...q].length < SEARCH_MIN) {
      this.stopSearch();
      this.answer = null;
      this.box.showChoices([], q === "" ? "Type words to find them in every note." : "Type one more character.", q);
      return;
    }
    if (this.answer?.query !== q) {
      if (this.timer !== null) clearTimeout(this.timer);
      this.asked++;
      this.timer = setTimeout(() => this.search(q), SEARCH_DELAY_MS);
    }
    this.drawText(q);
  }

  private drawText(q: string): void {
    const lower = q.toLowerCase();
    const names = this.files.filter((p) => p.toLowerCase().includes(lower));
    const shownNames = names.slice(0, NAMES_WITH_TEXT);
    const found = this.answer?.query === q ? this.answer.found : null;
    const choices: Choice[] = shownNames.map((path) => ({ path }));
    for (const hit of found?.hits ?? []) choices.push({ path: hit.path, hit });
    const files =
      names.length === 0
        ? this.arriving
          ? "No file’s name holds it so far (the library’s list is still arriving)"
          : "No file’s name holds it"
        : `${names.length} file${names.length === 1 ? "" : "s"} by name${names.length > NAMES_WITH_TEXT ? ` (the first ${NAMES_WITH_TEXT} shown)` : ""}`;
    let lines = this.fetching === q ? "fetching the notes not downloaded, then searching…" : "searching the text…";
    if (found !== null) {
      const n = found.hits.length;
      lines = n === 0 ? "no line holds it" : `${n}${found.more ? "+" : ""} line${n === 1 && !found.more ? "" : "s"}${found.more ? ` (the first ${n} shown)` : ""}`;
      const skipped = found.skipped ?? 0;
      if (skipped > 0) lines += `; ${skipped} file${skipped === 1 ? " was" : "s were"} not searched (not UTF-8, or too large)`;
      const remote = found.remote ?? 0;
      if (remote > 0) {
        lines += `; ${remote} note${remote === 1 ? " was" : "s were"} not searched (not downloaded on this device)`;
        choices.push({ path: "", fetch: remote });
      }
    }
    this.box.showChoices(choices, `${files}; ${lines}.`, q);
  }

  private async search(q: string, fetch = false): Promise<void> {
    this.timer = null;
    const mine = this.asked;
    let found: SearchAnswer;
    try {
      found = await this.actions.search(q, fetch);
    } catch (e) {
      if (mine === this.asked && this.dialog.open) this.box.say(`The text could not be searched: ${e instanceof Error ? e.message : String(e)}`);
      return;
    }
    // a newer search was asked meanwhile, or the dialog closed or moved on
    if (mine !== this.asked || !this.dialog.open || this.finding !== "text") return;
    this.fetching = null;
    this.answer = { query: q, found };
    if (this.input.value.trim() === q) this.drawText(q);
  }

  private stopSearch(): void {
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = null;
    this.asked++;
  }

  private async makeNote(name: string, held: boolean): Promise<void> {
    const why = await this.actions.make(name, held || this.newTab);
    if (why === null) {
      this.returnTo = null;
      this.dialog.close();
    } else if (this.dialog.open && this.input.value.trim() === name) {
      this.box.say(`Not made: ${why}`);
    }
  }
}
