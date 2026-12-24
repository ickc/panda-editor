---
title: On Windows and Linux
---

Panda for Windows and for Linux is the same application as on a Mac, with the menus, the keys and the windows of the system it is on.
If you know VS Code there, you know most of its keys: [Coming from VS Code or Zed](from-vs-code.md) lists them, with Ctrl for Cmd and Alt for Option.

## Windows and menus

- **Each window is a library**, and has its own menus: File, Edit, Format, View and Help.
  Alt with a menu's letter opens it.
- **Closing the last window ends Panda**, and so does File > Exit (File > Quit on Linux).
  There is nothing to save first: all you typed is saved.
- **Opening a file or a folder while Panda runs** shows it in the Panda that runs, in a window of its own or in its library's.
- **Settings** are in the File menu (Ctrl-,).
- **F11** fills the screen, and F11 again goes back.

## Opening a note from the file manager

Panda offers itself for Markdown files, and changes nothing about what opens them now.
On Windows, right-click a note and choose Open with; on Linux, "Open With" in your file manager.
There you can also choose Panda for all of them.

A note opened so is shown alone, without the rest of its folder.
To have links, search and images from the folder, open the folder: File > Open Folder….

## Where Panda keeps things

The history of your notes, your drafts, your settings and Panda's SSH key are in one folder of Panda's own:

| System | Where |
|---|---|
| Windows | `%LOCALAPPDATA%\dev.kolen.panda` |
| Linux | `~/.local/share/dev.kolen.panda` (or under `$XDG_DATA_HOME`) |

The program called [`panda`](panda-command.md), which shows a folder in a web browser, has another: what one of them keeps, the other does not see.

## Spelling

On Windows, Edit > Check Spelling While Typing uses the languages of Windows.
On Linux it needs the dictionary of your language, a package such as `hunspell-en-us` (Ubuntu, Debian) or `hunspell-en-US` (Fedora).

## Removing Panda

On Windows, Settings > Apps > Installed apps has it.
What Panda keeps stays, unless you tick "Delete the application data" there; if you have drafts, Panda's uninstaller then asks about them once more.

On Linux, remove the package `panda`; the folder above stays until you delete it.
Your own folders of notes are never touched.
