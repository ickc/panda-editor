// The library's folders as a tree (WAI-ARIA's tree pattern): folders open
// and close, the open file is shown and selected, and the keyboard alone
// works it (arrows, Home, End, Enter, type a letter; F2 renames and Delete
// removes the item with the focus; the menu key or Shift-F10 opens the
// item's menu, as a right click or a long press does). A folder's items are made the first
// time it opens, so a library of thousands of files costs only what is
// shown. A name is edited in place (`edit`): a text field in the item's
// row, or in a new row at the top of a folder.

import { fileIcon, folderIcon } from "./fileicons";
import type { Decoration } from "./git";
import { icon, markIcon } from "./icons";
import { newTabHeld } from "./keymap";
import { kindOfName } from "./kinds";
import { baseName, hrefOf } from "./paths";

interface Folder {
  path: string;
  folders: Map<string, Folder>;
  files: string[];
}

function folderOf(paths: readonly string[], folders: readonly string[]): Folder {
  const root: Folder = { path: "", folders: new Map(), files: [] };
  const at = (parts: string[]): Folder => {
    let f = root;
    for (const name of parts) {
      let next = f.folders.get(name);
      if (next === undefined) {
        next = { path: f.path ? `${f.path}/${name}` : name, folders: new Map(), files: [] };
        f.folders.set(name, next);
      }
      f = next;
    }
    return f;
  };
  for (const p of paths) at(p.split("/").slice(0, -1)).files.push(p);
  // (an empty folder is shown too)
  for (const d of folders) at(d.split("/"));
  return root;
}

/** The item an action applies to: the tree's item with the focus (its tab
 * stop), or none in an empty library. */
export interface Target {
  path: string;
  kind: "folder" | "file";
}

/** What an edit in the tree does with the text typed: resolves to an
 * error to show under it (the edit stays open), or to null when done. */
export type Submit = (value: string) => Promise<string | null>;

/** Where an edit goes: in place of an item's name, or as a new item at the
 * top of a folder (`""`: the library's root). */
export type EditPlace = { replace: string } | { inside: string };

export const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

/** A file's name as the tree shows it: without `.md`. */
export function shownName(path: string): string {
  return baseName(path).replace(/\.md$/i, "");
}

export class FileTree {
  private root: Folder = folderOf([], []);
  private readonly expanded = new Set<string>();
  private current = "";
  /** Whether a list was shown already. */
  private listed = false;
  /** Whether the open file's item has been shown (its folders opened, it
   * scrolled into view) since it became the open file: until it is, each
   * list shows it if it has it (a list still arriving may have it only in
   * a later part, and the list may come after the file opened). */
  private shownCurrent = false;
  /** The tab stop is the first item only so that Tab reaches the tree
   * (the open file not listed yet, or none): no one chose it, so actions
   * have nothing to act on until the person moves to an item or the open
   * file is listed (a library listed in parts renamed its first folder,
   * 2026-12-02). */
  private fallback = false;
  /** The list that is shown, as text, to tell an unchanged one. */
  private shown = "";
  /** The edit under way: its field's row, and how it ends. */
  private editing: { host: HTMLElement; end: (focus: string | null) => void } | null = null;
  /** A list that came while an edit was under way, or a press on the
   * tree was not yet released: shown after it. */
  private deferred: { paths: readonly string[]; folders: readonly string[]; remote: ReadonlySet<string> } | null = null;
  /** The files whose content is not on this device (iCloud Drive has not
   * downloaded them): marked. */
  private remote: ReadonlySet<string> = new Set();
  /** A press on the tree, not yet released. */
  private pressed = false;
  /** A row's git mark (git.ts gives it): drawn on each item as it is
   * made, and on all of them again when the marks change. */
  decorate: (path: string, kind: "file" | "folder") => Decoration | null = () => null;

