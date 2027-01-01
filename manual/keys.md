---
title: Keys and menus
---

<!-- Made by scripts/manual-keys.mjs from Panda's own tables: do not edit it by hand. -->

Every command Panda has, with the keys it comes with, and the menus of the desktop applications.
This page is made from Panda's own lists, so it says what the program does.

To find a command by its name, open the command list (Shift-Cmd-P on a Mac, Ctrl-Shift-P or F1 elsewhere) and type a few of its words.
The list shows each command's keys beside it.
A command is offered only where it can act: a table's commands in a table, a notebook's in a notebook.

## How keys are written

Cmd is the Command key (⌘), Option the Option key (⌥), Ctrl the Control key and Shift the Shift key.
Cmd-B means: hold Cmd and press B.
Two keys with a space between them are pressed one after the other.

The **Apple keyboard** column is for a Mac, an iPad with a keyboard, and any keyboard on an Apple device.
The **other keyboard** column is for Linux and Windows.
A key marked “(app)” works in Panda's applications, and not in a web browser, which keeps that key for itself or cannot do the thing.

Keys you do not see here are left to the system.
On a Mac, the text keys every Mac application has keep their meaning: Ctrl-A and Ctrl-E go to the start and the end of the line, Ctrl-K deletes to its end and Ctrl-Y puts back what was deleted.
You can change any key in your own keymap file, `keymap.json`, beside your [settings file](settings.md): it names each command by the name in the last column.

## The menus of the Mac application

macOS adds a few items of its own (in Edit and in Window) that are not listed here.
An item that cannot act where you are is greyed: Show Whitespace in a note drawn as a document, a note's commands with no note open, Insert Table in a table.
A switch that is on has a tick beside it, or its words say what choosing it does: Show Sidebar / Hide Sidebar.

### Panda

- About Panda
- Settings… (Cmd-,)
- Install Command Line Tool…
- Services
- Hide Panda
- Hide Others
- Show All
- Quit Panda

### File

- New Note (Cmd-N)
- New Tab (Cmd-T)
- Open… (Cmd-O)
- Open Folder… (Shift-Cmd-O)
- Open Remote…
- Open Quickly… (Cmd-P)
- Open Recent
- Switch Library… (Ctrl-R)
- Reopen Closed Tab (Shift-Cmd-T)
- Close Tab (Cmd-W)
- Close Window (Shift-Cmd-W)
- Keep Tab Open
- Save (Cmd-S)
- Save As… (Shift-Cmd-S)
- New Note Here…
- New Folder…
- Rename…
- Move To…
- Duplicate
- Remove…
- Show Drafts in Finder

### Edit

- Undo (Cmd-Z)
- Redo (Shift-Cmd-Z)
- Cut
- Copy
- Paste
- Paste and Match Style (Option-Shift-Cmd-V)
- Select All
- Find
    - Find… (Cmd-F)
    - Find and Replace… (Option-Cmd-F)
    - Find Next (Cmd-G)
    - Find Previous (Shift-Cmd-G)
    - Search All Notes… (Shift-Cmd-F)
- Check Spelling While Typing

### Format

- Strong (Cmd-B)
- Emphasis (Cmd-I)
- Inline Code
- Strikeout
- Link (Cmd-K)
- Heading
    - Heading 1
    - Heading 2
    - Heading 3
    - Heading 4
    - Heading 5
    - Heading 6
    - Plain Text
- Block Quote
- Code Block
- Bullet List
- Numbered List
- Task List
- Tick or Untick Task
- Insert Table
- Open Table Editor (Option-Cmd-Enter)
- Format Document

### View

- Show Sidebar / Hide Sidebar
- Show Preview / Hide Preview (Shift-Cmd-V)
- Site View
- Refresh Preview (Cmd-R)
- Show Right Sidebar / Hide Right Sidebar (Option-Cmd-B)
- Contents
- History
- Hide Markup
- Reading Follows Writing
- Show as Text
- Show as Document
- Show Whitespace
- Zoom In (Cmd-+)
- Zoom Out (Cmd--)
- Actual Size (Cmd-0)
- Toggle Full Screen

