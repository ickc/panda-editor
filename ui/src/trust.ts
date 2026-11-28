// Restricted mode (DESIGN, "Trusting a library"): a library (the folder
// open in Panda) is restricted until the person trusts it, once, on this
// device; restricted, no code of it runs (power mode is refused by the
// core). The page only shows what the core says (`hello`'s `trust`, the
// `trust` event, to every page of the library) and asks it (`trust`).
//
// - No dialog when a library opens. While it is restricted, a quiet
//   shield in the bar (an icon alone, its words its name and tooltip; on
//   a phone's width, where the bar is full, Panda's menu carries it
//   instead) opens the choice: "Trust this library".
// - Both ways are commands of the command list: "Trust this library"
//   while restricted, "Restrict this library" while trusted; neither
//   where the shell decides (a file opened alone: never; a server
//   started with `--trusted`). Drafts is a library as any other.
// - What is held back says so in its place, once (power mode's connect
//   answers with `heldBack()`); no banner stays.
// - `trusted` is the one question the page asks ("may code of this
//   library run here?"); the core asks its own gate all the same.

import type { Connection } from "./connection";
import { iconButton } from "./icons";
import { ProtocolError, type Trust } from "./protocol";

/** What the page asks of the rest (main.ts gives it). */
export interface TrustHost {
  conn: Connection;
  /** An answer to what the person did (status.ts). */
  say(text: string): void;
  /** Something about the person's work that stays until seen. */
  event(text: string): void;
  /** The trust changed (the command list, Panda's menu, power mode). */
  changed(): void;
}

/** The commands, by name. */
export const TRUST_COMMANDS = ["library.trust", "library.restrict"] as const;

const OURS: ReadonlySet<string> = new Set(TRUST_COMMANDS);

/** The shield's words: its accessible name and its tooltip. */
const NAME = "Restricted library";
const TOOLTIP = "This library is restricted on this device: no code of it runs. Click to choose whether to trust it.";

export class LibraryTrust {
  private state: Trust = { trusted: false };
  /** Whether a `hello` has said it (before, nothing is shown). */
  private known = false;
  private readonly yes: HTMLButtonElement;

  constructor(
    private readonly host: TrustHost,
    private readonly dialog: HTMLDialogElement,
    /** The shield in the bar. */
    private readonly indicator: HTMLButtonElement,
  ) {
    iconButton(indicator, "shield-lock", NAME, TOOLTIP);
    indicator.addEventListener("click", () => this.openChoice());
    this.yes = this.part<HTMLButtonElement>("button.trust");
    this.yes.addEventListener("click", () => {
      dialog.close();
      void this.set(true);
    });
    this.part("button.cancel").addEventListener("click", () => dialog.close());
    this.show();
  }

  /** Whether this library is trusted on this device, as the core said
   * last: the one question the page asks before anything would run code
   * of it. */
  get trusted(): boolean {
    return this.state.trusted;
  }

  /** Whether the person can change it here (not a file opened alone,
   * not a server started trusted). */
  get changeable(): boolean {
    return this.known && (this.state.fixed ?? "") === "";
  }

  /** A `hello`: what holds for this library. */
  hello(t: Trust | undefined): void {
    this.known = true;
    this.state = t ?? { trusted: false };
    this.show();
    this.host.changed();
  }

  /** The core's `trust` event: every page of the library hears it. A
   * `message` (the list found damaged, the library's place changed) is
   * about the person's work: it stays until seen. */
  changed(e: Trust & { message?: string }): void {
    const was = this.state.trusted;
    this.state = { trusted: e.trusted, ...(e.fixed === undefined ? {} : { fixed: e.fixed }) };
    this.known = true;
    this.show();
    this.host.changed();
    if (e.message !== undefined && e.message !== "") this.host.event(e.message);
    if (this.dialog.open && e.trusted) this.dialog.close();
    if (was !== e.trusted && e.message === undefined) {
      this.host.say(e.trusted ? "This library is trusted on this device: its notebooks’ cells may run." : "This library is restricted on this device: no code of it runs.");
    }
  }

  /** What is held back says so in its place: power mode's connect in a
   * restricted library. */
  heldBack(): string {
    const fixed = this.state.fixed ?? "";
    if (fixed !== "") return fixed;
    return "This library is restricted on this device: Panda runs none of its code. To run this notebook’s cells, trust the library (“Trust this library”: the shield in the bar, Panda’s menu or the command list), if you trust where its files came from.";
  }

  /** Whether the command `name` is offered now. Every other command is. */
  offers(name: string): boolean {
    if (!OURS.has(name)) return true;
    if (!this.changeable) return false;
    return name === "library.trust" ? !this.state.trusted : this.state.trusted;
  }

  static owns(name: string): boolean {
    return OURS.has(name);
  }

  /** The commands, by name (the command list, keymap.ts). */
  commands(): Record<string, () => boolean> {
    return {
      "library.trust": () => this.offers("library.trust") && (void this.set(true), true),
      "library.restrict": () => this.offers("library.restrict") && (void this.set(false), true),
    };
  }

  /** Panda's menu's item while the library is restricted and can be
   * trusted (on a phone, the shield's place). */
  menuItem(): { label: string; run: () => void } | null {
    if (!this.changeable || this.state.trusted) return null;
    return { label: "Restricted library: trust it…", run: () => this.openChoice() };
  }

  /** The choice: what trusting means, and the button. */
  openChoice(): void {
    if (!this.changeable || this.state.trusted) return;
    this.dialog.showModal();
    this.yes.focus();
  }

  private async set(trusted: boolean): Promise<void> {
    try {
      await this.host.conn.request({ t: "trust", trusted });
    } catch (e) {
      this.host.say(e instanceof ProtocolError ? e.message : `Not ${trusted ? "trusted" : "restricted"}: the server is not reachable. Try again when it is.`);
    }
  }

  /** The shield: there while the library is restricted and can be
   * trusted; nothing otherwise. */
  private show(): void {
    this.indicator.hidden = !this.changeable || this.state.trusted;
    document.body.dataset["library"] = !this.known ? "" : this.state.trusted ? "trusted" : "restricted";
  }

  private part<T extends HTMLElement = HTMLElement>(selector: string): T {
    const e = this.dialog.querySelector<T>(selector);
    if (e === null) throw new Error(`#${this.dialog.id} ${selector} is missing`);
    return e;
  }
}
