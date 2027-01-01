# Status

Panda is an alpha (December 2026).
What it stores is settled: a library's files, its history and its settings files are read by later versions, or left alone and said.
Names of commands, keys, settings and the protocol between the page and the core may still change.

## Platforms

| Platform | State |
| --- | --- |
| macOS 15 or later, the application | works on Apple silicon; built and opened once on GitHub for Intel, not otherwise tried there; ad hoc signed and not notarized, so its first opening is allowed by hand |
| macOS, the App Store's build | builds and runs in the App Sandbox; not submitted |
| iOS and iPadOS, the application | works on a phone and in the simulator; built and opened once in a simulator on GitHub; built from source only; little tested on an iPad |
| Windows 10 and 11 (x86-64), the application | new: built, installed and opened once on GitHub's Windows Server at each change, not yet used on a person's computer; not signed, so SmartScreen warns of its installer |
| Windows 11 on ARM, the application | new: as the one above, on GitHub's Windows 11; the Site view's worker is x86-64's, emulated by Windows |
| Linux (x86-64 and ARM), the application | new: opened at each change on Ubuntu 22.04 and 24.04, Debian 12 and 13 and Fedora, on a display with no graphics card; not yet used day to day |
| Linux (x86-64 and ARM), `panda` in a browser | works, on glibc 2.28 or newer; the platform most tests run on |
| Alpine and other musl systems (x86-64 and ARM), `panda` in a browser | works; the releases are tried on Alpine, the tests run on x86-64 (those of power mode that need a Jupyter server do not) |
| macOS 15 or later (Apple silicon and Intel), `panda` in a browser | works |
| Windows (x86-64 and ARM), `panda` in a browser | works; its Rust tests run on each change, no browser test does |
| Android 12 or later, the application | built and opened in an emulator on GitHub, not tried on a phone; an APK signed for debugging, from a run's artifact or built from source |

The page is tested in WebKit, Chromium and Firefox.

## What works

| Part | What it does |
| --- | --- |
| Starting | a copy of the manual to try things on (`panda try`), and a start screen while no note is open |
| Files | a folder as a library, or one file alone; new, rename, move, duplicate and remove, with the links to a note kept right; a trash, never an unlink; shown in Finder, File Explorer or the file manager, and their paths copied |
| Safety | atomic saves; typing on the disk before it is acknowledged; `panda open` answers only under a secret path, new at each run; a change made by another program followed or merged; every version kept in a history, restored from the page, and exported to Git |
| Editing | the text styled by the reader that makes the preview; markup hidden and formulas, images, task boxes drawn in place; several cursors; images pasted or dropped; HTML pasted as Markdown; spelling, with the system's checker; keys that can be changed |
| Preview | pandoc's HTML, with formulas and coloured code, scrolled with the text; figures, tables, equations and theorems numbered and referred to, in a note that asks for it; no document's code runs in it |
| Tables | grid and pipe tables in the text and in a table editor; CSV and TSV files in the same grid, which draws only the rows in view of a large table; blocks of cells copied from and pasted from a spreadsheet |
| Formatting | a whole document or library in pandablack's style, when asked for |
| Notebooks | a Jupyter notebook as Jupytext's Markdown, with its outputs; cells run on a Jupyter server that you name, in a library that you trust, one, all, or those above or below |
| Outlines | TaskPaper files, with an outliner's keys, `@done` and TaskPaper 3's queries |
| Finding | files by name, words in every note, the headings of the note |
| Git | what changed, Commit…, a note's changes discarded, and Sync now over SSH |
| Over SSH | `panda open ssh://HOST/PATH`: a folder of another computer in the browser here, through your own `ssh`, jump hosts and codes to type included; new, from a terminal only, both computers Linux in the tests |
| Site view | a note as [para](https://github.com/ickc/parasite) builds its page, with the whole site behind it: lists, tags, search; in the desktop applications and in the releases of `panda` |

## What does not

- **No collaboration.** Two pages of one server share a document; two people on two machines meet through Git or a synced folder, and what cannot be merged is kept beside.
- **Git is small on purpose**: no branches, no staging, no history rewritten, no address over HTTPS.
- **Limits.** A file over 16 MB (a notebook, 64 MB) is not opened, a note too large to colour is shown plain, and a CSV file of more than 2,000,000 rows or 100,000 columns opens as text.
- **Settings are files**, `settings.json` and `keymap.json`: the page's Panda menu has the text's size and light or dark, the rest is typed.
- **The trash is not emptied by Panda.**
- **The App Store's build runs no program**: no filter that is a program, and no `git` or `ssh` of the system's.
  Its first Site view needs the network: pandoc is downloaded then, once.
- **The Site view** is not on iOS or Android.
- **Android** has one library, its own folder, which uninstalling removes; no power mode.

## Checks

`scripts/ci-local` runs them all: format and lints, the citations of DESIGN.md, the Rust and interface tests, the licences, and the end-to-end tests in the three engines.
GitHub runs the Rust tests on Linux (x86-64 and ARM, and musl on x86-64), macOS (Apple silicon and Intel) and Windows (x86-64 and ARM), and the lints (`.github/workflows/ci.yml`). It opens the iOS application once in a simulator when its code changes (`ios.yml`), and the Android application in an emulator (`android.yml`).
