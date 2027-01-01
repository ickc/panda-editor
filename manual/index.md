---
title: Start here
---

Panda is a place to write notes in Markdown and read them as they will look.
You type in the editor, and the preview beside it shows the note as pandoc renders it.
Everything you type is saved as you type it: there is no Save to forget.
Panda also keeps the earlier versions of every note, so you can go back to one even after the note was closed.

In the application on a computer, Help > Panda Help opens this manual in Panda itself, as a library of its own: you can read it, search it and copy from it, but not change it.

**To learn by doing**, open a copy of it that is yours to change: Help > Try Panda on a Copy, or `panda try` in a terminal.
It opens on [a tour](tour.md), a page with one of everything.

## A library is a folder you open

Your notes are ordinary files in a folder on your disk.
When you open a folder in Panda, it becomes a **library**: Panda lists its notes, searches them and keeps their history.
The files stay where they are and as they are, so other programs can read and change them too, and Panda follows their changes.

To open a folder:

- in the application on a computer, choose File > Open Folder… (Shift-Cmd-O on a Mac, Ctrl-Shift-O elsewhere), or a folder in File > Open Recent;
- on an iPhone or an iPad, tap the library's name at the top of the files and choose "Open a folder…";
- from a terminal on a Mac, run `panda .` for the folder you are in, or `panda FOLDER` (choose Panda > Install Command Line Tool… once: it gives the line that puts `panda` in `~/.local/bin`);
- [in a web browser](panda-command.md), run `panda open FOLDER` in a terminal, then open the address it prints.

Panda adds one hidden folder to a library, `.panda`, for the library's own settings and for the notes you remove, which go to a trash there.
Their history is kept in Panda's own folder, never in yours.

In the applications you can have several libraries open.
The library's name at the top of the files, or Ctrl-R, lists them, so you can go from one to another.

## Drafts

In the application on a computer, File > New Note (Cmd-N on a Mac, Ctrl-N elsewhere) starts a note at once, with no folder to choose.
Such a note is a **draft**.
Drafts live in Panda's own folder, in a library of their own called Drafts, and are saved as you type, like any note.

When a draft should live somewhere else, choose File > Save (Cmd-S, or Ctrl-S): Panda asks where, and moves the draft there.
A draft you leave empty goes away by itself.
File > Show Drafts in Finder (in File Explorer on Windows, in File Manager on Linux) shows their folder.

## Restricted until you trust it

Every library opens **restricted**, and nothing asks you about it when it opens.
A small shield beside the note's name, at the top, says so.

While a library is restricted, Panda runs none of its code: a notebook's cells cannot be run.
Everything else works as usual: reading, writing, the history, search, pictures.

If you trust where the library's files came from, click the shield and choose "Trust this library".
Panda remembers your choice on this device, for that folder only: a copy of the folder, or the folder moved somewhere else, is restricted again.
"Restrict this library", in the command list, takes your trust back.
Drafts are a library like any other: restricted until you trust them.

On a phone the shield is not shown; Panda's menu begins with "Restricted library: trust it…" instead.

## A library in git

When a library is a git repository, or a folder inside one, Panda shows what git knows, as VS Code does:

- **The branch** is at the top, beside the note's name, with git's branch icon: `main`, then `main*` once something changed since the last commit.
  While another program is in the middle of a rebase or a merge it says so (`main (Rebasing)`), and with no branch checked out it shows the commit (`0a1b2c3d (detached)`).
  Point at it for the rest: how many files changed.
- **The files** that changed are coloured, with a letter at the end of the row: **M** changed since the last commit, **U** new (not in git yet), **A** added but not committed, **!** in conflict.
  A folder that holds one is coloured too, with a dot.
  What `.gitignore` leaves out is greyed.

- **Beside the text**, a green bar marks lines added since the last commit, a blue bar lines changed, and a small red wedge where lines were removed. The marks follow your typing.
- **History** (in the right sidebar) lists the note's commits among its saved versions, newest first, each with git's commit icon, its message and its author.
  Choose one to see what that commit changed in the note: lines removed with −, lines added with +.
  "More commits…" shows older ones.
  A note larger than 16 MB in a commit (more than Panda opens) shows no marks beside the text, and its changes in that commit are not shown.

### Committing

**Commit…** opens from the branch at the top (click it), from the git line of Panda's menu on a phone, or from the command list ("Git: commit…").
It lists the files that changed, each with its letter (**D**: removed), and has a box for the message and one button.
With nothing ticked, Commit takes every change; tick some to commit only those.
A link is listed with its box off: Panda commits no links, so "every change" leaves it out, and Commit… says so.
Ctrl-Enter (Cmd-Enter on a Mac) commits from the message box.
What you typed is committed even if it was not saved yet.
The commit is by your `user.name` and `user.email`, as git knows them, and Commit… says so under the list.
Where git has none, the name and address in Panda's settings file are used instead (`"git"`: see [Settings](settings.md)), and Commit… says they are from Panda's settings; with neither, it says how to set them, and Panda makes none up.
The Mac and iOS applications cannot read git's global configuration (`~/.gitconfig`): there, put them in Panda's settings, or in the repository's own configuration with `git config user.name "Your Name"` and `git config user.email you@example.com` in its folder.

