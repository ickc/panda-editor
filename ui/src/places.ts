// A file's place on the computer (DESIGN, "A file's place on the
// computer"): the chosen note or folder shown in the system's file manager,
// its path copied, its path in the library copied. VS Code's three, by its
// words on each system.
//
// What is offered is what `hello`'s `places` says, and an item that has no
// meaning where the page runs is not there at all: in an application of the
// desktop, all three, which the application does (the page is never told
// where the library is); in a browser, whose server may be on another
// computer, the path in the library alone, which the page copies itself; in
// a phone's application, none.

import type { Connection } from "./connection";
import type { MenuItem } from "./menu";
import { type FileManager, type Places, ProtocolError } from "./protocol";
import type { Target } from "./tree";

export const REVEAL_COMMAND = "files.reveal";
export const COPY_PATH_COMMAND = "files.copy_path";
export const COPY_RELATIVE_COMMAND = "files.copy_relative_path";
/** The three, in VS Code's order. */
const COMMANDS = [REVEAL_COMMAND, COPY_PATH_COMMAND, COPY_RELATIVE_COMMAND] as const;
type PlaceCommand = (typeof COMMANDS)[number];

/** The words of each file manager: the menu's (VS Code's), and the command
 * list's. */
const REVEALS: Record<FileManager, { item: string; title: string }> = {
  finder: { item: "Reveal in Finder", title: "Files: reveal the chosen note or folder in Finder" },
  explorer: { item: "Reveal in File Explorer", title: "Files: reveal the chosen note or folder in File Explorer" },
  other: { item: "Open Containing Folder", title: "Files: open the containing folder of the chosen note or folder" },
};

export interface PlacesHost {
  conn: Connection;
  /** An answer to the person (the status line's). */
  say(text: string): void;
  /** The note or the folder chosen in the files. */
  target(): Target | null;
  /** A command's key, as the keyboard says it ("" for none). */
  key(name: string): string;
}

export class FilePlaces {
  private places: Places | undefined;

  constructor(private readonly host: PlacesHost) {}

  /** A `hello`: what can be done here. */
  hello(places: Places | undefined): void {
    this.places = places;
  }

  /** Whether the command `name` is offered here (one that is not of these:
   * always). */
  offers(name: string): boolean {
    if (!FilePlaces.owns(name)) return true;
    if (this.places === undefined) return false;
    return name === COPY_RELATIVE_COMMAND || this.places["file-manager"] !== undefined;
  }

  static owns(name: string): name is PlaceCommand {
    return (COMMANDS as readonly string[]).includes(name);
  }

  /** The command list's words for `name`, where they are the system's. */
  title(name: string): string | undefined {
    const manager = this.places?.["file-manager"];
    return name === REVEAL_COMMAND && manager !== undefined ? REVEALS[manager].title : undefined;
  }

  /** Why a command is not offered here. */
  notOffered(): string {
    return "A file is shown in its folder, and its path copied, by Panda’s desktop application only.";
  }

  /** The commands, by name (the command list, keymap.ts). */
  commands(): Record<string, () => boolean> {
    return Object.fromEntries(
      COMMANDS.map((name) => [
        name,
        () => {
          if (!this.offers(name)) return false;
          const t = this.host.target();
          if (t === null) this.host.say("Choose a note or a folder in the files first.");
          else void this.run(name, t.path);
          return true;
        },
      ]),
    );
  }

  /** The items of the files' menu for `t`: none where nothing is offered,
   * greyed as the menu's others are with nothing chosen. */
  items(t: Target | null): MenuItem[] {
    const manager = this.places?.["file-manager"];
    const words: Record<PlaceCommand, string> = {
      [REVEAL_COMMAND]: manager === undefined ? "" : REVEALS[manager].item,
      [COPY_PATH_COMMAND]: "Copy Path",
      [COPY_RELATIVE_COMMAND]: "Copy Relative Path",
    };
    return COMMANDS.filter((name) => this.offers(name)).map((name) => ({
      label: words[name],
      keys: this.host.key(name),
      disabled: t === null,
      run: () => t !== null && void this.run(name, t.path),
    }));
  }

  private async run(name: PlaceCommand, path: string): Promise<void> {
    const hosted = this.places?.["file-manager"] !== undefined;
    const relative = path.replaceAll("/", this.places?.separator ?? "/");
    try {
      if (name === REVEAL_COMMAND) {
        await this.host.conn.request({ t: "reveal", path });
        return;
      }
      const inLibrary = name === COPY_RELATIVE_COMMAND;
      if (hosted) await this.host.conn.request({ t: "copy-path", path, relative: inLibrary });
      // (asked at once, within the person's click: Safari refuses it later)
      else await navigator.clipboard.writeText(relative);
      this.host.say(inLibrary ? `Copied: ${relative}` : `Copied the path of ${path}.`);
    } catch (e) {
      if (e instanceof ProtocolError) this.host.say(e.message);
      else if (hosted) this.host.say("Panda’s server is not reachable: nothing was done.");
      else this.host.say(`This browser did not let Panda copy. The path is ${relative}`);
    }
  }
}
