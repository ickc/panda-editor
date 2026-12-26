---
title: Plugins
---

A plugin adds a way of writing to your notes: a table written as a list, for one.
It is a [pandoc filter](https://pandoc.org/filters.html), the same that changes the note when pandoc makes a PDF or a web page of it, so the preview shows what pandoc will make.

Plugins belong to a library.
Every note's preview in that library goes through them, in the order you added them.

## Add one

Choose "Plugins of this library…" in the list of commands (Shift-Cmd-P on a Mac, Ctrl-Shift-P elsewhere), then "Add a plugin…".
Panda then asks [pandoc-forge](https://prefix.dev/channels/pandoc-forge) which there are.
Add fetches one, and the preview changes at once.

There are few yet, and those written in Lua do not run in Panda.

- **The switch** beside a plugin says whether it runs on this device.
- **Update** fetches newer versions. Nothing is updated by itself.
- **The bin** takes it out of the library.

## On your other devices

The library remembers which plugins it has, and their exact versions, in two small files in its `.panda` folder, `pixi.toml` and `pixi.lock`.
They go with it, through git or iCloud.

Another device does not run them by itself.
The line at the bottom says that a plugin is not allowed there, and leads to the list: switch it on, and Panda fetches it.
The same holds for a library somebody gave you, so nothing of theirs runs before you say so.

The two files are [pixi](https://pixi.sh)'s: `pixi add` and `pixi remove`, in the `.panda` folder, change them too.

## What a plugin can do

It gets the note's text and gives it back changed.
It cannot read a file, reach the network or see anything else of your device, in a library you trust or not.

In a folder that is a para site, the notes go through the filters its `parasite.toml` names instead.
