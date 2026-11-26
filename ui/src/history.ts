// A file's history: a dialog that lists its versions (when, why, how
// large), shows the text of the one chosen, and restores it after a
// confirmation. The restore is the core's: it arrives in every page as an
// ordinary update, and the text it replaced stays in the history, so a
// restore is undone by restoring the version before it. The same dialog
// lists the notes removed (to the trash); choosing one shows its versions,
// and restoring one makes the note again. With them, the renames that
// changed links: choosing one undoes it.

import type { Connection } from "./connection";
import { ProtocolError, type Removal, type RenameInfo, type VersionInfo } from "./protocol";

const ORIGINS: Record<VersionInfo["origin"], string> = {
  opened: "as first opened",
  saved: "saved",
  disk: "changed by another program",
  merged: "merged with a change on disk",
  restored: "restored",
  removed: "removed (moved to the trash)",
  renamed: "renamed",
};

function size(bytes: number): string {
  if (bytes < 1000) return `${bytes} bytes`;
  if (bytes < 1_000_000) return `${(bytes / 1000).toFixed(1)} kB`;
  return `${(bytes / 1_000_000).toFixed(1)} MB`;
}

/** The time, with the date unless it is today. */
function when(ms: number): string {
  const d = new Date(ms);
  const time = d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit", second: "2-digit" });
  if (d.toDateString() === new Date().toDateString()) return time;
  return `${d.toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" })} ${time}`;
}

export class History {
  private path = "";
  private chosen: VersionInfo | null = null;
  private returnTo: HTMLElement | null = null;

  constructor(
    private readonly dialog: HTMLDialogElement,
    private readonly conn: Connection,
    /** Called with a sentence for the person. */
    private readonly notice: (text: string) => void,
    /** Called after a restore of `path`, which may not have been open (a
     * removed note made again). */
    private readonly restored: (path: string) => void = () => {},
  ) {
    this.part("button.close").addEventListener("click", () => dialog.close());
    this.part("button.restore").addEventListener("click", () => void this.restore());
    dialog.addEventListener("close", () => {
      this.returnTo?.focus();
      this.returnTo = null;
    });
    dialog.addEventListener("click", (e) => {
      if (e.target === dialog) dialog.close();
    });
  }

  private part<T extends HTMLElement>(selector: string): T {
    const e = this.dialog.querySelector<T>(selector);
    if (e === null) throw new Error(`the history dialog has no ${selector}`);
    return e;
  }

  /** Opens the dialog on `path`'s versions. */
  async show(path: string): Promise<void> {
    this.path = path;
    this.chosen = null;
    this.part("h2").textContent = `History of ${path}`;
    const list = this.part("ul");
    const summary = this.part(".summary");
    list.replaceChildren();
    summary.textContent = "Loading…";
    this.part("pre").textContent = "";
    this.part("button.restore").hidden = true;
    if (!this.dialog.open) {
      this.returnTo = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      this.dialog.showModal();
    }
    let versions: VersionInfo[];
    try {
      versions = (await this.conn.request({ t: "versions", path })).versions;
    } catch (e) {
      summary.textContent = `The history could not be read: ${e instanceof Error ? e.message : String(e)}`;
      return;
    }
    summary.textContent =
      versions.length === 0
        ? "No version is recorded yet."
        : `${versions.length} version${versions.length === 1 ? "" : "s"}, newest first. Choose one to see its text.`;
    for (const v of versions) {
      const li = document.createElement("li");
      const b = document.createElement("button");
      b.type = "button";
      b.dataset["n"] = String(v.n);
      b.setAttribute("aria-pressed", "false");
      const named = v.path !== undefined && v.path !== path ? `, as ${v.path}` : "";
      b.textContent = `${when(v.time)}, ${ORIGINS[v.origin] ?? v.origin}, ${size(v.size)}${named}`;
      b.addEventListener("click", () => void this.choose(v, b));
      li.append(b);
      list.append(li);
    }
    list.querySelector("button")?.focus();
  }