### Window

- Minimize
- Zoom
- Show Previous Tab (Ctrl-Shift-Tab)
- Show Next Tab (Ctrl-Tab)
- Move Tab to New Window
- Merge All Windows
- Bring All to Front

### Help

- Panda Help
- Try Panda on a Copy
- Show Every Command (Shift-Cmd-P)

## The menus on Windows and Linux

Each window has its own: the Mac's File, Edit, Format, View and Help, their items' keys those of the other keyboard below.
Alt with the letter underlined in a menu's title opens it, and so do F10 and the arrows.
There is no Panda menu and no Window menu; these items are only there:

- File > Show Drafts in File Explorer, on Windows
- File > Show Drafts in File Manager, on Linux
- File > Settings… (Ctrl-,)
- File > Exit, on Windows
- File > Quit (Ctrl-Q), on Linux
- View > Full Screen (F11)
- Help > About Panda

## Every command

### The cursor, and several cursors

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Cursor: a character left | Left, Ctrl-B | Left | `cursor.left` |
| Cursor: a character right | Right, Ctrl-F | Right | `cursor.right` |
| Cursor: a line up | Up, Ctrl-P | Up | `cursor.up` |
| Cursor: a line down | Down, Ctrl-N | Down | `cursor.down` |
| Cursor: a word left | Option-Left | Ctrl-Left | `cursor.word_left` |
| Cursor: a word right | Option-Right | Ctrl-Right | `cursor.word_right` |
| Cursor: to the line’s start | Home | Home | `cursor.line_start` |
| Cursor: to the line’s end | End | End | `cursor.line_end` |
| Cursor: to the line’s left edge | Cmd-Left |  | `cursor.line_left` |
| Cursor: to the line’s right edge | Cmd-Right |  | `cursor.line_right` |
| Cursor: to the paragraph line’s start | Ctrl-A |  | `cursor.logical_line_start` |
| Cursor: to the paragraph line’s end | Ctrl-E |  | `cursor.logical_line_end` |
| Cursor: a page up | Page Up, Ctrl-Up | Page Up | `cursor.page_up` |
| Cursor: a page down | Page Down, Ctrl-Down, Ctrl-V | Page Down | `cursor.page_down` |
| Cursor: to the note’s start | Cmd-Home, Cmd-Up | Ctrl-Home | `cursor.document_start` |
| Cursor: to the note’s end | Cmd-End, Cmd-Down | Ctrl-End | `cursor.document_end` |
| Cursors: add a cursor above | Option-Cmd-Up | Ctrl-Alt-Up | `cursor.add_above` |
| Cursors: add a cursor below | Option-Cmd-Down | Ctrl-Alt-Down | `cursor.add_below` |
| Cursors: a cursor at the end of each selected line | Option-Shift-I | Alt-Shift-I | `cursor.line_ends` |

