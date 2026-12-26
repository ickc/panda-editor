// A library of another computer in an application with one window (a
// phone's; DESIGN, "A library over SSH", "With one window"): when its
// connection is lost and cannot be made again without the person, the page
// that asks (connect.html) is shown here, over the note, so that nothing
// typed goes away with the page. Elsewhere it has a window of its own.
//
// The near end's own address is asked meanwhile (`connect/state`): it is
// this device's, and answers with no connection.

import type { Connection, Status } from "./connection";

export interface RemoteHost {
  conn: Connection;
  /** The notes whose typing has not reached the other computer. */
  unconfirmed(): string[];
  raise(key: string, text: string, dismiss: undefined, action: { words: string; run: () => void }): void;
  clear(key: string): void;
}

const KEY = "remote-lost";

/** How long a connection is away before the page says more than the status
 * line does. */
const QUIET_MS = 4_000;

export class RemoteConnection {
  /** The library is another computer's, and what it asks is shown here. */
  private here = false;
  /** One watch at a time: counted up when the connection is back. */
  private watch = 0;
  private lost = false;
  private readonly unsaved: HTMLElement;
  private readonly leave: HTMLButtonElement;

  constructor(
    private readonly host: RemoteHost,
    private readonly dialog: HTMLDialogElement,
  ) {
    this.unsaved = this.part(".unsaved");
    this.leave = this.part("button.leave");
    this.leave.addEventListener("click", () => this.leaves());
    this.part("button.cancel").addEventListener("click", () => dialog.close());
    // (the page asks its state for as long as it is there)
    dialog.addEventListener("close", () => dialog.querySelector("iframe")?.remove());
    host.conn.onStatus((s) => this.status(s));
  }

  hello(asksHere: boolean): void {
    this.here = asksHere;
  }

  private status(s: Status): void {
    if (s === "open") {
      this.lost = false;
      this.watch++;
      this.host.clear(KEY);
      if (this.dialog.open) this.dialog.close();
    } else if (this.here && !this.lost) {
      this.lost = true;
      void this.wait(++this.watch);
    }
  }

  /** Until the connection is back: asks, when it needs the person. */
  private async wait(watch: number): Promise<void> {
    setTimeout(() => {
      if (watch === this.watch) {
        this.host.raise(KEY, "The connection to the other computer was lost. What you type is kept here, and saved once it is back.", undefined, {
          words: "Connection…",
          run: () => this.show(),
        });
      }
    }, QUIET_MS);
    let seen = "";
    let asked = false;
    while (watch === this.watch) {
      try {
        const s = (await (await fetch(`connect/state?${seen}`)).json()) as { version: number; phase: string; why: string | null };
        if (watch !== this.watch) return;
        seen = String(s.version);
        // (connected again: this page's own connection now, not at its next try)
        if (s.phase === "open") this.host.conn.check();
        if (s.phase === "lost" && s.why !== null && !asked) {
          asked = true;
          this.show();
        }
      } catch {
        await new Promise((done) => setTimeout(done, 1000));
      }
    }
  }

  private show(): void {
    if (this.dialog.open) return;
    this.unsaved.hidden = true;
    this.leave.textContent = "Leave this folder";
    const frame = document.createElement("iframe");
    frame.title = "The connection to the other computer";
    frame.src = "connect.html";
    this.dialog.prepend(frame);
    this.dialog.showModal();
  }

  /** Back to this device's own folder; what was not saved is named first. */
  private leaves(): void {
    const names = this.host.unconfirmed();
    if (names.length > 0 && this.unsaved.hidden) {
      this.unsaved.textContent = `What you typed last in ${names.join(", ")} is not saved there: leaving may lose it.`;
      this.unsaved.hidden = false;
      this.leave.textContent = "Leave without it";
      return;
    }
    void fetch("connect/leave", { method: "POST" });
  }

  private part<T extends HTMLElement>(selector: string): T {
    const e = this.dialog.querySelector<T>(selector);
    if (e === null) throw new Error(`#${this.dialog.id} has no ${selector}`);
    return e;
  }
}
