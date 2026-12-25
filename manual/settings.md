---
title: Settings
---

Panda's settings are a small file you edit, `settings.json`.
There is no settings window, but the two things most people change are also in Panda's menu (the Panda mark at the top left): choose Settings… there for larger or smaller text, and for light or dark.
Panda writes what you choose in the file, and leaves the rest of it as you wrote it.
Every setting can be left out: what is missing takes Panda's own value.

## Opening it

In the application, choose Panda > Settings… (Cmd-,) on a Mac, and File > Settings… (Ctrl-,) on Windows and Linux.
The file opens in a tab of the Drafts window, as a file of text.
If you have none yet, Panda first writes one with its own values in it.
It is saved as you type, like any note.

When you use Panda in a web browser on a computer, Settings… in Panda's menu says where the file is, and copies its path.
Edit it with any editor.
On a phone or a tablet the menu has the text's size and light or dark only: the file is on the computer that runs Panda.
For Panda in a browser it is in your own configuration folder:

| System | Where |
|---|---|
| macOS | `~/Library/Application Support/panda/settings.json` |
| Linux | `~/.config/panda/settings.json` (or under `$XDG_CONFIG_HOME`) |
| Windows | `%APPDATA%\panda\settings.json` |

`panda serve --settings FILE` uses another file.

## Followed as it is saved

Panda reads the file again each time it is saved, and every open window takes the change at once, with nothing to reload.

If something in the file cannot be used, a notice says which key and what is allowed, and that key keeps its last good value.
A file that is not JSON at all keeps all of the last good settings.
While you are still typing in the file, Panda waits for a moment before it says anything, and the notice goes as soon as the file is right.

## An example

```json
{
  "write": { "ground": "auto", "font": "", "size": 16, "ligatures": false },
  "read": { "ground": "auto", "font": "", "size": 17, "ligatures": true },
  "code": { "font": "", "ligatures": false },
  "math": { "font": "tex" },
  "indent": 4,
  "paste": "markdown",
  "format_on_save": "off",
  "git": { "name": "Your Name", "email": "you@example.com" },
  "remote": { "install": true }
}
```

The file is strict JSON: no comments, and no comma after the last item.

## The keys

**`write`**
: The editor's side: the editor, the menus, the bars and the dialogs.

**`read`**
: The preview's side.

Each of the two has four keys:

- `ground`: light or dark.
  `"ink"` is light text on black, `"paper"` black text on white, and `"system"` follows your system's light or dark setting.
  `"auto"`, the default, writes on ink and reads on paper when the editor and the preview are side by side, and follows your system when you see one at a time.
- `font`: the font, by its name, such as `"Charter"`; or several names separated by commas, the first one your device has being used.
  `""` is Panda's own.
  Letters, digits, spaces, commas, quotes, hyphens, underscores and full stops are allowed.
- `size`: the size of the text in pixels, a whole number from 12 to 32.
  Panda's own are 16 for writing and 17 for reading.
- `ligatures`: `true` draws the font's ligatures (in a font that has them, `=>` or `!=` as one glyph), `false` draws each character as itself.
  Off for writing, so what you type is drawn as you typed it (as in VS Code), and on for reading.

**`code.font`**
: The font of fixed width: code in the editor and in the preview, and files shown as text.
  The same rule as the other fonts; `""` is Panda's own.

**`code.ligatures`**
: `true` draws the code font's ligatures, in the editor and in the preview; `false`, the default, draws each character as itself.

**`math.font`**
: The font of formulas, one of the eleven fonts of MathJax 4, by its short name: `"tex"` (the default, the font of TeX), `"asana"` (Asana Math), `"bonum"` (TeX Gyre Bonum Math), `"dejavu"` (TeX Gyre DejaVu Math), `"fira"` (Fira Math), `"modern"` (Latin Modern Math), `"newcm"` (New Computer Modern Math), `"pagella"` (TeX Gyre Pagella Math), `"schola"` (TeX Gyre Schola Math), `"stix2"` (STIX Two Math) or `"termes"` (TeX Gyre Termes Math).
  Panda carries them all; a font is fetched from Panda the first time it is named, so the first formula drawn in it may take a moment longer (a few megabytes for the largest, `"newcm"`).

**`indent`**
: How far Tab moves a line in, in notes and in files of text: a number of spaces from 1 to 8, or `"tab"` for the tab character.
  Panda's own is 4.
  In a list, Tab moves the item under the one before it by this much, and Shift-Tab moves it back out.

**`paste`**
: What pasting formatted text, such as a web page's, writes in a note: `"markdown"`, the default, keeps its headings, emphasis, links, lists, tables and code as Markdown; `"plain"` pastes only its text.
  Either way, Paste and Match Style (Option-Shift-Cmd-V on a Mac, Ctrl-Alt-Shift-V elsewhere) pastes only the text.
  Chosen from the command list, or with the key on Linux or Windows, it reads the clipboard itself, and the browser may first ask you to allow that or show a Paste button to press.

**`format_on_save`**
: Whether Save (Cmd-S) formats the note you are in: `"off"`, the default, or `"on"`.
  A library can say otherwise for itself; see [Formatting a note](formatting.md).

**`remote.install`**
: Whether Panda may be fetched to another computer when you open a folder there over SSH and it is not installed: `true`, the default, or `false`.
  See [A folder on another computer](panda-command.md).

**`git.name`** and **`git.email`**
: Who commits, where git itself has no name and address for you: the Mac and iOS applications cannot read git's global configuration (`~/.gitconfig`), so a name set with `git config --global` is not seen there.
  Git's own always wins: the repository's, and the global one where Panda can read it.
  Both are needed; each is plain text without `<`, `>` or a line break, at most 200 characters.
  Panda never writes them into a repository, and Commit… says when a commit is by them.
  There is no default.
  Where that much would not make it part of the item before (under `100. `, four spaces are not enough), Panda moves it as far as it must instead; inside a quote, `"tab"` moves an item by four spaces.
  A numbered item that moves is numbered for its new list, and the list it left is counted again.

A font must be installed on the device that shows Panda.
Safari offers a web page only the fonts that come with the system, so in Safari a font you installed yourself may not show.

## Your own keys

Beside `settings.json` you can keep a `keymap.json`, which changes Panda's keys.
It is read and followed in the same way.
For example, this binds Cmd-Shift-O (Ctrl-Shift-O elsewhere) to open a file by its name, and leaves Ctrl-T to the system in the editor:

```json
[
  { "bindings": { "secondary-shift-o": "note.quick_open" } },
  { "context": "editor", "bindings": { "ctrl-t": null } }
]
```

`secondary` means Cmd on an Apple keyboard and Ctrl on any other.
[Keys and menus](keys.md) gives every command's name, such as `note.quick_open`.
