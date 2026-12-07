// Git in Panda (DESIGN, "Git in Panda", "Reading a repository"): the
// repository around the library, seen. The core reads it (on a thread of
// its own) and tells every page what it is (`git` events); the page only
// shows it, as VS Code shows its git:
//
// - the branch in the status line: the branch's icon and its name, with
//   VS Code's `*` when something changed and `!` while a merge or a rebase
//   is under way, and the state in words beside it ("(Rebasing)", as VS
//   Code's; "(Merging)", "(detached)", "(no commits yet)"); a commit's
//   icon and its first 8 digits when no branch is checked out;
// - the files' marks: a changed file's name in its colour with VS Code's
//   letter at the row's end (M changed, A added, U new, T a link that
//   became a file or the other way, ! conflicted), a folder that holds
//   one in that colour with a dot, an ignored file or folder dimmed
//   (`gitDecoration.*`'s colours: `grounds.css`);
// - in a restricted library, git is not read at all (VS Code's git is off
//   in its Restricted Mode): the status line says so in a few words.
// - commit.ts: where Panda may write to the repository (`writes`:
//   an application's server, or one started with `--git`), the branch is
//   a button that opens Commit…, as Zed's branch in its status bar opens
//   its git panel.

import type { SyncCopy, SyncKept } from "./protocol";
import type { FileTree } from "./tree";
import { icon } from "./icons";

/** VS Code's letters: changed, added, new (untracked), type changed,
 * conflicted; `I` ignored (dimmed, no letter shown). */
export type Letter = "M" | "A" | "U" | "T" | "!";

export interface GitHead {
  branch?: string;
  commit?: string;
  detached?: boolean;
  unborn?: boolean;
  doing?: "merge" | "rebase" | "cherry-pick" | "revert" | "bisect" | "apply";
}

export interface GitMarks {
  files: Record<string, Letter>;
  untracked?: string[];
  ignored?: string[];
  removed?: number;
  /** Too many changes to mark (the core's bound): none are sent. */
  too_many?: boolean;
}

/** The core's `git` event (DESIGN, protocol 0). */
export interface GitView {
  state: "none" | "restricted" | "off" | "refused" | "slow" | "repository";
  message?: string;
  head?: GitHead;
  marks?: GitMarks;
  above?: boolean;
  /** Panda may write to this repository (Commit…). */
  writes?: boolean;
  /** Sync now (sync.ts): only where this server syncs. */
  sync?: SyncView;
}

/** The status line's sync (the core's `SyncView`). */
export interface SyncView {
  /** "origin/main"; absent: none (`refused` says why). */
  upstream?: string;
  host?: string;
  ahead?: number;
  behind?: number;
  /** Why Sync now cannot run here (no upstream, a setting refused). */
  refused?: string;
  /** The last sync that ended well, in ms since 1970. */
  synced_at?: number;
  failed?: "offline" | "not-answering" | "refused" | "stopped" | "new-host";
  failed_since?: number;
  message?: string;
  /** A sync stopped half way: the next Sync now finishes it. */
  half_way?: boolean;
  copies?: SyncCopy[];
  kept?: SyncKept[];
  /** This Panda syncs with its own SSH (the applications): its key's
   * place is offered (sshkey.ts). */
  own?: boolean;
  /** A host the last sync met for the first time (Panda's own SSH). */
  new_host?: HostKey;
}

/** A host's key, as the person is shown it (sshkey.ts). */
export interface HostKey {
  host: string;
  port: number;
  /** `ssh-ed25519`, `ssh-rsa`. */
  kind: string;
  /** `SHA256:` and unpadded base64, as OpenSSH writes it. */
  fingerprint: string;
  key: string;
}

/** A row's mark: its letter (`I`: ignored), and its words. */
export interface Decoration {
  letter: Letter | "I";
  /** A folder's mark is what it holds: drawn as a dot. */
  holds: boolean;
  words: string;
}

