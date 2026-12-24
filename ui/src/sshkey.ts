// Git in Panda (DESIGN, "Git in Panda", "Panda's
// own SSH"): where Panda syncs with its own SSH (the applications), the one
// place for its key, and a new host's question.
//
// - "Git: Panda's SSH key…" in the command list: the public half with
//   Copy, a button to GitHub's page for an account's SSH keys, the line
//   for `authorized_keys` on a computer of the person's own (restricted to
//   git), and the hosts Panda knows, each forgotten by its own act
//   (OpenSSH's `ssh-keygen -R`; GitHub's, built in, are not). The private
//   half is never sent to the page.
// - A sync that meets a host for the first time asks, after Sync now by
//   hand: "First connection to HOST", its key's fingerprint, and what to
//   check; Cancel is the default (Enter or Esc trusts nothing); "Trust and
//   Sync" keeps the key and syncs. Never asked on a sync the person did not
//   start here, never trusted without the act. A changed key is refused in
//   the sync's own words, with no button to accept it (sync.rs).

import type { Connection } from "./connection";
import type { Git, HostKey, SyncView } from "./git";
import { icon, iconButton } from "./icons";
import { ProtocolError, type GitKey } from "./protocol";

/** GitHub's page for an account's SSH keys ("New SSH key" there). */
export const GITHUB_KEYS = "https://github.com/settings/keys";

export const KEY_COMMANDS = ["git.key"] as const;

export interface KeyHost {
  conn: Connection;
  say(text: string): void;
  /** A page of the web, in a new tab or the browser (main.ts). */
  openTab(url: string): void;
}

function why(e: unknown): string {
  return e instanceof ProtocolError ? e.message : "the server is not reachable. Try again when it is.";
}

/** A host's name as the person reads it: `host`, or `host, port N`. */
export function hostName(h: { host: string; port: number }): string {
  return h.port === 22 ? h.host : `${h.host}, port ${h.port}`;
}

export class SshKey {
  constructor(
    private readonly host: KeyHost,
    private readonly git: Git,
    /** `#ssh-key`. */
    private readonly dialog: HTMLDialogElement,
    /** `#new-host`. */
    private readonly ask: HTMLDialogElement,
  ) {
    const close = dialog.querySelector<HTMLButtonElement>("button.close");
    if (close !== null) iconButton(close, "x", "Close");
    close?.addEventListener("click", () => dialog.close());
    const github = dialog.querySelector<HTMLButtonElement>("button.github");
    if (github !== null) {
      github.prepend(icon("brand-github"));
      github.addEventListener("click", () => this.host.openTab(GITHUB_KEYS));
    }
    for (const b of dialog.querySelectorAll<HTMLButtonElement>("button.copy")) {
      b.replaceChildren(icon("copy"));
      b.addEventListener("click", () => void this.copy(b));
    }
  }

  private get view(): SyncView | undefined {
    const g = this.git.current;
    return g.state === "repository" && g.writes === true ? g.sync : undefined;
  }

  /** Whether this Panda syncs with its own SSH (the key's place offered). */
  get own(): boolean {
    return this.view?.own === true;
  }

  offers(name: string): boolean {
    return !(KEY_COMMANDS as readonly string[]).includes(name) || this.own;
  }

  notOffered(): string {
    // (the server's words, `git::NO_OWN_KEY`: true in the server build and
    // in the application alike)
    return "Panda’s own SSH key is not used for this library: only the desktop application syncs with it, in a trusted git repository not opened read only.";
  }

  commands(): Record<string, () => boolean> {
    return { "git.key": () => this.offers("git.key") && (void this.open(), true) };
  }

  private part<T extends HTMLElement = HTMLElement>(d: HTMLElement, s: string): T {
    return d.querySelector<T>(s)!;
  }

  /** The key's place, read again from the core (the key made on its
   * first use). */
  async open(): Promise<void> {
    const d = this.dialog;
    this.part(d, "p.error").textContent = "";
    let k: GitKey;
    try {
      k = (await this.host.conn.request({ t: "git-key" }))["git-key"];
    } catch (e) {
      this.host.say(`Panda’s key is not shown: ${why(e)}`);
      return;
    }
    this.fill(k);
    if (!d.open) d.showModal();
    this.part<HTMLButtonElement>(d, "button.copy.public").focus();
  }