  constructor(
    private readonly tree: HTMLElement,
    /** Opens a file (the tree changes the address through its links). */
    private readonly open: (path: string) => void,
    /** The item actions apply to changed. */
    private readonly targetChanged: (t: Target | null) => void = () => {},
    /** F2 or Delete on an item. */
    private readonly action: (a: "rename" | "remove") => void = () => {},
    /** The item's menu asked for (a right click, a long press, the menu
     * key): at a point, or under the item's row. */
    private readonly menu: (at: HTMLElement | { x: number; y: number }) => void = () => {},
    /** Opens a file in a new tab: Command-click (Ctrl-click elsewhere),
     * a middle click, Command-Enter (Ctrl-Enter) on its item. */
    private readonly openNew: (path: string) => void = () => {},
    /** A file double-clicked: its tab (the temporary one its first click
     * opened) kept open, as VS Code's explorer does. */
    private readonly keep: (path: string) => void = () => {},
  ) {
    tree.setAttribute("role", "tree");
    tree.addEventListener("click", (e) => this.click(e));
    tree.addEventListener("dblclick", (e) => {
      const item = (e.target as Element).closest<HTMLElement>('[role="treeitem"][data-path]');
      if (item === null || item.dataset["kind"] === "folder" || this.editing !== null || newTabHeld(e)) return;
      this.keep(item.dataset["path"] ?? "");
    });
    // a middle click: a new tab, as on a browser's link (not the browser's
    // own tab: the row is a link)
    tree.addEventListener("auxclick", (e) => {
      if (e.button !== 1) return;
      const item = (e.target as Element).closest<HTMLElement>('[role="treeitem"][data-path]');
      if (item === null || item.dataset["kind"] === "folder" || this.editing !== null) return;
      e.preventDefault();
      this.makeTabStop(item);
      this.openNew(item.dataset["path"] ?? "");
    });
    // (the press of the middle button scrolls nothing over a row)
    tree.addEventListener("mousedown", (e) => {
      if (e.button === 1 && (e.target as Element).closest('[role="treeitem"][data-path] > .row') !== null) e.preventDefault();
    });
    tree.addEventListener("keydown", (e) => this.key(e));
    tree.addEventListener("contextmenu", (e) => {
      const item = (e.target as Element).closest<HTMLElement>('[role="treeitem"][data-path]');
      if (item === null || this.editing !== null) return;
      e.preventDefault();
      this.focusItem(item);
      this.menu({ x: e.clientX, y: e.clientY });
    });
    this.longPress();
    // A list that comes between a press and its release (a file made by
    // another program, at that moment) waits for the click: drawing again
    // would replace the item pressed, and the click would be lost.
    tree.addEventListener("pointerdown", () => (this.pressed = true));
    const released = () => {
      if (!this.pressed) return;
      this.pressed = false;
      // (after the click, which follows the release)
      setTimeout(() => this.showDeferred(), 0);
    };
    window.addEventListener("pointerup", released);
    window.addEventListener("pointercancel", released);
    // the item with the focus is the one actions apply to
    tree.addEventListener("focusin", (e) => {
      const item = (e.target as Element).closest<HTMLElement>('[role="treeitem"][data-path]');
      if (item !== null && (item.tabIndex !== 0 || this.fallback)) this.makeTabStop(item);
    });
  }

  private showDeferred(): void {
    const d = this.deferred;
    if (d === null || this.editing !== null || this.pressed) return;
    this.deferred = null;
    this.setFiles(d.paths, d.folders, d.remote);
  }

  /** `remote`: the files whose content is not on this device, each marked
   * with a cloud (DESIGN, "Coordinated reads and saves"). */
  setFiles(paths: readonly string[], folders: readonly string[] = [], remote: ReadonlySet<string> = new Set()): void {
    if (this.editing !== null || this.pressed) {
      // drawing again would take the text field away mid-word, or the
      // item away under the pointer
      this.deferred = { paths, folders, remote };
      return;
    }
    // The same files and folders as are shown (a save changes a file's
    // size and time, not the list): nothing to draw. Drawing again would
    // replace every item, and a click whose press and release fall on
    // either side of that is lost.
    const key = JSON.stringify([[...paths].sort(), [...folders].sort(), [...remote].sort()]);
    if (this.listed && key === this.shown) return;
    this.shown = key;
    this.remote = remote;
    this.root = folderOf(paths, folders);
    // (the item with the focus, or its row: a click on a file's row
    // gives the focus to the row's link, which has no path of its own)
    const focused = this.tree.contains(document.activeElement)
      ? document.activeElement?.closest<HTMLElement>('[role="treeitem"]')?.dataset["path"]
      : undefined;
    // Later lists (files made or removed elsewhere) keep the item actions
    // apply to, and the tree where it was on the screen: an item shown
    // stays at its place.
    const stop = this.listed ? this.target()?.path : undefined;
    const anchor = stop ?? this.current;
    const top = this.itemOf(anchor)?.getBoundingClientRect().top;
    this.tree.replaceChildren(...this.items(this.root, 1));
    // The first list that has the open file shows it. Later ones keep the
    // folders as the person left them: one they closed stays closed.
    const show = this.current !== "" && !this.shownCurrent;
    this.reveal(this.current, show, show || !this.listed);
    if (show) this.shownCurrent = this.itemOf(this.current) !== null;
    this.listed = true;
    const kept = stop === undefined ? null : this.itemOf(stop);
    if (kept !== null) this.makeTabStop(kept);
    const now = this.itemOf(anchor)?.getBoundingClientRect().top;
    // (not when the open file was just shown: that scroll is the one wanted)
    if (!(show && this.shownCurrent) && top !== undefined && now !== undefined) this.tree.scrollTop += now - top;
    if (focused !== undefined) this.itemOf(focused)?.focus({ preventScroll: true });
    this.targetChanged(this.target());
  }