**Discarding a note's changes** puts back its text from the last commit: the arrow at the end of its row in Commit…, or "Git: discard this note's changes…" in the command list for the open note.
Panda asks first.
What the note held is kept in its History, where Restore brings it back; a new note (not in git yet) goes to the library's trash, and "Removed, renamed…" lists it.
The arrow is off for a file Panda does not open (an image, a file of data); for a file git would change on its way out (Git LFS, line endings) Panda says so instead of discarding. Use `git restore` for those.

Panda does not commit when it cannot do it safely, and says why: no branch checked out, another git at work or in the middle of a merge or a rebase, a repository that signs its commits, a file that git would change on its way in (Git LFS, line endings), more than 8 GB of files at once.
Branches, stash and the rest are not in Panda: use git as you do, and Panda follows within a second.

In the applications Panda may commit.
`panda serve` and `panda open` commit only when started with `--git`: without it they show the repository and change nothing in it, and Commit… is not offered.

### Sync now

`panda serve` and `panda open` started with `--git` also sync: beside the branch at the top is a sync button, as in VS Code.
Click it, or choose "Git: sync now" in the command list, and Panda fetches the branch's upstream, brings in what came, and sends this branch's commits; it does not commit what you have not committed.
Beside it are the counts (`1↓ 2↑`: commits to bring in, commits to send) and the last state: "Synced 14:02", "2 changes not sent", "Offline", or "git.example.org does not answer since 14:02". Its tooltip has the rest, ssh's own words after a failure.
The application on a computer syncs too, with an SSH of its own and a key of its own (below); the iPhone and iPad application does not sync yet.

`panda serve` and `panda open` sync through your computer's `ssh`, as `git pull` and `git push` do from a terminal, with your `~/.ssh/config` and your ssh agent; it never asks for a passphrase and never reads or keeps a key.
A key whose passphrase is not in your agent, or a host ssh does not know yet, fails at once with ssh's words: add the key to the agent (`ssh-add`), or connect once with `ssh HOST` in a terminal, then sync again.
The upstream must be an ssh address (`git@github.com:you/notes.git` or `ssh://host/path`), the library must be the repository's top folder, and the branch must have an upstream (`git push -u origin main` once).
Panda leaves to git a repository whose configuration changes what runs or where (`core.sshCommand`, a `pushurl`, an `insteadOf` for that address, several addresses for the remote, a `pushRemote` or `pushDefault` naming another remote), and says so.

What came is brought in as `git pull` does, with a merge commit when both sides have commits.
Changes on different lines of a note are merged.
When the same lines changed on both sides, or the file is not text, what came keeps the name and your text is saved beside it as `NAME (conflict, DEVICE, DATE).md`, with a notice that stays until you dismiss it; its Compare button shows the two side by side, the lines that differ marked.
A note removed on one side and changed on the other is kept, changed, and the notice says so.
Panda never writes conflict markers into a note.
When something comes for a note you changed and have not committed, Panda syncs nothing and names the note: commit it first.
If you type in a note while a sync writes it, your text and what came go through the same rule: merged when they touch different lines (the note then shows as changed, not committed), or kept beside it as a conflict copy.
Open notes take what came, your typing kept; what they held is in their History.
A note git would change on its way out of a commit (Git LFS, line endings made CRLF), by your repository's attributes or by those that come with the sync, is left to git.

A sync never pushes by force, sends only this branch, and never rewrites a commit already sent or made outside Panda.
While it syncs, click the sync button again, or choose "Git: stop syncing", to stop it: nothing of what came is believed, or, if it was already writing what came, the next Sync now finishes it.
If it is stopped half way (Panda killed, the computer off), the top says "Sync not finished", and the next Sync now finishes it.
Panda keeps its record of a sync under way in its own data folder, never in the library; when that folder cannot be used, Panda does not sync, and says so.
A host that sends nothing for 30 seconds, or sends too slowly, or more than 2 GB at once, is ended, and Panda says so: sync such a library with git.
Panda believes what came only when every file of the new commits is there: a host that leaves one out is refused, and nothing moves.

### Panda's SSH key (the application on a computer)