const WORDS: Record<Letter | "I", string> = {
  M: "changed since the last commit",
  A: "added, not committed yet",
  U: "new: not in git yet",
  T: "changed from a file to a link, or a link to a file",
  "!": "conflicted",
  I: "ignored by git (.gitignore)",
};

/** Which mark a folder shows when it holds several: the strongest. */
const RANK: Record<Letter, number> = { "!": 5, M: 4, T: 3, A: 2, U: 1 };

const DOING: Record<NonNullable<GitHead["doing"]>, string> = {
  merge: "Merging",
  rebase: "Rebasing",
  "cherry-pick": "Cherry-picking",
  revert: "Reverting",
  bisect: "Bisecting",
  apply: "Applying patches",
};

/** The folders above `path` ("a/b/c.md": "a/b", "a"), nearest first, and
 * `""` (the library) last. */
function above(path: string): string[] {
  const out: string[] = [];
  let p = path;
  for (;;) {
    const i = p.lastIndexOf("/");
    if (i < 0) break;
    p = p.slice(0, i);
    out.push(p);
  }
  out.push("");
  return out;
}

export class Git {
  private view: GitView = { state: "none" };
  private files = new Map<string, Letter>();
  private untracked = new Set<string>();
  private ignored = new Set<string>();
  /** Each folder holding a mark, with the strongest it holds. */
  private holds = new Map<string, Letter>();

  /** Commit… (commit.ts), opened by the branch where Panda may write. */
  onCommit: (() => void) | null = null;

