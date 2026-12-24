# Panda

Panda is an editor for Markdown whose preview is what
[pandoc](https://pandoc.org) makes of it. It works on a folder of ordinary
files: notes, and the tables, notebooks and outlines beside them.

![Panda: the files, the editor, and the preview beside it.](manual/pictures/panda.png)

- **What you see is what pandoc reads.** Tables with captions, footnotes,
  attributes, formulas: the editor's colours, the preview and the commands all
  come from one reader of pandoc's Markdown, so a heading in the editor is a
  heading in the document you make.
- **Your files stay yours.** Panda writes only what you change, byte for byte,
  as you type it. It keeps every earlier version in a database of its own,
  outside the folder, and follows what other programs change.
- **More than notes.** Tables edited as in a spreadsheet, in a note or in a CSV
  file; Jupyter notebooks as text with their results; TaskPaper outlines; code.
- **A folder from somebody else is safe to open.** Nothing in it runs until
  you say that you trust it.
- **Git when you want it**: what changed, Commit… and Sync now.
- **A web site from the same notes.** In a [para](https://github.com/ickc/parasite)
  site, see the note you are writing as its page.

**It is an alpha.** It is tested in three browser engines but has had few
users: keep a copy of what you cannot lose. [STATUS.md](STATUS.md) says what
works, and on which platforms.

## Try it

| | |
| --- | --- |
| **Mac** with Apple silicon | [Panda.app](https://github.com/ickc/panda-editor/releases/download/continuous/Panda-macos-arm64.zip) |
| **Mac** with an Intel processor | [Panda.app](https://github.com/ickc/panda-editor/releases/download/continuous/Panda-macos-x86_64.zip) |
| **Linux** (x86-64) | [panda-linux-x86_64.tar.gz](https://github.com/ickc/panda-editor/releases/download/continuous/panda-linux-x86_64.tar.gz) |
| **Linux** (ARM) | [panda-linux-aarch64.tar.gz](https://github.com/ickc/panda-editor/releases/download/continuous/panda-linux-aarch64.tar.gz) |
| **Alpine** and other musl systems (x86-64) | [panda-linux-x86_64-musl.tar.gz](https://github.com/ickc/panda-editor/releases/download/continuous/panda-linux-x86_64-musl.tar.gz) |
| **Alpine** and other musl systems (ARM) | [panda-linux-aarch64-musl.tar.gz](https://github.com/ickc/panda-editor/releases/download/continuous/panda-linux-aarch64-musl.tar.gz) |
| **Windows** 10 or 11 (Intel or AMD) | [panda-windows-x86_64.zip](https://github.com/ickc/panda-editor/releases/download/continuous/panda-windows-x86_64.zip) |
| **Mac, in a browser** (Apple silicon) | [panda-macos-arm64.tar.gz](https://github.com/ickc/panda-editor/releases/download/continuous/panda-macos-arm64.tar.gz) |
| **Mac, in a browser** (Intel) | [panda-macos-x86_64.tar.gz](https://github.com/ickc/panda-editor/releases/download/continuous/panda-macos-x86_64.tar.gz) |

Which Mac you have is in Apple menu > About This Mac: "Chip: Apple …"
is Apple silicon, "Processor: … Intel …" is Intel. Panda needs macOS 15 or
later.

**The Mac application** is not signed by Apple's programme yet, so macOS
stops it the first time: open it once, then choose "Open Anyway" in System
Settings > Privacy & Security. Help > Try Panda on a Copy then opens a copy
of the manual to play with.

**On Linux**, Panda is a program that shows a folder in your web browser. This
fetches it and opens the same copy of the manual, on a tour:

```sh
curl -fsSL https://github.com/ickc/panda-editor/releases/download/continuous/panda-linux-x86_64.tar.gz | tar -xz
panda-linux-x86_64/panda try
```

and `panda open path/to/folder` opens a folder of yours. It needs glibc 2.28
or newer: RHEL 8 and its kin, Debian 10, Ubuntu 20.04 or later. OpenSSL is
built in; which certificates are trusted is still the system's to say (its
`ca-certificates` package, which a container may lack).

The `-musl` builds are for Alpine Linux and other systems whose C library is
musl, and run nowhere else; they need two of the system's libraries
(`apk add gmp libstdc++`). Everywhere else take the ones above.

**On Windows** it is the same program. Extract the `.zip` (right-click it,
Extract All), open the folder `panda-windows-x86_64` in it, right-click there
and choose Open in Terminal, then:

```powershell
.\panda try
.\panda open C:\path\to\folder
```

Each prints an address to open in your browser. The program is not signed, so
Windows may say that it protected your PC: More info, then Run anyway.

These are the newest builds, made by GitHub from each change
([all of them, with checksums](https://github.com/ickc/panda-editor/releases/tag/continuous)).
The iPhone and iPad application is built from source for now, and the Android
one too, or taken from a run of GitHub's (BUILDING.md).

## Read more

- [The manual](https://ickc.github.io/panda-editor/): how to use it, and what
  is different if you come from VS Code or another Markdown editor.
- [BUILDING.md](BUILDING.md): building it, the repository and its tests.
- [DESIGN.md](DESIGN.md): how it is made, and why.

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
