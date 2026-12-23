// Git in Panda (DESIGN, "Git in Panda", "Sync"):
// Sync now, by hand, where this Panda syncs (`panda serve` and `panda
// open` started with `--git`; the applications' sync is to come). The core
// fetches, brings in and pushes, through the system's `ssh`; the page asks
// and shows. A page sends no address, branch or option: `git-sync` has no
// fields.
//
// - VS Code's sync beside the branch in the status line: its icon, the
//   counts (`1↓ 2↑`, VS Code's), and the state in words: "Synced 14:02",
//   "2 changes not sent", "Offline", "HOST does not answer since 14:02";
//   the rest in its tooltip (ssh's own words after a failure). A click, or
//   Enter, syncs (VS Code's); while it syncs, stops it (as a download's
//   button stops it in Safari): the connection ended, nothing of it
//   believed, or, while it writes what came, finished by the next.
// - The command list's "Git: sync now" and "Git: stop syncing"; Panda's
//   menu's line on a phone.
// - The conflict rule's notices: a note whose same lines changed on both
//   sides keeps what came under its name, this device's text beside it as
//   `NAME (conflict, DEVICE, DATE).md`; a notice says so and stays (in
//   every page, until dismissed), with Compare: the two side by side,
//   their differing lines marked. A note removed on one side and changed
//   on the other is kept, changed, and said.

import type { Connection } from "./connection";
import type { Git, SyncView } from "./git";
import { icon, iconButton } from "./icons";
import { lineDiff } from "./linediff";
import { ProtocolError, type GitSynced, type SyncCopy, type SyncKept } from "./protocol";

/** What Sync now asks of the rest (main.ts gives it). */
export interface SyncHost {
  conn: Connection;
  /** An answer to what the person did (status.ts). */
  say(text: string): void;
  /** A state that stays (status.ts), with a × and one action. */
  raise(key: string, text: string, dismiss?: () => void, action?: { words: string; run: () => void }): void;
  clear(key: string): void;
  /** After a sync by hand that failed: a new host's question (sshkey.ts);
   * true when the person trusted it. */
  askNewHost?(): Promise<boolean>;
}

export const SYNC_COMMANDS = ["git.sync", "git.stop"] as const;