  /** Opens the dialog on the notes removed and the renames that changed
   * links, newest first: choosing a removed note shows its versions;
   * choosing a rename undoes it, after a confirmation. */
  async showRemoved(): Promise<void> {
    this.path = "";
    this.chosen = null;
    this.part("h2").textContent = "Removed and renamed";
    const list = this.part("ul");
    const summary = this.part(".summary");
    list.replaceChildren();
    summary.textContent = "Loading…";
    this.part("pre").textContent = "";
    this.part("button.restore").hidden = true;
    if (!this.dialog.open) {
      this.returnTo = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      this.dialog.showModal();
    }
    let removals: Removal[];
    let renames: RenameInfo[];
    try {
      [removals, renames] = await Promise.all([
        this.conn.request({ t: "removals" }).then((a) => a.removals),
        this.conn.request({ t: "renames" }).then((a) => a.renames),
      ]);
    } catch (e) {
      summary.textContent = `The removed notes could not be read: ${e instanceof Error ? e.message : String(e)}`;
      return;
    }
    const parts: string[] = [];
    if (removals.length > 0) parts.push(`${removals.length} removed note${removals.length === 1 ? "" : "s"}: choose one to see its versions and restore it`);
    if (renames.length > 0) parts.push(`${renames.length} rename${renames.length === 1 ? "" : "s"} that changed links: choose one to undo it`);
    summary.textContent =
      parts.length === 0
        ? "No note was removed, and no rename changed links. (Removed notes and folders are in the vault's .panda/trash.)"
        : `${parts.join("; ")}. Newest first. (Everything removed is also in the vault's .panda/trash.)`;
    const items: { time: number; button: HTMLButtonElement }[] = [];
    for (const r of removals) {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = `${r.path}, removed ${when(r.time)}, ${size(r.size)}`;
      b.addEventListener("click", () => void this.show(r.path));
      items.push({ time: r.time, button: b });
    }
    for (const r of renames) {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = `${r.from} renamed to ${r.to} ${when(r.time)}, ${r.links} link${r.links === 1 ? "" : "s"} in ${r.notes} note${r.notes === 1 ? "" : "s"} changed`;
      b.addEventListener("click", () => void this.undoRename(r));
      items.push({ time: r.time, button: b });
    }
    items.sort((a, b) => b.time - a.time);
    for (const { button } of items) {
      const li = document.createElement("li");
      li.append(button);
      list.append(li);
    }
    list.querySelector("button")?.focus();
  }

  /** Undoes a rename that changed links, after a confirmation. */
  private async undoRename(r: RenameInfo): Promise<void> {
    const ok = window.confirm(
      `Undo the rename of ${r.from} to ${r.to}? It goes back to ${r.from}, and the links in ${r.notes} note${r.notes === 1 ? "" : "s"} are put back as they were (a line changed since keeps its new text).`,
    );
    if (!ok) return;
    try {
      const a = await this.conn.request({ t: "undo-rename", n: r.n });
      this.dialog.close();
      const c = a.changed;
      const kept = c?.kept ? ` ${c.kept} note${c.kept === 1 ? "" : "s"} kept a line changed since.` : "";
      const skipped = c?.skipped ? ` ${c.skipped} note${c.skipped === 1 ? "" : "s"} could not be changed.` : "";
      this.notice(`${r.to} is ${a.path} again, its links as they were.${kept}${skipped}`);
    } catch (e) {
      const why = e instanceof ProtocolError || e instanceof Error ? e.message : String(e);
      this.part(".summary").textContent = `Not undone: ${why}`;
    }
  }

  private async choose(v: VersionInfo, button: HTMLButtonElement): Promise<void> {
    for (const b of this.dialog.querySelectorAll("ul button")) b.setAttribute("aria-pressed", "false");
    button.setAttribute("aria-pressed", "true");
    const pre = this.part("pre");
    const restore = this.part<HTMLButtonElement>("button.restore");
    try {
      const a = await this.conn.request({ t: "fetch", path: this.path, n: v.n });
      this.chosen = v;
      pre.textContent = a.text;
      restore.textContent = `Restore the version of ${when(v.time)}`;
      restore.hidden = false;
    } catch (e) {
      this.chosen = null;
      pre.textContent = `This version could not be read: ${e instanceof Error ? e.message : String(e)}`;
      restore.hidden = true;
    }
  }

  private async restore(): Promise<void> {
    const v = this.chosen;
    if (v === null) return;
    const ok = window.confirm(
      `Restore the version of ${when(v.time)} in ${this.path}? The text there now stays in the history: restoring it undoes this.`,
    );
    if (!ok) return;
    try {
      await this.conn.request({ t: "restore", path: this.path, n: v.n });
      this.dialog.close();
      this.notice(`${this.path}: the version of ${when(v.time)} was restored.`);
      this.restored(this.path);
    } catch (e) {
      const why = e instanceof ProtocolError || e instanceof Error ? e.message : String(e);
      this.part(".summary").textContent = `Not restored: ${why}`;
    }
  }
}
