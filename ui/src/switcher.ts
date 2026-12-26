// The library switcher (DESIGN, "The library switcher"):
// the library's name at the top of the left
// sidebar, a button with a small chevron when an application around the
// server switches libraries (the Mac's, iOS's); plain text in a browser,
// where a page serves one library. The list is the page's own menu
// (menu.ts), its keys the menus': the current library first and marked,
// the others most recent first as the application orders them, "Open a
// folder…" last. On a phone, the files' drawer: the list the drawer's
// width, rows a finger can hit. The command `library.switch` (Ctrl-R in
// the application only: a browser's Ctrl-R reloads) opens it too.
//
// The page asks its own server, which asks the application (`libraries`,
// `switch`, `open-folder`, `forget`): each library by a token made for
// this run, never its address or its path. A switch is asked only when
// the server has confirmed everything typed in every tab; what the switch
// does to the window is the application's.

import type { Connection } from "./connection";
import { icon } from "./icons";
import { closeMenu, type MenuItem, type MenuItems, showMenu } from "./menu";
import { type LibraryRow, ProtocolError } from "./protocol";

/** What the switcher asks of the rest of the page (main.ts gives it). */
export interface SwitcherHost {
  conn: Connection;
  /** An answer to what the person did (status.ts). */
  say(text: string): void;
  /** The notes whose typing the server has not confirmed (open in a tab,
   * or kept from a page before): a switch waits for them. */
  unconfirmed(): string[];
  /** Whether the page is a phone's (the files are a drawer). */
  narrow(): boolean;
  /** On a phone, the files' drawer opened (the list is drawn in it). */
  reveal(): void;
  /** The command's key, as the keyboard says it ("" for none). */
  key(): string;
}

/** The command. */
export const SWITCH_COMMAND = "library.switch";
/** The command that opens Panda's manual (DESIGN, "The manual"), as Help >
 * Panda Help does: asked of the application, offered when it has one. */
export const MANUAL_COMMAND = "library.manual";

/** What a switch says when typing has not reached the server:
 * nothing else happens. */
export function waitsFor(notes: readonly string[]): string {
  return `Your last typing in ${notes.join(", ")} has not reached Panda yet: the switch waits until it has.`;
}

/** A row's icon: a folder, Panda's own folder (its mark), a file alone
 * (the tree's note icon), a folder of another computer. */
const ICONS = { folder: "folder", panda: "mark", file: "file-text", remote: "server" } as const;

export class LibrarySwitcher {
  /** Whether an application around the server switches libraries. */
  private hosted = false;
  /** Whether it opens Panda's manual. */
  private manual = false;
  /** Whether it opens folders of other computers. */
  private remote = false;
  private name = "";
  /** The list asked for last: what a row's failure is drawn into. */
  private rows: LibraryRow[] = [];
  /** A library that could not be reached, and why: drawn in its row's
   * place until the list is asked for again. */
  private failed: { token: string; why: string } | null = null;
  private shown = false;

  constructor(
    private readonly host: SwitcherHost,
    /** The library's name as plain text (a browser's page). */
    private readonly plain: HTMLElement,
    /** The same name as the switcher's button. */
    private readonly button: HTMLButtonElement,
    /** The files' drawer, on a phone. */
    private readonly drawer: HTMLElement,
  ) {
    const name = document.createElement("span");
    name.className = "name";
    const chevron = icon("selector");
    chevron.classList.add("chevron");
    button.replaceChildren(name, chevron);
    button.setAttribute("aria-haspopup", "menu");
    button.setAttribute("aria-expanded", "false");
    button.addEventListener("click", () => {
      if (this.shown) closeMenu();
      else void this.open();
    });
  }

  /** A `hello`: the library's name, whether the switcher is there, and
   * whether the application opens the manual, and other computers'
   * folders. */
  hello(name: string, hosted: boolean, manual = false, remote = false): void {
    this.name = name;
    this.hosted = hosted;
    this.manual = manual;
    this.remote = remote;
    this.show();
  }

  /** The notes whose typing the server has not confirmed. */
  unconfirmed(): string[] {
    return this.host.unconfirmed();
  }

  /** Whether `name` is offered now (the switcher's command only with an
   * application around the server). */
  offers(name: string): boolean {
    if (name === MANUAL_COMMAND) return this.manual;
    return name !== SWITCH_COMMAND || this.hosted;
  }

  static owns(name: string): boolean {
    return name === SWITCH_COMMAND || name === MANUAL_COMMAND;
  }

  /** The command, by name (the command list, keymap.ts). */
  commands(): Record<string, () => boolean> {
    return {
      [SWITCH_COMMAND]: () => {
        if (!this.hosted) return false;
        void this.open();
        return true;
      },
      [MANUAL_COMMAND]: () => {
        if (!this.manual) return false;
        this.host.conn.request({ t: "manual" }).catch((e: unknown) => {
          this.host.say(e instanceof ProtocolError ? e.message : "Panda’s manual cannot be opened: Panda’s server is not reachable.");
        });
        return true;
      },
    };
  }

  /** The name, a button or plain text. */
  private show(): void {
    this.plain.textContent = this.name === "" ? "Panda" : this.name;
    this.plain.hidden = this.hosted;
    this.button.hidden = !this.hosted;
    this.button.querySelector(".name")!.textContent = this.name;
    const key = this.host.key();
    this.button.setAttribute("aria-label", `Library: ${this.name}. Switch library`);
    this.button.title = key === "" ? "Switch library" : `Switch library (${key})`;
  }

