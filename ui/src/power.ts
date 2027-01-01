// Power mode (DESIGN, "Power mode: a Jupyter server"): a notebook's cells
// run through a Jupyter server the person names, the core being the
// Jupyter client; the page only asks the core (`kernel-*`) and shows what
// it says (the `kernel` event, `styled`'s cells' `run`).
//
// - Nothing runs without a person's act: this page sends `kernel-connect`
//   only from the dialog's Connect, and `kernel-run` only from a command
//   or a cell's control; never on opening a notebook, on a reconnection,
//   or from a notebook's metadata.
// - The token is typed in the dialog's field and sent in `kernel-connect`
//   alone: never kept by the page (not in what it remembers, not in the
//   tab's storage, not in the event record), and the field is emptied when
//   the dialog closes. The address is remembered (`jupyter`: memory.ts),
//   without a token, a user or a query (jupyter.ts).
// - A build that cannot run code (`hello` without `power`) offers none of
//   it; with no kernel connected, only "connect".
// - In a restricted library (trust.ts) "connect" answers with the way to
//   trust it, and the core refuses `kernel-connect` and `kernel-run`
//   anyway (`restricted`).
// - Each notebook's kernel is its tab's (DESIGN, "Tabs inside one page"):
//   a tab not shown keeps what the core says of its kernel, and the bar's
//   kernel line shows the tab shown's.

import type { Connection } from "./connection";
import type { Session } from "./editor";
import type { Kind } from "./protocol";
import { splitAddress, transportOf, transportWords } from "./jupyter";
import { recall, remember } from "./memory";
import { cellsOf, contentStart, newCodeCell } from "./notebook";
import { cellAt, nextCell } from "./jupyter";
import { ConnectionLost, type KernelChoice, type KernelInfo, ProtocolError, type RunFrom } from "./protocol";
import { record } from "./record";

/** What power mode keeps of a notebook, in its tab. */
export class KernelState {
  /** Its kernel, as the core said last; null for none. */
  info: KernelInfo | null = null;
  /** A disconnection or a shut down this page asked for: its answer is
   * said when the core's `disconnected` comes. */
  asked: "disconnect" | "shutdown" | null = null;
}

/** A tab as power mode sees it (tab.ts). */
export interface PowerTab {
  readonly path: string;
  readonly kind: Kind;
  readonly session: Session;
  readonly kernel: KernelState;
}

/** What power mode asks of the page (main.ts gives it). */
export interface PowerHost {
  conn: Connection;
  /** The tab commands act on (the focused group's current), if any. */
  tab(): PowerTab | null;
  /** Every open tab. */
  tabs(): Iterable<PowerTab>;
  /** A cell of `tab`'s was asked to run: a change of its note's (a
   * temporary tab is kept open). */
  ran(tab: PowerTab): void;
  /** An answer to what the person did (status.ts). */
  say(text: string): void;
  /** Something that happened to the person's data: stays until seen. */
  event(text: string): void;
  /** Whether this library is trusted on this device (trust.ts): power
   * mode needs it, and the core refuses it otherwise. */
  trusted(): boolean;
  /** What a restricted library says in place of the dialog. */
  heldBack(): string;
}

/** The power mode's commands, by name. */
export const POWER_COMMANDS = [
  "notebook.connect",
  "notebook.run_next",
  "notebook.run",
  "notebook.run_all",
  "notebook.run_above",
  "notebook.run_below",
  "notebook.run_from_here",
  "notebook.interrupt",
  "notebook.restart",
  "notebook.disconnect",
  "notebook.shutdown",
] as const;

const POWER: ReadonlySet<string> = new Set(POWER_COMMANDS);

/** The words of a kernel's state in the status bar. */
function stateWords(k: KernelInfo): string {
  const name = k.display || k.name || "The kernel";
  switch (k.state) {
    case "connecting":
      return "Kernel: connecting…";
    case "starting":
      return `${name}: starting…`;
    case "idle":
      return name;
    case "busy":
      return (k.queued ?? 0) > 0 ? `${name}: busy, ${k.queued} queued` : `${name}: busy`;
    case "restarting":
      return `${name}: restarting…`;
    case "dead":
      return `${name}: dead (restart it)`;
    case "disconnected":
      return "";
  }
}

export class Power {
  /** Whether this build can run code (`hello`'s `power`). */
  private able = false;
  /** The tab whose kernel the bar's line shows (groupview.ts). */
  private shown: PowerTab | null = null;
  /** The dialog's choice of kernels, when the server asked for one. */
  private choosing = false;
  private busy = false;

