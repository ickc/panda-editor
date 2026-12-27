// The library's plugins (DESIGN, "Plugins"): pandoc filters that its notes'
// previews go through. The core knows which they are, fetches them and
// keeps what the person allowed on this device; this shows it and asks.
//
// - "Plugins of this library…" in the command list: each with a switch,
//   whether it runs on this device, and its removal from the library; and
//   those there are to add, asked of the channel only when the person
//   wants to see them.
// - Nothing asks when a library opens. One that came with it (from git, a
//   copy, a folder shared) and was not allowed here does not run: the
//   status line says so once, and leads here.

import type { Connection } from "./connection";
import { icon, iconButton } from "./icons";
import { type Plugin, type PluginOffer, type Plugins, ProtocolError } from "./protocol";

export interface PluginsHost {
  conn: Connection;
  say(text: string): void;
  /** A state of the status line ("": it ended), with its × and an action. */
  raise(text: string, dismiss?: () => void, action?: { words: string; run: () => void }): void;
  openTab(url: string): void;
}

const NAME = "library.plugins";

/** What the switch's row says under the name. */
function words(p: Plugin): string {
  if (p.state === "unusable") return `It cannot run: ${p.why ?? "it has no filter"}.`;
  if (p.state === "missing") return "Its package is not on this device: switch it on to fetch it again.";
  // (what is known of one never fetched is where it is)
  if (p.state === "not-allowed" && (p.summary ?? "") === "") return `Not allowed on this device. From ${p.from}`;
  return p.summary ?? "";
}

export class LibraryPlugins {
  private has = false;
  private now: Plugins = { plugins: [] };
  private offered: PluginOffer[] | null = null;
  /** The digests that the person closed the status line's words about. */
  private seen = "";

  constructor(
    private readonly host: PluginsHost,
    private readonly dialog: HTMLDialogElement,
  ) {
    const close = this.part<HTMLButtonElement>("button.close");
    iconButton(close, "x", "Close");
    close.addEventListener("click", () => dialog.close());
    dialog.addEventListener("close", () => (this.offered = null));
    this.part("button.browse").addEventListener("click", () => void this.browse());
    this.part("button.update").addEventListener("click", () => void this.change("Looking for newer versions…", () => this.host.conn.request({ t: "plugins-update" })));
  }

  /** A `hello`: whether there can be plugins here. */
  hello(has: boolean): void {
    this.has = has;
    this.now = { plugins: [] };
    // (a connection lost meanwhile asks again when it is back)
    if (has) this.host.conn.request({ t: "plugins" }).then((p) => this.changed(p), () => {});
    else this.changed({ plugins: [] });
  }

  /** The plugins as the core says they are. */
  changed(now: Plugins): void {
    this.now = now;
    const held = now.plugins.filter((p) => p.state === "not-allowed");
    const which = held.map((p) => p.sha256).join(" ");
    const text =
      (now.note ?? "") !== ""
        ? now.note!
        : held.length === 0 || which === this.seen
          ? ""
          : `${held.length === 1 ? `The plugin ${held[0]!.name} of this library is` : `${held.length} plugins of this library are`} not allowed on this device: the preview is without ${held.length === 1 ? "it" : "them"}.`;
    this.host.raise(text, () => (this.seen = which), { words: "Plugins…", run: () => this.open() });
    if (this.dialog.open) this.fill();
  }

  offers(name: string): boolean {
    return name !== NAME || this.has;
  }

  notOffered(): string {
    return "Plugins belong to a library: open the file’s folder.";
  }

  commands(): Record<string, () => boolean> {
    return { [NAME]: () => this.has && (this.open(), true) };
  }

  open(): void {
    this.part("p.error").textContent = "";
    this.fill();
    if (!this.dialog.open) this.dialog.showModal();
  }

  private part<T extends HTMLElement = HTMLElement>(s: string): T {
    return this.dialog.querySelector<T>(s)!;
  }

