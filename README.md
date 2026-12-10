# panda-editor

Panda: a Markdown editor on pandoc's own reading of Markdown
([pandadown](https://github.com/ickc/pandadown)), meant for every platform.
At its beginning: today a server that edits a folder of
Markdown files in a browser, the folder's files of code and plain text
beside them (coloured by their language, with no preview), and its
TaskPaper outlines (an outliner's keys, a filter by TaskPaper's queries,
the outline as the preview), and its Jupyter notebooks (edited as one
text, Jupytext's Markdown, their outputs shown and never run).

- [DESIGN.md](DESIGN.md): the decisions and the architecture.

## Layout

- `crates/panda-core`: the core, plain synchronous Rust: the library and
  its settings file, documents, CodeMirror's change sets, the integrity
  rules, the history database (SQLite), the three-way merge, rendering
  through pandadown and the text's styling from its source spans,
  protocol 0's types, the rules for names and the
  operations on notes and folders (a trash, never an unlink), the
  person's settings file, Jupyter notebooks as Jupytext's Markdown
  (`notebook`, a library) and their outputs as shown (`shown`).
- `crates/panda-server`: the command `panda` (`panda serve`, `panda
  export-git`): HTTP and a WebSocket over the core, with axum and tokio;
  the journal before each acknowledgement, the watchers of the library and
  of the person's settings file.
- `ui/`: the interface: Vite, strict TypeScript, CodeMirror 6, MathJax 4
  (loaded when a document has a formula), no framework. The folder tree
  with its actions (new note, new folder, rename, move, remove), the
  filter and the quick-open (Ctrl-P or Cmd-P), the editor (its text
  styled by the reader that makes the preview; markup hidden and
  bullets, task boxes, formulas and images drawn in place, away from
  the cursor; code blocks coloured by their language, as in the
  preview), the preview in
  a sandboxed frame, the status line, one pane at a time on a phone with
  the menu a drawer; the look is "ink and paper" (two grounds, no hue;
  code alone has a palette); a file of code or plain text (`.py`, `.txt`,
  `Makefile`…) opens in the same editor as text, without Markdown:
  coloured by its language, with line numbers (DESIGN.md, "Kinds, and
  files of text"; files of text under `node_modules`, `target`, `dist`,
  `build` and the like are not listed); a TaskPaper outline
  (`.taskpaper`) opens styled by the core (projects heavier, notes
  quieter, what is done struck through with everything under it), its
  tasks' dashes drawn as boxes that mark them `@done`, with an
  outliner's Enter, Tab and moves (an item with its subtree), Command-D
  for done, a filter by TaskPaper 3's queries (`secondary-alt-f`) and
  "Save a copy as Markdown" (DESIGN.md, "TaskPaper"); a Jupyter notebook
  (`.ipynb`) opens as its text, Jupytext's Markdown, styled cell by cell
  (each code cell a fenced block, coloured), each code cell's outputs
  under it (text, errors, images) and in the preview (HTML in a shadow
  root of the sandboxed frame), never run; a save puts the text back into
  the file cell by cell; "a new code cell", "Save a copy as Markdown",
  and on a note "Save a copy as a notebook" (DESIGN.md, "Notebooks: the
  text and the file" and "Notebooks in the editor"); and, in power mode,
  a notebook's cells run through a Jupyter server the person names
  (address and token, the token kept in memory only), their outputs
  written into the notebook; nothing runs until a person asks, and a build
  without the `jupyter` feature cannot run code at all (DESIGN.md, "Power
  mode: a Jupyter server"; the tests start a Jupyter server through
  pixi's `jupyter` environment).
  DESIGN.md's "Architecture" lists its modules.
- `e2e/`: the end-to-end tests (Playwright) and their small library of
  invented text; `global-setup.ts` adds 3000 generated files to the
  tests' copy of it.
- `scripts/`: `ci-local` (everything), `e2e`, `check-js-licences.mjs`,
  `deploy-dev` (the working server on this machine, published to a
  tailnet with `tailscale serve`), `release` (builds put on the
  repository's GitHub Releases).

## Build and run

Needs Rust 1.97, Node 22 or later and npm; for the tests also `podman`
(with the image `mcr.microsoft.com/playwright:v1.65.1-noble`) and `pixi`
(for cargo-deny, from conda-forge).

```sh
(cd ui && npm ci && npm run build)       # the interface, into ui/dist
cargo build --release -p panda-server    # target/release/panda
target/release/panda open path/to/folder-or-note.md
```

`panda open` prints the address to open and runs until Ctrl-C: a folder
is the library; a note is opened in the library above it, or in its own
folder. It listens on 127.0.0.1 only, on a free port. On a machine you
reach over your tailnet, `panda open --tailnet 443 PATH` asks Tailscale
to publish it at `https://MACHINE.TAILNET/` for your tailnet only
(`tailscale serve`, never `funnel`), accepts your own Tailscale login
only, and takes the port back when it stops (Ctrl-C, or the terminal
closing). The first time, it makes `.panda/` in the folder: the library's
identifier (`library.toml`, to commit if the folder is a repository) and a
`.gitignore` for the trash. DESIGN.md, "Opening a folder", says what
guards it and what does not.

`panda serve FOLDER` is the same server on a port that stays (7263): then
open <http://127.0.0.1:7263/>. Options: `--data DIR` (where the
library's history is kept, in a folder named by the library's identifier;
default `~/.local/share/panda` on Linux, `~/Library/Application
Support/panda` on macOS, `%LOCALAPPDATA%\panda` on Windows; never inside
the library, which is refused), `--port N` (0 takes a free one; the address
is printed), `--ui DIR` (default `ui/dist`), `--allow-login NAME` (behind
`tailscale serve`: every request must carry `Tailscale-User-Login:
NAME`), `--settings FILE` (the person's settings file, below). The
server listens on 127.0.0.1 only.

The look is set in a JSON file you edit, `settings.json` in Panda's
configuration folder (`~/.config/panda` on Linux, `~/Library/Application
Support/panda` on macOS, `%APPDATA%\panda` on Windows; never made by
Panda): each side's ground (`auto`, `system`, `ink`, `paper`), font and
size. The open pages follow it as it is saved; what it holds that is not
used is said in the page's notice. DESIGN.md, "The person's settings
file", has the keys.

The keys are a table too: every key is bound to a command's name, and a
`keymap.json` beside `settings.json` binds yours after Panda's own
(`[{"context": "editor", "bindings": {"alt-b": "cursor.word_left",
"ctrl-t": null}}]`; `secondary` is Command on an Apple keyboard and Ctrl
on any other). Enter goes on with a list or a quote, Tab moves an item in
and out and elsewhere indents (it never leaves the text: Escape, then
Tab, does), `(`, `[` and `{` close themselves and their closer is typed
over, `secondary-b`, `-i` and `-k` make strong, emphasis and a link,
`secondary-f` finds in the note. On a Mac, Ctrl with a letter keeps the
system's meaning. DESIGN.md, "Commands and keys", has the commands and
the rules.

In a grid table, typing keeps the borders in place (the column widens
when the text needs it), Tab and Shift-Tab go from cell to cell (a new
row after the last), Enter is a line in the cell, `secondary-enter` and
`secondary-shift-enter` add a row below and above, `alt-up` and
`alt-down` move the row, `secondary-shift-k` deletes it, `secondary-]`
and `secondary-[` move the column, `shift-alt-f` realigns the table.
Columns added and deleted, alignments, a pipe table made a grid table
and a new table are commands without a key (`table.insert_column_right`,
`table.align_center`, `table.to_grid`, `table.insert`...: bind them in
`keymap.json`). DESIGN.md, "Tables in the text", has them all.

In any table (pipe or grid), `secondary-alt-enter` (Cmd-Option-Enter on
a Mac) or the "Edit table" button at its corner opens the table editor:
a grid of its cells over the editor, with a spreadsheet's keys (arrows,
Shift to select, Enter or F2 or typing to edit, Option-Enter a line,
Tab, Escape) and a toolbar (rows, columns, head, body and foot,
alignment, merge, split, undo, the caption). Every change is written to
the note at once; a pipe table stays one until it is given what it
cannot hold. DESIGN.md, "The table editor", has it.

A CSV or TSV file (`.csv`, `.tsv`) opens in the same grid, its first row
the head: an edit changes on disk the cells it touches and nothing else
(a cell is quoted only when it needs it, every other cell keeps its
bytes, the file keeps its line endings); rows and columns are inserted,
deleted and moved from the "⋯" menu or a cell's; "Show as text" (or
Escape) shows the file's text and "Show as table" (or
`secondary-alt-enter`) the grid again. A file of more than 5,000 rows or
10,000 cells opens as text, saying so. DESIGN.md, "CSV files in the table
editor", has it.

`secondary-shift-p` (or F1) lists every command by its name, with its
keys: type a few words, Enter runs it.

The library gets a small settings file, `.panda/library.toml`: its identifier
(keep it when the library is copied or synced: it finds the history) and
its reading format (`pfm`; for example `pfm+wikilinks_title_after_pipe`
for `[[wikilinks]]`). DESIGN.md says what each does. (A library was
called a vault until 2026-11-30: a folder with only `.panda/vault.toml`
has it renamed to `.panda/library.toml`, unchanged, when it is next
opened.)

### The history as a Git repository

`panda export-git FOLDER` writes the library's whole history (every
version of every file that Panda recorded) as a `git fast-import`
stream, to standard output or to a file with `-o FILE`:

```sh
git init history
target/release/panda export-git path/to/folder | git -C history -c core.ignorecase=false fast-import
git -C history checkout main
```

(`-c core.ignorecase=false` matters on a Mac: there `git init` sets it,
and with it fast-import would keep a rename that changes only the case
under the old name.) Each version is one commit on the branch `main`, oldest first, holding
the file's bytes exactly, at the time it was recorded; a note removed or
renamed in Panda is deleted or renamed in its commit. `--data DIR` is
the data folder, as for `serve`; `--author "Name <address>"` names the
commits' author (by default `Panda <panda@panda.invalid>`). It only
reads, and can run while a server has the library open. The editor needs
no `git` for it; the repository is made by whichever Git reads the
stream. DESIGN.md ("Exporting the history to Git") says exactly what is
written and what is not.

### Notes and folders

Under the files, New note and "⋯" (the tree's menu, also a right click
or a long press on an item) act on the tree's item with the focus: New
note, New folder, Rename (F2), Move (the whole path), Remove (Delete),
and Removed, renamed… (the notes removed, to see or restore one, and
the renames that changed links, to undo one). Each file in the tree and
the quick open has an icon of its type (DESIGN.md, "Icons"). A name is typed
in place, in the tree; the quick-open (Ctrl-P) makes the note typed when
no file matches. A removal moves the note or folder, with everything in
it, to the library's trash, `.panda/trash/` (nothing is deleted; emptying
the trash is not built), and its notes' versions stay in the history.
A name typed with an extension that says a kind (`tool.py`) makes that
file; any other name makes a note (`.md` added). A
rename keeps an open note open, in every page, with its typing and its
history. When links in other notes lead to what is renamed or moved (or
a note moved has relative links), the rename first lists those notes
and offers to change the links so that they keep working, or to rename
only. Names that would not work on another system (Windows' reserved
characters and names, a final space or full stop, a hidden name, two
names that differ only by case) are refused, and the page says why.
DESIGN.md ("Notes and folders") has the rules and what each operation
guarantees.

### Builds on GitHub Releases

The pre-release `continuous` holds the newest build of each platform,
(no supported product): `panda` with
its `ui/` for Linux x86-64 (glibc 2.39 or newer), and `Panda.app` for
Apple-silicon Macs (ad hoc signed: "Open Anyway" in Privacy & Security
the first time).

```sh
gh release download continuous -R ickc/panda-editor -p 'panda-*' -p SHA256SUMS
sha256sum -c --ignore-missing SHA256SUMS
tar -xzf panda-*-linux-x86_64.tar.gz
panda-*-linux-x86_64/panda open path/to/folder
```

`scripts/release` makes them (`--dry-run` builds and packs only);
DESIGN.md, "Releases", says how.

For work on the interface, `cd ui && npm run dev` serves it with Vite and
sends `/ws` and `/library` to a `panda serve` on port 7263.

## Test

```sh
scripts/ci-local                  # format, clippy, Rust tests, the interface's build, licences, end to end
scripts/ci-local lint test        # some of them
cargo test --workspace            # the Rust tests alone
scripts/e2e                       # the browsers alone; arguments go to Playwright:
scripts/e2e --project webkit tests/hostile.spec.ts
```

`cargo run --release -p panda-core --example durability [FOLDER]` measures
what a synchronous commit costs on a disk (DESIGN.md, rule 3).

`scripts/e2e` builds the server and the interface, starts the server on
the host on a free port against a temporary copy of `e2e/library` (with a
temporary data folder), and a second one that a loop restarts whenever a
test asks for it to be killed (`tests/restart.spec.ts`), and runs
Playwright in the container, in WebKit, Chromium and Firefox, and the
small screens' tests also as Playwright's iPhone and iPad (WebKit,
`--project iphone`, `--project ipad`). It prints each project's count and
the times the tests record (a key to the preview, 500 formulas, 3000
files) and what became of each hostile TeX case.

Licences: every dependency, Rust or JavaScript, must be permissive (DESIGN,
decision 9). `pixi run deny` checks the Rust ones (`deny.toml`);
`node scripts/check-js-licences.mjs` checks the JavaScript that ships in
the page: the packages the build put in it (`ui/dist/shipped.json`, so
build the interface first). The build also writes their licences' texts
to `ui/dist/third-party-licences.txt`, served beside the page. The icons are Tabler's
(MIT): `node scripts/icons.mjs` writes those the page uses into
`ui/src/icondata.ts` from the package, and the build counts the package as
shipped.

## Licence

Copyright (C) 2026 Kolen Cheung

This program is free software: you can redistribute it and/or modify it
under the terms of the GNU General Public License as published by the Free
Software Foundation, either version 2 of the License, or (at your option) any
later version.

This program is distributed in the hope that it will be useful, but WITHOUT
ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more
details.

The licence is the same as pandoc's. It is in [LICENSE.md](LICENSE.md): the
Free Software Foundation's own Markdown text of version 2, from
<https://www.gnu.org/licenses/old-licenses/gpl-2.0.md>.
