---
title: Coming from a Markdown editor
---

If you wrote in Obsidian, Typora or iA Writer, most of Panda will feel familiar: your notes are Markdown files in a folder, and Panda shows them styled as you type.
The keys below are a Mac's; elsewhere Ctrl takes Cmd's place.

## What works the same

- **Your notes are files.**
  A library is a folder of Markdown files, as an Obsidian vault is, and Panda changes nothing in it but what you type.
- **Cmd-B, Cmd-I and Cmd-K** make words strong, emphasised, or a link, as in every writing program.
- **The Markdown marks hide** when the cursor is away from them, so a note reads almost as it will look, as in Obsidian's live preview and in Typora.
  "Hide markup", in Panda's menu, turns this off.
- **A task's box** can be ticked with a click.
- **`[[`** offers the library's notes as you type, as Obsidian does.
  The note you choose is written as an ordinary Markdown link, which every program reads.
- **Pictures pasted or dropped** into a note are saved beside it, and the note gets a link to them.
- **A web page's text pasted** into a note keeps its headings, emphasis, links, lists, tables, code and pictures, written as Markdown, as in Obsidian and Typora.
  So does a copy from Google Docs, Word or a spreadsheet.
  Cmd-Z right after leaves the plain text instead, and Paste and Match Style (Option-Shift-Cmd-V) pastes the plain text from the start.
  Inside code, a formula or front matter a paste is always plain.
  Pictures stay on the web: the note links to them.
- **Search** in every note's text: Shift-Cmd-F.
- **Contents**, in the right sidebar, lists the note's headings, as Obsidian's outline does.

## What differs

- **Headings, lists, quotes, inline code, code blocks and strikeout have no keys**, because the programs do not agree on them.
  You find them in the Format menu of the application and in the command list (Shift-Cmd-P): type "heading" or "list".
- **Some keys you know do other things here**, as they do in VS Code:
  Cmd-L selects the line, Shift-Cmd-L selects every occurrence, Cmd-T opens a new tab, and Cmd-0, Cmd-+ and Cmd-- zoom in the application.
- **Shift-Cmd-V shows or hides the preview**; it does not paste plain text.
  The plain paste is macOS's own Paste and Match Style, Option-Shift-Cmd-V, in the Edit menu (Ctrl-Alt-Shift-V on Linux and Windows).
  An address pasted over selected words makes them a link; Cmd-Z right after leaves the address pasted plainly.
- **Nothing rewrites what you type**: no automatic capitals and no corrections, no curly quotes and no long dashes.
- **The preview is a pane of its own**, beside the editor, and shows the note as pandoc renders it.
  Typora has one pane; Panda has both, and the preview can be hidden with Shift-Cmd-V.
- **Panda reads pandoc's Markdown.**
  Syntax only one program has may not be drawn: Obsidian's `==highlight==`, for one, is not read as a highlight.

## What is not there

- A key or a command for a highlight, a footnote, a formula or a horizontal rule: you type their Markdown.
- Focus mode and typewriter mode.
- A graph of the notes, publishing and syncing.
- Plugins that change the editor itself: Panda's [plugins](plugins.md) are pandoc filters.
