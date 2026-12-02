---
title: Coming from VS Code or Zed
---

Panda takes VS Code's keys wherever it has the same thing to do, so most of your habits carry over.
The keys below are a Mac's; on Linux and Windows, Ctrl takes Cmd's place and Alt Option's, as in VS Code.
[Keys and menus](keys.md) has every key.

## What works the same

| Key | What it does |
|---|---|
| Cmd-P | open a file by its name |
| Shift-Cmd-P, F1 | the command list |
| Cmd-F, Option-Cmd-F | find, find and replace |
| Cmd-G, Shift-Cmd-G | the next, the one before |
| Shift-Cmd-F | search the text of every note |
| Cmd-X, Cmd-C with nothing selected | cut or copy the line |
| Option-Up, Option-Down | move the line |
| Shift-Option-Up, Shift-Option-Down | copy the line |
| Shift-Cmd-K | delete the line |
| Cmd-Enter | a new line below |
| Cmd-], Cmd-[ | indent, outdent |
| Cmd-/ | comment the lines out, or in |
| Option-click | add a cursor (again: take it away) |
| Option-Cmd-Up, Option-Cmd-Down | add a cursor above, below |
| Cmd-D | select the word, then add its next occurrence |
| Shift-Cmd-L | select every occurrence |
| Shift-Option-I | a cursor at the end of each selected line |
| Cmd-U | undo the last cursor added |
| Shift-Option and drag | select a column |
| Cmd-L | select the line |
| Ctrl-G | go to a line by its number |
| F12 | follow the link at the cursor (VS Code's "go to definition") |
| Shift-Cmd-V | show or hide the preview, as VS Code's Markdown preview |
| Option-Cmd-B | the right sidebar, as VS Code's secondary side bar |

Some things behave as they do in VS Code and Zed too:

- **The temporary tab** is VS Code's preview editor: a file clicked opens in a tab whose name is in italics, which the next click replaces; typing in it or double-clicking its name keeps it.
  Opening a file by its name (Cmd-P) keeps it at once.
- **Restricted until trusted** is VS Code's Workspace Trust and Zed's restricted mode: a library runs no code until you trust it.
- **Settings and keys are JSON files**, as in Zed: `settings.json`, and `keymap.json` with keys written as Zed writes them (`cmd-b`, `ctrl-shift-p`).
  See [Settings](settings.md).
- **Show whitespace**, in the text view, is VS Code's "render whitespace" set to "boundary": a single space between two words is not drawn.

## What differs

- **Tab never leaves the text.**
  To move the focus with the keyboard, press Escape and then Tab, or turn on "Tab moves the focus" with Shift-Option-M (VS Code's key for it is Ctrl-Shift-M).
- **Cmd-K is a link**, as in writing programs, so no key sequence starts with it: there is no Cmd-K Cmd-C and the like.
- **Option-Enter follows a link** at the cursor; in the find panel, its "all" button selects every match.
- **Cmd-T opens a file in a new tab**, in the applications, and Shift-Cmd-O opens a folder, in the Mac application: they do not go to a symbol.
  The Contents panel lists a note's headings instead.
- **Ctrl-Tab and Ctrl-Shift-Tab**, in the applications, go to the next tab and the one before in the order of the row of tabs, not in the order you last used them.
- **Ctrl-1 to Ctrl-9** show the tab of that number, as in VS Code (Ctrl-9 the ninth); in the applications **Cmd-1 to Cmd-8** do too and **Cmd-9 shows the last tab**, as in a browser.
- **Shift-Cmd-Enter** adds a row above in a grid table, and nothing elsewhere: there is no key for a new line above.
- **The text always wraps**: there is no Option-Z.
- **Whitespace, once shown, is shown everywhere** in the text (but a single space between two words), not only in the selection as VS Code shows it at first.
- **Show whitespace also marks the other spaces**: a non-breaking space as a ring, an em space, a thin space and the like as a box, each named when the pointer is on it. VS Code marks them apart from its whitespace, and not in Markdown or plain text.
- **Ctrl-Up and Ctrl-Down** go up and down a page, as in any Mac text box.

## What is not there

- Folding in the text: the Contents panel folds the headings in the sidebar instead.
- Going to the matching bracket, and growing or shrinking the selection by the syntax.
- Linting, problems and language servers: files of code are edited as text, coloured, and nothing more.
- A history of places to go back and forward through.
- A terminal, extensions, or a Git panel.
