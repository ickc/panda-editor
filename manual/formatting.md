---
title: Formatting a note
---

Format Document rewrites a note in one consistent style: the same headings, lists, emphasis, tables and spacing everywhere, as [pandablack](https://github.com/ickc/pandablack) writes them.
It never changes what the note says: before it changes anything, Panda reads the note again as it would be and checks that it renders the same.
If it would not, the note is left as it is and Panda says which line would read differently.

The names you gave to footnotes, links (`[text][name]`) and numbered examples stay, and so do footnotes written in the line (`^[...]`).
A footnote's text goes right after the paragraph that first refers to it, or stays at the end if it was there; links' addresses go to the end.
Three things do go: a footnote or a link's address that nothing refers to, a comment between such lines, and numbering by hand (`1. 1. 1.` becomes `1. 2. 3.`).

## How to format

- Choose Format > Format Document in the Mac application, or "Format Document" in the command list (Shift-Cmd-P on a Mac, Ctrl-Shift-P elsewhere).
- It has no key of its own: VS Code's Shift-Option-F types a character on a Mac, and inside a grid table it realigns the table.
  To give it a key, bind `note.format` in your `keymap.json` (see [Keys and menus](keys.md)).
- Or turn on `format_on_save` (below): then Save (Cmd-S) formats the note.

The formatting is one change like any other: one Undo takes it back, the cursor stays on its word, and the note's history keeps the version before it.
Anything you type while it is being worked out is kept; a change that would touch it is left out, and formatting again picks it up.
When the note is formatted already, nothing happens and nothing is said.

A TaskPaper outline is formatted too, as TaskPaper writes it.
A notebook, a CSV file and a file of code have no formatter: the command is greyed for them.

## Which style

A project that formats its notes with panblack or pandablack has a `.panblack.yaml`.
Panda uses the same file, so what you format in Panda is what the project's checks expect:
it looks for `.panblack.yaml` in the note's folder, then in each folder above it, up to the library's folder (and no further; nor past a folder that is a git repository of its own).
The profile in it that covers the note is the style.

- If the profile reads the note in another flavour than the library does, Panda follows the profile and says so the first time.
- If the profile reads pandoc's own Markdown (`from: markdown`), only panblack can format it: Format Document is greyed for that note, and choosing it says to run panblack.
- If no profile of the file covers the note, it is not formatted, as the command would not format it either.
- A profile's `hooks` are never run in Panda: run them with the command.
- A `defaults:` file named in the profile is read only from the `.panblack.yaml`'s own folder or below it.

With no `.panblack.yaml`, Panda formats in pandablack's recommended style for the library's flavour (`pfm` unless the library says otherwise): lines kept where you broke them (`wrap: preserve`), 72 columns for what has a width, and the same check of the source and the HTML.

## Formatting on Save

**`format_on_save`** is `"off"` by default.
Set it to `"on"` in your [settings file](settings.md), and Save (Cmd-S, or File > Save) formats the note you are in.
Only an explicit Save formats: what you type is still saved as you type it, unformatted.

A library can choose for itself, whatever your own setting, in its `.panda/library.toml`:

```toml
format_on_save = "on"
```

Leave it off for a library whose notes were never formatted, or Cmd-S pressed out of habit will rewrite a whole old note (one Undo still takes it back).