  private fill(): void {
    const { plugins, note = "", fixed = "" } = this.now;
    // (the two are one where the files are not understood)
    this.part("p.note").textContent = note === fixed ? note : [note, fixed].filter((t) => t !== "").join(" ");
    this.part("ul.installed").replaceChildren(...plugins.map((p) => this.row(p, fixed === "")));
    this.part<HTMLButtonElement>("button.browse").hidden = fixed !== "" || this.offered !== null;
    this.part<HTMLButtonElement>("button.update").hidden = fixed !== "" || (plugins.length === 0 && note === "");
    const more = (this.offered ?? []).filter((o) => plugins.every((p) => p.name !== o.name));
    this.part("ul.offered").replaceChildren(...more.map((o) => this.offer(o)));
  }

  private about(p: { name: string; version: string }, said: string): HTMLElement {
    const about = document.createElement("span");
    about.className = "words";
    const name = document.createElement("span");
    name.append(p.name, " ");
    const version = document.createElement("span");
    version.className = "version";
    version.textContent = p.version;
    name.append(version);
    const summary = document.createElement("span");
    summary.className = "summary";
    summary.textContent = said;
    about.append(name, summary);
    return about;
  }

  private row(p: Plugin, changeable: boolean): HTMLElement {
    const li = document.createElement("li");
    const label = document.createElement("label");
    const on = document.createElement("input");
    on.type = "checkbox";
    on.checked = p.state === "on" || p.state === "unusable";
    on.title = "Runs on this device";
    on.addEventListener("change", () => {
      const allowed = on.checked;
      void this.change(allowed ? `Fetching ${p.name}…` : "", () => this.host.conn.request({ t: "plugin-allow", sha256: p.sha256, allowed }));
    });
    label.append(on, this.about(p, words(p)));
    li.append(label);
    const home = p.home ?? "";
    if (/^https:\/\//.test(home)) li.append(this.button("world-www", `${p.name}’s page`, () => this.host.openTab(home)));
    if (changeable) {
      li.append(this.button("trash", `Remove ${p.name} from this library`, () => void this.change("", () => this.host.conn.request({ t: "plugin-remove", name: p.name }))));
    }
    return li;
  }

  private offer(o: PluginOffer): HTMLElement {
    const li = document.createElement("li");
    const about = document.createElement("div");
    about.append(this.about(o, o.summary ?? ""));
    const add = document.createElement("button");
    add.type = "button";
    add.textContent = "Add";
    add.setAttribute("aria-label", `Add ${o.name}`);
    add.addEventListener("click", () => void this.change(`Fetching ${o.name}…`, () => this.host.conn.request({ t: "plugin-add", name: o.name })));
    li.append(about, add);
    return li;
  }

  private button(name: Parameters<typeof icon>[0], title: string, run: () => void): HTMLButtonElement {
    const b = document.createElement("button");
    b.type = "button";
    iconButton(b, name, title);
    b.addEventListener("click", run);
    return b;
  }

  private browse(): Promise<void> {
    return this.busy("Asking for the plugins there are…", async () => {
      this.offered = (await this.host.conn.request({ t: "plugins-offered" })).offered;
      this.fill();
      if (this.part("ul.offered").childElementCount === 0) this.part("p.busy").textContent = "There is no other plugin to add.";
    });
  }

  private change(doing: string, ask: () => Promise<Plugins>): Promise<void> {
    return this.busy(doing, async () => this.changed(await ask()));
  }

  /** Does one thing at a time, and says what went wrong with it. */
  private async busy(doing: string, act: () => Promise<void>): Promise<void> {
    const [busy, error] = [this.part("p.busy"), this.part("p.error")];
    error.textContent = "";
    busy.textContent = doing;
    const all = () => this.dialog.querySelectorAll<HTMLButtonElement | HTMLInputElement>("button:not(.close), input");
    for (const b of all()) b.disabled = true;
    try {
      await act();
      if (busy.textContent === doing) busy.textContent = "";
    } catch (e) {
      busy.textContent = "";
      error.textContent = e instanceof ProtocolError ? e.message : "The server is not reachable. Try again when it is.";
      this.fill();
    }
    for (const b of all()) b.disabled = false;
  }
}
