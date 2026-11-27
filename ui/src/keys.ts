// Keystrokes as a keymap writes them (DESIGN, "Commands and keys"):
// `cmd-b`, `ctrl-shift-p`, `alt-enter`, and a sequence of them with spaces
// between (`ctrl-k ctrl-s`). The modifiers are `ctrl`, `alt`, `shift`, `cmd`
// (also written `super` or `win`) and `secondary`, which is `cmd` on an
// Apple keyboard and `ctrl` on any other: a keymap on a server is read by
// browsers of both kinds. A key is one character or a name (NAMED below).
// The notation is Zed's, as its documentation describes it.
//
// Only erasable TypeScript, so that Node can run the tests on this file as
// it is.

/** One key with its modifiers. */
export interface Stroke {
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  cmd: boolean;
  /** One character (a letter in lower case), or a name of NAMED. */
  key: string;
}

/** The keys with a name, and what a browser's event calls each. */
export const NAMED: Readonly<Record<string, string>> = {
  enter: "Enter",
  escape: "Escape",
  tab: "Tab",
  space: " ",
  backspace: "Backspace",
  delete: "Delete",
  up: "ArrowUp",
  down: "ArrowDown",
  left: "ArrowLeft",
  right: "ArrowRight",
  home: "Home",
  end: "End",
  pageup: "PageUp",
  pagedown: "PageDown",
  f1: "F1",
  f2: "F2",
  f3: "F3",
  f4: "F4",
  f5: "F5",
  f6: "F6",
  f7: "F7",
  f8: "F8",
  f9: "F9",
  f10: "F10",
  f11: "F11",
  f12: "F12",
};

/** The name a keymap gives the key a browser's event calls `key`
 * (`ArrowUp` is `up`, `P` is `p`); null for what is no key of a keymap (a
 * modifier alone, a key with a longer name that NAMED does not have). */
export function nameOfKey(key: string): string | null {
  for (const [name, theirs] of Object.entries(NAMED)) if (theirs === key) return name;
  return [...key].length === 1 ? key.toLowerCase() : null;
}

const MODIFIERS: Readonly<Record<string, "ctrl" | "alt" | "shift" | "cmd" | "secondary">> = {
  ctrl: "ctrl",
  alt: "alt",
  shift: "shift",
  cmd: "cmd",
  super: "cmd",
  win: "cmd",
  secondary: "secondary",
};

/** What `text` says, one stroke for each key of the sequence; or a
 * sentence that says what is wrong with it. `apple` says which key
 * `secondary` is. */
export function parseKeys(text: string, apple: boolean): Stroke[] | string {
  const strokes: Stroke[] = [];
  const parts = text.split(" ");
  if (text === "" || parts.some((p) => p === "")) {
    return `"${text}" is not a key: keys are written like cmd-b, with one space between the keys of a sequence`;
  }
  for (const part of parts) {
    const lower = part.toLowerCase();
    // the key is what follows the last hyphen; a hyphen itself is a key
    const cut = lower.endsWith("-") ? lower.length - 1 : lower.lastIndexOf("-") + 1;
    const key = lower.slice(cut);
    const stroke: Stroke = { ctrl: false, alt: false, shift: false, cmd: false, key };
    if (!(key in NAMED) && [...key].length !== 1) {
      return `"${part}": "${key}" is not a key (one character, or one of ${Object.keys(NAMED).slice(0, 14).join(", ")}, f1 to f12)`;
    }
    for (const word of cut === 0 ? [] : lower.slice(0, cut - 1).split("-")) {
      const m = MODIFIERS[word];
      if (m === undefined) {
        return word === "fn"
          ? `"${part}": the fn key cannot be seen by a page`
          : `"${part}": "${word}" is not a modifier (ctrl, alt, shift, cmd, secondary)`;
      }
      stroke[m === "secondary" ? (apple ? "cmd" : "ctrl") : m] = true;
    }
    strokes.push(stroke);
  }
  return strokes;
}

/** One way to write a stroke, the same for every way it can be written. */
export function canonical(s: Stroke): string {
  return `${s.ctrl ? "ctrl-" : ""}${s.alt ? "alt-" : ""}${s.shift ? "shift-" : ""}${s.cmd ? "cmd-" : ""}${s.key}`;
}

/** The same for a sequence. */
export function canonicalKeys(strokes: readonly Stroke[]): string {
  return strokes.map(canonical).join(" ");
}

/** The sequence as CodeMirror's keymaps write it (`Ctrl-Shift-p`,
 * `Meta-ArrowUp`). */
export function toCodeMirror(strokes: readonly Stroke[]): string {
  return strokes
    .map((s) => {
      const key = s.key === "space" ? "Space" : (NAMED[s.key] ?? s.key);
      return `${s.ctrl ? "Ctrl-" : ""}${s.alt ? "Alt-" : ""}${s.shift ? "Shift-" : ""}${s.cmd ? "Meta-" : ""}${key}`;
    })
    .join(" ");
}

/** A sequence as a person reads it: on an Apple keyboard `Cmd-Shift-P`,
 * `Option-Enter`; on another `Ctrl-Shift-P`, `Alt-Enter`. */
export function shownKeys(strokes: readonly Stroke[], apple: boolean): string {
  const names: Readonly<Record<string, string>> = { pageup: "Page Up", pagedown: "Page Down", space: "Space" };
  return strokes
    .map((s) => {
      const key = names[s.key] ?? (s.key in NAMED ? s.key[0]!.toUpperCase() + s.key.slice(1) : s.key.toUpperCase());
      const mods = [s.ctrl ? "Ctrl" : "", s.alt ? (apple ? "Option" : "Alt") : "", s.shift ? "Shift" : "", s.cmd ? (apple ? "Cmd" : "Win") : ""];
      return [...mods.filter((m) => m !== ""), key].join("-");
    })
    .join(" ");
}