### Selecting

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Select: a character left | Shift-Left, Ctrl-Shift-B | Shift-Left | `select.left` |
| Select: a character right | Shift-Right, Ctrl-Shift-F | Shift-Right | `select.right` |
| Select: a line up | Shift-Up, Ctrl-Shift-P | Shift-Up | `select.up` |
| Select: a line down | Shift-Down, Ctrl-Shift-N | Shift-Down | `select.down` |
| Select: a word left | Option-Shift-Left | Ctrl-Shift-Left | `select.word_left` |
| Select: a word right | Option-Shift-Right | Ctrl-Shift-Right | `select.word_right` |
| Select: to the line’s start | Shift-Home | Shift-Home | `select.line_start` |
| Select: to the line’s end | Shift-End | Shift-End | `select.line_end` |
| Select: to the line’s left edge | Shift-Cmd-Left |  | `select.line_left` |
| Select: to the line’s right edge | Shift-Cmd-Right |  | `select.line_right` |
| Select: to the paragraph line’s start | Ctrl-Shift-A |  | `select.logical_line_start` |
| Select: to the paragraph line’s end | Ctrl-Shift-E |  | `select.logical_line_end` |
| Select: a page up | Shift-Page Up, Ctrl-Shift-Up | Shift-Page Up | `select.page_up` |
| Select: a page down | Shift-Page Down, Ctrl-Shift-Down | Shift-Page Down | `select.page_down` |
| Select: to the note’s start | Shift-Cmd-Home, Shift-Cmd-Up | Ctrl-Shift-Home | `select.document_start` |
| Select: to the note’s end | Shift-Cmd-End, Shift-Cmd-Down | Ctrl-Shift-End | `select.document_end` |
| Select: all | Cmd-A | Ctrl-A | `select.all` |
| Select: the line (again: the next line too) | Cmd-L | Ctrl-L | `select.line` |
| Cursors: select the word, or add the next occurrence | Cmd-D | Ctrl-D | `select.next_occurrence` |
| Cursors: select every occurrence | Shift-Cmd-L | Ctrl-Shift-L | `select.all_occurrences` |

### Deleting

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Delete: the character before | Backspace, Shift-Backspace, Ctrl-H | Backspace, Shift-Backspace | `delete.left` |
| Delete: the character after | Delete, Ctrl-D | Delete | `delete.right` |
| Delete: the word before | Option-Backspace, Ctrl-Option-H | Ctrl-Backspace | `delete.word_left` |
| Delete: the word after | Option-Delete | Ctrl-Delete | `delete.word_right` |
| Delete: to the line’s start | Cmd-Backspace |  | `delete.to_line_start` |
| Delete: to the line’s end | Cmd-Delete |  | `delete.to_line_end` |
| Delete: to the paragraph line’s end | Ctrl-K |  | `delete.to_logical_line_end` |
| Delete: the line (in a grid table, the row) | Shift-Cmd-K | Ctrl-Shift-K | `delete.line` |

### Editing

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Undo | Cmd-Z | Ctrl-Z | `edit.undo` |
| Redo | Shift-Cmd-Z | Ctrl-Y, Ctrl-Shift-Z | `edit.redo` |
| Paste and Match Style | Option-Shift-Cmd-V | Ctrl-Alt-Shift-V | `edit.paste_plain` |
| Undo the selection’s change (the last cursor added) | Cmd-U | Ctrl-U | `edit.undo_selection` |
| Redo the selection’s change | Shift-Cmd-U | Alt-U | `edit.redo_selection` |
| Split the line at the cursor | Ctrl-O |  | `edit.split_line` |
| Swap the characters around the cursor | Ctrl-T |  | `edit.transpose` |
| Put back what was deleted last | Ctrl-Y |  | `edit.yank` |
| Comment the lines out, or in | Cmd-/ | Ctrl-/ | `edit.toggle_comment` |
| Tab: indent (in a grid table, the next cell) | Tab | Tab | `edit.indent` |
| Shift-Tab: outdent (in a grid table, the cell before) | Shift-Tab | Shift-Tab | `edit.outdent` |

