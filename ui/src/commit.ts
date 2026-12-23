// Git in Panda (DESIGN, "Git in Panda", "Commit and discard"):
// Commit… by hand, and a note's changes discarded. The core does the
// writing (git.rs's `write`); the page asks and shows. Only where Panda may
// write to the repository (`writes` in the `git` event: an application's
// server, or one started with `--git`); elsewhere neither is offered, and
// the core refuses both whatever a page sends.
//
// - Commit… is VS Code's and Zed's commit box, in a dialog: the message
//   (its placeholder `Message (commit on "main")`, VS Code's; Ctrl-Enter,
//   Cmd-Enter on a Mac, commits, as both), the changed files each with git's
//   letter, a box to tick and the discard button at the row's end (VS Code's
//   inline "Discard Changes"), and one button, Commit. Nothing ticked: every
//   change is committed (VS Code's smart commit, Zed's commit with nothing
//   staged), said above the button; some ticked: those. No staging area.
// - Who commits is said under the list ("Name <email>", as git reads it);
//   with none, or anything else that stops a commit (a merge under way,
//   another git's lock, a detached HEAD), the core's sentence instead, and
//   the button is off.
// - Discard asks first, in VS Code's words, and says where what is
//   discarded stays: a note's text goes to its History (restored from
//   there), a new note to the library's trash.
// - Opened by the branch in the status line (Zed's), Panda's menu's git
//   line on a phone, and the command list ("Git: commit…", "Git: discard
//   this note's changes…").

import type { Connection } from "./connection";
import type { Git } from "./git";
import { icon } from "./icons";
import { type GitChange, type GitChanges, ProtocolError } from "./protocol";

/** What the dialog asks of the rest (main.ts gives it). */
export interface CommitHost {
  conn: Connection;
  /** An answer to what the person did (status.ts). */
  say(text: string): void;
  /** The open note's name in the library, if a note is open. */
  currentPath(): string | null;
}

/** The commands, by name. */
export const COMMIT_COMMANDS = ["git.commit", "git.discard"] as const;

const OURS: ReadonlySet<string> = new Set(COMMIT_COMMANDS);

/** Each letter's words (git.ts's, and `D`). */
const WORDS: Record<GitChange["mark"], string> = {
  M: "changed since the last commit",
  A: "added, not committed yet",
  U: "new: not in git yet",
  T: "changed from a file to a link, or a link to a file",
  "!": "conflicted",
  D: "removed since the last commit",
};

function why(e: unknown): string {
  return e instanceof ProtocolError ? e.message : "the server is not reachable. Try again when it is.";
}

const apple = /Mac|iPhone|iPad/.test(navigator.platform);

export class Commit {
  private listed: GitChanges | null = null;
  private busy = false;
  private readonly message: HTMLTextAreaElement;
  private readonly list: HTMLUListElement;
  private readonly scope: HTMLElement;
  private readonly author: HTMLElement;
  private readonly error: HTMLElement;
  private readonly button: HTMLButtonElement;

