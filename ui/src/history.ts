// A file's history: a list of its versions (when, why, how large), the
// text of the one chosen, and a restore after a confirmation. The restore
// is the core's: it arrives in every page as an ordinary update, and the
// text it replaced stays in the history, so a restore is undone by
// restoring the version before it.
//
// Two places show it. The open note's is a panel of the right sidebar
// (panels.ts; "History"), which follows the note open. The notes removed
// (to the trash) and the renames that changed links are the library's, a
// dialog the files' menu opens ("Removed, renamed…"): choosing a removed
// note shows its versions there, and restoring one makes the note again;
// choosing a rename undoes it.
//
// In a library in git (DESIGN, "Git in Panda", "Reading a repository"), the
// open note's commits are in the same list, by time, as VS Code's Timeline
// puts its local history and its git history together: each with the
// commit's icon, its first line, who and its 8 digits; choosing one shows
// what that commit changed in the note. A commit is not restored (this
// changes nothing of git's; a save in the list is).

import type { Connection } from "./connection";
import { here } from "./focus";
import { Chunk } from "@codemirror/merge";
import { Text } from "@codemirror/state";

import { icon, iconButton } from "./icons";
import { lineDiff } from "./linediff";
import { type CommitInfo, type GitCursor, ProtocolError, type Removal, type RenameInfo, type VersionInfo } from "./protocol";

