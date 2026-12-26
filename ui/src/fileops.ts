// Making, renaming, moving and removing notes and folders from the page
// (DESIGN.md, "Notes and folders: making, renaming, moving, removing"; "The sides by purpose"). "New note"
// under the tree, the tree's menu (a right click, a long press, the
// keyboard's menu key or Shift-F10 on an item, or the "⋯" beside New
// note), F2 and Delete in the tree, and the commands `files.*` act on the
// tree's item with the focus: a new note or folder goes in its folder (in
// it, for a folder); a name or a path is typed in place, in the tree. The
// rules for names are the core's: the page shows what the core says, under
// the field where the name was typed.

import type { Connection } from "./connection";
import { icon, iconButton } from "./icons";
import { closeMenu, showMenu } from "./menu";
import { baseName, dirOf } from "./paths";
import type { FilePlaces } from "./places";
import type { LinkCount } from "./protocol";
import { collator, type FileTree, shownName, type Target } from "./tree";

function why(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** How many notes a rename's dialog names; the rest are counted. */
const SHOWN = 8;

/** `n` and the word, plural when it is not one ("2 links"). */
export function count(n: number, word: string): string {
  return `${n} ${word}${n === 1 ? "" : "s"}`;
}

function join(dir: string, name: string): string {
  return dir === "" ? name : `${dir}/${name}`;
}

/** The note to show after `removed` went: the next in its folder (as the
 * tree orders them), or the last before it, or the nearest in a folder
 * above it; none in a library with no note. */
export function nearest(files: readonly string[], removed: string): string | null {
  let dir = dirOf(removed);
  let name = shownName(removed);
  for (;;) {
    const here = files.filter((f) => f !== removed && dirOf(f) === dir).sort((a, b) => collator.compare(shownName(a), shownName(b)));
    if (here.length > 0) return here.find((f) => collator.compare(shownName(f), name) > 0) ?? here[here.length - 1]!;
    if (dir === "") return null;
    name = baseName(dir);
    dir = dirOf(dir);
  }
}

export class FileActions {
  private target: Target | null = null;

  constructor(
    /** What can be done with a file's place on the computer: a group of
     * the menu. */
    private readonly places: FilePlaces,
    /** The strip under the tree: New note (its `data-action`). */
    private readonly bar: HTMLElement,
    /** "⋯": it opens the tree's menu. */
    private readonly more: HTMLButtonElement,
    /** Where a refusal that has no text field is said. */
    private readonly error: HTMLElement,
    private readonly tree: FileTree,
    private readonly conn: Connection,
    /** A note was made: open it, the editor focused. */
    private readonly made: (path: string) => void,
    /** Something was moved to the trash (`trash`, a path of the library). */
    private readonly trashed: (path: string, trash: string) => void,
    /** Lists the notes removed (and the renames that changed links). */
    private readonly showRemoved: () => void,
    /** The dialog a rename asks in when links would change. */
    private readonly linksDialog: HTMLDialogElement,
    /** Says something to the person (the notice). */
    private readonly tell: (text: string) => void,
    /** Opens a file in a new tab (the menu's "Open in a new tab"). */
    private readonly openNew: (path: string) => void = () => {},
    /** A removal of `path` is asked of the core (`on`), or answered: the
     * core's `trashed` events of the notes open under it come between,
     * and are this page's own doing (main.ts says them as an answer). */
    private readonly removing: (path: string, on: boolean) => void = () => {},
    /** Resolves when what this page typed in `path` is the core's. */
    private readonly typed: (path: string) => Promise<void> = () => Promise.resolve(),
  ) {
    bar.addEventListener("click", (e) => {
      const b = (e.target as Element).closest<HTMLButtonElement>("button[data-action]");
      if (b !== null) this.run(b.dataset["action"] ?? "");
    });
    // (both icons alone, named by setTarget)
    const note = bar.querySelector<HTMLElement>('button[data-action="note"]');
    if (note !== null) iconButton(note, "file-plus", "New note");
    more.replaceChildren(icon("dots"));
    more.classList.add("icon-only");
    more.setAttribute("aria-expanded", "false");
    more.addEventListener("click", () => {
      if (more.getAttribute("aria-expanded") === "true") closeMenu();
      else this.openMenu(more);
    });
    this.setTarget(null);
  }

  /** Opens the tree's menu (menu.ts) for the tree's chosen item: under
   * "⋯", or at a point or an item's row (a right click, a long press, the
   * menu key; the tree gave the item the focus, which comes back to it
   * when the menu closes). */
  openMenu(at: HTMLElement | { x: number; y: number }): void {
    const t = this.target;
    const none = t === null;
    const run = (action: string) => () => this.run(action);
    const fromMore = at === this.more;
    if (fromMore) this.more.setAttribute("aria-expanded", "true");
    showMenu(
      [
        { label: "New note", keys: "", run: run("note") },
        { label: "New folder", keys: "", run: run("folder") },
        null,
        // (where VS Code has them, before the actions on names)
        ...this.places.items(t),
        null,
        { label: "Rename…", keys: "F2", disabled: none, run: run("rename") },
        { label: "Move…", keys: "", disabled: none, run: run("move") },
        // (after Rename, as the Finder has it; a folder is not copied)
        { label: "Duplicate", keys: "", disabled: t === null || t.kind === "folder", run: run("duplicate") },
        { label: "Remove…", keys: "Delete", disabled: none, run: run("remove") },
        null,
        // (after the actions on names: the menu's first and last items, and
        // their keys, are as they were before tabs)
        { label: "Open in a new tab", keys: "", disabled: t === null || t.kind === "folder", run: () => t !== null && this.openNew(t.path) },
        null,
        { label: "Removed, renamed…", keys: "", run: run("removed") },
      ],
      at,
      t === null ? "Notes and folders" : `Notes and folders: ${t.path}`,
      {
        opener: fromMore ? this.more : undefined,
        closed: () => this.more.setAttribute("aria-expanded", "false"),
        // (the tree drawn again while the menu was open, a file made
        // elsewhere at that moment: the item is another element now)
        back: fromMore || t === null ? undefined : () => this.tree.itemElement(t.path),
      },
    );
  }

  /** The folder a new note or folder goes in. */
  private here(): string {
    const t = this.target;
    if (t === null) return "";
    return t.kind === "folder" ? t.path : dirOf(t.path);
  }

  /** The tree's item with the focus changed: the buttons say what they
   * act on (their names begin with what they show). */
  setTarget(t: Target | null): void {
    this.target = t;
    const where = this.here() === "" ? "the library" : this.here();
    const labels: Record<string, string> = {
      note: `New note in ${where}`,
      folder: `New folder in ${where}`,
      rename: t === null ? "Rename" : `Rename ${t.path}`,
      move: t === null ? "Move" : `Move ${t.path}`,
      remove: t === null ? "Remove" : `Remove ${t.path}`,
    };
    for (const b of this.bar.querySelectorAll<HTMLButtonElement>("button[data-action]")) {
      const label = labels[b.dataset["action"] ?? ""];
      if (label === undefined) continue;
      b.setAttribute("aria-label", label);
      b.title = label;
    }
    const more = t === null ? "More actions in the library" : `More actions on ${t.path}`;
    this.more.setAttribute("aria-label", more);
    this.more.title = more;
  }

  /** The note or the folder chosen in the files, if one is (what Rename…,
   * Move…, Duplicate and Remove… act on). */
  get chosen(): Target | null {
    return this.target;
  }

  /** Says why something was refused, or nothing (""). */
  private say(text: string): void {
    this.error.textContent = text;
    this.error.hidden = text === "";
  }

  run(action: string): void {
    this.say("");
    switch (action) {
      case "note":
        return this.create("note");
      case "folder":
        return this.create("folder");
      case "rename":
        return this.rename(false);
      case "move":
        return this.rename(true);
      case "duplicate":
        return void this.duplicate();
      case "remove":
        return void this.remove();
      case "removed":
        return this.showRemoved();
    }
  }

  private create(kind: "note" | "folder"): void {
    const dir = this.here();
    const where = dir === "" ? "the library" : dir;
    this.tree.edit({ inside: dir }, "", `Name of the new ${kind} in ${where}`, async (name) => {
      try {
        const path = join(dir, name);
        const a =
          kind === "note"
            ? await this.conn.request({ t: "create", path, text: "" })
            : await this.conn.request({ t: "create-folder", path });
        this.tree.endEdit(a.path);
        if (kind === "note") this.made(a.path);
        return null;
      } catch (e) {
        return why(e);
      }
    });
  }

  /** A rename in place (the name), or a move (the whole path). */
  private rename(whole: boolean): void {
    const t = this.target;
    if (t === null) return this.say("Choose a note or a folder in the tree first.");
    // a note is shown without `.md`, and the core gives it back
    const shown = t.kind === "file" ? t.path.replace(/\.md$/i, "") : t.path;
    const value = whole ? shown : baseName(shown);
    const label = whole ? `New path of ${t.path} in the library` : `New name of ${t.path}`;
    this.tree.edit({ replace: t.path }, value, label, async (typed) => {
      if (typed === value) {
        this.tree.endEdit(t.path);
        return null;
      }
      try {
        const to = whole ? typed : join(dirOf(t.path), typed);
        // renamed at once when no link would change; otherwise the notes
        // that would are listed, and the person chooses
        let a = await this.conn.request({ t: "rename", from: t.path, to, links: "ask" });
        if (a.links !== undefined && a.links.length > 0) {
          const choice = await this.askLinks(t.path, a.path, a.links);
          if (choice === "") {
            this.tree.endEdit(t.path);
            return null;
          }
          a = await this.conn.request({ t: "rename", from: t.path, to, links: choice });
        }
        this.tree.endEdit(a.path);
        const c = a.changed;
        if (c !== undefined && c.notes > 0) {
          const skipped = c.skipped ? ` ${count(c.skipped, "note")} could not be changed (gone, not UTF-8, or too large).` : "";
          this.tell(
            `${t.path} is now ${a.path}; ${count(c.links, "link")} in ${count(c.notes, "note")} changed to follow it. “Removed, renamed…” undoes it.${skipped}`,
          );
        }
        return null;
      } catch (e) {
        return why(e);
      }
    });
  }

  /** A copy of the file beside it, opened as a new note is. */
  private async duplicate(): Promise<void> {
    const t = this.target;
    if (t === null) return this.say("Choose a note in the files first.");
    if (t.kind === "folder") return this.say(`${t.path} is a folder: only a file is duplicated.`);
    try {
      await this.typed(t.path);
      const a = await this.conn.request({ t: "duplicate", path: t.path });
      this.made(a.path);
    } catch (e) {
      this.say(`${t.path} was not duplicated: ${why(e)}`);
    }
  }

  /** Shows which notes' links a rename of `from` to `to` would change;
   * resolves to the choice: "change", "keep", or "" (cancelled). */
  private askLinks(from: string, to: string, notes: readonly LinkCount[]): Promise<"change" | "keep" | ""> {
    const d = this.linksDialog;
    const links = notes.reduce((n, l) => n + l.links, 0);
    d.querySelector("h2")!.textContent = `Rename ${from} to ${to}`;
    d.querySelector(".summary")!.textContent =
      `${count(links, "link")} in ${count(notes.length, "note")} would break. Change them so that they keep working?`;
    const list = d.querySelector("ul")!;
    const shown = notes.slice(0, SHOWN);
    list.replaceChildren(
      ...shown.map((n) => {
        const li = document.createElement("li");
        li.textContent = `${n.path}: ${count(n.links, "link")}`;
        return li;
      }),
    );
    if (notes.length > shown.length) {
      const li = document.createElement("li");
      li.textContent = `and ${count(notes.length - shown.length, "more note")}`;
      list.append(li);
    }
    d.returnValue = "";
    return new Promise((resolve) => {
      d.addEventListener(
        "close",
        () => {
          const v = d.returnValue;
          resolve(v === "change" || v === "keep" ? v : "");
        },
        { once: true },
      );
      d.showModal();
      d.querySelector<HTMLButtonElement>("button.prominent")?.focus();
    });
  }

  private async remove(): Promise<void> {
    const t = this.target;
    if (t === null) return this.say("Choose a note or a folder in the tree first.");
    const what = t.kind === "folder" ? `the folder ${t.path} and everything in it` : t.path;
    const kept = t.kind === "folder" ? "its notes’ versions stay" : "its versions stay";
    const ok = window.confirm(
      `Remove ${what}? It is moved to the library’s trash (.panda/trash), and ${kept} in the history (“Removed, renamed…” lists removed notes).`,
    );
    if (!ok) return;
    this.removing(t.path, true);
    try {
      const a = await this.conn.request({ t: "remove", path: t.path });
      this.trashed(t.path, a.trash);
      // the focus to what is left nearby
      const dir = dirOf(t.path);
      if (dir !== "") this.tree.focusPath(dir);
    } catch (e) {
      this.say(`${t.path} was not removed: ${why(e)}`);
    } finally {
      this.removing(t.path, false);
    }
  }
}