The application does not start your computer's `ssh`: it connects by itself, with **one key of its own** for all your libraries, an Ed25519 key, made the first time you sync or look at it.
It is kept in a file of Panda's own data folder, readable by you only, and "Git: Panda's SSH key…" says where.
On a Mac, a later build that is signed for iCloud Keychain will make a key of its own there, to be added again.
Panda never shows its private half, never writes it into a library, and never reads your `~/.ssh`, your agent or your `~/.ssh/config` (so a name from `~/.ssh/config` is not known to it: use the host's own name in the address).

To see it, choose "Git: Panda's SSH key…" in the command list. There is:

- **the public half**, with a copy button beside it;
- **Add on GitHub**, which opens GitHub's page of your SSH keys: choose "New SSH key" there and paste;
- **the line for a computer of your own**, to add to `~/.ssh/authorized_keys` of your account there: `restrict,command="git-shell -c \"$SSH_ORIGINAL_COMMAND\"" ssh-ed25519 … Panda`. With it, Panda's key may run git's commands for your repositories and nothing else: no shell, no forwarding.
- **the hosts Panda knows**, each with its key's fingerprint, and a button to forget one.

**A host Panda has not connected to before** is asked about after you press Sync now: "First connection to HOST", with its key's fingerprint.
Trust it only if it is the fingerprint the host's owner publishes (GitHub's are on its page "GitHub's SSH key fingerprints"; on a computer of your own, `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub` there shows it).
Cancel is the default, so Return or Esc trusts nothing; "Trust and Sync" keeps the key in Panda's own data folder and syncs.
GitHub's keys are built in: syncing with GitHub asks nothing.

**A host whose key changed** is refused, with both fingerprints, and nothing is sent: someone may be between you and it.
There is no button to accept it there. Ask the host's owner which key is its own; if they did replace it, forget the host in "Git: Panda's SSH key…", then sync again and check the fingerprint you are asked about.
If GitHub ever replaces its keys, Panda refuses the new ones until you update Panda, and says so.

Panda's SSH asks only for today's ways of securing a connection; a host that offers only older ones is refused, and Panda names what it offered.
A host that refuses Panda's key is named, with the user Panda signed in as (the one in the address, else your account's name on this computer): add the key there, then sync again.

If a repository cannot be read to its end (a file in it that never ends, or one libgit2 cannot read), the top says "Git not answering": Panda goes on without git for that library, and tries again only when you quit Panda and open it again.
When more files changed than Panda marks (100,000), none is marked, and the branch's tooltip says so.

Panda reads git only in a library you trust: a restricted library shows "Git not read" instead, and trusting it shows the branch.
Panda never runs anything a repository names (hooks, filters, other programs), and writes to `.git` only when you commit or sync.
A repository that belongs to another user of the computer is not read, as git itself refuses it; the words at the top say how to allow it.
Nor is a library whose `.git` points to, or shares, the git folder of a repository elsewhere that does not point back to it (a linked worktree or a submodule does), or whose git folder has a link where a commit writes: Panda shows no git there.
On an iPhone or iPad, a library in iCloud Drive is left alone, and Panda says why.

## Where things are

![Panda in a wide window: the files, the editor and the preview.](pictures/panda.png)

On a wide window there are four parts, from left to right:

- **The files**, on the left: the library's name, a filter with "New note" and "⋯" beside it, then the folders and notes; "⋯" has the rest (a new folder, rename, move, duplicate, remove, and what was removed).
  A right click on a note or a folder gives the same choices.
  In the desktop application they include Reveal in Finder (Reveal in File Explorer on Windows, Open Containing Folder on Linux), which shows the note or the folder where it is on your computer, and Copy Path.
  Copy Relative Path, in a browser too, copies its path in the library.
  The Files button at the top shows or hides this side.
- **The editor**: the note as you write it.
  Headings are larger and words in bold are bold, and the Markdown marks around them hide when the cursor is elsewhere.
- **The preview**: the note as it reads.
  The eye button at the top, or Shift-Cmd-V (Ctrl-Shift-V elsewhere), shows or hides it.
- **The right sidebar**: Contents, the note's headings (click one to go there), or History, the note's earlier versions, each of which you can restore.
  The button at the top right, or Option-Cmd-B (Ctrl-Alt-B elsewhere), opens and closes it.

At the top of the editor is the note's name: click it to open another note by its name.
The Panda mark at the top left opens Panda's menu: the preview, the sidebar's panels, a few switches, and the settings (the text's size, light or dark).
When two or more notes are open, their tabs show in a row above the editor.

On a phone you see one part at a time.
Write and Read switch between the editor and the preview, and the files and the right sidebar slide in from the sides.

![Reading a note on a phone.](pictures/phone.png){width=45%}

## Every command in one list

Shift-Cmd-P on a Mac (Ctrl-Shift-P or F1 elsewhere) opens the **command list**.
Type a few words of what you want, then press Enter to do it.
Each command's keys are shown beside it, so the list is also the way to learn them.
Panda's menu has it too ("Every command…"), and so does Help in the application on a computer (on a Mac its search field finds any item of the menus).

## Where to go next

- [The words](words.md): what Panda calls things.
- [Keys and menus](keys.md): every command and its keys.
- Coming from [VS Code or Zed](from-vs-code.md), from [a Markdown editor](from-markdown-editors.md), or from [any Mac application](from-mac.md).
- [Numbers and references](references.md): figures, tables and equations numbered, and referred to by name.
- [Other files in a note](including.md): a program's source, a part of a text or a CSV table, shown where the note names it.
- [Plugins](plugins.md): more ways of writing, one library at a time.
- [Settings](settings.md): fonts, sizes, light and dark.
- [On Windows and Linux](windows-and-linux.md): the application there, and where it keeps things.
- [In a web browser](panda-command.md): the `panda` program, for Linux, Windows and a Mac.