  /** A long press of a finger on an item opens its menu (iOS's Safari
   * sends no `contextmenu` for it); the click that ends it is not one. */
  private longPress(): void {
    let timer = 0;
    let from: { x: number; y: number } | null = null;
    const cancel = () => {
      clearTimeout(timer);
      from = null;
    };
    this.tree.addEventListener("pointerdown", (e) => {
      const item = (e.target as Element).closest<HTMLElement>('[role="treeitem"][data-path]');
      if (e.pointerType !== "touch" || item === null || this.editing !== null) return;
      from = { x: e.clientX, y: e.clientY };
      const at = from;
      timer = window.setTimeout(() => {
        from = null;
        this.longPressed = Date.now();
        this.focusItem(item);
        this.menu(at);
      }, 500);
    });
    this.tree.addEventListener("pointermove", (e) => {
      if (from !== null && Math.hypot(e.clientX - from.x, e.clientY - from.y) > 10) cancel();
    });
    for (const t of ["pointerup", "pointercancel"]) this.tree.addEventListener(t, cancel);
  }

  /** When a long press last opened a menu. */
  private longPressed = 0;

  /** The element of `path`'s item, if it is drawn. */
  itemElement(path: string): HTMLElement | null {
    return this.itemOf(path);
  }

  /** The item actions apply to. */
  target(): Target | null {
    if (this.fallback) return null;
    const item = this.tree.querySelector<HTMLElement>('[role="treeitem"][tabindex="0"]');
    if (item === null) return null;
    return { path: item.dataset["path"] ?? "", kind: item.dataset["kind"] === "folder" ? "folder" : "file" };
  }

  /** Shows `path`'s item (its folders open) and gives it the focus. */
  focusPath(path: string): void {
    const parts = path.split("/");
    for (let i = 1; i < parts.length; i++) this.setExpanded(parts.slice(0, i).join("/"), true);
    const item = this.itemOf(path);
    if (item !== null) {
      this.focusItem(item);
      item.scrollIntoView({ block: "nearest" });
    }
  }