  private readonly form: HTMLFormElement;
  private readonly address: HTMLInputElement;
  private readonly token: HTMLInputElement;
  private readonly warn: HTMLElement;
  private readonly error: HTMLElement;
  private readonly kernels: HTMLElement;
  private readonly choice: HTMLSelectElement;
  private readonly wanted: HTMLElement;
  private readonly connectButton: HTMLButtonElement;

  constructor(
    private readonly host: PowerHost,
    private readonly dialog: HTMLDialogElement,
    /** The quiet state in the bar: the kernel's name and state. */
    private readonly indicator: HTMLElement,
  ) {
    this.form = this.part("form");
    this.address = this.part("input[name=address]");
    this.token = this.part("input[name=token]");
    this.warn = this.part(".warn");
    this.error = this.part(".error");
    this.kernels = this.part(".kernels");
    this.choice = this.part("select[name=kernel]");
    this.wanted = this.part(".wanted");
    this.connectButton = this.part("button.connect");
    this.address.addEventListener("input", () => this.addressTyped());
    this.form.addEventListener("submit", (e) => {
      e.preventDefault();
      void this.connect();
    });
    this.part("button.cancel").addEventListener("click", () => dialog.close());
    // the token goes with the dialog, however it closes (Escape too)
    dialog.addEventListener("close", () => this.forget());
    this.showLine();
  }

  /** A `hello`: whether this build can run code. The kernels the page
   * knew are not known now: the core says each again after `open` (a
   * `kernel` event) if there is one. */
  hello(power: boolean): void {
    this.able = power;
    this.lost();
  }

  /** `tab` is shown (null: none), its kernel's state in the bar's line;
   * the dialog, about the tab before, closes. */
  show(tab: PowerTab | null): void {
    this.shown = tab;
    this.showLine();
    if (this.dialog.open) this.dialog.close();
  }

  /** The connection was lost: what the kernels do is not known until the
   * core says it again. */
  lost(): void {
    for (const t of this.host.tabs()) this.clear(t);
  }

  /** Whether the command `name` is offered now: power mode's only in a
   * notebook, "connect" when this build can run code and no kernel is
   * connected, the others while one is. Every other command is. */
  offers(name: string): boolean {
    if (!POWER.has(name)) return true;
    const t = this.host.tab();
    if (t === null || t.kind !== "notebook") return false;
    if (name === "notebook.connect") return this.able && t.kernel.info === null;
    return t.kernel.info !== null;
  }

  /** Whether `name` is power mode's (for the command list's words when it
   * is not offered). */
  static owns(name: string): boolean {
    return POWER.has(name);
  }

  /** The commands, by name (keymap.ts, the command list). */
  commands(): Record<string, () => boolean> {
    const when = (name: string, run: () => boolean) => () => this.offers(name) && run();
    return {
      "notebook.connect": when("notebook.connect", () => this.openDialog()),
      "notebook.run_next": when("notebook.run_next", () => this.runNext()),
      "notebook.run": when("notebook.run", () => this.runHere()),
      "notebook.run_all": when("notebook.run_all", () => this.run("all")),
      "notebook.run_above": when("notebook.run_above", () => this.runFrom("above")),
      "notebook.run_below": when("notebook.run_below", () => this.runFrom("below")),
      "notebook.run_from_here": when("notebook.run_from_here", () => this.runFrom("here")),
      "notebook.interrupt": when("notebook.interrupt", () => this.ask("kernel-interrupt")),
      "notebook.restart": when("notebook.restart", () => this.ask("kernel-restart")),
      "notebook.disconnect": when("notebook.disconnect", () => this.ask("kernel-disconnect")),
      "notebook.shutdown": when("notebook.shutdown", () => this.ask("kernel-shutdown")),
    };
  }

  /** A cell's control pressed or chosen from its menu (notebook.ts):
   * runs the cell at `at`, or what `what` says of it. */
  runAt(at: number, what?: RunFrom | "all"): void {
    if ((this.host.tab()?.kernel.info ?? null) === null) return;
    void this.queue(what === "all" ? "all" : at, what === "all" ? undefined : what);
  }