  constructor(
    /** The status line's place for it (`#git`). */
    private readonly indicator: HTMLElement,
    private readonly tree: FileTree,
  ) {
    indicator.hidden = true;
    tree.decorate = (path, kind) => this.decoration(path, kind);
    const open = () => {
      if (this.writes) this.onCommit?.();
    };
    indicator.addEventListener("click", open);
    indicator.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" && e.key !== " ") return;
      e.preventDefault();
      open();
    });
  }

  /** Whether Panda may write to the repository now: Commit… is offered. */
  get writes(): boolean {
    return this.view.state === "repository" && this.view.writes === true;
  }

  /** Whether the note at `path` changed since the last commit (its
   * changes can be discarded). */
  changedNote(path: string): boolean {
    if (this.view.state !== "repository") return false;
    const l = this.files.get(path);
    return l === "M" || l === "U" || l === "T" || (l === undefined && [path, ...above(path)].some((f) => this.untracked.has(f)));
  }

  /** What the core said last. */
  get current(): GitView {
    return this.view;
  }

  /** A new `hello`: nothing is known until the core says (it says
   * nothing of a library in no repository). */
  hello(): void {
    this.changed({ state: "none" });
  }

  /** The core's `git` event. */
  changed(v: GitView): void {
    this.view = v;
    const m = v.state === "repository" ? v.marks : undefined;
    this.files = new Map(Object.entries(m?.files ?? {}));
    this.untracked = new Set(m?.untracked ?? []);
    this.ignored = new Set(m?.ignored ?? []);
    this.holds = new Map();
    const hold = (folder: string, l: Letter) => {
      const was = this.holds.get(folder);
      if (was === undefined || RANK[l] > RANK[was]) this.holds.set(folder, l);
    };
    for (const [p, l] of this.files) for (const f of above(p)) hold(f, l);
    for (const d of this.untracked) {
      hold(d, "U");
      for (const f of above(d)) hold(f, "U");
    }
    this.showIndicator();
    this.tree.redecorate();
  }

  /** The mark of a row of the files' list, or none. */
  decoration(path: string, kind: "file" | "folder"): Decoration | null {
    if (this.view.state !== "repository") return null;
    const under = (set: ReadonlySet<string>) => set.has(path) || above(path).some((f) => set.has(f));
    if (kind === "file") {
      const l = this.files.get(path) ?? (under(this.untracked) ? "U" : under(this.ignored) ? "I" : null);
      return l === null ? null : { letter: l, holds: false, words: WORDS[l] };
    }
    if (under(this.untracked)) return { letter: "U", holds: true, words: "new: not in git yet" };
    const l = this.holds.get(path);
    if (l !== undefined) return { letter: l, holds: true, words: "holds changes since the last commit" };
    if (under(this.ignored)) return { letter: "I", holds: false, words: WORDS.I };
    return null;
  }

  /** How many notes changed (for the tooltip). */
  private changedCount(): number {
    return this.files.size + this.untracked.size + (this.view.marks?.removed ?? 0);
  }

  /** The status line's words and tooltip, or none. */
  line(): { icon: "git-branch" | "git-commit"; text: string; title: string } | null {
    const v = this.view;
    switch (v.state) {
      case "none":
        return null;
      case "restricted":
        return {
          icon: "git-branch",
          text: "Git not read",
          title:
            "This library is in a git repository. Panda does not read git in a restricted library (as VS Code, whose git is off in its Restricted Mode): trust the library to see its branch and its changes.",
        };
      case "off":
        return { icon: "git-branch", text: "Git left alone", title: v.message ?? "" };
      case "refused":
        return { icon: "git-branch", text: "Git not read", title: v.message ?? "" };
      case "slow":
        return { icon: "git-branch", text: "Git not answering", title: v.message ?? "" };
      case "repository":
        break;
    }
    const h = v.head ?? {};
    const changed = this.changedCount();
    const tooMany = v.marks?.too_many === true;
    const dirty = changed > 0 || tooMany ? "*" : "";
    const bang = h.doing === "merge" || h.doing === "rebase" ? "!" : "";
    const doing = h.doing === undefined ? "" : ` (${DOING[h.doing]})`;
    const where = v.above ? " The repository’s root is a folder above this library: only this library’s notes are shown." : "";
    const count = tooMany
      ? "Too many changes to mark: more files changed since the last commit than the files' list marks (100,000, or 8 MB of their names), so none is marked."
      : changed === 0
        ? "Nothing changed since the last commit."
        : `${changed} ${changed === 1 ? "file" : "files"} changed since the last commit.`;
    if (h.detached || h.branch === undefined) {
      const id = h.commit ?? "";
      return {
        icon: "git-commit",
        text: `${id}${dirty}${bang} (detached)${doing}`,
        title: `Git: no branch is checked out; the commit ${id} is (a detached HEAD).${doing === "" ? "" : ` ${DOING[h.doing!]}: another git is in the middle of it.`} ${count}${where}`,
      };
    }
    const unborn = h.unborn ? " (no commits yet)" : "";
    return {
      icon: "git-branch",
      text: `${h.branch}${dirty}${bang}${doing}${unborn}`,
      title: `Git: the branch ${h.branch}${h.unborn ? ", which has no commit yet" : ""}.${doing === "" ? "" : ` ${DOING[h.doing!]}: another git is in the middle of it.`} ${count}${where}`,
    };
  }

  /** Panda's menu's line on a phone's width, where the bar has no room. */
  menuLine(): string | null {
    const l = this.line();
    return l === null ? null : l.text.startsWith("Git") ? l.text : `Git: ${l.text}`;
  }

  private showIndicator(): void {
    const l = this.line();
    this.indicator.hidden = l === null;
    this.indicator.dataset["state"] = this.view.state;
    if (l === null) {
      this.indicator.replaceChildren();
      this.indicator.removeAttribute("title");
      return;
    }
    const words = document.createElement("span");
    words.textContent = l.text;
    this.indicator.replaceChildren(icon(l.icon), words);
    const title = this.writes ? `${l.title} Click to commit (Commit…).` : l.title;
    this.indicator.title = title;
    this.indicator.setAttribute("aria-label", title);
    // (a button only where it does something)
    if (this.writes) {
      this.indicator.setAttribute("role", "button");
      this.indicator.tabIndex = 0;
    } else {
      this.indicator.removeAttribute("role");
      this.indicator.removeAttribute("tabindex");
    }
  }
}