### Lines

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| A new line (a list or a quote goes on) | Enter | Enter | `line.new` |
| A new line | Shift-Enter | Shift-Enter | `line.new_plain` |
| A new line below (in a grid table, a row) | Cmd-Enter | Ctrl-Enter | `line.new_below` |
| Move the line up (in a grid table, the row) | Option-Up | Alt-Up | `line.move_up` |
| Move the line down (in a grid table, the row) | Option-Down | Alt-Down | `line.move_down` |
| Copy the line up | Option-Shift-Up | Alt-Shift-Up | `line.copy_up` |
| Copy the line down | Option-Shift-Down | Alt-Shift-Down | `line.copy_down` |
| Go to a line by its number… | Ctrl-G | Ctrl-G | `line.go_to` |
| Indent the lines (in a grid table, move the column right) | Cmd-] | Ctrl-] | `line.indent` |
| Outdent the lines (in a grid table, move the column left) | Cmd-[ | Ctrl-[ | `line.outdent` |

### Lists

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| List: move the items in |  |  | `list.indent` |
| List: move the items out |  |  | `list.outdent` |
| List: make the lines a bullet list (again: plain) |  |  | `list.bullets` |
| List: make the lines a numbered list (again: plain) |  |  | `list.numbers` |
| List: make the lines a task list (again: plain) |  |  | `list.tasks` |
| List: tick the task, or untick it |  |  | `list.toggle_task` |

### Formatting

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Format: strong | Cmd-B | Ctrl-B | `format.strong` |
| Format: emphasis | Cmd-I | Ctrl-I | `format.emphasis` |
| Format: a link | Cmd-K | Ctrl-K | `format.link` |
| Format: strikeout |  |  | `format.strikeout` |
| Format: inline code |  |  | `format.code` |
| Format: a code block (again: the fences off) |  |  | `format.code_block` |
| Format: toggle block quote |  |  | `format.quote` |
| Format: heading 1 (again: plain text) |  |  | `format.heading_1` |
| Format: heading 2 (again: plain text) |  |  | `format.heading_2` |
| Format: heading 3 (again: plain text) |  |  | `format.heading_3` |
| Format: heading 4 (again: plain text) |  |  | `format.heading_4` |
| Format: heading 5 (again: plain text) |  |  | `format.heading_5` |
| Format: heading 6 (again: plain text) |  |  | `format.heading_6` |
| Format: plain text, no heading |  |  | `format.plain` |

### Tables

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Table: the next cell |  |  | `table.next_cell` |
| Table: the cell before |  |  | `table.previous_cell` |
| Table: realign | Option-Shift-F | Alt-Shift-F | `table.realign` |
| Table: insert a row above | Shift-Cmd-Enter | Ctrl-Shift-Enter | `table.insert_row_above` |
| Table: insert a row below |  |  | `table.insert_row_below` |
| Table: delete the row |  |  | `table.delete_row` |
| Table: move the row up |  |  | `table.move_row_up` |
| Table: move the row down |  |  | `table.move_row_down` |
| Table: insert a column left |  |  | `table.insert_column_left` |
| Table: insert a column right |  |  | `table.insert_column_right` |
| Table: delete the column |  |  | `table.delete_column` |
| Table: move the column left |  |  | `table.move_column_left` |
| Table: move the column right |  |  | `table.move_column_right` |
| Table: align the column by default |  |  | `table.align_default` |
| Table: align the column left |  |  | `table.align_left` |
| Table: centre the column |  |  | `table.align_center` |
| Table: align the column right |  |  | `table.align_right` |
| Table: make the pipe table a grid table |  |  | `table.to_grid` |
| Table: insert a new table |  |  | `table.insert` |
| Table: open the table editor | Option-Cmd-Enter | Ctrl-Alt-Enter | `table.open_editor` |
| Table: merge the selected cells |  |  | `table.merge` |
| Table: split the merged cell |  |  | `table.split` |
| Table: make the row a head row |  |  | `table.row_head` |
| Table: make the row a body row |  |  | `table.row_body` |
| Table: make the row a foot row |  |  | `table.row_foot` |
| Table: the menu of the selected cells | Shift-F10 | Shift-F10 | `table.menu` |

### Table files

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Show as text |  |  | `csv.show_text` |
| Show as table |  |  | `csv.show_table` |

### The view

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Show as text |  |  | `view.show_text` |
| Show as document |  |  | `view.show_document` |
| View: show whitespace (on or off) |  |  | `view.whitespace` |
| View: show or close the right sidebar | Option-Cmd-B | Ctrl-Alt-B | `view.right` |
| View: show or hide the preview | Shift-Cmd-V | Ctrl-Shift-V | `view.preview` |
| View: refresh the preview, and the files it includes | Cmd-R (app), F5 (app) | F5 (app) | `view.refresh` |
| View: Site view or preview (a note or notebook of a para site) |  |  | `view.site` |
| View: this note’s contents in the right sidebar (again: closed) |  |  | `view.contents` |
| View: this note’s history in the right sidebar (again: closed) |  |  | `view.history` |
| View: show or hide the files |  |  | `view.files` |
| View: hide markup away from the cursor (on or off) |  |  | `view.hide_markup` |
| View: reading follows writing (on or off) |  |  | `view.follow` |
| Check spelling (on or off) |  |  | `view.spelling` |

### Finding in a note

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Find in the note | Cmd-F | Ctrl-F | `find.open` |
| Find the next | Cmd-G, F3 | Ctrl-G, F3 | `find.next` |
| Find the one before | Shift-Cmd-G, Shift-F3 | Ctrl-Shift-G, Shift-F3 | `find.previous` |
| Replace in the note | Option-Cmd-F | Ctrl-H | `find.replace` |

### The editor

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Escape: close the find panel, or one cursor | Escape | Escape | `editor.escape` |
| Tab moves the focus (on or off) | Option-Shift-M | Ctrl-M | `editor.toggle_tab_focus` |

### Notes and files

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Open a file by name | Cmd-P | Ctrl-P | `note.quick_open` |
| Search the text of every note | Shift-Cmd-F | Ctrl-Shift-F | `note.search` |
| Save (typing is saved as it is typed; formats the note when format_on_save is on) | Cmd-S | Ctrl-S | `note.save` |
| Format Document |  |  | `note.format` |
| Save a copy as a notebook |  |  | `note.copy_notebook` |

### Links

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Follow the link at the cursor (in an outline: filter by the tag) | F12, Option-Enter | F12, Alt-Enter | `link.follow` |
| Follow the link at the cursor in a new tab |  |  | `link.follow_new_tab` |

### Outlines (TaskPaper)

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Outline: mark done, or not done | Cmd-D | Ctrl-D | `outline.toggle_done` |
| Outline: mark cancelled, or not |  |  | `outline.toggle_cancelled` |
| Outline: a task made a note, or a note a task |  |  | `outline.toggle_note` |
| Outline: sort the project’s items by @due |  |  | `outline.sort_by_due` |
| Outline: archive what is done or cancelled |  |  | `outline.archive` |
| Outline: format the file |  |  | `outline.format` |
| Outline: filter by a query… | Option-Cmd-F | Ctrl-Alt-F | `outline.filter` |
| Outline: filter by the tag at the cursor |  |  | `outline.filter_tag` |
| Outline: save a copy as Markdown |  |  | `outline.copy_markdown` |

### Notebooks

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Notebook: a new code cell below this cell |  |  | `notebook.new_cell` |
| Notebook: save a copy as Markdown |  |  | `notebook.copy_markdown` |
| Notebook: open this cell’s output live |  |  | `notebook.live` |
| Notebook: connect to a Jupyter server… |  |  | `notebook.connect` |
| Notebook: run this cell and go to the next | Shift-Enter | Shift-Enter | `notebook.run_next` |
| Notebook: run this cell | Cmd-Enter | Ctrl-Enter | `notebook.run` |
| Notebook: run all cells |  |  | `notebook.run_all` |
| Notebook: run above |  |  | `notebook.run_above` |
| Notebook: run below |  |  | `notebook.run_below` |
| Notebook: run from here |  |  | `notebook.run_from_here` |
| Notebook: interrupt the kernel |  |  | `notebook.interrupt` |
| Notebook: restart the kernel |  |  | `notebook.restart` |
| Notebook: disconnect from the kernel |  |  | `notebook.disconnect` |
| Notebook: shut the kernel down |  |  | `notebook.shutdown` |

### Git

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Git: commit… |  |  | `git.commit` |
| Git: discard this note’s changes… |  |  | `git.discard` |
| Git: sync now |  |  | `git.sync` |
| Git: stop syncing |  |  | `git.stop` |
| Git: Panda’s SSH key… |  |  | `git.key` |

### Libraries

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Trust this library |  |  | `library.trust` |
| Restrict this library |  |  | `library.restrict` |
| Plugins of this library… |  |  | `library.plugins` |
| Switch library… | Ctrl-R (app) | Ctrl-R (app) | `library.switch` |
| Open Panda’s manual (Panda Help) |  |  | `library.manual` |

### The command list

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Show every command | Shift-Cmd-P, F1 | Ctrl-Shift-P, F1 | `commands.show` |

### Settings

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Settings: the text’s size, light or dark, and the file |  |  | `settings.show` |

### Tabs

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Tab: open a file in a new tab… | Cmd-T (app) | Ctrl-T (app) | `tab.new` |
| Tab: close this tab | Cmd-W (app) | Ctrl-W (app) | `tab.close` |
| Tab: keep this tab open |  |  | `tab.keep` |
| Tab: the next tab | Ctrl-Tab (app), Shift-Cmd-] (app) | Ctrl-Tab (app), Ctrl-Shift-] (app) | `tab.next` |
| Tab: the tab before | Ctrl-Shift-Tab (app), Shift-Cmd-[ (app) | Ctrl-Shift-Tab (app), Ctrl-Shift-[ (app) | `tab.previous` |
| Tab: move this tab left |  |  | `tab.move_left` |
| Tab: move this tab right |  |  | `tab.move_right` |
| Tab: reopen the tab closed last | Shift-Cmd-T (app) | Ctrl-Shift-T (app) | `tab.reopen` |
| Tab: the first tab | Ctrl-1, Cmd-1 (app) | Ctrl-1 (app) | `tab.show_1` |
| Tab: the second tab | Ctrl-2, Cmd-2 (app) | Ctrl-2 (app) | `tab.show_2` |
| Tab: the third tab | Ctrl-3, Cmd-3 (app) | Ctrl-3 (app) | `tab.show_3` |
| Tab: the fourth tab | Ctrl-4, Cmd-4 (app) | Ctrl-4 (app) | `tab.show_4` |
| Tab: the fifth tab | Ctrl-5, Cmd-5 (app) | Ctrl-5 (app) | `tab.show_5` |
| Tab: the sixth tab | Ctrl-6, Cmd-6 (app) | Ctrl-6 (app) | `tab.show_6` |
| Tab: the seventh tab | Ctrl-7, Cmd-7 (app) | Ctrl-7 (app) | `tab.show_7` |
| Tab: the eighth tab | Ctrl-8, Cmd-8 (app) | Ctrl-8 (app) | `tab.show_8` |
| Tab: the ninth tab | Ctrl-9 |  | `tab.show_9` |
| Tab: the last tab | Cmd-9 (app) | Ctrl-9 (app) | `tab.show_last` |

### Telling us about a problem

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Turn the event record on or off |  |  | `debug.record` |
| Save a report (for an issue) |  |  | `debug.report` |

### The files

| Command | Apple keyboard | Other keyboard | Name |
|---|---|---|---|
| Files: a new note beside the chosen one |  |  | `files.new_note` |
| Files: a new folder beside the chosen note |  |  | `files.new_folder` |
| Files: rename the chosen note or folder |  |  | `files.rename` |
| Files: move the chosen note or folder |  |  | `files.move` |
| Files: duplicate the chosen file |  |  | `files.duplicate` |
| Files: remove the chosen note or folder |  |  | `files.remove` |
| Files: the notes removed, and the renames |  |  | `files.removed` |
| Files: reveal the chosen note or folder in Finder, File Explorer or the file manager | Option-Cmd-R (app) | Alt-Shift-R (app, on Windows), Ctrl-Alt-R (app, on Linux) | `files.reveal` |
| Files: copy the path of the chosen note or folder | Option-Cmd-C (app) | Alt-Shift-C (app, on Windows), Ctrl-Alt-C (app, on Linux) | `files.copy_path` |
| Files: copy the relative path of the chosen note or folder | Option-Shift-Cmd-C (app) | Ctrl-Alt-Shift-C (app, on Linux) | `files.copy_relative_path` |
