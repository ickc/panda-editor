---
title: In a web browser
---

Beside the application there is a program called `panda`, for Linux, Windows and a Mac, that shows a folder in your web browser.
Take it for a computer without a screen of its own, to read your notes from your other devices, or where the application does not run.
On Windows, type its commands in Windows Terminal, as `.\panda` in the folder you extracted (or as `panda` anywhere, once that folder is in your `Path`).
Everything stays on your computer: only programs on it can reach the page.

## Open a folder

`panda open FOLDER` prints an address to open in your browser, and runs until you press Ctrl-C.
The address holds a secret, new each time, so other programs and accounts on your computer cannot reach your notes without it: open the whole address, and do not pass it on.
`panda open NOTE.md` opens that note, in the library it belongs to, or in its own folder.
`panda try` makes a copy of this manual, in a folder called `Panda manual`, for you to change as you like.

The first time a folder is opened, Panda makes `.panda` in it.
If the folder is a git repository, commit the `library.toml` in there: it holds the library's name to Panda, by which its history is found again.

## Leave it running

`panda serve FOLDER` is the same at an address that stays, <http://127.0.0.1:7263/>.
`--port N` takes another port.

## From your other devices

With [Tailscale](https://tailscale.com), `panda open --tailnet 443 FOLDER` also shows the folder at `https://MACHINE.TAILNET/`, to your own login on your own devices only.
It is taken back when Panda stops.

## A folder on another computer, over SSH

If you can reach a computer with `ssh`, you can open a folder there and edit it in the browser here:

```sh
panda open ssh://HOST/~/notes
```

`HOST` is what you would type after `ssh`, with `USER@` before it or `:PORT` after it if needed; `/~/` is your home folder there, and `ssh://HOST/srv/notes` is `/srv/notes`.
If Panda is not installed there, it is fetched from its releases the first time (about 110 MB, into `~/.local/share/panda-remote`), and the terminal says so.
To have it never do that, put `"remote": { "install": false }` in [your settings](settings.md), or add `--remote-install false`.
Your own `ssh` makes the connection, so your keys and your `~/.ssh/config` work as they do in a terminal, and it asks in the terminal for a password or a code.

The applications for Windows, Linux and the Mac have the same in **File > Open Remote…**, and ask for the password or the code in a window.
The folders you opened there are in the list of libraries and in **File > Open Recent**.

On an iPhone or an iPad it is **Open a folder on another computer…** in the list of libraries.
There, and in the Mac's application from the App Store, Panda connects by itself, as Apple lets it start no `ssh`.
So your `~/.ssh/config` is not used: write the computer as `USER@HOST`, and the one to go through first, if any, under **Go through**.
It asks for your password or code, unless you add Panda's own key there: the window shows the line to put in `~/.ssh/authorized_keys`.
With the key, a connection lost while the phone was asleep comes back without asking.

The notes and their history stay on the other computer.
Your settings and keys are the ones of the computer you sit at.
When the connection is lost, what you type stays in the page, and is saved once Panda has connected again.
Where a password or a code is needed for that, Panda waits for you to press Enter in the terminal, or Connect again in its window.

- **Through another computer first**: a `ProxyJump` in your `~/.ssh/config` just works, or add `--jump USER@GATE`.
- **Panda installed in a place of its own there**: say where, as in `--remote-panda /opt/panda/panda`.
- **"Too different to talk"**: one of the two Pandas is older.
  Where Panda fetched it itself, remove `~/.local/share/panda-remote` there, and it is fetched again.
- **A key for this alone**: in `~/.ssh/authorized_keys` on the other computer, put `restrict,command="panda connect"` before the key, with the whole path of `panda`.
  That key then starts Panda and nothing else.
  Guard it all the same: with Panda it can read and change any folder of your account there.

## Where Panda keeps things

The history of your notes is in `~/.local/share/panda` on Linux, `%LOCALAPPDATA%\panda` on Windows and `~/Library/Application Support/panda` on a Mac, never in your folder.
`--data FOLDER` keeps it somewhere else.
Your settings are in [a file of their own](settings.md).

## The history as a git repository

`panda export-git` writes every version Panda kept of every file, oldest first, for git to read:

```sh
git init history
panda export-git FOLDER | git -C history -c core.ignorecase=false fast-import
git -C history checkout main
```

Each version is one commit, with the time it was saved.
It only reads your library, which can stay open meanwhile.
On Windows, type these in a Command Prompt: PowerShell changes what goes through `|`.

`panda --help` lists every option.