  /** The core's `kernel` event for the notebook of `tab`, shown or not. */
  kernelEvent(tab: PowerTab, e: KernelInfo & { path: string; message?: string }): void {
    record("kernel", { state: e.state });
    const k = tab.kernel;
    if (e.state === "disconnected") {
      const asked = k.asked;
      k.asked = null;
      this.clear(tab);
      if (e.message !== undefined && e.message !== "") this.host.event(e.message);
      else if (asked === "disconnect") this.host.say(`Disconnected: the kernel keeps running on ${e.address || "the server"}.`);
      else if (asked === "shutdown") this.host.say("The kernel was shut down.");
      else this.host.say("The notebook’s kernel was disconnected.");
      return;
    }
    const { state, name, display, address, running, queued } = e;
    k.info = { state, name, display, address, ...(running === undefined ? {} : { running }), ...(queued === undefined ? {} : { queued }) };
    tab.session.setKernel(true);
    if (tab === this.shown) this.showLine();
    // (outputs cut or dropped, the connection lost while a cell ran, the
    // cells left unrun after an error: about the person's work, it stays)
    if (e.message !== undefined && e.message !== "") this.host.event(e.message);
  }

  /** `tab`'s kernel is not known (none, or not said yet). */
  private clear(tab: PowerTab): void {
    tab.kernel.info = null;
    tab.session.setKernel(false);
    if (tab === this.shown) this.showLine();
  }

  /** The bar's quiet state, the tab shown's: nothing when there is no
   * kernel. */
  private showLine(): void {
    const k = this.shown?.kernel.info ?? null;
    const words = k === null ? "" : stateWords(k);
    this.indicator.textContent = words;
    this.indicator.hidden = words === "";
    if (k === null) {
      delete this.indicator.dataset["state"];
      this.indicator.removeAttribute("title");
      return;
    }
    this.indicator.dataset["state"] = k.state;
    const cells = [(k.running ?? 0) > 0 ? `${k.running} running` : "", (k.queued ?? 0) > 0 ? `${k.queued} queued` : ""].filter((x) => x !== "");
    this.indicator.title = `The notebook’s kernel, ${k.display || k.name}, on ${k.address}: ${k.state}${cells.length > 0 ? ` (${cells.join(", ")})` : ""}.`;
  }

  // ---- running ----

  /** "Run this cell and go to the next" (Jupyter's Shift-Enter): a code
   * cell is queued; the cursor goes to the start of the next cell's
   * content, or, at the last cell, into a new code cell below it. In a
   * Markdown or a raw cell it only moves on. */
  private runNext(): boolean {
    const view = this.host.tab()?.session.view;
    if (view === undefined) return false;
    const state = view.state;
    const head = state.selection.main.head;
    const cells = cellsOf(state);
    const here = cellAt(cells, head);
    if (here >= 0 && cells[here]!.kind === "code") void this.queue(head);
    const next = nextCell(cells, head);
    if (next < 0) return newCodeCell(view);
    view.dispatch({ selection: { anchor: contentStart(state, cells[next]!) }, scrollIntoView: true, userEvent: "select" });
    return true;
  }

  /** "Run this cell": the code cell at the cursor; elsewhere the key is
   * the text's (false). */
  private runHere(): boolean {
    const view = this.host.tab()?.session.view;
    if (view === undefined) return false;
    const head = view.state.selection.main.head;
    const cells = cellsOf(view.state);
    const here = cellAt(cells, head);
    if (here < 0 || cells[here]!.kind !== "code") return false;
    void this.queue(head);
    return true;
  }

  private run(what: "all"): boolean {
    void this.queue(what);
    return true;
  }

  /** "Run above", "Run below", "Run from here": of the cell the cursor is
   * in. */
  private runFrom(from: RunFrom): boolean {
    const view = this.host.tab()?.session.view;
    if (view === undefined) return false;
    void this.queue(view.state.selection.main.head, from);
    return true;
  }

  /** Asks the core to queue the cell at `at`, those `from` there, or all. */
  private async queue(at: number | "all", from?: RunFrom): Promise<void> {
    const tab = this.host.tab();
    const s = tab?.session ?? null;
    if (tab === null || s === null) return;
    this.host.ran(tab);
    try {
      const n = await s.kernelRun(at, from);
      if (at === "all" || from !== undefined) this.host.say(n === 0 ? "There is no code cell there to run." : n === 1 ? "1 cell is queued to run." : `${n} cells are queued to run.`);
    } catch (e) {
      this.host.say(
        e instanceof ProtocolError
          ? e.message
          : e instanceof ConnectionLost
            ? "Not run: the server is not reachable (or the text is not confirmed yet). Try again when it is."
            : `Not run: ${e instanceof Error ? e.message : String(e)}`,
      );
    }
  }