const ORIGINS: Record<VersionInfo["origin"], string> = {
  opened: "As first opened",
  saved: "Saved",
  disk: "Changed by another program",
  merged: "Merged with a change on disk",
  restored: "Restored",
  removed: "Removed (moved to the trash)",
  renamed: "Renamed",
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

/** What a row says: its first words, and the rest small under them. */
function row(first: string, rest: readonly string[]): HTMLElement {
  const words = document.createElement("span");
  words.className = "words";
  const main = document.createElement("span");
  main.textContent = first;
  const detail = document.createElement("span");
  detail.className = "detail";
  detail.textContent = rest.join(" · ");
  // (the space keeps the two apart where they are read as one name)
  words.append(main, " ", detail);
  return words;
}

export class History {
  private path = "";
  private chosen: VersionInfo | null = null;
  private returnTo: HTMLElement | null = null;
  /** The dialog, or null for the panel. */
  private readonly dialog: HTMLDialogElement | null;

  constructor(
    /** The dialog, or the panel's element. */
    private readonly root: HTMLElement,
    private readonly conn: Connection,
    /** Called with a sentence for the person. */
    private readonly notice: (text: string) => void,
    /** Called after a restore of `path`, which may not have been open (a
     * removed note made again). */
    private readonly restored: (path: string) => void = () => {},
    /** Whether the library's git is read (git.ts): its commits are then
     * in the list. */
    private readonly gitRead: () => boolean = () => false,
  ) {
    this.dialog = root instanceof HTMLDialogElement ? root : null;
    this.part("button.restore").addEventListener("click", () => void this.restore());
    const dialog = this.dialog;
    if (dialog === null) return;
    const close = this.part("button.close");
    iconButton(close, "x", "Close");
    close.addEventListener("click", () => dialog.close());
    dialog.addEventListener("close", () => {
      this.returnTo?.focus();
      this.returnTo = null;
    });
    dialog.addEventListener("click", (e) => {
      if (e.target === dialog) dialog.close();
    });
  }

  private part<T extends HTMLElement>(selector: string): T {
    const e = this.root.querySelector<T>(selector);
    if (e === null) throw new Error(`#${this.root.id} has no ${selector}`);
    return e;
  }

  private openDialog(): void {
    if (this.dialog !== null && !this.dialog.open) {
      this.returnTo = here();
      this.dialog.showModal();
    }
  }

  /** The heading: in the dialog, the file's name with it; the panel's note
   * is the one shown, whose name the bar has, so only its accessible name
   * says it. */
  private title(path: string): void {
    const whole = path === "" ? "History" : `History of ${path}`;
    this.part("h2").textContent = this.dialog === null ? "History" : whole;
    if (this.dialog === null) this.root.setAttribute("aria-label", whole);
  }

  /** The panel with no note open. */
  empty(): void {
    this.path = "";
    this.chosen = null;
    this.title("");
    this.part("ul").replaceChildren();
    this.part(".summary").textContent = "Open a note to see its versions.";
    this.part("pre").textContent = "";
    this.part("button.restore").hidden = true;
  }

  /** Shows `path`'s versions (the dialog opens); `focus`: the first of
   * them takes the focus (the dialog's always does). In a library in git,
   * its commits too, by time. */
  async show(path: string, focus = true): Promise<void> {
    this.path = path;
    this.chosen = null;
    this.title(path);
    const list = this.part("ul");
    const summary = this.part(".summary");
    list.replaceChildren();
    summary.textContent = "Loading…";
    this.part("pre").textContent = "";
    this.part("button.restore").hidden = true;
    this.openDialog();
    let versions: VersionInfo[];
    let commits: CommitInfo[] = [];
    let next: GitCursor | undefined;
    let gitWhy = "";
    try {
      const log = this.gitRead()
        ? this.conn.request({ t: "git-log", path }).catch((e: unknown) => {
            gitWhy = e instanceof Error ? e.message : String(e);
            return { commits: [] as CommitInfo[], next: undefined };
          })
        : Promise.resolve({ commits: [] as CommitInfo[], next: undefined });
      const [v, l] = await Promise.all([this.conn.request({ t: "versions", path }).then((a) => a.versions), log]);
      versions = v;
      commits = l.commits;
      next = l.next;
    } catch (e) {
      if (this.path === path) summary.textContent = `The history could not be read: ${e instanceof Error ? e.message : String(e)}`;
      return;
    }
    // (another note was asked for meanwhile)
    if (this.path !== path) return;
    list.replaceChildren();
    const said: string[] = [];
    said.push(versions.length === 0 ? "No version is recorded yet" : `${versions.length} version${versions.length === 1 ? "" : "s"}`);
    // (a page of commits ends on its time, perhaps before it found one: a
    // history whose commits are costly to read; "More commits…" goes on)
    if (this.gitRead())
      said.push(
        gitWhy !== ""
          ? `its commits could not be read (${gitWhy})`
          : commits.length === 0
            ? next === undefined
              ? "no commit"
              : "no commit in the first part of the history"
            : `${commits.length}${next === undefined ? "" : " or more"} commit${commits.length === 1 && next === undefined ? "" : "s"}`,
      );
    summary.textContent = `${said.join(", ")}${versions.length + commits.length === 0 ? "." : ", newest first. Choose one to see its text."}`;
    const items: { time: number; li: HTMLLIElement }[] = [];
    for (const v of versions) items.push({ time: v.time, li: this.versionItem(v, path) });
    for (const c of commits) items.push({ time: c.time, li: this.commitItem(c) });
    items.sort((a, b) => b.time - a.time);
    for (const { li } of items) list.append(li);
    if (next !== undefined) this.moreItem(path, next);
    if (focus || this.dialog !== null) list.querySelector("button")?.focus();
  }

  private versionItem(v: VersionInfo, path: string): HTMLLIElement {
    const li = document.createElement("li");
    li.dataset["time"] = String(v.time);
    const b = document.createElement("button");
    b.type = "button";
    b.dataset["n"] = String(v.n);
    b.setAttribute("aria-pressed", "false");
    const named = v.path !== undefined && v.path !== path ? [`as ${v.path}`] : [];
    b.append(row(when(v.time), [ORIGINS[v.origin] ?? v.origin, size(v.size), ...named]));
    b.addEventListener("click", () => void this.choose(v, b));
    li.append(b);
    return li;
  }

  /** A commit in the list: its icon, its first line, who, when and its 8
   * digits (VS Code's Timeline: the message, then the author). */
  private commitItem(c: CommitInfo): HTMLLIElement {
    const li = document.createElement("li");
    li.className = "commit";
    li.dataset["time"] = String(c.time);
    const b = document.createElement("button");
    b.type = "button";
    b.dataset["commit"] = c.id;
    b.setAttribute("aria-pressed", "false");
    const named = c.path !== this.path ? [`as ${c.path}`] : [];
    b.append(icon("git-commit"), row(c.summary === "" ? "(no message)" : c.summary, [c.author, when(c.time), `commit ${c.id.slice(0, 8)}`, ...named]));
    b.addEventListener("click", () => void this.chooseCommit(c, b));
    li.append(b);
    return li;
  }

  /** "More commits": the next page, each in its place by time. */
  private moreItem(path: string, from: GitCursor): void {
    const list = this.part("ul");
    const li = document.createElement("li");
    li.className = "more";
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = "More commits…";
    b.addEventListener("click", async () => {
      b.disabled = true;
      try {
        const l = await this.conn.request({ t: "git-log", path, from });
        if (this.path !== path) return;
        li.remove();
        for (const c of l.commits) {
          const item = this.commitItem(c);
          // (in its place among the saves, newest first)
          const after = [...list.querySelectorAll<HTMLElement>(":scope > li[data-time]")].find((e) => Number(e.dataset["time"]) < c.time);
          if (after === undefined) list.append(item);
          else list.insertBefore(item, after);
        }
        if (l.next !== undefined) this.moreItem(path, l.next);
      } catch (e) {
        b.disabled = false;
        this.part(".summary").textContent = `The commits could not be read: ${e instanceof Error ? e.message : String(e)}`;
      }
    });
    li.append(b);
    list.append(li);
  }

  /** A commit chosen: what it changed in the note, as lines removed and
   * added with two lines of context around each change. */
  private async chooseCommit(c: CommitInfo, button: HTMLButtonElement): Promise<void> {
    for (const b of this.root.querySelectorAll("ul button")) b.setAttribute("aria-pressed", "false");
    button.setAttribute("aria-pressed", "true");
    this.chosen = null;
    this.part("button.restore").hidden = true;
    const pre = this.part("pre");
    try {
      const a = await this.conn.request({ t: "git-show", path: c.path, commit: c.id });
      const shown = changesOf(a.before ?? "", a.text ?? "");
      pre.replaceChildren();
      if (a.before === undefined) pre.append(line("note", `${c.path} was added by this commit.\n`));
      // (in batches: one argument a line is past an engine's limit on a
      // large commit)
      for (let i = 0; i < shown.length; i += 1000) pre.append(...shown.slice(i, i + 1000));
    } catch (e) {
      pre.textContent = `This commit could not be read: ${e instanceof Error ? e.message : String(e)}`;
    }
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
    this.openDialog();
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
        ? "No note was removed, and no rename changed links. (Removed notes and folders are in the library’s .panda/trash.)"
        : `${parts.join("; ")}. Newest first. (Everything removed is also in the library’s .panda/trash.)`;
    const items: { time: number; button: HTMLButtonElement }[] = [];
    for (const r of removals) {
      const b = document.createElement("button");
      b.type = "button";
      b.append(row(r.path, [`removed ${when(r.time)}`, size(r.size)]));
      b.addEventListener("click", () => void this.show(r.path));
      items.push({ time: r.time, button: b });
    }
    for (const r of renames) {
      const b = document.createElement("button");
      b.type = "button";
      b.append(row(`${r.from} renamed to ${r.to}`, [when(r.time), `${r.links} link${r.links === 1 ? "" : "s"} in ${r.notes} note${r.notes === 1 ? "" : "s"} changed`]));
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
      this.dialog?.close();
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
    this.part("pre").replaceChildren();
    for (const b of this.root.querySelectorAll("ul button")) b.setAttribute("aria-pressed", "false");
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
      const path = this.path;
      this.notice(`${path}: the version of ${when(v.time)} was restored.`);
      if (this.dialog !== null) this.dialog.close();
      // (the panel stays, its list with the restore in it)
      else void this.show(path);
      this.restored(path);
    } catch (e) {
      const why = e instanceof ProtocolError || e instanceof Error ? e.message : String(e);
      this.part(".summary").textContent = `Not restored: ${why}`;
    }
  }
}

function line(kind: "added" | "removed" | "same" | "note" | "gap", text: string): HTMLElement {
  const e = document.createElement("span");
  e.className = kind;
  e.textContent = text;
  return e;
}

/** The most lines of a commit's changes shown (GitHub's: a file's diff
 * shows at most 20,000 lines; DESIGN, "What a hostile repository can do",
 * measured): past it, the first ones and how many more. */
export const LINES_SHOWN = 20_000;

/** What changed between two texts, by lines: each change with two lines
 * around it, `+` before a line added and `−` before a line removed (a
 * unified diff's marks), `…` between the parts; at most `most` lines, then
 * how many more there are. */
export function changesOf(before: string, after: string, most = LINES_SHOWN): HTMLElement[] {
  const split = (s: string) => Text.of(s.split(/\r\n?|\n/));
  const a = split(before);
  const b = split(after);
  const chunks = Chunk.build(a, b, { override: lineDiff });
  const out: HTMLElement[] = [];
  if (chunks.length === 0) return [line("note", "No change to this note’s text.\n")];
  let more = 0;
  // (a line's element made only while there is room: its text read then)
  const put = (kind: Parameters<typeof line>[0], text: () => string) => {
    if (out.length < most) out.push(line(kind, text()));
    else more++;
  };
  const CONTEXT = 2;
  let shownUpTo = 0; // lines of b shown, as a line number
  for (const [i, c] of chunks.entries()) {
    const next = chunks[i + 1];
    const nextFirstB = next === undefined ? Infinity : b.lineAt(Math.min(next.fromB, b.length)).number;
    const firstA = a.lineAt(Math.min(c.fromA, a.length)).number;
    const firstB = b.lineAt(Math.min(c.fromB, b.length)).number;
    const lastA = c.fromA === c.toA ? firstA - 1 : a.lineAt(Math.min(c.endA, a.length)).number;
    const lastB = c.fromB === c.toB ? firstB - 1 : b.lineAt(Math.min(c.endB, b.length)).number;
    const from = Math.max(shownUpTo + 1, firstB - CONTEXT);
    if (from > shownUpTo + 1 && out.length > 0) put("gap", () => "…\n");
    for (let n = from; n < firstB; n++) put("same", () => `  ${b.line(n).text}\n`);
    if (out.length >= most) {
      more += Math.max(0, lastA - firstA + 1) + Math.max(0, lastB - firstB + 1);
    } else {
      for (let n = firstA; n <= lastA; n++) put("removed", () => `− ${a.line(n).text}\n`);
      for (let n = firstB; n <= lastB; n++) put("added", () => `+ ${b.line(n).text}\n`);
    }
    shownUpTo = Math.max(lastB, firstB - 1);
    const to = Math.min(b.lines, shownUpTo + CONTEXT, nextFirstB - 1);
    for (let n = shownUpTo + 1; n <= to; n++) put("same", () => `  ${b.line(n).text}\n`);
    shownUpTo = to;
  }
  if (more > 0) out.push(line("note", `… ${more.toLocaleString("en")} more line${more === 1 ? "" : "s"} of this commit’s changes are not shown (at most ${most.toLocaleString("en")}, as GitHub shows of a file).\n`));
  return out;
}
