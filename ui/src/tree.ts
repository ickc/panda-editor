// The vault's folders as a tree (WAI-ARIA's tree pattern): folders open
// and close, the open file is shown and selected, and the keyboard alone
// works it (arrows, Home, End, Enter, type a letter). A folder's items are
// made the first time it opens, so a vault of thousands of files costs
// only what is shown.

import { baseName, hrefOf } from "./paths";

interface Folder {
  path: string;
  folders: Map<string, Folder>;
  files: string[];
}

function folderOf(paths: readonly string[]): Folder {
  const root: Folder = { path: "", folders: new Map(), files: [] };
  for (const p of paths) {
    const parts = p.split("/");
    let f = root;
    for (const name of parts.slice(0, -1)) {
      let next = f.folders.get(name);
      if (next === undefined) {
        next = { path: f.path ? `${f.path}/${name}` : name, folders: new Map(), files: [] };
        f.folders.set(name, next);
      }
      f = next;
    }
    f.files.push(p);
  }
  return root;
}

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

/** A file's name as the tree shows it: without `.md`. */
export function shownName(path: string): string {
  return baseName(path).replace(/\.md$/i, "");
}

export class FileTree {
  private root: Folder = folderOf([]);
  private readonly expanded = new Set<string>();
  private current = "";
  /** Whether a list was shown already. */
  private listed = false;

  constructor(
    private readonly tree: HTMLElement,
    /** Opens a file (the tree changes the address through its links). */
    private readonly open: (path: string) => void,
  ) {
    tree.setAttribute("role", "tree");
    tree.addEventListener("click", (e) => this.click(e));
    tree.addEventListener("keydown", (e) => this.key(e));
  }

  setFiles(paths: readonly string[]): void {
    this.root = folderOf(paths);
    const focused = this.tree.contains(document.activeElement)
      ? (document.activeElement as HTMLElement).dataset["path"]
      : undefined;
    this.tree.replaceChildren(...this.items(this.root, 1));
    // The first list shows the open file. Later ones (files made or
    // removed by another program) keep the folders as the person left
    // them: one they closed stays closed.
    this.reveal(this.current, false, !this.listed);
    this.listed = true;
    if (focused !== undefined) this.itemOf(focused)?.focus();
  }

  /** Shows `path` as the open file: its folders open, it selected and in
   * view. */
  setCurrent(path: string): void {
    this.current = path;
    this.reveal(path, true);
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
      if (first !== null && this.tree.querySelector('[tabindex="0"]') === null) this.makeTabStop(first);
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
      row.textContent = name;
      li.append(row);
      li.setAttribute("aria-expanded", "false");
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
      a.textContent = shownName(path);
      a.title = path;
      li.append(a);
      li.setAttribute("aria-selected", "false");
      out.push(li);
    }
    return out;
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

  private makeTabStop(item: HTMLElement): void {
    for (const old of this.tree.querySelectorAll<HTMLElement>('[role="treeitem"][tabindex="0"]')) old.tabIndex = -1;
    item.tabIndex = 0;
  }

  private focusItem(item: HTMLElement | undefined): void {
    if (item === undefined) return;
    this.makeTabStop(item);
    item.focus();
  }

  private click(e: MouseEvent): void {
    const item = (e.target as Element).closest<HTMLElement>('[role="treeitem"]');
    if (item === null) return;
    this.makeTabStop(item);
    if (item.dataset["kind"] === "folder") {
      this.toggle(item, item.getAttribute("aria-expanded") !== "true");
    } else if (!(e.target as Element).closest("a")) {
      // (a click on the row's link changes the address itself)
      this.open(item.dataset["path"] ?? "");
    }
  }

  private key(e: KeyboardEvent): void {
    const item = (e.target as Element).closest<HTMLElement>('[role="treeitem"]');
    if (item === null || e.altKey || e.ctrlKey || e.metaKey) return;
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