  /** Asks for the list, then shows it under the name. */
  async open(): Promise<void> {
    if (!this.hosted) return;
    try {
      const a = await this.host.conn.request({ t: "libraries" });
      this.rows = a.libraries;
    } catch (e) {
      this.host.say(e instanceof ProtocolError ? e.message : "The list of libraries cannot be shown: Panda’s server is not reachable.");
      return;
    }
    this.failed = null;
    this.draw();
  }

  /** The list, as a menu under the name (the drawer's width on a phone;
   * with the files hidden, where they would be), the focus on the row of
   * `focus` (a token), else on what failed, else on the current one. */
  private draw(focus?: string): void {
    const items: MenuItem[] = [];
    let first: MenuItem | undefined;
    let wanted: MenuItem | undefined;
    for (const row of this.rows) {
      if (this.failed?.token === row.token) {
        // (its sentence and two actions in its place)
        items.push({ label: this.failed.why, keys: "", note: true, run: () => {} });
        const again = { label: "Pick it again…", keys: "", run: () => void this.openFolder(row) };
        items.push(again);
        if (row.forget === true) items.push({ label: "Forget", keys: "", run: () => void this.forget(row) });
        first ??= again;
        continue;
      }
      const item = this.item(row);
      if (row.token === focus) wanted = item;
      items.push(item);
    }
    const openFolder = { label: "Open a folder…", keys: "", run: () => void this.openFolder(null) };
    const elsewhere = { label: "Open a folder on another computer…", keys: "", run: () => void this.openFolder(null, true) };
    const listed: MenuItems = [...items, null, openFolder, ...(this.remote ? [elsewhere] : [])];
    const narrow = this.host.narrow();
    if (narrow) this.host.reveal();
    // (the files hidden: under the bar, where the name would be)
    const shown = this.button.getClientRects().length > 0;
    const r = (shown ? this.button : (this.drawer.ownerDocument.getElementById("bar") ?? this.button)).getBoundingClientRect();
    const at = shown ? { x: r.left, y: r.bottom } : { x: r.left + 8, y: r.bottom };
    // (a list open already, drawn again: closed first, so that its end
    // does not mark the new one closed)
    closeMenu();
    this.shown = true;
    this.button.setAttribute("aria-expanded", "true");
    showMenu(listed, narrow && shown ? this.button : at, "Libraries", {
      opener: this.button,
      className: "libraries",
      cover: narrow && shown ? this.drawer : undefined,
      focus: wanted ?? first ?? items.find((i) => i.checked === true) ?? openFolder,
      back: () => (this.button.getClientRects().length > 0 ? this.button : null),
      closed: () => {
        this.shown = false;
        this.button.setAttribute("aria-expanded", "false");
      },
    });
  }

  /** A library's row: its icon, its name, where it is, a dot when a
   * window shows it; the current one marked; its own menu (Forget) when
   * it may be forgotten. */
  private item(row: LibraryRow): MenuItem {
    return {
      label: row.name,
      detail: row.place ?? "",
      icon: ICONS[row.kind],
      keys: "",
      checked: row.current === true,
      dot: row.open === true ? "open in a window" : undefined,
      run: () => void this.switchTo(row),
      more: row.forget === true ? { label: `${row.name}: more`, items: () => [{ label: "Forget", keys: "", run: () => void this.forget(row) }] } : undefined,
    };
  }

  /** A switch, when everything typed has reached the server; a library
   * that cannot be reached is said in its row's place. */
  private async switchTo(row: LibraryRow): Promise<void> {
    if (row.current === true) return;
    const waiting = this.host.unconfirmed();
    if (waiting.length > 0) {
      this.host.say(waitsFor(waiting));
      return;
    }
    try {
      await this.host.conn.request({ t: "switch", library: row.token });
    } catch (e) {
      if (e instanceof ProtocolError && e.code === "unreachable") {
        this.failed = { token: row.token, why: e.message };
        this.draw();
        return;
      }
      this.host.say(e instanceof ProtocolError ? e.message : "Not switched: Panda’s server is not reachable. Try again when it is.");
    }
  }

  /** The application's folder picker; at `row`'s place to pick it again;
   * `remote`: its question which other computer. */
  private async openFolder(row: LibraryRow | null, remote = false): Promise<void> {
    try {
      await this.host.conn.request(remote ? { t: "open-folder", remote } : row === null ? { t: "open-folder" } : { t: "open-folder", library: row.token });
    } catch (e) {
      this.host.say(e instanceof ProtocolError ? e.message : "The folder picker cannot be shown: Panda’s server is not reachable.");
    }
  }

  /** Forgets `row`'s library; the list shown again without it. */
  private async forget(row: LibraryRow): Promise<void> {
    const before = this.rows;
    try {
      const a = await this.host.conn.request({ t: "forget", library: row.token });
      this.rows = a.libraries;
    } catch (e) {
      this.host.say(e instanceof ProtocolError ? e.message : "Not forgotten: Panda’s server is not reachable.");
      return;
    }
    if (this.failed?.token === row.token) this.failed = null;
    this.host.say(`${row.name} is forgotten: it is no longer in the list. Its history is kept.`);
    // (the focus on the row that took its place, else the one before)
    const at = before.findIndex((r) => r.token === row.token);
    const next = before.slice(at + 1).find((r) => this.rows.some((n) => n.token === r.token)) ?? before.slice(0, at).reverse().find((r) => this.rows.some((n) => n.token === r.token));
    this.draw(next?.token);
  }
}