  private fill(k: GitKey): void {
    const d = this.dialog;
    this.part(d, ".place").textContent = `One key for all your libraries. Its private half stays ${k.place}; Panda never shows it. Add the public half where your repositories are.`;
    this.part(d, "code.public").textContent = k.public;
    this.part(d, ".fingerprint").textContent = k.fingerprint;
    this.part(d, "code.authorized").textContent = k.authorized;
    const list = this.part(d, "ul.hosts");
    list.replaceChildren(
      ...k.hosts.map((h) => {
        const li = document.createElement("li");
        const name = document.createElement("span");
        name.className = "name";
        name.textContent = h.name;
        const fp = document.createElement("code");
        fp.textContent = h.fingerprint;
        fp.title = h.kind;
        li.append(name, fp);
        if (h.built_in === true) {
          const b = document.createElement("span");
          b.className = "built-in";
          b.textContent = "built in";
          b.title = "GitHub’s published key, built into Panda: a newer Panda knows GitHub’s new keys.";
          li.append(b);
        } else {
          const forget = document.createElement("button");
          forget.type = "button";
          forget.className = "forget";
          forget.append(icon("trash"));
          forget.title = `Forget ${h.name}: its next connection asks again`;
          forget.setAttribute("aria-label", forget.title);
          forget.addEventListener("click", () => void this.forget(h.name));
          li.append(forget);
        }
        return li;
      }),
    );
  }

  private async forget(name: string): Promise<void> {
    try {
      await this.host.conn.request({ t: "git-host-forget", name });
      this.host.say(`Panda forgot ${name}: its next connection asks again.`);
      await this.open();
    } catch (e) {
      this.part(this.dialog, "p.error").textContent = why(e);
    }
  }

  /** Copy, as report.ts copies: the text beside the button; where the
   * page cannot, the text selected for the keyboard. */
  private async copy(b: HTMLButtonElement): Promise<void> {
    const code = b.parentElement?.querySelector("code");
    if (code === null || code === undefined) return;
    try {
      await navigator.clipboard.writeText(code.textContent ?? "");
      this.host.say(b.classList.contains("public") ? "Panda’s public key was copied." : "The line for authorized_keys was copied.");
    } catch {
      const range = document.createRange();
      range.selectNodeContents(code);
      const sel = window.getSelection();
      sel?.removeAllRanges();
      sel?.addRange(range);
      this.part(this.dialog, "p.error").textContent = "It could not be copied by the page: it is selected, copy it with the keyboard.";
    }
  }

  /** After a sync by hand that failed: the host it met for the first
   * time, if any, asked about. True when the person trusted it (the sync
   * is then to run again). */
  async askNewHost(): Promise<boolean> {
    if (!this.own) return false;
    let h: HostKey | undefined;
    try {
      h = (await this.host.conn.request({ t: "git-host" }))["git-host"].host;
    } catch {
      return false;
    }
    if (h === undefined) return false;
    const d = this.ask;
    const name = hostName(h);
    this.part(d, "h2").textContent = `First connection to ${name}`;
    for (const e of d.querySelectorAll(".host")) e.textContent = name;
    this.part(d, "code.fingerprint").textContent = h.fingerprint;
    this.part(d, ".kind").textContent = h.kind;
    this.part(d, "p.error").textContent = "";
    // (the answer names what was asked: the server takes it only for
    // that host, port and key)
    const asked = { host: h.host, port: h.port, fingerprint: h.fingerprint };
    return new Promise<boolean>((done) => {
      const trust = this.part<HTMLButtonElement>(d, "button.trust");
      const cancel = this.part<HTMLButtonElement>(d, "button.cancel");
      const end = (v: boolean) => {
        trust.removeEventListener("click", onTrust);
        cancel.removeEventListener("click", onCancel);
        d.removeEventListener("close", onClose);
        if (d.open) d.close();
        done(v);
      };
      const onCancel = () => end(false);
      const onClose = () => end(false);
      const trustIt = async () => {
        try {
          await this.host.conn.request({ t: "git-host-trust", ...asked });
          end(true);
        } catch (e) {
          this.part(d, "p.error").textContent = why(e);
        }
      };
      const onTrust = () => void trustIt();
      trust.addEventListener("click", onTrust);
      cancel.addEventListener("click", onCancel);
      d.addEventListener("close", onClose);
      if (!d.open) d.showModal();
      // (the default: Enter trusts nothing)
      cancel.focus();
    });
  }
}