/** "14:02", the device's time. */
export function clock(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** The status line's words for a sync's view: the text and the tooltip,
 * and the state (for its colour); null: nothing shown. */
export function syncLine(v: SyncView | undefined, busy: boolean): { text: string; title: string; state: string } | null {
  if (v === undefined) return null;
  if (v.refused !== undefined) {
    return { text: "", title: `Sync now is off here: ${v.refused}`, state: "refused" };
  }
  const ahead = v.ahead ?? 0;
  const behind = v.behind ?? 0;
  const counts = ahead > 0 || behind > 0 ? `${behind}↓ ${ahead}↑` : "";
  const host = v.host ?? "the remote";
  const where = `${v.upstream ?? "the upstream"} on ${host}`;
  const known = [
    ahead > 0 ? `${plural(ahead, "commit", "commits")} here not sent.` : "",
    behind > 0 ? `${plural(behind, "commit", "commits")} fetched not brought in yet.` : "",
    v.synced_at !== undefined ? `Last synced at ${clock(v.synced_at)}.` : "",
  ]
    .filter((s) => s !== "")
    .join(" ");
  const click = "Click to sync now: fetch, bring in, then send this branch.";
  const with_ = (words: string) => [counts, words].filter((s) => s !== "").join(" ");
  if (busy) return { text: with_("Syncing…"), title: `Syncing with ${where}… Click to stop.`, state: "syncing" };
  if (v.half_way === true) {
    return { text: with_("Sync not finished"), title: `A sync with ${where} stopped half way: Sync now finishes it. ${known}`, state: "half-way" };
  }
  if (v.failed !== undefined) {
    const since = v.failed_since === undefined ? "" : ` since ${clock(v.failed_since)}`;
    if (v.failed === "stopped") {
      return { text: with_("Sync stopped"), title: `${v.message ?? "Sync stopped by you."} ${known} ${click}`.trim(), state: "ready" };
    }
    const words =
      v.failed === "offline"
        ? "Offline"
        : v.failed === "not-answering"
          ? `${host} does not answer${since}`
          : v.failed === "new-host"
            ? `New host: ${host}`
            : "Not synced";
    return { text: with_(words), title: `${v.message ?? words} ${known} ${click}`.trim(), state: "failed" };
  }
  const words = ahead > 0 ? `${plural(ahead, "change", "changes")} not sent` : v.synced_at !== undefined ? `Synced ${clock(v.synced_at)}` : "";
  return { text: with_(words), title: `Git: ${where}. ${known} ${click}`.replace(/\s+/g, " ").trim(), state: "ready" };
}

/** A conflict copy's notice. */
export function copyWords(c: SyncCopy): string {
  return `${c.path}: the same lines changed here and on another device. What came keeps the name; your text is beside it, in ${c.copy}.`;
}

/** A note kept, changed, though removed on one side. */
export function keptWords(k: SyncKept): string {
  return k.removed_here
    ? `${k.path} was removed here and changed on another device: the changed note is kept.`
    : `${k.path} was removed on another device and changed here: your changed note is kept.`;
}

/** What a sync did, in a sentence. */
export function syncedWords(s: GitSynced): string {
  const parts = [
    s.resumed === true ? "a sync stopped half way finished" : "",
    s.brought > 0 ? `${plural(s.brought, "commit", "commits")} brought in` : "",
    s.sent > 0 ? `${plural(s.sent, "commit", "commits")} sent` : "",
    s.copies.length > 0 ? `${plural(s.copies.length, "note", "notes")} kept beside another` : "",
  ].filter((p) => p !== "");
  return parts.length === 0 ? "Synced: nothing new on either side." : `Synced: ${parts.join(", ")}.`;
}

function why(e: unknown): string {
  return e instanceof ProtocolError ? e.message : "the server is not reachable. Try again when it is.";
}

export class Sync {
  private busy = false;
  /** The notices raised, by key. */
  private raised = new Set<string>();

  constructor(
    private readonly host: SyncHost,
    /** The status line's place for it (`#git-sync`). */
    private readonly indicator: HTMLElement,
    private readonly git: Git,
    private readonly compare: HTMLDialogElement,
  ) {
    indicator.hidden = true;
    indicator.addEventListener("click", () => void this.press());
    indicator.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" && e.key !== " ") return;
      e.preventDefault();
      void this.press();
    });
    const close = compare.querySelector<HTMLButtonElement>("button.close");
    if (close !== null) iconButton(close, "x", "Close");
    close?.addEventListener("click", () => compare.close());
  }

  private get view(): SyncView | undefined {
    const g = this.git.current;
    return g.state === "repository" && g.writes === true ? g.sync : undefined;
  }

  /** Whether Sync now runs here now. */
  get ready(): boolean {
    const v = this.view;
    return v !== undefined && v.refused === undefined && !this.busy;
  }

  offers(name: string): boolean {
    if (name === "git.stop") return this.busy;
    return !(SYNC_COMMANDS as readonly string[]).includes(name) || this.ready;
  }

  /** Why "Git: sync now" (or "Git: stop syncing") is not offered. */
  notOffered(): string {
    if (!this.busy && this.ready) return "No sync is under way on this page.";
    const g = this.git.current;
    if (g.state !== "repository") return "This library is not in a git repository Panda reads.";
    if (g.writes !== true) return "This Panda was started without --git: it shows the repository and changes nothing in it.";
    const v = g.sync;
    if (v === undefined) return "This Panda does not sync: Sync now is in panda serve and panda open started with --git.";
    if (v.refused !== undefined) return v.refused;
    return "A sync is under way.";
  }

  commands(): Record<string, () => boolean> {
    return {
      "git.sync": () => this.offers("git.sync") && (void this.now(), true),
      "git.stop": () => this.offers("git.stop") && (void this.stop(), true),
    };
  }

  /** Panda's menu's line on a phone's width; null: none. */
  menuLine(): { label: string; disabled: boolean } | null {
    const l = syncLine(this.view, this.busy);
    if (l === null) return null;
    if (this.busy) return { label: `${l.text}: stop`, disabled: false };
    return { label: l.text === "" ? "Git: sync now" : `${l.text}: sync now`, disabled: !this.ready };
  }

  /** The status line's item (and the menu's line): sync now, or stop the
   * sync under way. */
  press(): Promise<void> {
    return this.busy ? this.stop() : this.now();
  }

  /** Stops the sync under way (its own answer then says so). */
  async stop(): Promise<void> {
    if (!this.busy) return;
    try {
      await this.host.conn.request({ t: "git-sync-stop" });
    } catch (e) {
      this.host.say(`Not stopped: ${why(e)}`);
    }
  }

  /** Sync now. */
  async now(): Promise<void> {
    if (!this.ready) {
      if (this.view !== undefined || this.git.current.state === "repository") this.host.say(this.notOffered());
      return;
    }
    this.busy = true;
    this.changed();
    let again = false;
    try {
      const a = await this.host.conn.request({ t: "git-sync" });
      this.host.say(syncedWords(a["git-synced"]));
    } catch (e) {
      const w = why(e);
      this.busy = false;
      this.changed();
      // (Panda's own SSH: a host met for the first time is asked about,
      // and synced with once the person trusts it)
      again = (await this.host.askNewHost?.()) === true;
      if (!again) this.host.say(w.startsWith("Sync stopped by you") ? w : `Not synced: ${w}`);
    } finally {
      this.busy = false;
      this.changed();
    }
    if (again) await this.now();
  }

  /** The core's `git` event (after git.ts took it). */
  changed(): void {
    const v = this.view;
    const l = syncLine(v, this.busy);
    this.indicator.hidden = l === null;
    if (l === null) {
      this.indicator.replaceChildren();
      this.indicator.removeAttribute("title");
      this.indicator.removeAttribute("role");
      this.indicator.removeAttribute("tabindex");
    } else {
      this.indicator.dataset["state"] = l.state;
      const words = document.createElement("span");
      words.textContent = l.text;
      this.indicator.replaceChildren(icon("refresh"), ...(l.text === "" ? [] : [words]));
      this.indicator.title = l.title;
      this.indicator.setAttribute("aria-label", l.title);
      if (l.state === "refused") {
        this.indicator.removeAttribute("role");
        this.indicator.removeAttribute("tabindex");
      } else {
        this.indicator.setAttribute("role", "button");
        this.indicator.tabIndex = 0;
      }
    }
    this.notices(v);
  }

  /** The conflict rule's notices: raised while the core keeps them. */
  private notices(v: SyncView | undefined): void {
    const now = new Set<string>();
    for (const c of v?.copies ?? []) {
      const key = `sync-copy:${c.copy}`;
      now.add(key);
      const compare = c.commit === "" ? undefined : { words: "Compare", run: () => void this.show(c) };
      this.host.raise(key, copyWords(c), () => this.dismiss(c.copy), compare);
    }
    for (const k of v?.kept ?? []) {
      const key = `sync-kept:${k.path}`;
      now.add(key);
      this.host.raise(key, keptWords(k), () => this.dismiss(k.path));
    }
    for (const key of this.raised) if (!now.has(key)) this.host.clear(key);
    this.raised = now;
  }

  private dismiss(path: string): void {
    void this.host.conn.request({ t: "git-sync-dismiss", path }).catch(() => {});
  }

  /** Compare: this device's text and what came, side by side, as the
   * merge commit holds them; the lines that differ marked. */
  async show(c: SyncCopy): Promise<void> {
    const d = this.compare;
    const part = (s: string) => d.querySelector<HTMLElement>(s)!;
    part("h3.mine").textContent = `${c.copy} (this device’s)`;
    part("h3.theirs").textContent = `${c.path} (as it came)`;
    part("pre.mine").replaceChildren();
    part("pre.theirs").replaceChildren();
    part("p.error").textContent = "";
    if (!d.open) d.showModal();
    try {
      const [mine, theirs] = await Promise.all([
        this.host.conn.request({ t: "git-show", path: c.copy, commit: c.commit }),
        this.host.conn.request({ t: "git-show", path: c.path, commit: c.commit }),
      ]);
      if (mine.text === undefined || theirs.text === undefined) {
        part("p.error").textContent = "Not text, or too large to show here: open the two notes to compare them.";
        return;
      }
      const changes = lineDiff(mine.text, theirs.text);
      fill(part("pre.mine"), mine.text, changes.map((ch) => [ch.fromA, ch.toA]));
      fill(part("pre.theirs"), theirs.text, changes.map((ch) => [ch.fromB, ch.toB]));
    } catch (e) {
      part("p.error").textContent = why(e);
    }
  }
}

/** `pre` filled with `text`'s lines, those within `ranges` marked. */
function fill(pre: HTMLElement, text: string, ranges: readonly (readonly [number, number])[]): void {
  let at = 0;
  const out: Node[] = [];
  for (const line of text.split(/(?<=\n)/)) {
    const end = at + line.length;
    const changed = ranges.some(([from, to]) => from < to && from < end && to > at);
    if (changed) {
      const s = document.createElement("span");
      s.className = "changed";
      s.textContent = line;
      out.push(s);
    } else out.push(document.createTextNode(line));
    at = end;
  }
  pre.replaceChildren(...out);
}