  constructor(
    private readonly host: CommitHost,
    private readonly dialog: HTMLDialogElement,
    private readonly git: Git,
  ) {
    this.message = this.part<HTMLTextAreaElement>("textarea");
    this.list = this.part<HTMLUListElement>("ul.changes");
    this.scope = this.part("p.scope");
    this.author = this.part("p.author");
    this.error = this.part("p.error");
    this.button = this.part<HTMLButtonElement>("button.commit");
    this.part("button.cancel").addEventListener("click", () => dialog.close());
    this.part("form").addEventListener("submit", (e) => {
      e.preventDefault();
      void this.commit();
    });
    this.message.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && (apple ? e.metaKey : e.ctrlKey) && !e.shiftKey && !e.altKey) {
        e.preventDefault();
        void this.commit();
      }
    });
    this.message.addEventListener("input", () => this.showScope());
    this.list.addEventListener("change", () => this.showScope());
    git.onCommit = () => this.open();
  }

  /** Whether the command `name` is offered now. Every other command is. */
  offers(name: string): boolean {
    if (!OURS.has(name)) return true;
    if (!this.git.writes) return false;
    if (name === "git.commit") return true;
    const path = this.host.currentPath();
    return path !== null && this.git.changedNote(path);
  }

  static owns(name: string): boolean {
    return OURS.has(name);
  }

  /** Why the command `name` is not offered, for the command list. */
  notOffered(): string {
    if (!this.git.writes) {
      return this.git.current.state === "repository"
        ? "This Panda was started without --git: it shows the repository and changes nothing in it."
        : "This library is not in a git repository Panda reads.";
    }
    return "This note has no changes since the last commit.";
  }

  /** The commands, by name (the command list, keymap.ts). */
  commands(): Record<string, () => boolean> {
    return {
      "git.commit": () => this.offers("git.commit") && (this.open(), true),
      "git.discard": () => {
        const path = this.host.currentPath();
        if (path === null || !this.offers("git.discard")) return false;
        void this.discard(path, this.isNew(path) ? "U" : "M");
        return true;
      },
    };
  }

  /** Commit…: the changes asked of the core, the dialog shown. */
  open(): void {
    if (!this.git.writes) return;
    if (!this.dialog.open) {
      // (a new look: nothing of the last one's list, nothing ticked)
      this.listed = null;
      this.list.replaceChildren();
      this.author.textContent = "";
      this.error.textContent = "";
      this.scope.textContent = "Looking at the changes…";
      this.showScope();
      this.dialog.showModal();
    }
    this.message.focus();
    void this.refresh();
  }

  /** The core's `git` event: the repository changed (a save, a commit
   * made elsewhere): an open Commit… lists again, as VS Code's list
   * follows; closed where Panda may no longer write. */
  changed(): void {
    if (!this.dialog.open) return;
    if (!this.git.writes) {
      this.dialog.close();
      return;
    }
    if (!this.busy) void this.refresh();
  }

  /** The list asked again (after a discard, at opening). */
  private async refresh(): Promise<void> {
    const ticked = new Set(this.ticked());
    let c: GitChanges;
    try {
      c = (await this.host.conn.request({ t: "git-changes" }))["git-changes"];
    } catch (e) {
      this.listed = null;
      this.list.replaceChildren();
      this.author.textContent = "";
      this.scope.textContent = "";
      this.error.textContent = `The changes could not be listed: ${why(e)}`;
      this.showScope();
      return;
    }
    this.listed = c;
    this.message.placeholder = c.branch === undefined ? "Message" : `Message (commit on "${c.branch}")`;
    // the list made again, the focus and the scroll kept where they were
    // (by the row's path)
    const focused = document.activeElement;
    const at = focused instanceof HTMLElement && this.list.contains(focused) ? focused.closest<HTMLElement>("li")?.dataset["path"] : undefined;
    const part = focused instanceof HTMLElement && focused.classList.contains("discard") ? "button.discard" : "input";
    const scroll = this.list.scrollTop;
    this.list.replaceChildren(...c.files.map((f) => this.row(f, ticked.has(f.path))));
    this.list.scrollTop = scroll;
    if (at !== undefined) {
      const row = [...this.list.children].find((li) => (li as HTMLElement).dataset["path"] === at);
      const back = row?.querySelector<HTMLElement>(part);
      // (a row gone: the list itself keeps it in the dialog)
      if (back !== null && back !== undefined && !(back as HTMLButtonElement | HTMLInputElement).disabled) back.focus();
      else this.message.focus();
    }
    if (c.too_many) this.error.textContent = "More files changed than are listed here: commit them with git.";
    // (where the name comes from: git's configuration, or the person's
    // settings where git names no one)
    const from = c.from_settings === true ? "from Panda’s settings" : "as git says";
    this.author.textContent = c.refused ?? (c.author === undefined ? "" : `Committed by ${c.author}, ${from}. No hook runs.`);
    this.author.classList.toggle("refused", c.refused !== undefined);
    this.showScope();
  }

  private row(f: GitChange, ticked: boolean): HTMLLIElement {
    const li = document.createElement("li");
    li.dataset["path"] = f.path;
    li.dataset["git"] = f.mark;
    const label = document.createElement("label");
    const box = document.createElement("input");
    box.type = "checkbox";
    box.value = f.path;
    // (a link: Panda commits none; its box off, and left out of every
    // change)
    box.checked = ticked && f.link !== true;
    box.disabled = f.link === true;
    if (f.link === true) li.dataset["link"] = "";
    const name = document.createElement("span");
    name.className = "name";
    name.textContent = f.path;
    name.title = f.link === true ? `${f.path}: a link. Panda commits and discards no links: use git for it.` : `${f.path}: ${WORDS[f.mark]}`;
    const letter = document.createElement("span");
    letter.className = "letter";
    letter.textContent = f.mark;
    letter.title = WORDS[f.mark];
    label.append(box, name, letter);
    const discard = document.createElement("button");
    discard.type = "button";
    discard.className = "discard icon-only";
    discard.append(icon("arrow-back-up"));
    const words = f.mark === "U" ? `Remove ${f.path} (it is new: not in git)` : `Discard the changes of ${f.path}`;
    discard.title = words;
    discard.setAttribute("aria-label", words);
    // (what Panda cannot bring back is git's: a file it does not open, a
    // link, what git staged or left conflicted)
    discard.disabled = f.no_discard === true;
    discard.addEventListener("click", () => void this.discard(f.path, f.mark));
    li.append(label, discard);
    return li;
  }

  private ticked(): string[] {
    return [...this.list.querySelectorAll<HTMLInputElement>("input[type=checkbox]")].filter((b) => b.checked && !b.disabled).map((b) => b.value);
  }

  /** What "every change" takes: the listed files but links. */
  private every(): string[] {
    return (this.listed?.files ?? []).filter((f) => f.link !== true).map((f) => f.path);
  }

  /** What Commit takes, said above it; the button on when it can. */
  private showScope(): void {
    const c = this.listed;
    const n = this.every().length;
    const links = (c?.files.length ?? 0) - n;
    const ticked = this.ticked().length;
    const left = links === 0 ? "" : ` ${links === 1 ? "A link is" : `${links} links are`} left out: Panda commits no links (use git for ${links === 1 ? "it" : "them"}).`;
    if (c !== null)
      this.scope.textContent =
        (n === 0 && links === 0
          ? "Nothing changed since the last commit."
          : n === 0
            ? "Nothing Panda commits changed since the last commit."
            : ticked === 0
              ? `Commits every change: ${n === 1 ? "the one file" : `all ${n} files`}. Tick some to commit only those.`
              : `Commits the ${ticked === 1 ? "file" : `${ticked} files`} ticked.`) + left;
    this.button.disabled = this.busy || c === null || c.refused !== undefined || n === 0;
  }

  private async commit(): Promise<void> {
    const c = this.listed;
    if (this.busy || c === null || this.button.disabled) return;
    if (this.message.value.trim() === "") {
      this.error.textContent = "A commit needs a message.";
      this.message.focus();
      return;
    }
    const ticked = this.ticked();
    const paths = ticked.length > 0 ? ticked : this.every();
    this.busy = true;
    this.button.textContent = "Committing…";
    this.error.textContent = "";
    this.showScope();
    try {
      const done = (await this.host.conn.request({ t: "git-commit", message: this.message.value, paths }))["git-committed"];
      this.message.value = "";
      this.dialog.close();
      this.host.say(`Committed ${done.count === 1 ? "one file" : `${done.count} files`} on ${done.branch} (${done.id.slice(0, 8)}).`);
    } catch (e) {
      this.error.textContent = `Not committed: ${why(e)}`;
      void this.refresh();
    } finally {
      this.busy = false;
      this.button.textContent = "Commit";
      this.showScope();
    }
  }

  private isNew(path: string): boolean {
    return this.git.decoration(path, "file")?.letter === "U";
  }

  /** A note's changes discarded, asked first (VS Code's words, and where
   * they stay). */
  private async discard(path: string, mark: GitChange["mark"]): Promise<void> {
    const question =
      mark === "U"
        ? `Are you sure you want to DELETE the following untracked file: “${path}”?\n\nIt is moved to the library’s trash (.panda/trash); “Removed, renamed…” lists it, and its versions stay in the history.`
        : mark === "D"
          ? `Bring back '${path}' as it is in the last commit?`
          : `Are you sure you want to discard changes in “${path}”?\n\nIts text becomes the last commit’s. What it holds now stays in its History, from where it can be restored.`;
    if (!window.confirm(question)) return;
    try {
      await this.host.conn.request({ t: "git-discard", path });
      this.host.say(mark === "U" ? `${path} was removed to the library’s trash.` : mark === "D" ? `${path} is back, as in the last commit.` : `${path}’s changes were discarded: what it held is in its History.`);
    } catch (e) {
      const text = `${path}’s changes were not discarded: ${why(e)}`;
      if (this.dialog.open) this.error.textContent = text;
      else this.host.say(text);
    }
    if (this.dialog.open) void this.refresh();
  }

  private part<T extends HTMLElement = HTMLElement>(selector: string): T {
    const e = this.dialog.querySelector<T>(selector);
    if (e === null) throw new Error(`#${this.dialog.id} ${selector} is missing`);
    return e;
  }
}