  /** Interrupt, restart, disconnect, shut down. */
  private ask(t: "kernel-interrupt" | "kernel-restart" | "kernel-disconnect" | "kernel-shutdown"): boolean {
    const tab = this.host.tab();
    if (tab === null) return false;
    const path = tab.path;
    if (t === "kernel-disconnect") tab.kernel.asked = "disconnect";
    if (t === "kernel-shutdown") tab.kernel.asked = "shutdown";
    this.host.conn.request({ t, path }).then(
      () => {
        if (t === "kernel-interrupt") this.host.say("The kernel was interrupted: the cells queued are not run.");
        if (t === "kernel-restart") this.host.say("The kernel restarts: what it held (variables, imports) is gone.");
      },
      (e: unknown) => {
        if (t === "kernel-disconnect" || t === "kernel-shutdown") tab.kernel.asked = null;
        this.host.say(e instanceof ProtocolError ? e.message : "The kernel could not be reached: the server is not reachable.");
      },
    );
    return true;
  }

  // ---- the dialog ----

  private openDialog(): boolean {
    // (a restricted library: said here, once, with the way to trust it;
    // no token is asked for)
    if (!this.host.trusted()) {
      this.host.say(this.host.heldBack());
      return true;
    }
    this.forget();
    this.address.value = recall("jupyter") ?? "";
    this.addressTyped();
    this.dialog.showModal();
    (this.address.value === "" ? this.address : this.token).focus();
    return true;
  }

  /** What the address field holds now: a token pasted with it moves to
   * the token's field; the warning under it follows. */
  private addressTyped(): void {
    const typed = this.address.value;
    const split = splitAddress(typed);
    this.choosing = false;
    this.kernels.hidden = true;
    this.error.textContent = "";
    if ("error" in split) {
      this.warn.textContent = "";
      return;
    }
    if (split.token !== null) {
      this.token.value = split.token;
      this.address.value = split.address;
    }
    this.warn.textContent = transportWords(transportOf(split.address));
  }

  private async connect(): Promise<void> {
    if (this.busy) return;
    const s = this.host.tab();
    if (s === null || s.kind !== "notebook") {
      this.dialog.close();
      return;
    }
    const split = splitAddress(this.address.value);
    if ("error" in split) {
      this.error.textContent = split.error;
      this.address.focus();
      return;
    }
    if (split.token !== null) this.token.value = split.token;
    this.address.value = split.address;
    const kernel = this.choosing ? this.choice.value : "";
    this.busy = true;
    this.connectButton.disabled = true;
    this.error.textContent = "Connecting: the kernel starts (a few seconds)…";
    try {
      const a = await this.host.conn.request({
        t: "kernel-connect",
        path: s.path,
        address: split.address,
        token: this.token.value,
        ...(kernel === "" ? {} : { kernel }),
      });
      remember("jupyter", split.address);
      if (a.kernels !== undefined) {
        this.offerChoice(a.kernels, a.default, a.wanted);
        return;
      }
      // (to the tab of that notebook, shown or not, while it is open: a
      // switch meanwhile leaves it its kernel)
      if (a.kernel !== undefined && [...this.host.tabs()].includes(s)) this.kernelEvent(s, { ...a.kernel, path: s.path });
      this.dialog.close();
    } catch (e) {
      this.error.textContent =
        e instanceof ProtocolError ? e.message : "Not connected: Panda’s server is not reachable. Try again when it is.";
    } finally {
      this.busy = false;
      this.connectButton.disabled = false;
    }
  }

  /** The server has not the notebook's kernel (or no default): the choice. */
  private offerChoice(list: KernelChoice[], fallback: string | undefined, wanted: string | undefined): void {
    this.choosing = true;
    this.kernels.hidden = false;
    this.choice.replaceChildren(
      ...list.map((k) => {
        const o = document.createElement("option");
        o.value = k.name;
        o.textContent = k.display || k.name;
        if (k.name === fallback) o.selected = true;
        return o;
      }),
    );
    this.wanted.textContent =
      wanted !== undefined && wanted !== ""
        ? `The notebook’s kernel, ${wanted}, is not on this server: choose one.`
        : "Choose the kernel to start.";
    this.error.textContent = "";
    this.choice.focus();
  }

  /** The token and the choice, gone with the dialog. */
  private forget(): void {
    this.token.value = "";
    this.choosing = false;
    this.kernels.hidden = true;
    this.choice.replaceChildren();
    this.error.textContent = "";
    this.warn.textContent = "";
  }

  private part<T extends HTMLElement = HTMLElement>(selector: string): T {
    const e = this.dialog.querySelector<T>(selector);
    if (e === null) throw new Error(`#${this.dialog.id} ${selector} is missing`);
    return e;
  }
}