  /** A text field in the tree for a name or a path (Enter submits, Escape
   * or leaving it cancels); `submit`'s error shows under it. */
  edit(place: EditPlace, value: string, label: string, submit: Submit): void {
    this.editing?.end(null);
    let host: HTMLElement;
    let row: HTMLElement | null = null;
    let back: string;
    if ("replace" in place) {
      const item = this.itemOf(place.replace);
      if (item === null) return;
      host = item;
      row = item.querySelector<HTMLElement>(":scope > .row");
      back = place.replace;
    } else {
      const folder = place.inside;
      if (folder !== "") {
        this.focusPath(folder);
        this.setExpanded(folder, true);
      }
      const parent = folder === "" ? null : this.itemOf(folder);
      const group = parent === null ? this.tree : parent.querySelector<HTMLElement>(':scope > [role="group"]');
      if (group === null) return;
      host = document.createElement("li");
      host.setAttribute("role", "treeitem");
      host.setAttribute("aria-level", String(Number(parent?.getAttribute("aria-level") ?? "0") + 1));
      host.dataset["kind"] = "new";
      group.prepend(host);
      back = folder;
    }
    const form = document.createElement("form");
    form.className = "edit";
    const input = document.createElement("input");
    input.type = "text";
    input.value = value;
    input.setAttribute("aria-label", label);
    input.autocomplete = "off";
    input.spellcheck = false;
    const error = document.createElement("p");
    error.className = "error";
    error.id = `edit-error-${Date.now()}`;
    error.setAttribute("role", "alert");
    form.append(input, error);
    if (row !== null) row.hidden = true;
    host.append(form);
    let pending = false;
    const end = (focus: string | null) => {
      if (this.editing?.host !== host) return;
      this.editing = null;
      form.remove();
      if (row !== null) row.hidden = false;
      if (!("replace" in place)) host.remove();
      this.showDeferred();
      const to = focus ?? back;
      if (to !== "") this.focusPath(to);
      else this.tree.querySelector<HTMLElement>('[role="treeitem"][tabindex="0"]')?.focus();
    };
    this.editing = { host, end };
    // (the tree's own keys and clicks are not the field's)
    form.addEventListener("keydown", (e) => {
      e.stopPropagation();
      if (e.key === "Escape") {
        e.preventDefault();
        end(null);
      }
    });
    form.addEventListener("click", (e) => e.stopPropagation());
    input.addEventListener("blur", () => {
      if (!pending) end(null);
    });
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      if (pending) return;
      pending = true;
      input.readOnly = true;
      void submit(input.value).then((why) => {
        pending = false;
        input.readOnly = false;
        if (why === null) {
          // (done: the submitter ended it already, with the focus where
          // it belongs)
          end(null);
          return;
        }
        error.textContent = why;
        input.setAttribute("aria-invalid", "true");
        input.setAttribute("aria-describedby", error.id);
        input.focus();
      });
    });
    input.focus();
    // the name without its extension chosen, as file managers do
    const dot = value.lastIndexOf(".");
    input.setSelectionRange(0, "replace" in place && dot > 0 && !value.includes("/") ? dot : value.length);
  }

  /** Ends the edit under way, the focus going to `path`'s item. */
  endEdit(path: string | null): void {
    this.editing?.end(path);
  }

  /** Shows `path` as the open file: its folders open, it selected and in
   * view. */
  setCurrent(path: string): void {
    this.current = path;
    this.reveal(path, true);
    this.shownCurrent = this.itemOf(path) !== null;
  }

  private reveal(path: string, scroll: boolean, expand = true): void {
    for (const old of this.tree.querySelectorAll('[aria-selected="true"]')) {
      old.setAttribute("aria-selected", "false");
    }
    const parts = path.split("/");
    if (expand) for (let i = 1; i < parts.length; i++) this.setExpanded(parts.slice(0, i).join("/"), true);
    const item = this.itemOf(path);
    if (item !== null) {
      item.setAttribute("aria-selected", "true");
      this.makeTabStop(item);
      if (scroll) item.scrollIntoView({ block: "nearest" });
    } else {
      const first = this.tree.querySelector<HTMLElement>('[role="treeitem"]');
      if (first !== null && (this.fallback || this.tree.querySelector('[tabindex="0"]') === null)) this.makeTabStop(first, true);
    }
  }

  private itemOf(path: string): HTMLElement | null {
    for (const item of this.tree.querySelectorAll<HTMLElement>('[role="treeitem"]')) {
      if (item.dataset["path"] === path) return item;
    }
    return null;
  }

  private items(folder: Folder, level: number): HTMLElement[] {
    const folders = [...folder.folders.entries()].sort((a, b) => collator.compare(a[0], b[0]));
    const files = [...folder.files].sort((a, b) => collator.compare(shownName(a), shownName(b)));
    const out: HTMLElement[] = [];
    const count = folders.length + files.length;
    let i = 0;
    for (const [name, sub] of folders) {
      const li = this.item(sub.path, "folder", level, ++i, count);
      const row = document.createElement("span");
      row.className = "row";
      // (the chevron and the folder, closed or open: `toggle` swaps it)
      const chev = icon("chevron-right");
      chev.classList.add("chev");
      row.append(chev, icon(folderIcon(false)), name);
      li.append(row);
      li.setAttribute("aria-expanded", "false");
      this.mark(li);
      out.push(li);
      if (this.expanded.has(sub.path)) {
        this.expanded.delete(sub.path);
        this.toggle(li, true);
      }
    }
    for (const path of files) {
      const li = this.item(path, "file", level, ++i, count);
      const a = document.createElement("a");
      a.className = "row";
      a.href = hrefOf(path);
      a.tabIndex = -1;
      // (its icon the row's own `::before`: no element more a file)
      markIcon(a, fileIcon(path, kindOfName(path)));
      a.textContent = shownName(path);
      a.title = path;
      if (this.remote.has(path)) {
        // (as the Files app marks it: a cloud with its arrow down)
        const cloud = icon("cloud-download");
        cloud.classList.add("remote");
        a.append(cloud);
        a.title = `${path}: not downloaded on this device yet`;
        li.dataset["remote"] = "true";
        li.setAttribute("aria-description", "not downloaded");
      }
      li.append(a);
      li.setAttribute("aria-selected", "false");
      this.mark(li);
      out.push(li);
    }
    return out;
  }

  /** Every item shown drawn again with its git mark (the marks changed). */
  redecorate(): void {
    for (const li of this.tree.querySelectorAll<HTMLElement>('[role="treeitem"][data-path]')) this.mark(li);
  }

  /** An item's git mark (DESIGN, "Git in Panda"): VS Code's, its name in
   * the mark's colour (`data-git`), its letter at the row's end, a dot for
   * a folder that holds a mark, an ignored one dimmed; its words its
   * description and in its tooltip. */
  private mark(li: HTMLElement): void {
    const row = li.querySelector<HTMLElement>(":scope > .row");
    if (row === null) return;
    const kind = li.dataset["kind"] === "folder" ? "folder" : "file";
    const d = this.decorate(li.dataset["path"] ?? "", kind);
    row.querySelector(":scope > .git")?.remove();
    const base = (row.dataset["title"] ??= row.title);
    const remote = li.dataset["remote"] === "true" ? "not downloaded" : "";
    if (d === null) {
      delete li.dataset["git"];
      if (base === "") row.removeAttribute("title");
      else row.title = base;
      if (remote === "") li.removeAttribute("aria-description");
      else li.setAttribute("aria-description", remote);
      return;
    }
    li.dataset["git"] = d.letter;
    if (d.letter !== "I") {
      const badge = document.createElement("span");
      badge.className = d.holds ? "git dot" : "git";
      badge.setAttribute("aria-hidden", "true");
      if (!d.holds) badge.textContent = d.letter;
      row.append(badge);
    }
    row.title = base === "" ? d.words : `${base} • ${d.words}`;
    li.setAttribute("aria-description", remote === "" ? d.words : `${remote}; ${d.words}`);
  }

  private item(path: string, kind: "folder" | "file", level: number, pos: number, size: number): HTMLElement {
    const li = document.createElement("li");
    li.setAttribute("role", "treeitem");
    li.setAttribute("aria-level", String(level));
    li.setAttribute("aria-posinset", String(pos));
    li.setAttribute("aria-setsize", String(size));
    li.tabIndex = -1;
    li.dataset["path"] = path;
    li.dataset["kind"] = kind;
    return li;
  }

  /** Opens or closes a folder's item, making its items the first time. */
  private toggle(li: HTMLElement, open: boolean): void {
    const path = li.dataset["path"] ?? "";
    if (open === (li.getAttribute("aria-expanded") === "true")) return;
    li.setAttribute("aria-expanded", String(open));
    li.querySelector(':scope > .row > [data-icon="folder"], :scope > .row > [data-icon="folder-open"]')?.replaceWith(icon(folderIcon(open)));
    let group = li.querySelector<HTMLElement>(':scope > [role="group"]');
    if (open) {
      this.expanded.add(path);
      if (group === null) {
        group = document.createElement("ul");
        group.setAttribute("role", "group");
        const folder = this.folderAt(path);
        if (folder !== null) group.append(...this.items(folder, Number(li.getAttribute("aria-level")) + 1));
        li.append(group);
      }
      group.hidden = false;
    } else {
      this.expanded.delete(path);
      if (group !== null) group.hidden = true;
    }
  }

  private setExpanded(path: string, open: boolean): void {
    const li = this.itemOf(path);
    if (li !== null && li.dataset["kind"] === "folder") this.toggle(li, open);
  }

  private folderAt(path: string): Folder | null {
    let f: Folder | undefined = this.root;
    for (const name of path.split("/")) f = f?.folders.get(name);
    return f ?? null;
  }

  /** The items one can see (not inside a closed folder), in order. */
  private visible(): HTMLElement[] {
    return Array.from(this.tree.querySelectorAll<HTMLElement>('[role="treeitem"]')).filter(
      (item) => item.parentElement?.closest('[role="group"][hidden]') == null,
    );
  }

  private makeTabStop(item: HTMLElement, fallback = false): void {
    this.fallback = fallback;
    for (const old of this.tree.querySelectorAll<HTMLElement>('[role="treeitem"][tabindex="0"]')) old.tabIndex = -1;
    item.tabIndex = 0;
    this.targetChanged(this.target());
  }

  private focusItem(item: HTMLElement | undefined): void {
    if (item === undefined) return;
    this.makeTabStop(item);
    item.focus();
  }

  private click(e: MouseEvent): void {
    const item = (e.target as Element).closest<HTMLElement>('[role="treeitem"]');
    if (item === null) return;
    // (the release of a long press that opened the menu)
    if (Date.now() - this.longPressed < 1000) {
      this.longPressed = 0;
      e.preventDefault();
      return;
    }
    this.makeTabStop(item);
    if (item.dataset["kind"] === "folder") {
      this.toggle(item, item.getAttribute("aria-expanded") !== "true");
    } else if (newTabHeld(e)) {
      // (the row's link is not followed: no browser tab)
      e.preventDefault();
      this.openNew(item.dataset["path"] ?? "");
    } else if (!(e.target as Element).closest("a")) {
      // (a click on the row's link changes the address itself)
      this.open(item.dataset["path"] ?? "");
    }
  }

  private key(e: KeyboardEvent): void {
    const item = (e.target as Element).closest<HTMLElement>('[role="treeitem"]');
    if (item !== null && e.key === "Enter" && !e.shiftKey && item.dataset["kind"] !== "folder" && newTabHeld(e)) {
      this.makeTabStop(item);
      this.openNew(item.dataset["path"] ?? "");
      e.preventDefault();
      return;
    }
    if (item === null || e.altKey || e.ctrlKey || e.metaKey) return;
    if (e.key === "F2" || e.key === "Delete") {
      this.makeTabStop(item);
      this.action(e.key === "F2" ? "rename" : "remove");
      e.preventDefault();
      return;
    }
    if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
      this.makeTabStop(item);
      this.menu(item.querySelector<HTMLElement>(":scope > .row") ?? item);
      e.preventDefault();
      return;
    }
    const folder = item.dataset["kind"] === "folder";
    const expanded = item.getAttribute("aria-expanded") === "true";
    const items = this.visible();
    const at = items.indexOf(item);
    const parent = item.parentElement?.closest<HTMLElement>('[role="treeitem"]') ?? undefined;
    switch (e.key) {
      case "ArrowDown":
        this.focusItem(items[at + 1]);
        break;
      case "ArrowUp":
        this.focusItem(items[at - 1]);
        break;
      case "Home":
        this.focusItem(items[0]);
        break;
      case "End":
        this.focusItem(items[items.length - 1]);
        break;
      case "ArrowRight":
        if (folder && !expanded) this.toggle(item, true);
        else if (folder) this.focusItem(this.visible()[at + 1]);
        break;
      case "ArrowLeft":
        if (folder && expanded) this.toggle(item, false);
        else this.focusItem(parent);
        break;
      case "Enter":
      case " ":
        if (folder) this.toggle(item, !expanded);
        else this.open(item.dataset["path"] ?? "");
        break;
      default:
        // type a letter: the next item whose name starts with it
        if (e.key.length === 1 && e.key.trim() !== "") {
          const k = e.key.toLowerCase();
          const next = [...items.slice(at + 1), ...items.slice(0, at)].find((i) =>
            (i.querySelector(".row")?.textContent ?? "").toLowerCase().startsWith(k),
          );
          this.focusItem(next);
          break;
        }
        return;
    }
    e.preventDefault();
  }
}
