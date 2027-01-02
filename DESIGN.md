# Design

Panda is a Markdown editor on pandoc's own reading of Markdown ([pandadown](https://github.com/ickc/pandadown)), for every platform.
This file says how it is made and why: the decisions, the architecture, what is stored and where, the rules that keep a person's text and machine safe, and each large part in short.
What works today, and where, is in [STATUS.md](STATUS.md).
Comments and tests cite this file by the names of its sections and the numbers of its rules, so neither is changed lightly (`scripts/check-citations` finds a citation whose section is gone).

A **library** is a folder opened in Panda.
Early versions called it a vault; what is left of that name is in "Calling it a library".

# Foundations

## Decisions

1. **Tauri 2 and CodeMirror 6.**
   Tauri is a shell only: the interface is a plain web application that reaches the core through one interface of ours and never calls Tauri itself, and the core is plain Rust that knows nothing of Tauri.
   That makes the browser, the server and the tests cheap, and the shell replaceable.
2. **The source is the truth; the tree is beside it.**
   A file is exactly what was typed.
   pandoc's tree, from pandadown, drives the preview, the styling and the structural commands, and is never written back whole except by Format Document, when asked for.
3. **Files are the documents; a database beside them.**
   A library is a folder of files.
   An SQLite database holds the history of every save and the journal; losing it costs history, not documents.
   **The database never lives in the library**: a synced folder would corrupt or overwrite a live database.
   It is in the application's data folder on each device, tied to the library by an identifier in a small settings file that travels with the library.
   So a library can be in iCloud Drive, Dropbox or Syncthing, and history is each device's own.
4. **The server came first.**
   `panda serve FOLDER` is the native core in a browser: it can be driven with no display, so everything can be tested.
5. **The first shells are macOS and iOS.**
   Both are WebKit, so WebKit is the first engine for tests and budgets.
6. **One parser.**
   pandadown styles the source too, through its source map: there is no second Markdown grammar in the editor, and a heading in the editor is a heading in the preview.
7. **The preview runs no document's code**: a sandboxed frame without scripts, a content security policy, no remote loads.
   A notebook's output whose scripts run does so in a frame of its own, over the preview, at the person's act ("Live outputs").
8. **Taken from others, not written here**: the editing component (CodeMirror), the shell (Tauri), formulas (MathJax), code colouring (CodeMirror's grammars), other formats and citations (pandoc), spell checking (the system's).
   Formulas are MathJax rather than KaTeX because KaTeX refused far more of a large sample of notes with formulas (`\eqref`, `\label`, the physics package); siunitx's everyday commands, which MathJax lacks, are a small part of ours (`ui/src/siunitx.ts`) that hands TeX back to MathJax's parser, so it is limited and filtered as any TeX.
   MathJax and the font in use are chunks loaded when a document first has a formula, and asked for again when that request fails (`ui/src/mathload.ts`).
9. **Licence: GPL-2.0-or-later**, the same as pandoc's.
   The copyright holder may license the code separately where the GPL cannot go (an app store), so every dependency, Rust or JavaScript, must be **permissive**: MIT, Apache-2.0, BSD, ISC, Zlib, Unicode, MPL-2.0, CC0-1.0, BSL-1.0, and in the page Unlicense.
   `cargo deny` (`deny.toml`) checks the Rust, `scripts/check-js-licences.mjs` the JavaScript the build puts in the page (`ui/dist/shipped.json`), and the build writes their texts to `third-party-licences.txt`.
   The exceptions, each by name:
   - the project's own sibling crates (pandadown, pandablack, parasite, libpandoc-rs), under the GPL as this is;
   - the glyphs of the formulas' fonts, under the SIL Open Font License 1.1 or the GUST Font License, which let a font ship in a program of any licence (`ui/math-font-licences.json`);
   - **libgit2**, GPL-2.0 with an exception that lets it be linked into any program; no file of it is changed.
     One part it always compiles, LibXDiff, is LGPL-2.1-or-later: accepted, since the public source lets anyone change it and link again, and its notice ships.
     `crates/panda-core/libgit2-compiled.json` lists every part compiled, with its licence, and `scripts/check-libgit2.mjs` fails when a version, a feature or a bundled folder is not the list's.

   A prebuilt bundle declares nothing of what it holds, so plotly.js's parts are listed one by one in `ui/plotly-bundled.json` (`scripts/plotly-bundled.mjs`, run again at each upgrade).
   No GPL source is read to write our own code.
10. **Names:** the product is Panda, the parser pandadown, this repository `panda-editor`, the command `panda`.
11. **The server is for development and one person, not a product.**
    It has no accounts and no page that browses the server's folders, and nothing is built that only a hosted edition would need.
    A hosted edition would first need several people editing at once, and authentication, properly engineered.

Rules of thumb behind the rest: good use with fewer features, so in doubt a feature is not built; where VS Code, Zed, Safari or macOS has a convention it is copied, not invented; a limit is put where use really degrades, measured in the three engines, and is said in words when it is met; all else equal, the safer construct.

## Architecture

```
engine     pandadown (Markdown to HTML, spans), panir (the tree), pandablack (the formatter), panclude and csv-table (files and CSV in a note)   sibling folders
core       crates/panda-core      library, documents, history, rendering, git: plain synchronous Rust
carrier    crates/panda-server    HTTP and WebSocket over the core (`panda serve`, `panda open`)
shells     crates/panda-app (macOS, Windows, Linux), crates/panda-ios (iOS, Android)   Tauri around the carrier, on the loopback address
interface  ui/                    TypeScript and CodeMirror 6; speaks only protocol 0
```

- **`panda-core`** is synchronous Rust with `#![forbid(unsafe_code)]` and owns every rule about files and text.
  `library.rs` paths, listing and rule 7; `document.rs`, `changes.rs`, `encoding.rs` a document, its change sets, its bytes; `save.rs` and `merge.rs` rules 2 and 6; `history.rs` all of the SQL; `files.rs` and `names.rs` making, renaming, moving, removing; `links.rs` links through a rename; `render.rs`, `style.rs`, `table.rs`, `csv.rs`, `format.rs`; `notebook/` a notebook as text, `shown.rs` its outputs; `settings.rs` the library's settings and the data folder, `user.rs`, `keymap.rs`, `memory.rs`, `trust.rs`; `git/`; `coordinated.rs`; `protocol.rs` the messages' types.
  It uses panir as pandadown exports it, so there is one panir.
- **`panda-gitmem`** is libgit2's bounded allocator and **`panda-keychain`** the Apple Keychain: the `unsafe` they need is kept out of the core.
- **`panda-server`** holds the open documents (`docs.rs`: the journal before each answer, the saves, changes from outside), a connection (`ws.rs`), the watcher (`watch.rs`), the interface's files (`ui.rs`), the kernel client (`kernel/`), git's thread (`git.rs`), the Site view (`site.rs`, `site/`), and what a shell around it provides (`host.rs`, `shell.rs`).
- **`panda-app`** and **`panda-ios`** are workspaces of their own, so that the server's build needs neither Tauri nor an Apple machine.
- **`ui/`** is built by Vite and uses no framework: the chrome is a tree, a few lists, dialogs and a status line, each a small module of plain DOM code.
  `main.ts` wires; `connection.ts`, `protocol.ts`, `collab.ts` the core; `editor.ts` a CodeMirror session; `preview.ts` the frame; `commands.ts`, `keymap.ts` and `keys.ts` the commands and keys; each file says at its top what it is for.

**Cargo features of `panda-server`.**
`jupyter`: power mode.
`plugins`: a library's plugins, fetched from their channel.
Without both the build has no network client.
`own-ssh`: Panda's own SSH, for the applications.
`site`: the Site view with libpandoc linked by a worker; `site-store`: the Site view without a native pandoc.

The address of a page is `#path` (each segment encoded), with `#fragment` after it for a place in the file.

# What is stored, and where

| What | Where | If lost |
|---|---|---|
| the documents | the library | they are the truth |
| the library's settings: identifier, reading format | `.panda/library.toml` in the library | a new identifier: the history is not found |
| removed notes | `.panda/trash/` in the library | the history still has their texts |
| history and journal | `DATA/ID/history.sqlite` | history only |
| what the page remembers | the data folder | conveniences only |
| the libraries trusted | `trusted.json` in the data folder | everything is restricted again |
| the library's plugins | `.panda/pixi.toml`, `.panda/pixi.lock` in the library | to be added again |
| the plugins allowed, and their packages | `plugins.json`, `plugins/` in the data folder | to be allowed, and fetched, again |
| the person's settings and keys | `settings.json`, `keymap.json` in the configuration folder | defaults |
| Panda's SSH key | the Keychain, or a private file of the data folder | a new key, to add to the servers again |

**The rules for changing any of it.**
A Panda already installed cannot be changed, so a new version writes only what an older one ignores or refuses in words, never what it would misread.
An unknown key of `settings.json` or `library.toml` is said or ignored.
A history that an older Panda must not open says so (`oldest_reader`, below).
In `trusted.json` a narrower kind of trust, if there is ever one, is a list of its own and **never a field of a place in `libraries`**: an older Panda would ignore the field and trust the library whole.

## The settings file and the data folder

**The settings file** is `.panda/library.toml`:

- `id`: the library's identifier, 128 random bits in hexadecimal, made once (1 to 64 letters, digits, `-`, `_`: it names a folder);
- `format`: the reading format as pandadown names it, `pfm` by default (`pfm+wikilinks_title_after_pipe` reads `[[Page]]` as a link);
- `format_on_save`: `"on"` or `"off"`, over the person's own ("Formatting").

A format pandadown refuses is said and the library is read as `pfm`.
A file that cannot be read or has no valid `id` is said and left as it is; then, or when the library cannot be written, the identifier comes from the library's path (`path-` and 32 hexadecimal digits of its SHA-256).

**The data folder** is `--data DIR`, by default `$XDG_DATA_HOME/panda` or `~/.local/share/panda` on Linux, `~/Library/Application Support/panda` on macOS, `%LOCALAPPDATA%\panda` on Windows.
The history is `DIR/ID/history.sqlite`, beside a `lock` that one server holds for its life: a second server on the same library and data folder is refused.
A library's folder there (`DIR/ID`) holds its notes' text, so it is made the person's alone (mode 0700), one that was open to others too; the data folder is, when Panda makes it.
**A data folder inside the library, a library inside the data folder, or one folder for both is refused** at start, after links are followed and before anything is made.
A data folder that cannot be used for another reason does not stop the server: history and journal are kept in memory for that run, and the person is told what that costs.

**Two folders with one identifier.**
The identifier is in a file of the library, so a folder made by anyone can carry another library's, and would see its removed notes.
So the database records the library's canonical root (`meta`'s `root`), and `settings::history_folder` decides at start: a database that records this root or none is this library's; one that records another root which is still a library with this identifier belongs to that one, and this folder gets a history of its own, `DIR/ID.HASH`, the person told once; one whose root is gone was moved, and adopts the new root.

## A data folder on a network

A cluster's login computers share one home folder, over NFS, Lustre or the like, and a person who comes back may be given another of them.

- **One server at a time.** The lock beside the history holds between the computers where the file system carries locks (NFS 4).
  Some are mounted with locks that reach no other computer, and nothing tells.
  So on a network's file system (`paths::on_network`) the server also writes a file, `in-use`, every 5 s, and another server is refused while it is younger than 25 s by the file server's own clock (`owner.rs`).
- **No WAL there** (`History::setup`): SQLite says it is not for a network's file system, and it is not.
  Tried on two computers with one NFS home and no locks: one stood still, the other took over, and when the first went on it wrote what it had held back over the other's database, which was damaged.
  With `journal_mode = TRUNCATE` each commit is whole on the server at once, and the same trial leaves the database sound.
- **What it costs**: a key's time to its journal is 6 to 8 ms there for 4 ms with WAL, on a file server of the same machine.
- **After a computer stops dead**, the library opens on another in 30 s, or in two minutes with NFS 4's locks, which the server keeps for a dead computer for 90 s (`HELD_AGAIN`). What was typed and acknowledged is there.
- **A change made from another computer** is not told by the system: it is seen when the note is opened, and merged when it is saved.

## The history database

SQLite (`rusqlite`, SQLite built in), WAL (but see "A data folder on a network"), `synchronous = FULL`, and `fullfsync` on macOS.
All of its SQL is in `history.rs`.

- `texts`: every text kept, by the SHA-256 of its bytes (the file's bytes exactly); up to 256 KB whole, larger ones in pieces.
- `pieces`, `text_pieces`: each piece of a large text once, by its SHA-256, and each large text's list of them in order.
- `versions`: a file's states, numbered across the library in the order recorded, each with its path, its parent, its time in milliseconds and its origin: `opened`, `saved`, `disk` (a change from outside), `merged`, `restored`, `removed`, `renamed`.
  One is added only when the bytes differ from the file's newest, and always after a removal or a rename.
  A file's history is the chain of parents from its path's newest version, across its names.
- `documents`, `updates`: the journal of integrity rule 3: for each document the version its replay starts from, what the file held before that base was saved, and CodeMirror's change sets after it.
  For a notebook, `file` is also the notebook's bytes its text was made from.
  A document keeps between 1000 and 2000 updates, and always every one since its last save.
- `renames`, `renamed_links`: each rename that changed links, for its undo.
- `meta`: `instance` (protocol 0), `root` (above), `oldest_reader`.

The schema's version is `PRAGMA user_version`, now 4 (1 removals and renames, 2 links changed by a rename, 3 notebooks, 4 pieces).
An older database is brought to the newest in one transaction when a server opens it; `panda export-git` reads any version and changes none.

**A database of a later version is opened as the code's own.**
Installed Pandas do so, hence the rule above: a new version adds only what an older Panda ignores or fails to read in words.
A Panda that cannot keep to that writes `oldest_reader` in `meta`, the lowest schema version a Panda must know; one that knows less refuses the database, changes nothing in it, does not set it aside, keeps that run's history in memory and says to update.

**Large texts in pieces.**
A notebook with images is tens of megabytes and a save changes one cell, so keeping whole texts would grow the database by the file at every save.
A text over 256 KB (`WHOLE_MAX`) is cut by its content with a gear hash (`history/pieces.rs`): a piece ends where the hash's top 16 bits are zero, never before 16 KiB, always at 256 KiB.
**The constants are fixed for good**, never per database, so the same bytes are cut the same way everywhere.
100 saves of a 20 MB notebook added 15 MB rather than 2 GB; the worst a hostile file can do is about a quarter more than whole.
In `texts` a text in pieces has its length, an integer, in place of its bytes: foreign keys stay true, and an older Panda gets an error, never a wrong text.
`history::text` is the one reader (the list without a gap, the length, and the whole's SHA-256 checked) and `history::keep` the one writer, in the transaction of the version that needs the text.

**When the database is corrupt or missing, the files are the truth.**
A file that is no database or fails the quick check is renamed (`history.sqlite.unreadable-TIME`, never deleted) and a new one begun; the person is told.
One that fails during a run is replaced by one in memory for the rest of it, and editing and saving go on.
Nothing is ever deleted from `texts` and `versions`: there is no retention rule yet.

## Exporting the history to Git

`panda export-git FOLDER [--data DIR] [-o FILE] [--author "Name <address>"]` writes the whole history as a `git fast-import` stream: no Git implementation is needed, and any Git reads it.
One commit a version on `refs/heads/main`, in the order of the versions' numbers (never of time: a clock set back would put a child before its parent), its mark the version's number, its one file set inline with its exact bytes, its time the version's in UTC, and a message that says what happened, the version, its parent and its origin.
A removal is `D PATH`, a rename `D OLD` and `M … NEW`.
The stream begins with `feature done` and ends with `done`, so one cut short is refused.
Paths beyond printable ASCII are quoted C-style.
The same history always gives the same bytes.

It writes nothing (`SQLITE_OPEN_READ_ONLY`, `query_only`; no settings file made), takes no lock, and reads one consistent state while a server has the library open.
Not exported: typing not yet saved, removals and renames by another program, files Panda never opened, and versions whose path has a part Git refuses (`.git` in every spelling `core.protectNTFS` and `core.protectHFS` refuse, empty parts, `.`, `..`), whose number is said.

**`-c core.ignorecase=false` for the import.**
`git init` on a file system that ignores case sets `core.ignorecase`, and `git fast-import` then puts a file renamed only by case back under its old name.

# The core's work on files

## Notes and folders: making, renaming, moving, removing

The file system's part is `files.rs` and `names.rs`; the documents' is `docs.rs`; the history's is `history.rs`.

**The trash.**
A removal never unlinks: the item is moved, by one rename of the file system, to `.panda/trash/TIME/` followed by its path (`TIME` in UTC to the millisecond, with ` 2`, ` 3` when shared), so nothing in the trash is ever replaced.
It is in the library so that a removal is a rename on one file system, never a copy; a move across file systems, or a trash that leads out of the library, is refused.
Emptying it is not built.

### The rules for names

For every part of a path that is new, so that a library synced to another system works there.
Refused, with a sentence that says why (`bad-name`):

- an empty name, `.`, `..`, and a name that begins with `.` (no operation acts on or through a hidden name);
- control characters, `/`, `\`, and `< > : " | ? *`;
- a name ending with a space or a full stop;
- Windows' reserved names with any extension in any case (`CON`, `PRN`, `AUX`, `NUL`, `CONIN$`, `CONOUT$`, `COM0`-`COM9`, `LPT0`-`LPT9`, and those with `¹²³`);
- more than 255 bytes of UTF-8;
- a name that differs from a sibling's only by case or Unicode normalization (the item being renamed is not its own sibling).

A new name with no extension that says a kind gets `.md`; an item renamed keeps its kind's extension.

### Duplicate

A file, not a folder, copied beside itself under the first free of `a copy.md`, `a copy 2.md`…, and of `a copy.md` itself `a copy 2.md` on, as VS Code and the Finder name them (`names::copies`).
It is the file as it is on disk, what is typed saved first: every byte, and its permissions (not macOS's tags or other extended attributes, which a save does not keep either).
It is opened as a new note is.

- A name taken in another case or Unicode normalization is taken on every system.
  A file of text that its whole name says is one is `Makefile copy.txt`, so that it stays listed; a name too long for 255 bytes is cut before ` copy`.
- The copy goes to a hidden temporary beside it, then by a rename that replaces nothing (`save::copy_new`): never over a file, never half of one under its name.
  It is streamed, so its size is not capped; in a coordinated library it is read whole, within the cap of what is opened.
- A symbolic link to a file of the library is copied as that file's text, a file of its own; one that leads out is refused.
- The copy's history begins with it (a file over the cap has none yet).
  No link is rewritten: beside the original, relative links lead where they did.
- A notebook's copy has the same cell ids, which are unique within a file only; a note holds no identifier of Panda's.

### What an operation guarantees

- Every open document under the item is settled first, its locks held until the history has recorded the move: a change on disk since the core last saw it refuses the operation (`changed`); typing not yet saved is saved.
- **A rename** keeps each open document open under its new path, with its version, its followers and the page's unconfirmed typing.
  A rename of only the case goes through a hidden temporary name on every system, since a file system that ignores case takes the direct rename for no change; a start finishes one that was cut short.
- **A removal** records a `removed` version for every note that went, one Panda never opened too, and closes the documents (`trashed`); `restore` makes the note again where it was.
- **A kill at any moment** leaves every file's bytes where they were or where they were going, never nowhere and never twice (tested by killing a server under thousands of operations).
  Between the file system's move and the history's record, the history is as if another program had moved the file.
- The target is checked just before the rename; a file another program makes there in that instant is replaced on Linux and macOS, whose rename replaces.
- A page whose typing had not been sent when its note was removed makes a note beside it with its whole text.

## Links kept through a rename

A rename or a move can change the links that lead to what moved and the relative links of the notes moved.
There is no index: `links::scan` reads every note when asked, parsing only those whose text holds the moved item's name (a few tens of milliseconds for 3,000 notes).

- **Only a destination's bytes are written**, the old one's way: `?query`, `#fragment`, `<…>`, `./`, a leading `/` and percent-encoding kept as they were; a link that still finds its target is not touched, nor one that was broken before, nor its text.
- **What counts** is what the reader says is a link: inline links and images, reference definitions, and wikilinks when the format reads them; nothing in code, formulas or raw HTML.
- With `links: "ask"` the server answers which notes would change and renames nothing; the page asks the person and sends `change` or `keep`; the server scans again and changes what it finds then.
  A page never sends a destination or a text.
- **Each note's change is an edit** of its document from the client `links`, journaled, sent to every page that has it open, saved, and let go of before the next note is read, so memory does not grow with the number of notes.
- The rename and each note's text before and after are one entry; `undo-rename` renames back and gives each note its text by a three-way merge, so a line changed since keeps its newer text.

Not found: a link that spells the name's letters as `%XX` or character references.

## Integrity rules

The core's, each with a test. Code and tests cite them by number.

1. **A file opened and saved with no edit is byte for byte the same.**
2. **A save is atomic**: a temporary file in the same folder, flushed, renamed over the target, the folder flushed.
   After a kill at any moment the file is the old content or the new, never a mix or empty.
   *A file opened alone* on a Mac or a phone, whose folder Panda may not write in: the temporary is in a folder of the application's own on the same disk; a file on another disk is refused, never written in place.
   *A coordinated library* (a folder picked on iOS): the same, renamed over the note inside a coordinated write; no temporary is ever made in the library.
3. **An edit acknowledged to the client is not lost by a crash.**
   A push's updates are committed to the journal before it is answered `accepted` and before any follower hears of them; an update from the disk, a restore or a merge goes the same way.
   One commit a push, waited for (a median of 0.43 ms with `synchronous = FULL` on an SSD: `cargo run --release -p panda-core --example durability`).
   A save records its version before the file is replaced.
   At start a document's journal is replayed: if the file holds what it held before the base was saved, that save is finished; if it holds anything else, that is a change from outside (rule 6).
   A kill of the process loses nothing acknowledged; nor does a power cut, on a disk that honours flushes.
4. **Line endings, byte order mark, final line break.**
   A file all `\n`, all `\r\n` or all `\r` keeps its ending in every line, new lines included.
   A mixed file is kept as it is until the first edit, then written with its most frequent ending, and the client is told.
   A byte order mark is kept.
   A final line break is neither added nor removed.
5. **A file that is not UTF-8 is not opened for editing.**
6. **A file changed on disk by something else is noticed, and nothing of either side is dropped.**
   The library is watched, changes gathered for 50 ms; the file is also read again before every save, and when a page opens a document whose file's size or time changed.
   What the core wrote itself is compared byte for byte and is no change.
   A change from outside is recorded in the history (`disk`) first, whatever follows.
   With no unsaved edits the document becomes the file's text, as one update from `disk` that replaces only what changed.
   With unsaved edits the two are merged by lines from what the file last held (`merge.rs`): a part changed on one side takes that side's; the same change on both is taken once; parts changed differently, or changes that touch, keep the document's lines and are a conflict, and the file's bytes, whole, go to `NAME (conflict YYYY-MM-DD HH-MM-SS).md` beside it (UTC).
   So every line either side added is in the document or in that file (property tests).
   *A program that writes in place and slowly* (a copy over a network) empties the file first, and would go on writing into a file that a save had replaced: so the saver writes over a file changed from outside only once it has been still for 1 s, or 10 s if it was left empty (`STILL`, `STILL_EMPTY`).
   Each state it was seen in meanwhile may leave a conflict file of its own.
   A file that never is (a log) is not written over: the typing stays in the journal until a save that does not wait.
   A coordinated library's saves do not wait, since the system has the programs take turns.
   Known limits: a pause longer than that, a change that begins just as a save does, and the saves that do not wait (the last page left, the server stopping, an operation on the note).
   A removed file's document stays open, and the next edit writes it again.
7. **No path leaves the library, nor enters a hidden name.**
   No absolute path, no `..`, no symbolic link that resolves outside the root; a part that begins with `.`, or that leads to one through a link, is refused (`outside-library`; 404 over HTTP).
   - *By the name on disk, exactly*: every part of a path a page gives must be a name its folder lists, byte for byte (`library::lists`).
     macOS and Windows ignore case and normalization, and asking the file system for the name answers for either spelling; the folder's listing is the answer every system gives alike, so a file has one name in the core and the history everywhere.
     An open document's file is read by its exact name too: `a.md` renamed `A.md` by another program is a removal of `a.md`.
     A removed document's next edit makes its file only where nothing is (`save::write_new`).
   - *Confined again at every read and write* of an open document's file (`Library::still_inside`): a folder swapped for a link out of the library is neither read nor written through.
     A swap in the microseconds between the check and the system call is not caught: `openat` on each part would, and is not portable.
   - *Listed: checked once a folder, not once a file.*
     A folder's names are read, then the folder is made canonical; if that is not the path it was reached by, nothing of it is listed.
     An entry that is a regular file is then inside by its name alone; a link is resolved in full, listed only if it leads inside to a file of its own name's kind, and a link to a folder is never walked.
     Per file it cost a `readlink` for every part of the path, which made large libraries slow on a phone, and found nothing more.
     Search and the links' scan confine each file again before reading it.
8. **What the page remembers is never written in the library.** It is in the data folder ("What the page remembers").
9. **A git repository is written only by Commit…, a discard and Sync now, and only with `--git`** (always in the applications).
   A commit writes objects, then the index under git's own lock, then the branch by compare-and-swap, then the index renamed into place, all flushed: a kill at any step leaves a repository git reads and nothing lost.
   A discard writes the note as a restore does, its text first kept in its History.

## Security rules

Input from a file, a repository, a server or a remote is hostile.
Each rule has tests; the files named hold most of them.

- **The server listens on the loopback address only.**
  Reaching it from another device is `tailscale serve`'s work, never a public address.
- **Another site's page reaches nothing.**
  A WebSocket and a `POST` are accepted only from the page the server itself served (`Origin` matches `Host`).
  Every request's `Host` must be a loopback name (`localhost`, `127.0.0.1`, `[::1]`), against DNS rebinding.
  With `--allow-login NAME` every request must carry Tailscale's `Tailscale-User-Login: NAME`, and `Host` must be a loopback name or the machine's name in the tailnet (`--tailnet-name`, required with it).
  (`server.rs`)
- **A secret path** for `panda open`, new at each run, and for `panda serve --secret-file FILE`: nothing is answered outside it (but a Site view's frame, by its own capability), compared in constant time.
  It keeps out the other programs and accounts of this computer that find the port; with `--tailnet`, not another account of the machine, which can read Tailscale's configuration.
  A library over SSH is under one too, on this computer.
  The file must be the person's alone and hold 32 to 128 letters, digits, `-` or `_`; the secret is never on a command line. (`open.rs`)
- **Every answer says `Cross-Origin-Resource-Policy: same-origin`**, and a library's file is served under a policy of `sandbox`, so that an HTML or SVG file opened on its own runs nothing in the server's origin.
- **A frame's navigation made by a document of no origin or of another site is refused on every route** (`Sec-Fetch-Dest` a frame and `Sec-Fetch-Site` not `same-origin`): a live output or a figure sending itself here reaches nothing.
- **The data folder is never served**, with one exception: the person's own `settings.json` and `keymap.json`, by those two names, in the desktop application's Drafts only ("Opened in Panda").
- **The preview frame** has `sandbox` without `allow-scripts` and a policy with no script source and images from this server only.
  A set of hostile documents is run in the three engines; a document's code running, or a request leaving for another host, fails the build. (`hostile.spec.ts`)
- **Links in the preview never navigate the frame.**
  WebKit runs none of the page's listeners on a document whose scripts are off, so a click there cannot be caught.
  So each `<a href>` loses its address before it is inserted (the page keeps it) and its content goes into a `<details>`: opening it is a change of the DOM that the page observes in every engine, closes and follows.
  Other links lose their address; `<base>` is removed.
  Every address is hostile (`paths.ts`): a fragment scrolls; a relative path to a file of the library opens it, one that climbs out is refused; `http`, `https` and `mailto` open in a new tab with `noopener` and `noreferrer`; anything else is not followed, and the page says why.
- **TeX is hostile.**
  MathJax runs in the trusted page with `safe`, without the packages that load code or change options (`require`, `autoload`, `setoptions`, `texhtml`), with 1000 macro substitutions and a 5 KiB buffer; output larger than 1500 ex or nested deeper than 200 elements is refused (800 nested roots crashed a browser's tab), and images are removed from it.
- **No file is read whole beyond a cap**: 16 MB (`library::FILE_MAX`), 64 MB for a notebook.
  A larger note is not opened; one that grows under an open note is neither read nor replaced, and the pages are told. `/library/` streams in pieces of 64 KB. (`large.rs`)
- **Nothing is built in proportion to what a small file says.**
  A 39 KB CSV file can hold 400 million empty cells: a request reads where rows start and answers at most 20,000 cells ("A windowed grid"); a note's table is counted before its model is made ("Tables in the text"); a rename's notes are held one at a time.
- **What a page is sent fits in what a connection may hold.**
  At most 20 MB of text as JSON to open a file (`OPEN_MAX`), 4 MB of styling (`STYLED_MAX`), 10 MB of preview (`RENDERED_MAX`); beyond, the document is edited as text and the page says why (`unshown`).
  A connection holds 40 MB waiting (`OUTBOX_LIMIT`, the sum and some); a page that reads more slowly is disconnected, and catches up when it reconnects.
  The limits are where the slowest engine already stalls: measured, no page was usable near them.
  A page whose connection drops three times within 10 s of opening one file stops opening it by itself.
- **The one write that is not protocol 0's**, `POST /attach`, takes only images by their bytes, up to 20 MB, two at a time, only beside an existing note, never over anything ("Images pasted or dropped").
- **What the page remembers** is a write the page asks for: only known keys, each value checked, a few kilobytes at most.
- **Restricted mode** ("Trusting a library"): no code of a library runs, and no repository of it is read, until the person trusts it, once, on this device.
  The core refuses; the page's greying is a courtesy. (`trust.rs`, `trust.spec.ts`)
- **Power mode** ("Power mode: a Jupyter server"): code runs only on a person's act on that run.
  The token is in memory for that notebook's connection only, sent in the `Authorization` header only, never written or logged; redirects are never followed; `https` is always verified; every answer is bounded (1 MB and 30 s an answer, 16 MB a message, 8 MB of outputs a cell). (`kernel.rs`, `jupyter.rs`)
- **Plotly figures** are drawn by Panda's own plotly.js in a sealed frame with no origin, and shown only as an `<img>` after only the drawing is kept ("Plotly figures as pictures"). (`figures.spec.ts`)
- **A filter** built as WebAssembly runs in a sealed frame with no origin, which nothing leaves, with its time, memory and output bounded ("Filters in a sealed frame"). (`runner.spec.ts`)
- **Live outputs**: nothing of an output runs until the person's act, one at a time, in a frame with no origin; a cell's own scripts only in a trusted library ("Live outputs"). (`live.spec.ts`)
- **A git repository is hostile input read by C code** ("What a hostile repository can do"): only in a trusted library, no program a configuration names ever run, nothing followed or opened outside the library, time and memory bounded.
- **A page cannot make Panda write to a repository** unless the process was started with `--git` or is an application's; otherwise `.git` is unchanged byte for byte by any request. (`git_write.rs`)
- **A site's page** is shown in a sealed frame under a capability's address, and made by a worker process that can be killed ("The Site view").
- **The library switcher's channel** is the one way the page asks something of the application around the server: a few requests, after `hello`, each library named by a token made for the run, never by a path.
  A file's place is asked on it too, by the file's path in the library, which the library checks before the application hears of it ("A file's place on the computer").

**Open.**
A plain `panda serve`, without `--secret-file`, trusts its loopback port to the machine's own programs and accounts.
`panda open`'s secret is in the terminal and in the browser's history; a program that reads either, or this account's memory or files, is not kept out.
A live output's frame has the secret in its address, which the output's scripts read (trusted libraries only; its policy lets them reach the library hosts).
After a click inside it, a live output can write, never read, the clipboard in WebKit and Firefox; one in an endless loop freezes its tab.

## Windows

The integrity and the security rules hold on Windows by other means, and in the places named here less.
What only Windows gives is asked for in one small crate, `panda-windows`, the only one here whose `unsafe` calls it.

**Saves.**

- *The replacement*: the temporary is renamed over the note by one call, which NTFS makes whole or not at all.
  `ReplaceFileW`, made for this, is two renames, with a state in its own documentation where the note has no name.
  What it would have kept is kept by Panda: the note's attributes, its own access list, its time of creation, its streams (where a download came from), and its encryption by the system.
- *The folder cannot be flushed*: Windows has no call for it.
  The renamed file is flushed through a handle held open over the rename, which on NTFS writes the disk's log up to it.
  What may be lost by a power cut where that is not so (a memory stick with exFAT, a server's share) is the last save's place in the folder: the note is then the one before it, and the journal, in the data folder, has what was typed.
- *A note another program holds*: a reader such as a virus scanner holds it for a moment, so the rename is tried again for about a second.
  One held longer is not saved, and the page says to close it there; what is typed stays in the journal and is saved at the next edit.
- *A read-only note is refused*, in words. On Unix the folder's permission decides, and Panda writes it; Windows' own programs do not.
- *A new file* is made by a rename that refuses to replace, so nothing made in the same instant is lost.

**Names** (rule 7).

- `a:b` is a stream of `a`, `nul.md` a device, `\` a separator, and `a.md.` another spelling of `a.md`: a part of a path that Windows does not take for one entry of exactly that name is refused before the system is asked (`paths::nameable`).
  A file with such a name, made by another system, is not listed.
- A short name (`NOTEOF~1.MD`) and another case are refused by the listing, as everywhere.
- A junction is a link to a folder. So is any link to another disk.
- *A link to a server is never followed*, nor is one to another disk: asking Windows what is at `\\server\share` connects to it and offers it the person's name and hashed password.
  Each link is read, and only then followed (`paths::stays_on_disk`).
  libgit2, reading `.gitignore` and `.gitattributes`, does not ask this: only a library the person trusts is read by it.
- Paths are kept without the `\\?\` that Windows puts before a resolved one, so that two are compared in one form; paths over 260 letters work.
- `/` is what a page, the history and a settings file say on every system.

**The person's alone.**

- The data folder's place, `%LOCALAPPDATA%`, is the person's by its access list.
  With `--data` in a place others may read or write (another drive's root gives every account both), the folder Panda makes there is made the person's alone.
  One that was there already is as the person made it.
  A disk that keeps no access lists (exFAT) cannot: Panda goes on, and the page says that others who use the computer may read its data.
- The list of trusted libraries, the SSH key and the secret's file are refused when their access lists let others in, as their modes are on Unix.
  Administrators and the system itself are not counted, as root is not on Unix.
- *A trusted folder* is known by its disk's number, its own number and its time of creation, so another put in its place is restricted.

**Processes.**

- The Site view's worker, `ssh` and what they start are in a job object, which ends them with Panda, however it ends.
  None opens a console's window.
- A program is looked for on `PATH` only, in its absolute folders, never in the current folder or in the library.
- Ctrl-C, Ctrl-Break, the window closed, the session ended and the computer shut down save first.
  Windows gives a program about five seconds for the last three. Task Manager's End Task gives none: the journal has what was typed.

**OneDrive**: a file that is online only is listed, and brought to the disk by what reads it, search in the notes' text too.

**Changes by other programs** (rule 6): Windows says when more changed at once than it had room for, but `notify` (8.2) does not pass it on, so 32 changes or more in one gathering are taken for a change of anything, and the whole library is looked at.

**Git.**

- *Line endings*: Git for Windows is installed with `core.autocrlf=true`, which has CRLF in the working tree and LF in a commit.
  Panda converts as git does (`git/endings.rs`: `text`, `eol`, `crlf`, `core.autocrlf` and `core.eol`), for Commit…, a discard and Sync now.
  Elsewhere it refuses such a file.
- A name that Windows does not take, sent by a remote, refuses that Sync whole, as git's checkout does.
- A file's executable bit is the last commit's (`core.filemode` is false).
- `ssh` is Windows' own, or Git's; an address like `C:/notes` is a path and no host.

**On ARM** (Windows 11) `panda.exe` and the application are native, and the Site view's worker is x86_64's with x86_64's libpandoc, which Windows runs emulated: GHC, pandoc's compiler, has no release for Windows on ARM.
The two talk over pipes, so neither has to know.
The native side is built with the server's half of the Site view alone (`site-view`), which needs no libpandoc (`worker_target` in `scripts/libpandoc.sh`).
Measured on GitHub's machines of 4 processors, ARM beside x86_64: pandoc compiled for the computer in 144 to 152 s against 46 to 73 s; the first restricted page after that in 1.5 s against 0.5 s; a page after a change in 0.70 s against 0.61 s, 0.5 s of it the pause in typing. The limits are the same (`SITE_PREPARE_TIME`, `SITE_OPEN_TIME`, `SITE_TIME`).

**The application** is in "The Windows and Linux applications".

# The page and the core

## The interface between `ui/` and the core

Protocol 0, over one WebSocket.
Messages are JSON objects with a type `t`.
A request carries an `id`, and its answer echoes it: `ok`, or `error` with a `code` and a `message` in words for the person.
Events have no `id`.
Paths are relative to the library's root, with `/`.
**The interface is additive**: a change to an existing message is written in this section first.
The types are in `crates/panda-core/src/protocol.rs` and `ui/src/protocol.ts`; a field that is empty, false or zero is left out.

**Documents.**

| request | fields | answer |
|---|---|---|
| `hello` | `protocol` (0), `client` | what the page needs to start: below |
| `list` | | `files` (`path`, `size`, `modified`, `kind`, `remote`: its content is not on this device), `folders`, `arriving`: the rest comes in `listing` events |
| `open` | `path` | `version`, `text`, `kind`, `site` (the folder of its para site), `format-refused` (why Format Document cannot act); the connection follows the document from here |
| `push` | `path`, `version`, `updates` (`client`, `changes`) | `accepted`: `false` when `version` is not the document's, and nothing is applied |
| `pull` | `path`, `version` | `version`, `updates` after the one given |
| `close` | `path` | |
| `render`, `style` | `path` | then a whole `rendered` or `styled` event, for a page that got a patch of one it does not have; `render` with `fresh`: made again, the included files read again, and sent as after a key |
| `versions` | `path` | `versions` across the file's names, newest first: `n`, `path`, `time` (ms), `origin` (`opened`, `saved`, `disk`, `merged`, `restored`, `removed`, `renamed`), `size` |
| `fetch` | `path`, `n` | `text`: that version's bytes exactly; a notebook's as its text |
| `restore` | `path`, `n` | the current text is saved first, then the document becomes the version's bytes; a removed note is made again |
| `merge` | `path`, `base`, `text` | `clean`, `copy`: typing that cannot be pushed, merged as rule 6 merges; when it is not clean, `copy` is the new file that holds `text` whole |
| `table` | `path`, `version`, `at` or `cell`, `op`, `window`, `keep-pipe` | `edit`, `cursor`, `cell`, `table` ("Tables in the text", "A windowed grid") |
| `taskpaper` | `path`, `version`, `op`, `at`, `today` | `edits`, `selection`, `markdown` ("TaskPaper") |
| `taskpaper-query` | `path`, `version`, `query`, `now`, `keep` | `matches`, `context`: lines |
| `format` | `path`, `version` | `edits`, `notice` ("Formatting") |
| `search` | `query`, `fetch` | `hits` (`path`, `line`, `col`, `text`, `at`, `len`), `more`, `skipped`, `remote` |

`table`, `taskpaper` and `format` never change the document: they answer the edits, which the page applies and pushes as its own typing, so they are undone, merged and saved as typing is.

**Files.**

| request | fields | answer |
|---|---|---|
| `create` | `path`, `text` | `path`: with `.md` added to a name with no extension that says a kind |
| `create-folder` | `path` | `path` |
| `rename` | `from`, `to`, `links`: `keep` (the default), `change` or `ask` | `path`; with `ask` and links that would change, nothing is renamed and `links` lists the notes; `changed` (`notes`, `links`, `n`, `skipped`) |
| `renames`, `undo-rename` | `n` for the second | the renames that changed links, at most 50; the item renamed back, `changed.kept` |
| `remove`, `removals` | `path` for the first | `trash`; the notes removed that are not there now |

**Kernels, git, trust, the Site view.**

| request | fields | answer |
|---|---|---|
| `kernel-connect` | `path`, `address`, `token`, `kernel` | `kernel`, or `kernels`, `default` and `wanted` for the person to choose, nothing being started |
| `kernel-run` | `path`, `version`, `at` (with `from`: `above`, `below` or `here`) or `all` | `queued`; the notebook is saved first, and what runs is the source at that version |
| `kernel-interrupt`, `-restart`, `-disconnect`, `-shutdown` | `path` | |
| `git-base` | `path` | `git-commit`, `text` in the last commit |
| `git-log` | `path`, `from` | `commits`, 50 a page, `next` |
| `git-show` | `path`, `commit` | `text`, `before` |
| `git-changes` | | `git-changes`: the changed files, and who commits |
| `git-commit` | `paths`, `message` | `git-committed` |
| `git-discard` | `path` | |
| `git-sync`, `git-sync-stop`, `git-sync-dismiss` | none: a page names no address, branch or option | `git-synced`: what the sync did |
| `git-key`, `git-host`, `git-host-trust`, `git-host-forget` | the host, port and fingerprint shown | Panda's public key and the hosts known |
| `trust` | `trusted` | the library trusted or restricted on this device |
| `plugins`, `plugin-add`, `plugin-remove`, `plugins-update`, `plugin-allow` | `name`; `sha256` and `allowed` | `plugins`: those of the library, each with its `state`; `note`, why none runs; `fixed`, why Panda does not change them |
| `plugins-offered` | | `offered`: those its channels have |
| `site` | `path`, or `on: false` | `site`; the pages come as `site-page` |
| `site-link` | `url` | `note` that a link of the frame names, or `""` |

**The person, and the application around the server.**

| request | fields | answer |
|---|---|---|
| `remember` | `key`, `value` | ("What the page remembers") |
| `libraries` | | `libraries`, each by a random `token` of this run, never a path it could be asked by |
| `switch`, `open-folder`, `forget` | `library` | ("The library switcher") |
| `manual`, `settings-file` | | the application shows the manual, or the person's settings file |
| `look` | `look`: `"larger"`, `"smaller"` or `{"ground": …}` | the person's settings file has it, and every page a `settings` event |
| `menus` | `off`, `on` | what the native menus say for this window |

**`hello`'s answer**: `protocol`, `library` (its name), `library-id`, `instance`, `styles` (those that `styled` numbers, each with a `shape`: `line`, `text` or `marker`), `kinds` (the names of each kind of document: the core alone decides a file's kind), `settings` and `settings-notes`, `format-on-save`, `memory`, `notes` (what there is to tell of the library), `trust`, and what this build or application can do: `power`, `site`, `libraries`, `manual`, `menus`, `read-only`.

| event | meaning |
|---|---|
| `updates` | the document went from `version` to `version + updates.length`; to every follower, the pusher too |
| `styled` | where the syntax of `version` is: `tokens`, `languages`, `cells`, `headings` ("The text styled") |
| `rendered` | the preview of `version`: `html`, `blocks`, `inner` ("The panes kept together") |
| `unshown` | the styling or the preview is over its bound; `message` says so |
| `outputs` | a notebook's outputs, each once by its hash, before the `styled` that names it |
| `kernel` | `state` (`connecting`, `starting`, `idle`, `busy`, `restarting`, `dead`, `disconnected`), `running`, `queued`, `message` |
| `saved` | `version` is on disk; `endings` when mixed line endings were written as one |
| `conflict` | the file changed outside on lines edited here; its bytes are in `copy` |
| `renamed`, `trashed`, `removed` | the document's file was moved, removed by a page (and the document closed), or removed by something else (and it stays open) |
| `files`, `listing` | files `present`, `gone` and `folders`; the next part of a listing, `whole` on the last |
| `settings`, `trust` | the person's settings, or the library's trust, changed |
| `plugins` | the library's plugins, when they change |
| `git` | `state` (`none`, `restricted`, `off`, `refused`, `slow`, `repository`), `head`, `marks`, `above`, `sync` |
| `site-page` | the Site view's page: `frame`, `url`, `html`, `warnings`; or `opening`, `failed`, `slow` |
| `notice`, `error` | something the person should know, or an error, that answers no request |

**Patches.**
After a document's first, `styled` and `rendered` are patches: `base` names the version patched and `keep` how many pieces are kept at its start and end.
A key in a long note sends some hundred bytes.

**Errors**: `bad-request`, `protocol`, `outside-library` (rule 7), `not-found`, `not-markdown` (a request that the document's kind does not have), `not-utf8` (rule 5), `not-open`, `bad-version`, `bad-changes` (lengths that do not fit, or a place inside a surrogate pair), `io`, `exists`, `bad-name`, `changed` (the file changed on disk since the core saw it), `table`, `table-too-large`, `taskpaper`, `query`, `notebook`, `kernel`, `format`, `format-refused`, `restricted`, `alone` (the library is one file), `git`, `site`, `no-libraries`, `unreachable`, `read-only`.

### Documents and versions

- **This is CodeMirror's collaboration scheme.**
  A document is a text and a version, the count of updates applied.
  A page pushes its unconfirmed updates against the version it knows; the core orders them; a page that was behind rebases on what it receives.
  One page or several, the same code runs.
  `changes` is `ChangeSet.toJSON()`: a number keeps that many characters, `[n, "line", "line"]` deletes `n` and inserts the lines.
- **Positions are UTF-16 code units, and a line break counts one.**
  The core keeps the text with `\n` only, and remembers the file's own line ending.
- **`instance` names the history database.**
  Versions continue across restarts of the server, since the journal keeps them (rule 3): a restart is, for a page, a dropped connection.
  A page that finds another instance, or whose version the core no longer has, takes the core's text; its unsent typing is carried over if that is the text it last had confirmed, and else sent with `merge`.
- **`library-id`** tells a page that its address now serves another folder.
  Holding nothing unsent it loads itself again; holding typing it stays as when offline, says so, and sends it if the first folder comes back. Nothing is merged into another library's note.

### Beside the WebSocket

- `GET /` and the interface's files, with an `ETag`; those under `assets/` carry a hash in their names and are immutable, the rest `no-cache`.
- `GET /library/PATH`: a file of the library, for the preview's images, under a policy of `sandbox`.
- `GET /output/PATH?cell&output&type&hash`: an image of an open notebook's outputs, only when that output has that hash, served as `image/…` alone.
- `GET /tree/PATH` ("Filters in the preview"): an open note's blocks as pandoc's JSON.
- `GET /plugin/SHA256/NAME` ("Plugins"): a filter that notes go through now, to the page alone.
- `GET /live/PATH?cell&hash` ("Live outputs"); `/site/CAP/` ("The Site view"); `/engine/` ("The Site view in the App Store build").
- `POST /attach` ("Images pasted or dropped"); `GET /healthz`.

## A connection that dies in silence

A page that slept in the background may come back to a socket that looks open and carries nothing.
It checks when it is shown again, when the browser says it is online, and when a request has waited 10 s with nothing heard: it sends a `close` of no note, and a socket silent for 4 s more is given up and a new one made.
A `hello` with no answer in 10 s is given up too.
A request in flight when a socket closes fails, never hangs; an open note is resumed first at the next connection.
Saved is shown only for the version that the core said is on disk.

The preview's frame whose own page or style sheets failed to load is loaded again, after a pause that doubles from 250 ms to 5 s.
**A hidden frame is only looked at, never loaded again**: Firefox computes no style in a frame that is not displayed, so it always looks unstyled.

## A page loaded again

Typing a page has not had confirmed is kept in the tab's own storage (`sessionStorage`, key `panda:kept`) when the page is hidden or left: for each note, the library's id, the version reached, the text there and at the last save, and the unconfirmed updates with their client's id.
The page loaded after it takes them back as its own and catches up as after any reconnection; the core's updates from the old client count as its own, so nothing is doubled.
Kept typing of a note that is not opened is pushed when everything after its version is the old page's own, and otherwise sent with `merge`.
That of another library waits in the tab, and a notice says which notes it holds.
It is pushed under a client of its own (`-kept`), or a session of this page would take those updates for confirmations of its own typing.

Not covered: a tab duplicated while hidden takes the same typing twice; storage refused, or a browser that drops a page without telling it, loses what was not sent.

## Typing and a change at one place

- **The core's change replaces only what changed** (`merge.rs`'s `changes`): whole lines first, then what a changed part has in common at its start and end.
  A line appended after a last line with no break is an insertion, not that line replaced.
- **Where a page's unconfirmed typing and an update it receives insert at one place, the typing goes first, unless the place is a line's start**, where what is received goes first.
  So a word continued at a line's end stays whole when another program appends a line, and a word typed at a line's start stays with its line.
- **The order is decided in one place**, the page's rebase (`receiveUpdates` in `ui/src/collab.ts`, which is `@codemirror/collab` taken in with this one rule changed).
  The core never rebases, takes a push only at its newest version, and decides no order in a merge: two insertions at one place are a conflict there.
- **It converges whatever the rule says**: the page's text is always the core's text at its version with its own unconfirmed typing applied, and that is what the core gets.
  (`ui/tests/collab.test.mjs` runs a thousand random histories of three pages and another program.)

## The panes kept together

- **What the core sends**: the preview in pieces, pandadown's top-level blocks, each with its length in the HTML and its lines, as distances from the piece before, so that typing above a piece changes one number.
- **Finding a piece in the frame** (`blocks.ts`): secret comments stand between the pieces in the HTML that the page parses, so a document cannot forge a boundary, and are taken away once found.
- **One pane leads**, the one last used; the other follows, a line's place being worked out within its piece from the piece's box.
  The switch "Reading follows writing" turns it off.
- **WebKit runs none of the page's listeners in the frame**, since its scripts are off: so the frame's scroll and selection are looked at once a frame.
  A click is a collapsed selection that stays for `CLICKS_MS` (300 ms); the editor's cursor then goes to that place.
- **The cursor's block** has a quiet bar beside it in the preview.
- **Limits**: while typing, the map is the last rendering's; a piece whose parts the page cannot find is followed evenly.

### A double click on a word

It selects the same word in the editor (`wordplace.ts`): the word clicked and how many times it stands before it in its block are looked for in the block's source.
A word that the source does not hold as written (made by a filter, a formula, an entity) puts the cursor at the block.

### Inside a piece

A list is one piece however long, and a page followed evenly through one was off by many lines.
So the core also says where the blocks inside a piece begin (`inner`): list items, table rows, terms, definitions, quotations and code blocks, matched in the page by element and order.
Where the counts differ in a piece (raw HTML), it is followed as a whole.

## The text styled

The editor's text is styled by pandadown, the reader that makes the preview: a heading is a heading in the editor exactly when it is one in the preview, in the library's format, with no grammar of the editor's own.

- **The core** (`style.rs`) sends `styled` before the preview of the same version.
  `tokens` are two numbers each: how far past the token before, and `0` to end the span opened last or `n + 1` to open one of style `n`.
- **The page** (`spans.ts`, `styling.ts`) maps the spans it has through what is typed since, so the text is styled ahead of the core.
  After a change that is not the page's own, the new spans are shown only once CodeMirror has measured: decorations and changed heights in one update made it lose its scroll place.
- **Half-typed text does not restyle its paragraph**: a line of `-` or `=` under a paragraph is a setext heading's underline to the reader and usually the start of a list or a rule, so while the cursor is on it the paragraph keeps its look.
- **Limits**: while the connection is down, new typing is styled as what it was typed into.

## Markup hidden in place

With "Hide markup" on, as it is at first, the markers of emphasis, strong, links, headings, code spans and the like are not shown where the cursor is not.
An element at the cursor, its edges counted, or in the selection shows its markup; without the focus nothing is at the cursor.
The text is never changed by it, copying gives the source, and the arrow keys never stop inside what is hidden.
Showing an element's markup moves the rest of its line: that is the cost of it.

## Drawn in place

Some markup is drawn as what it means where the cursor is not: a bullet, a task's box, a rule, a quotation's `>`, a formula, an image alone on its line, a wikilink with a text.
The rules are `drawnOf` and `drawnIn` in `spans.ts`, the drawings `drawing.ts`.

**The line between the editor and the preview** is pandoc's own, reader, filters, writer.
**The editor draws what the reader found at that place**, decided by the element's own text (and, for a formula, the definitions above it).
**The preview shows what the writer made of the whole document**: numbers, citations, cross-references, a table of contents, raw HTML, a filter's work.

1. The text is never changed, but by a click on a task's box, which is typing.
2. A drawing takes the room of its markup wherever it can, so that showing the markup moves nothing.
3. A drawing never costs the text: if making one throws, the text is shown as typed.
4. Only what is certain is drawn: each is checked against the editor's text, since the spans are of a text a few milliseconds older.

- **Formulas** are typeset by a MathJax of the editor's own, without numbers, and redrawn at every key while typed, in a tooltip or under the lines.
  TeX being typed often does not stand, so the last drawing that did stays, dimmed, with MathJax's reason.
  The guards are the preview's ("Security rules"), and since the drawing goes into the page itself, every link in it loses its address first.
- **Images**: only a file of the library is fetched; one from elsewhere is said, with its host. All have one height, known before they load, so nothing moves.
  An image by reference (`![alt][label]`, `![label][]`, `![label]`) is drawn alike, by the first definition of its label anywhere in the text (of a notebook, its Markdown cells), and again when that changes.
  The definitions are gathered once a state and only where such an image is (a note of 0.65 MB, each update of the drawings of whole lines, three engines: 1,000 images by reference 2 to 3 ms, against 1 to 2 for as many inline; 100, no difference).
- CodeMirror lets only the state's own decorations replace line breaks, so display formulas and images are a field of the state and the rest a view plugin for the lines on screen.
- A line that begins with a list's or a quotation's markers wraps under its text.

## Cross-references

With `xref` or `amsthm` in its header, a note's figures, tables, equations, listings, theorems and sections are numbered, and a citation of one's id reads as "Figure 2", as [pandoc-xref](https://github.com/ickc/pandoc-xref) has them in every format.
A note that has neither is read as before: `@` is a citation.
A note of a para site is numbered without them when the site's `parasite.toml` has `pandoc-xref` among its filters, since that is how it will be published; the `xref` and `amsthm` of the site's `metadata-file` then hold for a note that has none (`site.rs` in panda-core; the files are only read, so a restricted library's too).

**The numbers are pandoc-xref's own**: the filter that numbers the published page goes over the preview too ("Filters in the preview"), so the two cannot differ, and Panda has no code that counts.
An equation's number is in its TeX or beside it, a reference is a link, and the styles they need come with them, as in the filter's HTML anywhere.
`e2e/tests/xref.spec.ts` has a document of every kind.

- Not done: a notebook's numbers, a heading's number before it, a reference in the title.

## Filters in the preview

A note's preview can go through pandoc filters built as WebAssembly, which run in the page's sealed frame ("Filters in a sealed frame").
A filter is an ordinary one and declares nothing: the same program makes the published page.
`pandoc-xref` is the only one so far, and is shipped with Panda (`ui/filters.mjs` builds it from the folder beside this repository).

**The core sends the note without its filters**, so that a block's HTML never depends on another block and a patch stays small, and beside it what filters read:

- `rendered` names the filters and carries the note's metadata (`filter`), and a patch the blocks of the pieces it brings, as pandoc's JSON (`trees`).
- `GET /tree/PATH` gives every piece's blocks, a line for each, with the version they are of: asked once when a note is opened.
  It is about five times the HTML, a tenth when compressed, so it is not part of a message.

**The frame's Worker keeps the note** (`ui/frame/note-worker.js`), and says after a pass only which pieces came out otherwise.

- Before each piece goes a raw block of a format that no filter knows, its name random: what comes out between two of them came of that piece.
  Of 22 filters tried, 19 do the same work with them there; one that moves blocks about is refused for now, with a sentence.
- What changed is written as HTML by pandadown, in the same Worker (`crates/panda-pieces`), with its footnotes numbered from those before it; the footnotes' section is put together from all of them.
- `ui/tests/notefilters.test.mjs`: after any edits, what the Worker has is the note opened anew.

**Two passes after a key** (`ui/src/filtering.ts`), so that typing does not wait for a long note:

1. **The piece typed in, alone and at once**, in a Worker of its own, if that piece is one that comes out alone as it does within the note.
   The Worker finds that out from the text before the key; nobody says it.
2. **The whole note behind it**, the newest text only: the numbers and the references.

- What is shown stays until there is something newer, and only pieces that differ are made again, wherever they are.
  A formula in a piece made again keeps its drawing.
- A note opened waits for its filters for a second at most, then is shown without them until they are done.
  A tab keeps what they made, so it shows at once when it is turned to.
- **A filter that fails** leaves the preview as it is without it, and the status line says which and why.
- **What it costs** (a real document of 0.34 MB with 1,061 formulas, and 4 and 16 copies of it end to end; Chromium and WebKit, 2026-12-26).
  A key to its preview: 19 to 21 ms, 68 ms, and 660 to 690 ms at 5.5 MB, where the preview before this took 22, 95, and 480 to 640.
  A figure at the top to the last number it moves: 56 to 77 ms, 0.2 to 0.35 s, and 1.1 to 1.3 s.
  Firefox takes longer to put many blocks in place at 5.5 MB (4 s, once, for a figure at the top).
- Of the raw HTML that filters put into a page's head, the preview takes the `<style>`s and nothing else.
  The rest of their work is a note's HTML, which the preview trusts no more than any ("Security rules").

## Included files and CSV tables

The preview shows what a note takes from other files with [panclude](https://github.com/ickc/panclude)'s `include` attribute, and makes tables of [csv-table](https://github.com/ickc/csv-table)'s code blocks and divs.
`includes.rs` in panda-core does both, with those repositories' own Rust libraries.

- **In the core, on each top-level block, before it is written.**
  The filters in the page's frame have no files, and a block's HTML still depends on no other block, so a patch stays small.
  The filters' trees have the included content, so pandoc-xref numbers it.
- **What is read**: any text in a code block, with panclude's `encoding`; in a div, Markdown by pandadown (pandoc's `markdown` as the library's own format), CSV and TSV.
  A notebook or another format in a div is not: the preview says so in the element's place, and the Site view and pandoc do it.
  A note's metadata, a notebook's cells and a TaskPaper outline include nothing in the preview.
- **Only files of the library**, by `Library::resolve`: inside its folder as written and with links resolved, no hidden name, and the sizes that the library opens.
  A file opened alone includes none.
- **A restricted library gains nothing by it**: no program runs, nothing outside the folder is read, and what is included is shown under the same rules as the note's own text ("Security rules").
- **1 MB of other files in a note at most** (`INCLUDED_MAX`), each counted as often as it is included, since files that include others twice double at each level.
  What is made of them is bounded too (`TREES_MAX`, 20 MB as pandoc's JSON, which 1 MB of ordinary files does not reach): a table's short rows are filled with empty cells, so a file of 3 KB can become megabytes.
  What is past either is said.
- **A key reads no file.** What was read is kept, as text and as blocks, until one of the files changes.
- **A changed file refreshes the preview.**
  Nothing more is watched for it: the library's watcher already tells of every file, and the core asks whether an open note has read it, by itself or through a file it includes, or has looked for it in vain.
- **Refresh Preview** (`view.refresh`; Cmd-R, and F5, in the applications) reads the files again for where watching does not work (some network folders), as opening the note does; in the Site view it opens the view again, which builds the site again.
  A browser keeps both keys, and loads the page again, which opens the note.

**What it costs** (`cargo run --release -p panda-core --example includes_key`, the core's part of a key, 2027-01-01; a note of 150 paragraphs takes 0.3 ms):

| the note includes | a key | its files read again |
|---|---|---|
| a CSV table of 50 rows | 0.3 ms | 0.3 ms |
| ten of them | 0.8 ms | 0.7 ms |
| a CSV table of 5,000 rows | 6 ms | 5 ms |
| a CSV table of 27,500 rows (1 MB) | 45 ms | 45 ms |
| Markdown, 20 KB | 0.4 ms | 0.9 ms |
| 20 files, one in another | 0.4 ms | 0.5 ms |

Asking whether a changed file is one of a note's takes 45 ns, and 1 µs with the 20 files.

## A key's time in a large document

A key must not cost more as the note grows, up to the bounds of "Security rules".

- The core sends patches; the page splices the tokens in place and replaces only the pieces that changed.
- A container block (a list, a quotation) is changed child by child, not replaced.
- The map of the panes is measured from the elements' boxes when it is needed, not at every key, and a quarter of the time at most (`follow.ts`): in a note of megabytes, every batch of formulas drawn asks for it.
- Formulas already typeset are kept by their input.
- What is left linear is a single piece: a list of hundreds of kilobytes is read again whole by the core at each key.

`e2e/tests/speed.spec.ts` holds it: under 300 ms from a key to its preview in 1 MB of prose and in a list of 300 KB, in the three engines.

## Typing near the bottom

A key that moves the cursor keeps **three lines between the cursor's line and the editor's edges** (`margin.ts`), at most half the lines beside it in a short editor; scrolling by hand puts any line anywhere.
Under the last line there is that much room and no more.
When the core's styling arrives within a second of a key and changes the height of the cursor's line, the cursor is kept in view in the same update, so the text moves once a key and not twice.

## What the page remembers

What a person set by using the page (which panels show and how wide, the last note, the files opened last, markup hidden, whitespace shown, Contents' folds) is kept **by the core, in the data folder's `memory.json`** (`memory.rs`), a part for each library, and not in the browser: `panda open` has another port, so another origin, each time.
`remember` writes one value; only the keys the core lists, each value checked and bounded.
`--no-memory` keeps none.
A person's choices that they would edit are in their settings file instead.

# The interface

## The look: ink and paper

- **Two grounds, no hue.**
  Every colour is one of seven tokens (ground, raised, line, edge, muted, text, seal) of two sets, ink and paper, in `ui/public/grounds.css`, which the page and the preview's frame both load.
  `ui/tests/grounds.test.mjs` holds their contrast: text on ground at least 7 to 1, muted and the seal at least 4.5, and the edge of what is typed in or ticked at least 3 (a hairline, `line`, is less, and says nothing by itself).
- **Things are told apart by weight, slant, an underline, fixed width with a raised ground, and the other ground** (selected, pressed, highlighted).
  The one colour, **the seal**, is for trouble only, and always with words.
- **Ink is softer than paper on purpose**: near-white on near-black is harsh, and the two grounds are tuned apart.
- **Writing and reading each take a ground** from the person's settings: `"auto"` (writing on ink and reading on paper where both show; the system's light or dark where one does), `"system"`, `"ink"`, `"paper"`.
- **Under 720 px there is one bar and one pane**, with a switch Write / Read, and the files are a drawer.
- **No font is fetched**: the system's fixed-width font for writing, its serif for reading, its sans for the interface.
- **The interface's words are set, not typed**: ’ “ ” … and never ' " or three dots (`ui/tests/typography.test.mjs`, on the interface's sources); what is code (a setting's key, a command to type) keeps the typewriter's.
  The command list finds a title by either apostrophe.
- **Nothing in the text has an opaque ground.**
  CodeMirror draws the selection in a layer behind the text, so an opaque ground hides it: a code block's ground is a see-through tint.

## The start screen

With no note open (a library just opened, the last tab closed), the editor and the preview give their place to one screen (`start.ts`): the mark, three lines (New note, Open a file by name with its key, the manual), and the six files opened last.
It is the one empty place that says something: it is the first thing a new person sees, and two blank halves told them nothing.

- It shows only when there is nothing to open: while a note is on its way the page stays as it is, so it never flashes between two notes.
- What acts on a note alone (the preview's eye, the globe, Write / Read) is not there with it.
- On a phone the files' drawer opens over it, as before.
- The manual is the application's own where there is one, and the one on the web in a browser.
- The files opened last are the library's (`recent`, "What the page remembers"); one that is no longer in the library does not show.

## Icons

An icon replaces words only where almost everyone reads it at once (close, undo, redo, more, a side, a folder); an explanation where a thing could be absent is clutter.
**A control drawn as an icon alone keeps its words as its accessible name and its tooltip.**
Menus keep their words, with no icons.

- **What is every day's is an icon; what asks something of the person is words**: the status line draws "Saved" and "Saving…" and says "Offline" and "Not saved".
- **A switch between panels is icons, the one shown with its words** (the right sidebar): the words are there to read, once.
- **A switch that is on has a rule under it**, the current tab's sign, and no box around it.
- **The find panel is CodeMirror's, drawn as VS Code's** (`findpanel.ts`); Replace and Replace all keep their words, since no icon tells one from the other.
- **Rows are denser than controls** under a pointer (28 px against 36), and both a finger's size (44) under a finger.

The set is Tabler Icons (MIT), drawn in the text's own colour, one stroke; a file's type is told by its drawing, never by a colour.
Only the icons used ship, as data: `scripts/icons.mjs` holds the names and writes `ui/src/icondata.ts`; to add one, put its name there, run it, use it.
They are painted as masks, not inline `<svg>`, which made a folder of 5,000 files two to three times slower to open.
The files' icons are one table, `ui/src/fileicons.ts`.

## Accessibility

The page and the preview meet WCAG 2.2, A and AA, on both grounds.
`e2e/tests/a11y.spec.ts` holds them to it as `para`'s own test does its themes: axe-core over every view (the sides, the menus, the lists, the find panel, the table editor, an outline, code, CSV, every dialog, a phone's), and two things axe does not measure:

- **an icon and a field's edge are at least 3 to 1** on what they are drawn on;
- **each stop of the Tab key has an outline.**

It runs with the other end-to-end tests, in Chromium alone, since the rules read the tree and the colours.

- **A formula is read aloud as its TeX**, in the text and in the preview: the drawing is paths.
- **What scrolls sideways in the preview is a stop of the Tab key**, and what fits is not.
  It is measured as the keyboard arrives there, never while typing, since it asks for a layout; the frame's own events are not heard in WebKit, so the page listens for the key on its way in.
- **The preview's frame runs no script, so axe cannot run in it**: the test checks a copy of its document.

## The person's settings file

`settings.json` in the person's configuration folder: `$XDG_CONFIG_HOME/panda` or `~/.config/panda`, `~/Library/Application Support/panda` on macOS, `%APPDATA%\panda` on Windows, or `--settings FILE`.
Strict JSON, every key optional; there is no settings screen.

**The page writes two things in it, and only when asked**: the text's size and light or dark (`write` and `read`, their `size` and `ground`), from "Settings…" in Panda's menu, since they are what most people would change and few would look for in a file.

- The server changes those keys where they stand, or puts them in, and keeps every other byte (`user::with_look`); a file that is not JSON is left alone, and the page says so.
- The request names a step or a ground (`look`), never a key or a value: nothing else in the file is ever a page's word.
- A file that is a link is written where it leads, and the link stays; a file that is not there is made with Panda's own values.
- Its folder is made at the first start, so that a file put there later is read without a restart.
- The rest is the file's: the menu opens it in the application, and gives its path in a browser, but not where the pointer is a finger: a phone cannot go to a path.

```json
{
  "write": { "ground": "auto", "font": "", "size": 16, "ligatures": false },
  "read": { "ground": "auto", "font": "", "size": 17, "ligatures": true },
  "code": { "font": "", "ligatures": false },
  "math": { "font": "tex" },
  "indent": 4,
  "paste": "markdown",
  "format_on_save": "off",
  "git": { "name": "", "email": "" }
}
```

- `font` is a CSS font-family list of at most 200 plain characters, `""` for Panda's own; `size` 12 to 32; `indent` 1 to 8 spaces or `"tab"`; `paste` `"markdown"` or `"plain"`.
- **Nothing in it stops anything.**
  A value refused keeps the last good one, an unknown key is left out, bad JSON keeps everything; each gives one sentence, shown once the file has stayed so for 1.5 s, since a file typed in Panda is invalid at most keys.
- **Followed as it is saved**: the server watches its folder and every page applies it without a reload.
- **The formulas' fonts** (`math.font`) are MathJax's eleven, each a file of its own that is fetched only when named, and whole: nothing is loaded on demand (decision 8).
  `scripts/math-fonts.mjs` makes the modules from the packages, and `--check` fails when they differ.

### Opened in Panda

The desktop applications open the settings file in a tab of the Drafts window.
It lies in the data folder, which the core never serves, so this is **the one exception, and the whole of it** (`Library::with_own`):

- only the Drafts library's server that the application starts, never `panda serve`, `panda open`, another library or a file opened alone;
- only `settings.json` and `keymap.json`, shown at the root by those exact names; no path leads into the data folder;
- each a regular file, not a link, in a folder that was not replaced by a link since the start;
- never made, renamed, moved or removed from the page, and nothing else of the data folder listed, read or written.

## Commands and keys

- **Every key is bound to a name, never to code.**
  The text's commands are one table (`ui/src/commands.ts`); the page's are given by `main.ts`.
- **A keymap is blocks** (`keymap.ts`), each a map from keystrokes to names, with an optional `context` (`"editor"` holds while the text has the focus).
  Later blocks win; `null` gives a key back to the browser or the system.
- **A keystroke** (`keys.ts`) is written `ctrl-shift-p`, `alt-enter`, or a sequence with spaces.
  `secondary` is `cmd` on an Apple keyboard and `ctrl` on any other, since one server is read by both.
- **The person's keymap** is `keymap.json` beside their settings: a list of blocks, read, watched and forgiving as the settings are.

  ```json
  [
    { "bindings": { "secondary-shift-o": "note.quick_open" } },
    { "context": "editor", "bindings": { "alt-b": "cursor.word_left", "ctrl-t": null } }
  ]
  ```

What guides Panda's own keys:

1. A key that the system's text boxes give a meaning keeps it: on an Apple keyboard the arrows with Option and Command, and the Emacs keys (Ctrl with a, e, b, f, n, p, d, h, k, o, t, v, y), with a kill buffer of the editor's own.
2. On an Apple keyboard no bare Option-letter is bound (it types a character), and no Ctrl-letter beyond the system's.
3. The rest is VS Code's where it has a key for the thing, else what writing programs agree on.

Zed's source is GPL and is not read; the shape of the keymap file is from its public documentation (decision 9).

What Markdown adds:

- **Enter** begins the next item of a list or line of a quotation; in an empty item it ends the list, a level out first.
- **Tab never leaves the text.** In a list it moves the item, with what is under it, a level in, and Shift-Tab out; what the reader takes for a list decides the columns, and the lists touched are numbered again.
  Escape then Tab, or `editor.toggle_tab_focus`, moves the focus.
- `*`, `_`, a backtick, `$`, `~`, brackets and `"` typed over a selection go around it; only `(`, `[` and `{` close themselves.
- `note.save` writes nothing, since typing is saved as it is typed; it formats when the person asked for that.
- **What a line is, is the reader's to say**: whether a line begins an item or is in code is asked of the core's spans wherever nothing was typed since.

**The focus** (`focus.ts`) goes back to the text after a click on a button, and when a menu, a list or a dialog closes, in every engine; a control chosen by the keys keeps it.
**Keys are shown** beside commands unless the pointer is a finger and no keyboard was seen.

### Several cursors

VS Code's keys and mouse: Option-click adds a cursor, Shift-Option-drag selects a column, `secondary-d` the next occurrence, `secondary-shift-l` every one.
Each of Panda's own commands acts at every cursor or steps aside in words (in a grid table), and never changes the text where no cursor is.
**At most 3,000 cursors from one command** (`MAX_CURSORS`): CodeMirror's typing at several ranges costs the square of their number, about 0.4 to 1 s a key there.

### The formatting commands

**Whatever Panda draws, a command can make and unmake**: headings, a quotation, lists, a task's box, a code block, strong, emphasis, code, strikeout, a link.
None but strong, emphasis and the link has a default key.
They act on the selection or the cursor's block; the level or kind asked again takes it off.
A quotation's `> ` goes at one column for the whole run, not inside each item; an address pasted over words makes them a link.

### HTML pasted as Markdown

A formatted paste into a note becomes Markdown, on by default (`paste`); one undo takes the conversion back to the plain text.
Turndown converts, and **`pastehtml.ts` makes it safe**, since Turndown is not a sanitiser:

- the clipboard is parsed in an inert document, never put in the page;
- scripts, styles, frames, form controls, media and SVG go with their content first;
- every text node is escaped for the reading format, so text stays text;
- a link keeps its address only for `http`, `https` and `mailto`, an image only for a web address, which the preview does not fetch;
- no rule writes HTML: a table that cannot be a pipe table is flattened.

A conversion's time goes by what is converted, so that is what is bounded: 250,000 elements, 4,000,000 characters of text, 10,000,000 places (columns times rows) in tables, each at most 1.5 seconds in the slowest engine.
The clipboard's own length is not its size: a browser writes each element's styles into what it copies, and a table of 360 rows was 5 million characters. Only the parser's input is bounded by it (`PASTE_HTML_MAX`, 50,000,000).
Over any of these the plain text is pasted, and the page says so.

### Paste

A paste is, in this order: an image file saved beside the note; Paste and Match Style's plain text; an address over words; HTML converted; plain text.

### Spelling

The system's own checker, through the `spellcheck` attribute, on in prose and off on code, formulas, addresses, metadata and raw text.
Nothing rewrites what is typed: autocorrection is off in the page, and the macOS application turns off the system's substitutions (they turned `"` into curly quotes in files).
WebKit checks what is typed, not what was there already.

## Formatting

**Format Document** (`note.format`) rewrites a note in one style through pandablack, whose guarantee is that the note read again gives the same tree, or nothing is changed.

- **The style** is the profile of the nearest `.panblack.yaml` from the note's folder up to the library's root, never outside; with none, pandablack's recommended profile for the library's format.
- **A library's configuration is hostile input**: read only through `library::confine`, in bounds, and running nothing.
- **Applied as typing**: the core answers small edits for the version named, and the page makes them one transaction, one undo.
- **`format_on_save`**, off by default, in the person's settings or the library's (which wins): Cmd-S formats, the save while typing never does.
- What the person sees is a sentence only when it was refused, with the line.

## Search in the notes' text

No index: each search reads the files (`search.rs`), and an open note by its text in the core.
One phrase, case ignored, at most 100 lines found, each cut to about 160 characters.
It runs off the async threads.
It is the quick open's second state.
In a coordinated folder, notes not on this device are counted, not fetched, until the person asks.

## Links in the editor

Where a link is and where it points is what the core's spans say.
Command-click (Ctrl-click elsewhere), F12 and Alt-Enter follow it, and a small button does on a phone.
`[[` offers the library's notes and writes a **Markdown link**, relative to the note, never a wikilink; wikilinks already there are followed and left.

## Opening a folder: `panda open`

A folder is the library; a file is a note of the nearest folder above it that is a library, else of its own.
The first time it makes `.panda/library.toml`, and `.panda/.gitignore` with `trash/`.
It serves under a secret path new at each run, as JupyterLab does with its token: the address it prints is the way in.
The secret is written nowhere: not in the data folder, the library, or what the page remembers.
So a page left open does not come back when `panda open` is started again, even on the same `--port`; `panda serve` is the address that stays.
Without `--tailnet` it serves this machine only.
With `--tailnet PORT` it asks Tailscale for the machine's name and owner and admits only that login, and Tailscale adds the secret path itself, so that no browser's address holds it.
Ctrl-C, SIGTERM and SIGHUP save first.
Started with nothing after its name in a window of its own (a double click on Windows), it says what to type and waits for Enter.

## A library over SSH

`panda open ssh://[USER@]HOST[:PORT]/PATH` opens a folder or a note of another computer (`remote.rs`, the feature `remote`).
The system's `ssh` starts `panda connect` there, and the two speak HTTP/2 over its standard input and output.
Keys, passwords, codes, known hosts, jump hosts and encryption are `ssh`'s, as set up for a terminal.
Where the system lets Panda start no `ssh`, Panda connects by itself ("With Panda's own SSH", below).

```text
browser ─ HTTP/1.1, loopback, a secret path ─ panda open ═ ssh ═ panda connect ─ the library
```

- **The far end is the ordinary server.** The library, its own settings, its history, its trust, its git and its Jupyter server are the other computer's.
  It opens no port, and serves this one connection.
- **The path is never in a command line.** `ssh` is asked for one command, `panda connect`; which folder is said over the connection.
  So any name of a folder will do, and a key can be allowed that command alone: `restrict,command="panda connect"`.
  That is no confinement: who holds the key may open and change any folder of the account.
- **Nothing is forwarded**, whatever `~/.ssh/config` asks for other logins: no agent, no X11, no port.
- **The other computer is not trusted with this one.**
  The page is always this computer's own files.
  Of what comes over, only named headers are given on, and a `sandbox` policy is added to every answer: a cookie, a script, or a page with an origin of this machine's, cannot come from there.
  The Site view's pages alone run scripts, at an address without the secret.
  The near end takes the page's requests from its own page only (`Origin`), as the server does.
  A browser's cookies for 127.0.0.1 are every port's, so none is sent over.
  A secret path, new at each run, keeps out the other accounts and programs of this computer.
- **A connection lost is made again.** Each end asks after 10 s of silence whether the other is there, and gives it up after 20 s more; the page keeps what is typed, as when a server restarts.
  The far end saves when its connection ends, and a library still held by the last one is waited for (45 s).
- **Signing in is tried again by itself only where nothing need be asked.**
  A refusal stops the trying until the person presses Enter: a computer's guards shut out who fails again and again.
  (`BatchMode` does not reach the `ssh` of a jump host, so what that one asks then is answered by nothing.)
- `--jump HOST` is `ssh -J`; a `ProxyJump` in `~/.ssh/config` needs no option.
- Before HTTP/2 each end says one line of JSON with the number of this way of talking (`remote::WIRE`); what a shell prints at its start is skipped.
  Two that differ say so.

**Panda is fetched where it is missing** (`remote-connect.sh`), from its releases, checked against their `SHA256SUMS`, into `~/.local/share/panda-remote`; it says so in the terminal.
(The `panda` that the Mac's application installs only opens files in it, and counts as missing.)
`"remote": {"install": false}` in the settings, or `--remote-install false`, forbids it.

- The one command `ssh` runs there looks for `panda`, fetches it and starts it: a second `ssh` would ask for a second code.
- The other computer fetches it itself, with `curl` or `wget`; one without a way out has it installed by hand.
- It is not brought up to date by itself: when the two are too different to talk, they say so, and the folder is removed by hand.

### Whose settings

**The person's settings and keys are those of the computer they sit at**, as in VS Code and Zed.
The library's own (`.panda/library.toml`) come with it.

- The page has one WebSocket and speaks as to any server; **the near end reads its messages** (`remote/page.rs`) and answers itself what is this computer's: the settings and the keymap, changed or watched; what the page remembers on this device; and what the application does (the library switcher, the settings file, the manual, the menus' state).
  `hello`'s answer is given this computer's values on its way back.
- **None of it goes over**: the other computer learns no name of a library here, and can ask nothing of the application.
  A message of its that could be read in two ways, or that answers what it was not asked, is not given on.
- The library's tabs and last note stay with the library, and so does the address of its Jupyter server, which the other computer connects to.
- One thing is sent: the name and address for commits (`git` in the settings), used there where git names no one.
- The other computer's `settings.json` and `keymap.json` are not read for the page.
  Neither VS Code's nor Zed's settings of the other computer, over the person's, have a counterpart: Panda has no setting that a computer would need its own value of.

### In the applications

File > Open Remote… (`remote/window.rs`; `crates/panda-app/src/remote.rs`), on Windows, Linux and the Mac.

- The near end runs in the application, and the library has a window as any other, named as VS Code names one: `notes [SSH: box]`.
- **A small window stands in for the terminal** (`connect.html`, served by the near end itself): where to connect, what `ssh` asks, `ssh`'s own words when it fails.
  It comes back when a lost connection cannot be made again without the person; closed, File > Open Remote… in the library's window brings it back.
- **`ssh` asks through its `SSH_ASKPASS`**, which is the application's own program started again (`askpass`).
  It hands the question to the near end, under a secret that opens nothing else, and prints the answer.
  An answer is kept nowhere, and a question ends with its `ssh`.
  The computer's name stays in sight above the question, whose words may be the other computer's.
- **What is kept** is where the person connected: the last ten computers, folders and jump hosts (`remote.json`).
  They are in the library switcher and in Open Recent by their addresses, `ssh://box/~/notes`, in the switcher with an icon of their own; chosen, the small window connects at once.
  The next launch opens none of them by itself: it might ask for a code.
- Save As… does not reach a library there yet, and the file manager and the path on the computer are not offered there: the files are not on this one.

### With Panda's own SSH

The App Store's build and the iPhone's may start no program, so there the client that Git's sync uses (`russh`; "Panda's own SSH" in "Git in Panda") takes `ssh`'s place (`panda_core::git::run`).
Everything above it is the same: the small window, its questions, HTTP/2 with `panda connect`, the connection made again.

- **One key, one list of known computers**, shared with the sync.
  The page shows the key's line for `~/.ssh/authorized_keys`, which may be behind the same `restrict,command="panda connect"`.
- **Signing in** tries the key, then asks what the computer asks: a password, a code.
  An answer is kept nowhere, and the time the person takes is not counted against the computer's.
- **A new computer's key** is shown with its fingerprint: yes or no.
  One that is not the key Panda knows is refused, whatever is said, until the person has Panda forget the old one.
- **Jump hosts**, one or several, each signed in to in the same way; the connection to the last goes through them, so that none reads it.
- **`~/.ssh/config` is not read**: the sandbox does not reach it, and a phone has none.
  The address says who and where; on a phone the user's name must be written, as none is known.
- The other builds keep the system's `ssh`, which knows the person's agent, hardware keys and configuration.

### With one window

On the iPhone and the iPad (`crates/panda-ios/src/remote.rs`; `Setup::one_window`), "Open a folder on another computer…" of the library switcher.

- The page that asks takes the window, with a Back to where the person was.
- **A lost connection is asked about over the note**, in a dialog of its page (`ui/src/remote.ts`): going to another page would lose what was typed since.
  The dialog can also leave the library, since the switcher asks the other computer's server and gets no answer; what is not saved is named first.
- **Back on the screen**, the connection is asked after at once and given up after 5 s (iOS holds a suspended application, and its connection may be dead without a word), and one being made again is tried at once.
  The near end's listener is made again as any library's.
- **The next launch opens the library shown last**, unlike a computer's applications: iOS ends an application that is out of sight when it likes, and the person would find another library each time.
  Its page says that it connects, and asks if it must.

## Images pasted or dropped

`POST /attach?note=PATH&name=NAME`, the bytes as the body: not a message of the WebSocket, which they would hold up.

- Taken by the bytes' signature, never by the claimed type or name: PNG, JPEG, GIF, WebP, up to 20 MB (`images::IMAGE_MAX`).
- Saved **beside the note**, so that the link is a name alone and holds when the folder moves; never over anything, a free name being found.
- The link is written as typing at the place of the paste, which moves with what is typed meanwhile.
- The bytes are a version in the history, so an export to Git carries them.

## The sides by purpose

**The left side is where the person goes** (the files), **the middle is the note** (the text, the preview), **the right side is about the note** (`Contents`, `History`).
Each opens and closes by itself, and an empty side is closed rather than explained.
Contents lists the headings the core read (`styled`'s `headings`).

- **A formula in a heading is drawn in its entry** by the editor's renderer (`drawing.ts`'s `math`: MathJax, loaded only once a text has a formula to draw).
  Where the formulas are is the spans', not a search for `$`.
  Its source shows until it is drawn, and when it fails; the drawing is held to the line's height; the entry's name stays the heading's words.
  An entry whose heading did not change keeps its drawing, moved with it.
- **The folds are kept across a reload** as what the page remembers (`folds`, a library's).
  A heading is known by the path of headings' words to it, with a count for those alike: one renamed or gone forgets its fold, and so do those under it.
  They are kept for the notes open in tabs, as the tabs' list is, and follow a note renamed in Panda while it is open; two pages of one library write one value, the last wins.
  At most 100 notes and 32 KiB, as the tabs' list; past it the notes folded longest ago are left out, unsaid.

## The command list

`secondary-shift-p` lists every command by its title, with its keys; one that cannot act is left out.
A command is there because it is in the table: a new one needs a title and nothing else.

## Messages

What the page says is of one of three kinds (`status.ts`), so that a trivial answer never hides what matters:

- **an answer** to a command just given: one at a time, gone after some seconds or at the next command;
- **a state** (offline, a settings file not understood), raised under a key and cleared under it by the code that knows it ended;
- **an event about the person's data** (a conflict's copy, line endings made one): it stays until acknowledged, and nothing overwrites it.

Escape dismisses the newest event.
A save that failed is an alert, in the seal's colour.

## The event record

For faults that only a person sees: once turned on, the page keeps its last 1,000 events in memory (`record.ts`), and "Save a report" shows them before they are saved.
**It never holds the text of a note or of a message**, and a note is "note 1" in it; nothing is sent anywhere.

## Tabs inside one page

A library is one page with tabs, each a CodeMirror session with its undo, scroll and unsent typing; the preview, the sides and the connection are the page's.

- A file is open in one tab at most; opening it again shows that tab.
- A **temporary tab** (its name in italic), opened by a single click in the files, is replaced by the next; typing in it or a double click keeps it.
- A tab closed with typing not yet confirmed hands it on as "A page loaded again" does.
- The tabs are remembered for the library, and a note is opened in the core only when its tab is first shown.
- In the desktop applications a window is a library (with macOS's own tab for it on a Mac), and the page's tabs are its files.

## Menus that say their state

`ui/src/menus.json` is the one table of the native menus, and says beside each item what it needs to act (`when`) and which switch it is.
The page sends the application only what changed (`menus`), at most every 100 ms.
As macOS does: an item that cannot act is greyed; what is shown and hidden changes its words; an attribute has a tick; never both.
The command list leaves out what cannot act.
Items whose state would cost a reading of the note at each move stay enabled and answer in words.

## The library switcher

The library's name at the top of the files opens the list of the person's libraries, where an application is around the server.

- `host.rs`'s `Host` trait is what the application implements: `libraries`, `switch`, `open_folder`, `forget`, and the manual and the menus.
- **The page never sees the application's keys.** Each library goes to it under a random token of this run, and only a token in the list last given is taken; a path in its place is refused before the application hears of it.
- What a script in the page could do with it: learn the names and places of the person's libraries, make the application show one or its folder picker, and forget one that is not current.
- A switch waits until everything typed is confirmed.

`crates/panda-server/examples/switcher_host.rs` is **the test host**: a made-up application for the browsers' tests.

## A file's place on the computer

The files' menu and the command list show the chosen note or folder in the system's file manager, copy its path, and copy its path in the library: VS Code's three, in its order and its words on each system (Reveal in Finder, Reveal in File Explorer, Open Containing Folder).

- **Offered only where it means something**, and absent elsewhere, not greyed: `hello`'s `places` says what the host can do (`Host::file_manager`), never the browser's name.
  A desktop application has all three.
  A page in a browser has the path in the library alone: its server may be on another computer.
  A phone's application has none.
- **The page is not told where the library is.**
  It asks by the path in the library (`reveal`, `copy-path`), and the application itself fills the clipboard.
  In a browser the page copies the path it has.
- **The path is checked by the code every request goes through** (`Library::place`): outside the library, by `..` or by a link, it is refused before the application hears of it.
  A link is shown where the link is, not where it leads.
- **The file is never opened**, and no command line is made of a name.
  macOS: `activateFileViewerSelectingURLs`, which Show Drafts in Finder uses too.
  Windows: `SHOpenFolderAndSelectItems`.
  Linux: `ShowItems` of `org.freedesktop.FileManager1` on the session's bus, the address percent-encoded; where no file manager answers, the folder that holds the file is opened, as Show Drafts opens one.
- **Nothing in the library is run or changed**, so a restricted or a read-only library has them too.
- **The path in the library** is copied with the system's separator (`\` on Windows), VS Code's default.
- **The keys are VS Code's**, in the applications only (`shell::place_keys`): a browser has keys of its own there.
  On Windows VS Code's for the path in the library begins with Ctrl-K, which makes a link here: none.

## The manual

`manual/` is a folder of Markdown pages for a person who uses Panda: only what works, in plain words, and only Markdown that every reader takes.
One page, the tour, is the exception: it has one of everything, and `manual/examples/` the kinds of file that are not notes.
It is a site made by `para`, and all of it travels inside the program (`panda_server::manual`), its `parasite.toml` too, so that the Site view shows it.
It is had in two ways:

- **To read**: the desktop application's Help, laid out beside the data folder as a read-only library, put back as the program has it at each opening.
- **To try Panda on**: a copy that is an ordinary library of the person's, made once and never written again by Panda, opened on the tour.
  `panda try [FOLDER]` makes it in the folder named, and refuses one that holds something else; in the application, Help > Try Panda on a Copy makes it beside Drafts.

The page of keys is made from the keymap by `scripts/manual-keys.mjs`, checked in `scripts/ci-local`.
In a read-only library every write is refused by the core (`read-only`), not only by the page.

# The applications

## The macOS application

`crates/panda-app`: a Tauri 2 window around `panda-server`, which runs inside the application's process on a free loopback port under a secret path.
There is no second way of carrying the messages, so what the browsers' tests hold holds here.

- **The page is given nothing**: no Tauri capability, no global object, no command.
  What the application tells the page is one fixed line; what the page asks is the switcher's channel.
- **Navigation**: only addresses under the secret are shown; `http`, `https` and `mailto` go to the browser; anything else, or an address that does not parse, goes nowhere (a second guard, since Tauri lets through what its `url` crate cannot parse).
- **No web data is kept**, or WebKit's cache would hold the secret.
- **Quitting saves first**, whatever ends the application.
- **`unsafe`** is in `src/macos.rs` alone.
- The data folder in the sandbox is in the application's container, by the same code.
- A folder is granted by the person's choice, and opened again through a security-scoped bookmark kept in `recent.json`.

### Two builds

- **The GitHub build** (`dev.kolen.panda.github`): not sandboxed, the native libpandoc, and in a trusted library the site's filters run as they do in a terminal, the login shell's `PATH` asked for once.
- **The store build** (`dev.kolen.panda`): sandboxed, pandoc as wasm in a web view ("The Site view in the App Store build"), and no program outside it.

Two identifiers, so that both can be installed.
A restricted library is as held in the one as in the other.

### What the sandboxed builds kept

At its first start the GitHub build copies what a sandboxed build of before kept in its container (the history, the settings, the recent list, the trust, the drafts), once, never over anything, and leaves the container as it was.

## The Windows and Linux applications

The same crate, `crates/panda-app`: what the system gives is `src/macos.rs` on a Mac and `src/elsewhere.rs` with `windows.rs` or `linux.rs` elsewhere, so what is said above of the page, of navigation and of quitting holds here.
One build each, not sandboxed, with the native libpandoc and the worker, as the Mac's GitHub build.
Where the systems differ, what VS Code and Zed do on that system is done.

- **The web view** is the system's: WebView2 (Chromium) on Windows, WebKitGTK 4.1 on Linux, each updated by the system and not by Panda.
  WebView2 is opened in private: its folder on the disk is under the application's own, and the secret is not in it (`scripts/windows-smoke.ps1` looks).
- **The menus are in each window**, from the one table, `menus.json`, where `for` names the systems of an item that not all have.
  There is no Panda menu and no Window menu: Settings… and Exit (Quit on Linux) are in File, About in Help.
- **The page has the keys first**, and the menus only show them.
  On Linux WebKitGTK gives a key back that the page did not take.
  WebView2 asks the application before the page: one of the application's own is taken there, unless the person's keymap has it; Alt and F10 open the menu bar, which has no focus to see them itself; the browser's own keys (find, print, reload) are off.
- **The last window closed ends the application.**
- **One Panda a person**: a second start gives its files to the first, over the session's D-Bus on Linux, and ends.
  An address is never taken so, only paths.
- **Everything of the application's is in one folder**: `%LOCALAPPDATA%\dev.kolen.panda`, `~/.local/share/dev.kolen.panda` (or under `$XDG_DATA_HOME`): the data folder (`data`, the settings file in it), Drafts, the manual, the copy to try.
  It is not the folder of `panda`, the program for a browser: two programs do not write one history.
- **Panda's SSH key** is the file "Panda's own SSH" describes, the person's alone.
- **A file opened alone, and Save As**, have their temporary in the file's own folder, since no sandbox forbids it: the rename then works on any disk.
- **Markdown files are offered to Panda, not taken**: it is in "Open with", and what opened them before still does.
- **Linux**: WebKitGTK checks spelling only when told to, in the session's languages, with the dictionaries installed (`hunspell`).
  It gives a page no way to read the clipboard, so Paste and Match Style is WebKit's own command there.
  It opens no window for a script without a click of the page's own, and a click in the preview is its frame's: that is allowed, and where an address goes is still the application's to say.
  WebKitGTK's sandbox around its web process is off, as in every Tauri application.

**What is given out** (`scripts/pack-app`):

- *Windows*: an installer (NSIS) for one person, who need not be an administrator.
  It carries no WebView2: Windows 11 and an updated Windows 10 have it, and where it is missing the installer fetches Microsoft's.
  Uninstalling leaves the data unless a box is ticked, and then asks again before it deletes drafts.
- *Linux*: a `.deb` and an `.rpm`, which ask the system for WebKitGTK 4.1, GTK 3, OpenSSL 3, GMP: Ubuntu 22.04, Debian 12, a current Fedora, or later.
  They are built on Ubuntu 22.04, for its glibc.
  The version ends in the commit's time, so that a newer one is an update to `apt`.
- **No AppImage.** One was built and tried: it carries WebKitGTK and over a hundred libraries of the builder's (205 MB), and on a plain Fedora its window stayed empty for want of one that it leaves to the system.
  Its WebKitGTK would have no security updates but ours, and every library's licence would have to travel with it.
  Where neither package fits there is `panda`, in a browser.

Neither updates itself, and nothing is reported to anyone.
Neither is signed: SmartScreen warns of the installer until it has a certificate and a reputation.

## Windows, tabs and drafts

- A window is a library, with a server of its own; a folder opened twice brings its window forward.
- **At launch: what was shown last, else a new draft**; never a dialog, never an empty window.
- **Drafts** is a library in the application's own folder, where New Note makes `Untitled.md`; Save on a draft asks where it goes, writes it there and removes it from Drafts.
- An empty draft let go of is removed, by the Drafts server's rule only.
- The last window closed leaves the application running on a Mac, and ends it elsewhere.

## The panda command

`Contents/Resources/bin/panda`, a POSIX `sh` script: `panda PATH…` opens folders and notes in the application that holds it, by macOS's `open`.
A path that is not there opens nothing, with status 1.
The application makes no link to it itself (its sandbox would not let it): Panda > Install Command Line Tool… shows the line to run.

## Alerts on the Mac

A message is a sheet of Panda's own on its front window (`macos::alert`).
Never the dialog plug-in's message: without a parent window that is macOS's alert service, which floats over every application and cannot be reached by Cmd-Tab.
Esc answers as OK does, by a key equivalent on a hidden button, since AppKit gives Esc only to Cancel.

## The menu bar

Built from `ui/src/menus.json`: separators, the system's own items, the application's actions, and the page's commands by name.
The page has the keys first, since a web view gets a key before the menus.
Undo and Redo are the page's, not the web view's, whose list holds only what was typed natively.
Zoom is the web view's own, 50 % to 300 %.

## The iOS application

`crates/panda-ios`: the same shape, one window, iPhone and iPad.

- **The first library is the container's `Documents`**, "On My iPhone › Panda" in Files; it is also where New note writes.
- **Leaving the screen**: iOS may kill a suspended application, so everything is saved within a background task at once, and a walk of the folder under way is never waited for.
- **Coming back**: the server is asked whether it answers and made again if not (iOS may take a suspended application's listener), at the same port when it can, and every open note is compared with the disk.
- **Watching** is a file presenter and that check on return; kqueue loses a note once a save has replaced it.
- **The container's path changes at every install**, so nothing keeps an absolute path to it.
- Tauri's Xcode project is generated, not kept in the repository (`scripts/ios-project`), with libiconv added to it: libgit2 calls it, and a static library cannot tell Xcode's link so.

### Several libraries

A folder picked in Files opens through a plain bookmark kept in the data folder, resolved only when the library is opened (the first may take a second).
Each library opened keeps its server for the run, about 1 MB each; the one window goes from one to the other.
One that cannot be reached says so in the switcher, with "Pick it again…".
A folder of another computer is a library too ("A library over SSH", "With one window").

## The Android application

`crates/panda-ios` again (its name is the first platform's): the iOS application's shape, with less around it.

- **The notes are in the application's own folder** on the shared storage, `Android/data/dev.kolen.panda/files/Documents`, which needs no permission.
  A computer reads it over USB; Android 11 and later close it to other applications, file managers among them (some find a way in); and **uninstalling Panda removes it**.
  Obsidian offers the same as its "app storage"; its default, and Markor's, is a shared folder under "All files access".
  A folder shared with other programs is not offered: the core reads real paths, which would take "All files access" (below).
- One library, so no switcher, no folder picker and no file opened alone.
- **No power mode**: its TLS would be an OpenSSL built in, which knows none of the system's certificates.
  No Site view.
- **The data folder** (history, journal, settings) is in the application's private folder; the interface is inside the library the activity loads, and is written to the cache when it is not there as built.
- **Leaving the screen** saves at once; **coming back** asks the server whether it answers and compares the open notes with the disk, as on iOS.
- **An activity the system ends while keeping the process** (its "Don't keep activities" setting; rarely otherwise) ends Panda, which saves first: Tauri takes its last window closing for the end of the application. The next start opens as usual.
- **Back** closes the keyboard, then a dialog or a drawer (the activity asks the page), then goes back through the notes visited, then leaves the application, which stays in memory.
- The web view is kept clear of the system bars, the cutout and the keyboard by the activity's padding.
- **One permission**, `INTERNET`, which a server on the loopback address takes.
  Unencrypted HTTP is allowed to `127.0.0.1` alone.
  The server's secret is made at each start and written nowhere; the web view keeps no cache.
- **Backup**: a cloud takes the notes alone (it holds 25 MB at most, over which it takes nothing, and the history keeps every earlier text); a transfer to a new device takes the notes and the data folder.
- Tauri's Gradle project is generated, not kept; the manifest, the activity and the resources in `crates/panda-ios/android` are laid over it (`scripts/android-project`).
- Android 12 or later.

**A folder of the person's own, not built.**
The core takes paths, so it means the permission "All files access" (`MANAGE_EXTERNAL_STORAGE`): a switch in the system's settings that gives Panda every file of the shared storage, a folder picker of Panda's own or a path to write, and for Google Play a declaration that the store may refuse.
The Storage Access Framework gives one folder and no paths: the core's reads, atomic saves and watching would need a second implementation over it, with no rename that replaces.

## Coordinated reads and saves

In a folder that another program may be moving (iCloud Drive, another application's folder), reads, saves, renames and removals go through `NSFileCoordinator`, by a trait the application gives the core (`coordinated.rs`); elsewhere they are plain.

- **The rules of saving stay the core's.** The file is read in a coordinated read and merged; then, inside a coordinated write, it is read again, and replaced only if it still holds what was merged. Three changes met in a row are a failed save, tried again.
- The temporary file is made outside the folder, which another program may be watching.
- Coordinated operations are never nested, which would lock.
- A file whose content is not on this device is marked in the list and fetched when opened; a search does not fetch it unasked.
- A refusal of the system, or another path handed back than the one asked for, is a failed save: the file stays as it was.

## The first opening of a library, shown as it happens

A folder in iCloud Drive can take many seconds to list, so a listing longer than 0.1 s is answered with what is there so far and goes on in `listing` events, every 0.25 s.
Everything else works meanwhile: a note is opened by its path, not from the list.

## A file opened alone

A file the system gives an application comes with the right to that file and to nothing else of its folder.
So it is a library of one file (`Library::open_lone`): one name resolves, its folder is never listed, and what would write anything else is refused in a sentence (`alone`).

- Nothing is made beside it: no `.panda`, no temporary file; a conflict's copy goes to the application's own folder, and the page says where.
- **Its save** writes the temporary file in a folder of the application's own on the same disk and renames it over the file, never in place.
  (On Windows and Linux, where the right is to the folder too, the temporary is beside the file for that moment.)
- It is never trusted, git is not read, and its history is kept under an identifier made from its path.

# Kinds of document

## Beyond Markdown: kinds of document

**A document has a kind**, which the core tells from the file's name alone (`kind.rs`) and says in `list` and `open`.
Everything else is one thing for all: one editor, one text and version a document, the same pushes, saves, history and merges.
A kind changes what is listed and how the text is shown, **never how it is kept**.
A notebook is the one whose text is not its file: it is made from the file and put back into it.

Panda runs no language server and no linter, and owns no code running ("Power mode: a Jupyter server").

## Kinds, and files of text

| kind | files |
|---|---|
| `markdown` | `.md`, `.markdown`, `.qmd`, `.Rmd` |
| `text` | code and plain text: the names of `crates/panda-core/src/text-files.txt` |
| `taskpaper` | `.taskpaper` |
| `notebook` | `.ipynb` |
| `csv` | `.csv`, `.tsv` |

Any other file is neither listed nor opened.
A symbolic link opens only when its name and its target's are of one kind.
**Folders of dependencies** (`node_modules`, `target` and the like) are not listed, or a library that is also a repository of code would be mostly them.
A name typed with no extension that says a kind makes a note.
A rename may change a document's kind, but never into or out of a notebook, whose file is JSON.

A file of text has line numbers, its language's colours and indentation, and no preview, contents or Markdown command.

## Kinds and views

A **kind** is what a file is; a **view** is how the editor shows it: `document` (styled as it is typed), `table` (a grid), `text` (the characters as they are, in one fixed-width font, with line numbers).
"Show as …" changes the view and nothing else: not the file, not a note's keys.
"Mode" is kept for what changes what Panda may do.
A view chosen is kept with its tab and forgotten when it closes.

### Whitespace shown

In the text view, VS Code's `boundary` rule: a space is drawn unless it is a single one between two characters that are not whitespace; a tab always.
Every other space of Unicode's is drawn apart and named on hover, wherever it is.
A mark is a class on the character itself, so turning it on moves nothing.

## Code coloured

CodeMirror's own parsers colour code, in the editor and the preview alike, each language's fetched when it is first met.

- **The language is the core's reading** of the block's info string; the page only finds a parser by that name.
- The preview's blocks are coloured by the page, since the frame runs no script, by building nodes, never HTML.
- A preview colours up to 500,000 characters of code, where the slowest engine's layout still keeps up; the editor colours what is on screen.
- The palette is in `grounds.css`, five muted hues a ground, kept apart for a person without red or green cones, at least 4.5 to 1.

## TaskPaper

A `.taskpaper` file opens as an outline.
pandadown's `taskpaper` is the one reading of it: the core styles, renders, edits and queries with it.

- Its commands (done, cancelled, sorting, archiving, moving an item with what is under it) are asked of the core as edits (`taskpaper`), with the person's own date, since the core has no clock of theirs.
- **The filter** takes TaskPaper 3's queries; the lines not shown are hidden in the editor, never removed, and a line typed in stays shown.
  They are hidden as whole lines, blocks of no height, and the cursor steps over them: hidden from the end of the shown line before them, they made End and a click beside its text go past them all, and what was typed then went to the end of the file.
  A query's cost is bounded by pandadown.
- "Save a copy as Markdown" makes a note beside it.

## The title block

A note's preview begins with its header's `title`, `subtitle`, `author` and `date`, as pandoc's HTML template writes them.
pandadown's writer writes blocks only, so the core reads the header a second time and sends the block as a piece of its own, followed as any.

# Tables

## Tables in the text

In a grid table the text's keys keep the table whole: typing in a cell keeps its right side in place, Tab goes from cell to cell, Enter is a line in the cell, and the keys that would break the table do the table's commands instead.

- **The core makes every edit that moves a border** (`table.rs`, over pandadown's model of a table), for the page to apply as typing; the page only decides that a change of one line that fits needs no asking.
- A change is made only to a table that pandadown reads, and what is written is read again and must be the table meant.
- **At most 5,000 rows or 10,000 cells** (`table-too-large`), counted before the model is made: beyond, the table is text.
- An input method's composition is drawn by the system, taken back when it ends and asked of the core.
- Cells keep their own source where they were not touched.

## The table editor

A panel over the text with a real HTML table, for the table at the cursor: cells set, merged and split, rows, columns, alignments, head and foot, the caption.

- **Every change is written to the note at once**, through the same `table` request, so nothing is lost by closing it.
- A pipe table stays one while it still can be (`keep-pipe`), and else becomes a grid table, said once.
- Its undo stops where it was opened.
- Escape always closes it, and it never closes in silence: when the table went or the note changed, it says so.
- **A cell being typed in is not disturbed by a change from elsewhere** (another page, another program): its text area stays the same element where the table has the same cells, and else gets its focus and caret back (`redraw`, `keepEditing`). The cell is found again by its row's or column's texts (`follow`); where that cannot be told, the editor closes in words, so that nothing typed is written over another cell. Two pages typing in one cell: the last has it.
- Three levels of showing a command: always visible what is always needed, in context what the selection makes possible, and everything in the menu and the command list.

## A block of cells copied and pasted

In the grid, with cells selected and none being edited, the clipboard's keys take a block of cells as a spreadsheet does (`cellblock.ts`, the core's `paste` operation).

- **Read**: tab-separated text, quoted as Google Sheets and Excel write it; the HTML table only where the clipboard has no text. Text with no tab and no line break is one value, as it is.
- **Put** from the selection's first cell on, the table grown where the block goes past its edge, in one edit (one step of undo), and selected. A selection that is a whole number of blocks each way is filled.
- **In a note's table** a value is the cell's source as typed in it, but for two things: in a pipe table a `|` is written `\|`, and a line break is a hard one (a blank line parts paragraphs), which makes the table a grid table. A merged cell under a block of more than one value refuses it, and so does a value that would not read back as its cell.
- **In a CSV file** a field that already has its value keeps its quoting.
- **Copied**: the selected cells as that text and as an HTML table, a note's `\|` and hard line breaks undone. Up to 20,000 cells, what the core answers at once; cells of a large file that are not drawn are asked for, and the clipboard given the promise of them.
- Firefox's and WebKit's clipboard events go where the page's selection is, which is the text behind the grid: the grid hears them first and keeps them, or a paste on a cell would type into the note too. A cut does nothing.
- While a cell is edited, and in the caption, copy and paste are the system's.

## CSV files in the table editor

A `.csv` or `.tsv` file opens in the same grid; the document is still the file's text, under every rule.

- **Read** as pandoc reads them: RFC 4180 for CSV, and **no quoting at all** for TSV. Where pandoc refuses a file, this reader goes on.
- **An edit changes what it touches and nothing else**: every other field keeps its bytes and its quoting; short rows stay short.
- What a CSV file does not have (merged cells, alignment, a caption) is not offered.
- The fixtures are made by `scripts/csv-fixtures.mjs`, with pandoc as the judge.

## A windowed grid

The page draws the rows and columns on screen and one screen around them, in a box as large as the whole.
Of a CSV file the core answers that part of the table (`window`), and an edit reads and writes the rows it touches.
Nothing is kept between requests: reading where the rows start is a few milliseconds at the file cap.

The bounds of a CSV file, set by measuring where it stops being usable: 2,000,000 rows (`MAX_ROWS`; past it a turn of the wheel jumps many rows), 100,000 columns (`MAX_COLUMNS`; each answer carries every column's width), 20,000 cells an answer (`MAX_ANSWER_CELLS`).
Beyond, the file opens as text.
The browser's own find sees only the rows drawn.

**A note's table of more than 2,000 cells** (`WHOLE_CELLS`) is drawn by the same code.
The core answers it whole, at most 10,000 cells, and the page cuts the part to draw from it, so that a scroll asks nothing and a selection, a copy and the keys have every cell.
Its head rows stay at the top, and its caption is under the last row.
As in a CSV file, a row is as high as its lines and a line longer than its column (32 characters at most) is cut with an ellipsis until the cell is edited; a smaller table wraps it.
A table with a cell merged across rows, or with more than 10 head rows, is drawn whole at any size: such a cell's rows could not be drawn apart.
Known: a change from elsewhere while a cell of a windowed grid is typed in draws it again, its text and caret kept, but an input method's composition in it ends.

Measured on a pipe table of short cells, in ms, the median of a few in each engine (WebKit / Chromium / Firefox), from the key to the page drawn (`TABLE_MEASURE=1`):

| rows by columns | drawn | open | arrow | a key in a cell | Enter, to the next row |
|---|---|---|---|---|---|
| 200 by 2 | whole | 25 / 29 / 19 | 16 / 2 / 3 | 26 / 8 / 6 | 20 / 12 / 10 |
| 1,000 by 2 | whole | 60 / 47 / 68 | 14 / 3 / 4 | 17 / 24 / 16 | 63 / 32 / 29 |
| 2,500 by 2 | whole, as before | 206 / 158 / 86 | 44 / 10 / 12 | 69 / 34 / 34 | 207 / 78 / 82 |
| 5,000 by 2 | whole, as before | 426 / 325 / 373 | 116 / 20 / 29 | 107 / 66 / 25 | 411 / 225 / 169 |
| 5,000 by 2 | windowed | 69 / 90 / 92 | 18 / 2 / 7 | 57 / 26 / 3 | 16 / 6 / 10 |

At 5,000 rows the text has the key after 227 / 76 / 65 ms: the core writes the table again, and the preview draws it.

# Notebooks

## Notebooks: the text and the file

A notebook is edited as one text, **Jupytext's Markdown** (its format 1.3), so that a paired or exported file means the same to both programs.
`crates/panda-core/src/notebook/` is a port of Jupytext's rules, tested against its output (`tests/notebook/`).
The header names no `jupytext_version`: Panda is not that program.

The file is read by a scanner that keeps where each value is, nbformat 4 only.
**Putting a text back** (`Notebook::with_text`), numbered because the code cites them:

1. The notebook's own text gives the file's bytes, untouched.
2. The text's cells are compared with those read from the notebook's own text; a cell that did not change is kept whole.
3. The others are matched to the notebook's as `jupytext --update` matches them.
4. A matched cell is rewritten only where its reading differs, in the cell's own style, its metadata key by key.
5. A new cell is written like its neighbours, with no outputs; a removed cell goes with its outputs.
6. The notebook's metadata changes only where the header did.
7. Every save reads back what it wrote and checks that its cells are the text's; if not, nothing is written.
8. **The guard**: before an edited text is put back, the notebook's own text is, and must give the file itself; if it does not, nothing is written, and the person is told.
9. **An edit inside a misread run**: some cells' lines make the reading take their neighbours into them (an open `'''`, an open fence); an edit there is refused, with the cell to repair named.
10. **A written cell must read back as written**, or nothing is written.
11. **A cell the edit did not reach is never dropped.**

### Where Panda differs from Jupytext

- What Jupytext's own round trip changes (carriage returns, open strings, a bare `%%`), Panda keeps.
- Metadata is written only where the text changed it, and Jupytext's own bookkeeping keys never into a notebook.
- A first raw cell that is YAML goes into the header only when the header would read it back whole.
- Not followed: `comment_magics`, `custom_cell_magics` and Jupytext's configuration files.

### Twins

Two cells of the same text are told apart by place: a cell kept whole stays itself, outputs and all, even when a copy of it is put before it, where Jupytext gives the copy its outputs.

## Notebooks in the editor

- **The text and its carrier**: beside the text the core keeps the notebook read from the file; a save puts the text into it.
  A change from outside is merged by its text, and the new file becomes the carrier, so the outputs shown are its own.
- **Every version in the history is the file's bytes.**
- **The Markdown cells are one document**: footnotes and reference links are shared between cells, while an open fence or list ends with its cell.
- **Outputs are untrusted.**
  In the editor every string of one is text and an image comes by its hash from `/output/`; HTML is in the preview only, in the frame that runs nothing.
  They are never run, but by the person's act ("Live outputs").
- Outputs are sent once each, by hash: typing sends none again.
- A notebook is opened up to 64 MB (`NOTEBOOK_MAX`): a save holds about eight times the file.

### A save that would take outputs away waits

While a fence is being typed in a Markdown cell, the code cell after it is read into it, and a save would write a notebook without that cell's outputs.
So a save that would take outputs away waits until the text has been quiet for 9 s (`LOSSY_PAUSE`), or the last page leaves; the typing is in the journal meanwhile.
A fence still open then is refused rather than written (rule 11 of "Putting a text back"), and the page names the cell.

# Trust, and code that runs

## Trusting a library

Trust is decided once for a library, on this device, as VS Code's and Zed's restricted mode: a question at every notebook would teach people to answer yes.
**Every library opens restricted, and nothing asks when it opens.**
A shield beside the note's name opens the choice; what is held back says so in its place, once, with the way to trust.

**Restricted means**: no kernel, no cell's own scripts, no program or script of a site, no repository read.
**It does not touch** reading, writing, history, search, outputs shown as they are in the file, or figures drawn as pictures by Panda's own library.

**The gate is one place**, `panda_server::trust::Gate`: it reads the list again each time it is asked, so a list changed since, or another folder put at the library's path under a running server, is seen at once.
Restricting refuses whatever is asked next, and ends the Site view's page and worker and a notebook's connection.
The page's side is `ui/src/trust.ts`, a courtesy: a request made by hand gets the same refusal (`restricted`).

**Where the decision is kept, and by what.**
In `trusted.json` in the data folder: a list of places, each the library's **canonical path** and its **folder's identity** (inode, and birth time where the file system has one).
Nothing in the folder is read: a cloned repository cannot say it is trusted.

| a folder that would inherit another's trust | gets | why |
|---|---|---|
| a copy, its `.panda/library.toml` with it | restricted | another path; the identifier is never asked |
| the library moved | restricted where it is now | another path |
| a link to a trusted library | trusted | judged by what it resolves to |
| a trusted path turned into a link elsewhere | restricted | another folder |
| **a folder put at a trusted one's old path**, a repository cloned again | restricted | another inode and birth time: this is how a hostile folder arrives where a trusted one was |
| the library moved away and back | trusted | the same folder |

The identifier was considered as the key and left: anyone can copy it.

**The list's rules** (`panda_core::trust`): written under a lock, atomically, mode 600; read only when it is a plain file, not writable by others, at most 8 MB and 1,000 libraries, and JSON of its shape.
**A list that cannot be believed trusts nothing**, and says so.

Drafts, the applications' own folder, is a library as any other: restricted until trusted, since a draft may be pasted from anywhere.
A file opened alone is never trusted.
`panda serve --trusted` trusts the folder for that run, by the person's act at their shell; it is never written to the list.

**Threat model.** An untrusted document or folder is held by restricted mode, the sealed frames and the bounds.
Trusting a library says its code may run as the person's own; what a kernel or a site's filter does then is theirs.
**Restricting again is not a rescue**: code that was trusted has already had its chance, so how fast trust is taken back defends nothing.
Known limits, not faults to fix: a cell already running goes on in its Jupyter server, a reconnection to a kernel looks at trust when it ends, and a git sync under way finishes.

## Power mode: a Jupyter server

A notebook's cells run through a Jupyter server **the person names** by address and token, typed for each connection.
Panda launches no kernel server, manages no environment and installs no package.

- **The core is the client**, so the page's policy stays closed: REST and the kernel's WebSocket, the token in the `Authorization` header only.
- **Nothing runs without a person's act on that run**: not on opening a notebook whatever its metadata says, not on a page's reconnection, not after a restart of the server.
- One cell at a time, so the core always knows which cell is running: the next is sent after the `execute_reply` and `idle`.
- "Run above", "run below" and "run from here" (`kernel-run`'s `from`) queue the code cells before the cursor's cell, after it, or it and those after: the core's choice, of the cells it saved. A cursor between two cells is before the second. Like "run all", an error leaves the cells after it unrun.
  They are in the command list and in the menu of a cell's control (a right-click, the menu key, a long press), which shows with markup hidden; no key is bound.
- The kernel is the one asked for, else the notebook's own if the server has it, else, for a notebook that names none, the server's default; else the answer lists the server's kernels and nothing is started.
- "Disconnect" leaves the kernel running on its server; "shut down" stops it.

**The credential's rules.**
Held by the notebook's session in memory (`protocol::Secret`: `Debug` never writes it, its bytes are overwritten when dropped).
Never in an address: one typed with a `?…` is refused.
Never in the settings, the data folder, the journal, the history, a log, an error or an event; what the server says is never quoted, since it could echo it.
**Redirects are never followed**: the token would go with them.
`https` is verified by the system's TLS (`native-tls`), with no way to skip it.
The id a server gives a kernel is checked before its first use, since it goes into addresses.

**What a page can make the server reach.**
`kernel-connect` takes any address, so a page can make the server try the machine's network, and tell a few kinds of answer apart.
That is accepted because `panda serve` is one person's server; one shared by several should be the restricted build.

**A running cell is followed**, so an output never lands in another cell: a run is a job at its cell's place in the notebook the next save writes, carried through every change by the matching that keeps a cell's outputs (`Saved::from`); a change from outside finds the cell by its identifier.
Outputs of a cell removed are dropped, and the person is told once.
Outputs are put in at most every 250 ms, saved when a cell ends and every 10 s while one writes.

**Bounds**: 1 MB and 30 s for a REST answer (120 s for a start or a restart), 10 s to connect, 16 MB a message, 8 MB and 2,000 outputs a cell, 200 kernels listed.

**After a restart** no cell is sent until the connection is heard to receive the new kernel: Jupyter answers the restart before its own subscription to the kernel's outputs is in place, and a cell sent at once lost them.
So the session sends a `kernel_info_request` every 500 ms until an IOPub message answers one.

**The restricted build** (`--no-default-features`) has no network client; `hello` has no `power`, and every `kernel-*` request is refused in words.

## Filters in a sealed frame

A pandoc filter built as WebAssembly (`wasm32-wasip1`: a program that takes a document's JSON and gives it changed) can be run by the page, on every platform alike and with no pandoc (`ui/src/runner.ts`).
The preview's filters run so ("Filters in the preview").

- **Where.**
  A Worker of one hidden frame, `sandbox="allow-scripts"`, made when a filter is first run.
  The frame's policy (`RUNNER_CSP`, and its own `<meta>`) allows its one script, WebAssembly and that Worker; no request of any kind.
  The Worker inherits it.
  The page talks to the Worker through a port of its own, which the frame hands over: a message through the frame would wait for the page's thread once more each way.
- **What a filter is given.**
  Its arguments and environment, the document on its input, an output, and an error output of which 64 KB is kept.
  No file, no folder, no network.
  Its clock and its random numbers are always 0, so the same note gives the same page.
  A program that imports anything but WASI's functions is refused before it runs.
- **Its bounds**: 10 s for all the filters of one run, 512 MB of memory each, 256 MB of output.
  A web engine takes a memory's bound only from the module, so it is written into the module's bytes (`wasmmemory.ts`); a module of shared or 64-bit memory is refused.
  A run that takes too long is ended with its Worker, which the frame does, so the page never waits; the next run has a new one.
- **Its output is a stranger's**: bytes, which whoever asked for them has to doubt as a note's own.

`runner.spec.ts` builds its programs byte by byte, good and hostile (an endless loop, all the memory there is, output without end), and tries a script's ways out from a Worker of the frame.
Not tried: a real iPhone, and Lockdown Mode, which has no WebAssembly.

## Plotly figures as pictures

A figure's output is data (`application/vnd.plotly.v1+json`); it is drawn by Panda's plotly.js and shown as a picture, in both panes, in any library, since no code of the notebook runs.
Until it is drawn its place holds its size; when it cannot be, a sentence says why.

- **The frame**: plotly.js runs in one hidden frame of the page with `sandbox="allow-scripts"` and no origin.
  Its page is a file of the build with three inline scripts, run by their hashes under its own `<meta>` policy and the server's `FRAME_CSP`; it can fetch nothing.
  Not a `srcdoc` frame, which would inherit the page's policy.
  The bundle is plotly's `strict` one, which needs no `eval`, with the coarse map outlines built in; map tiles and detailed outlines are said, not drawn.
- **Messages**: the page hands over the JSON's text, which only the frame parses, and believes only an answer of one shape from that window for the figure being drawn, with an SVG within 64 MB and a size of 10 to 4,000 pixels; reasons come from a list, the sentences are the page's.
- **The picture is cleaned** (`svgclean.ts`).
  A `blob:` address is of the page's origin, and opened as a page of its own an SVG is a document that runs scripts.
  So the SVG is parsed inertly and only drawing is kept: listed elements, no script, `foreignObject`, animation, style sheet, handler or link, no address but a fragment or a raster `data:`, no function but a listed few.
- **Lazily, nearest the screen first**, one at a time, and only when no key was pressed for 300 ms, so a notebook of 200 figures opens as one of five.
- `FIGURE_MAX` is 16 MB of JSON and `FIGURE_TIME` 15 s: within the first, every figure measured was a picture within 5 s, and the second is three times the slowest; a frame that does not answer is thrown away and made again.
- `HTML_MAX`, 1 MB for one HTML output: at 5 MB a table stopped the page for most of a second.

## Live outputs

Still pictures by default, **one output live at a time, on a click**, in a panel over the preview, which still runs nothing.

- **A plotly figure**, in any library: Panda's own plotly.js with its interactions, in a second frame of the figures' sealed page.
- **A cell whose outputs bring their own scripts**, in a trusted library only: the cell's outputs, all of them, in order, after the loaders of the cells above (a library loaded by one cell and used by the next).
  `GET /live/PATH?cell=N&hash=H` gives them, asked only by the page, refused by the gate in a restricted library before anything is read, within `LIVE_MAX` (16 MB).

**The scripts frame** (`ui/frame/live.js`, `LIVE_CSP`): `sandbox allow-scripts` and nothing else, so no origin, storage, popup, form, download or dialog, and a `Permissions-Policy` that grants nothing.
Inline scripts and `eval` (vega needs it) may run; scripts, styles and fonts come from a short list of CDNs that notebook libraries name, images from those and two map tile hosts (`library_hosts!` and `tile_hosts!` in `lib.rs`).
**No `'self'` and no `connect-src`**: nothing of this server and no connection anywhere.
The list adds no power (inline code may be anyone's already), only places to fetch from; each listed host learns what was asked for.
The referrer is the origin when the page was reached by a loopback name (some tile servers refuse without one) and nothing otherwise.

The page believes three messages of it: `ready`, `shown`, `escape`.
The frame is removed when the panel closes, when another opens, and when the library is restricted again; nothing opens live by itself, so a tab frozen by an endless loop can be closed and opened again.
`LIVE_TIME`, 15 s, is when the panel says that nothing has shown yet.

# Git

## Git in Panda

Sync is git's features run in order, so there is one engine, in the core, used by hand first.
What works on which platform is in `STATUS.md`; automatic sync, and sync on iOS, are not built.

Decisions, numbered because the code cites them:

1. **The engine is libgit2**, through `git2`, built in on every platform with **no network of its own**: neither HTTPS nor SSH is compiled.
   (gitoxide cannot push; its licence is decision 9 of "Decisions".)
2. **No pasted token.** SSH only.
3. **In the applications the transport is `russh`**, registered under libgit2, one connection for a whole sync.
   libssh2 was measured against it: larger, with an OpenSSL to keep patched, and its signing callback is unsafe code.
4. **One key of Panda's a user**, Ed25519, in the Keychain where the build has one.
5. **The server writes to a repository only when started with `--git`**, and a page cannot turn it on.
   Its transport is then **the system's `ssh`** in batch mode: Panda never reads, asks for or stores a key or a passphrase of the person's.
6. **By hand by default.** An automatic sync may only be the default where the repository is one Panda cloned itself.

The rules:

- Nothing is done while another git holds a lock or is in the middle of a merge or a rebase.
- `.gitignore` is honoured, hooks never run, submodules are left alone, Git LFS files are shown as the pointers they are.
- What was made outside Panda or already sent is never rewritten; a push is never forced.
- A repository in a folder that iOS coordinates (iCloud Drive) is left alone, and Panda says why: two programs moving `.git` at once is how repositories break.
- **No conflict marker is ever written into a note.**
- Files are written by Panda, not by libgit2's checkout, which knows nothing of an open note's typing or the History.
- There is no staging area: a commit takes every change, or the notes ticked.

### What git holds, and what it does not defend

Git is read only in a trusted library, and a server a person pulls from can replace every note in one honest commit. So the line is:

- **Always held.** No program is run from a repository or a server.
  Nothing is written outside the library and Panda's data folder.
  No note is lost to a crash, a kill, or two things working at once.
  Memory and time are bounded where it is cheap.
- **Not defended.** A server, or a `.git` folder the person chose to trust, changing what is in the library or the remote within those bounds: its content, a change made where the person does not look, a repository left in a state git calls broken.
  A finding of that kind is a known limit, not a fault to fix.

### Reading a repository

`panda_core::git` is the one place that calls libgit2; the server's `git.rs` runs it on **one thread a library**.
The page shows the branch and its state, the files' marks (VS Code's letters and colours), a note's changes beside its text (compared in the page, line by line, against the last commit: `gitgutter.ts`, `linediff.ts`), and the note's commits among its saves in the History, followed through renames.

- **Nothing is written**: the status is told not to refresh the index; `.git` is the same byte for byte after any reading.
- **No program runs**: libgit2 has no hooks and runs no external diff, textconv, editor or pager, and no filter unless one is registered (none is).
- **Paths from the repository never reach the file system**: they are matched as strings against the library's own list.
- **libgit2's ownership check is on** (git's `safe.directory`).
- **A repository whose root is above the library** is asked about the library's folder only.
- A text in a commit is read only up to the size at which Panda opens a note, its size taken from the object's header first.
- Changes are gathered for 100 ms, and two readings are at least 200 ms apart, or twice the last reading's time: what changed in 20,000 notes takes about 30 ms, so at most a fifth of a core.

**Which repository is the library's** (`own_gitdir`, at `find` and again before every write).
`.git` a folder must be the git folder and its own common folder.
`.git` a file must name a git folder **outside the working tree** that names this one back: a linked worktree's (`<common>/worktrees/<name>` with its `gitdir`), or a submodule's (`core.worktree`).
`.git` a link is refused.
Otherwise a folder could name another repository of the person's and have a commit written into it; then no git is shown at all, and why is said once.

### Commit and discard

`git/write.rs`. As `git commit --only PATHS`: the chosen notes as they are in the working tree, the rest of the index untouched. In this order, each step's kill tested:

1. **objects**: a blob a note, the tree, the commit, referenced by nothing yet;
2. **the index's lock**, git's own `index.lock`, made exclusively, the changed index written into it;
3. **the branch**, moved by compare-and-swap from the commit read at the start;
4. **the index**, the lock renamed over it, the folder flushed.

libgit2 is told to flush what it writes, as git's default does not for loose objects.

**Refused, in a sentence**: no branch checked out; a merge, rebase or the like under way; a lock; `commit.gpgSign`; no identity; an empty message; a conflicted file; a note that is a link or under one; a file over 64 MB, or over 8 GB together; a file git would change on its way in (a filter such as LFS's, `working-tree-encoding`, `ident`, line endings to convert); more than 100,000 changes; a split or sparse index; a link at any place a commit writes (`confined`: the branch's file, the logs, each `objects/XX`), which could lead into another repository.
Files a sparse checkout left out are not removals.
Names a page sends count only where they are in the core's own listing.

**A discard** writes nothing in `.git`: a changed note's text becomes the last commit's as a restore does, what it held kept in its History; a new note goes to the trash; a removed one is made again.
Refused when git staged something else for the note, or git would change the file on checkout.

**The time allowed** is set once the core has sized the work itself (10 s, 5 ms a note and 60 ms a MB, about four times what was measured), so an honest large commit is never taken for git that does not answer, and a page's list never sets it.

**Who commits**: git's own configuration as Panda can read it, else `"git": {"name", "email"}` of the person's settings file (a sandboxed application cannot read `~/.gitconfig`).
Never from a page or a library; Commit… says which.

### Sync

`git/sync.rs` and its transport `git/ssh.rs`: fetch, bring in, push, as one Sync now, on the library's git thread.

**The transport.**
Panda registers a subtransport for a URL of its own, `panda-ssh://library-remote`, so the remote's address never reaches libgit2's URL handling; a repository that rewrites that URL is refused.
With the system's `ssh`, each connection is one child in a process group of its own, with a cleared environment, `BatchMode=yes`, and agent, X11 and port forwarding and local commands off; `ssh` is found once, at the server's start, on absolute folders of the process's `PATH`.

**The address**: `ssh://[USER@]HOST[:PORT]/PATH` or `[USER@]HOST:PATH`, of listed characters, never starting with `-`; the path is quoted for the remote's shell and may hold no quote, `!`, `\`, `%` or control character. Everything else is refused (`file://`, `https://`, `ext::`, a local path).

**The configuration**: what would change which program runs or where git pushes is **refused, not ignored**: `core.sshCommand`, `pushurl`, `uploadpack`, `receivepack`, `proxy`, a matching `insteadOf`, several URLs, another push remote.
A page sends no address, branch or option: `git-sync` has no fields.

**Fetch.** Only the upstream branch.
libgit2 checks each object's hash and nothing else, so Panda checks what git does: every object reachable from the new commit is there and of the kind that names it.
Only then does the tracking reference move.

**Bring in.** A fast-forward, or a merge commit; never a rebase.
Different lines are merged (rule 6's merge).
The same lines, or not text: **what came keeps the name, and this device's text is saved beside it** as `NAME (conflict, DEVICE, DATE).EXT`, in the merge commit, with a notice that stays.
Removed on one side and changed on the other: the changed one is kept.
A change not committed where something comes refuses the sync, whole.

**Nothing is written half way.**
Everything that could refuse a write is asked before the first one: names, links, folders, the disk's longest name and path, room, permissions, files git would change on their way out by the attributes here *and* those coming.
Then the merge's objects; a journal; the files, each atomically; the index; the branch, last, by compare-and-swap; the journal removed.
The next Sync now finishes a sync killed at any step.
**The journal is `git-sync.json` in Panda's data folder**, never in `.git`, where anything that writes the library could plant one; without a data folder there is no sync.
One that is lost heals: a file that already holds what comes is not a change.
**A note saved while the sync writes it** goes through the conflict rule too, never skipped.

**Push.** The one branch to its upstream, only when the remote is still what this sync fetched; if it moved, the sync brings in once more, once.

**Bounds**: a connection ends when nothing moves for 30 s, when after 5 minutes it averages under 16 KiB a second, or past 2 GiB.
There is no limit on a whole sync, since an honest slow line must be able to finish; the person can stop it.

### Panda's own SSH

`git/own.rs`, `git/hosts.rs`, `git/key.rs`, the feature `own-ssh`: the applications' transport, with the same address rule, refusals, bounds and stop.

- **One request a channel**, `exec` of `git-upload-pack` or `git-receive-pack`; no shell, environment, agent or forwarding is asked for, and channels the host opens are refused.
  Every byte is counted at the socket.
  The exit status is not believed, only the pack and its check.
- **Only modern algorithms** (`own::preferred`): `mlkem768x25519` and `curve25519` key exchange, `ssh-ed25519` and `rsa-sha2` host keys (never SHA-1), `chacha20-poly1305` and AES-GCM.
- **A host's key is trusted on first use, by an act**: the sync stops before anything is sent, the page shows the fingerprint, Cancel is the default, and the answer counts only for the host, port and fingerprint shown.
  Known hosts are `ssh/known_hosts` in the data folder.
  A changed key is refused in words, and nothing there accepts it: the host is first forgotten, by a separate act.
- **GitHub's keys are built in** and never asked about.
  `node scripts/github-host-keys.mjs` compares them with GitHub's list: run it with each release.
- **Panda's key** (`KeyStore`): made at its first use, its private half never sent to a page, logged, or written in a library.
  It is in the Apple Keychain (`panda-keychain`), and **only the Keychain's answer that this build is not signed for it (-34018) chooses a file** instead (`FirstOrFile`): `ssh/ed25519` in the data folder, mode 0600 in a folder of 0700, read without following a link and checked on the open file.
  A reading cannot tell: a build not signed for it is answered "not found" on reading and refused only on adding, so the first use asks to add.
  A build that has a Keychain never reads the file.
  On Windows and Linux it is that file always.
- The page's place for it, the command "Git: Panda's SSH key…", shows the public half, a restricted `authorized_keys` line, and the hosts known.

`~/.ssh/config` is not read, and there is no ECDSA host key, passphrase or second key.

### What a hostile repository can do

In a trusted library, still: the most it can do is keep **one thread stuck, until Panda is quit**.

- **One thread a library touches libgit2**, for readings and requests alike; nothing else waits on it, a save least of all. At most 64 requests wait.
- **A budget and a latch**: a piece of work still going after 10 s makes that folder's git not answering for the rest of the process's life, and the pages are told.
  The time is counted in ticks seen, not since the start, so a suspended process is not latched.
  It is far above any honest reading (36 ms for 20,000 notes), since latching one would last.
- **libgit2's memory** (`panda-gitmem`): its allocator refuses any one allocation past 65 MB (`ALLOC_MAX`: the largest object Panda reads, and a little).
  A small object can be a delta of a base of gigabytes, and libgit2 reads bases whole.
  It is set once for the process, in `git::find`, the only place a repository is opened.
  The one honest file refused is one past 65 MB under a text filter that was only touched; the message says that `git status` mends it.
- `HEAD` and the index are read only if regular files, `HEAD` at most 8 KB: a named pipe would never answer.
- The marks are at most 100,000 or 8 MB of names; a page of commits walks for at most 2 s, then offers more; a commit's lines are shown up to 20,000; renames are looked for by likeness among at most 1,000 files.

# A site's page

## Plugins

A plugin is a conda package with a pandoc filter in it (`share/pandoc/filters/NAME.wasm` or `.lua`), and no more: no script, no manifest of ours.
A library's plugins are a **pixi environment**, `.panda/pixi.toml` and `.panda/pixi.lock`, in pixi's own formats: pixi reads and changes them too.
`crates/panda-plugins` has all of it but the network and the page; the server's `plugins.rs` fetches, asks the core what is allowed (`allowed.rs`) and hands a filter to the page (`plugins.ts`, `filtering.ts`).

- **Every note's preview goes through them**, in the order of `pixi.toml`, then through pandoc-xref when the note asks for numbers ("Filters in the preview").
  Not in a para site, whose `parasite.toml` says its pages' filters.
- **Allowed on this device, by digest**: `DATA/plugins.json`, for all its libraries, kept and doubted as the list of trusted libraries is, and a list of its own.
  What the person adds here is allowed by that; so is the next version of an allowed one, when they press Update and it comes from pandoc-forge.
  What came with a library is not, trusted or not, and the status line says so once.
  So a `git pull` brings no new code into use.
- **Nothing is fetched that was not asked for**: opening a library reaches no network, nor does showing its plugins or removing one.
  A package missing from the store is fetched when the person switches it on.
- **Refused before anything is written**: a package without a filter, one whose filter is in Lua (which needs pandoc), bytes of another digest.
- What there is to add is the channel's index: what names a `pandoc-api` and can be chosen for the platform.
  The index has no descriptions; prefix.dev's API gives a channel's in one request, and without its answer the names stand alone.
- The files are looked at again at each rendering (four times and sizes), so a change by pixi or git is followed.
- Not in the Android application, whose build has no TLS.
- **Not yet**: Lua filters, filters that move blocks, and trusting a filter's output, which nothing asks until a page made with a library's trust goes through one.

- **One platform, `wasi-wasm32`**, conda's name for WebAssembly outside a browser: only `noarch` packages can be chosen for it.
  So what is locked is the same on every device, and a filter that needs Python or a program cannot be chosen.
- **Resolved by pixi's own solver** (`rattler_solve`, `rattler_conda_types`, `rattler_lock`; not its installer).
  A version order, a match language and a lock format of our own would be a package manager to keep up.
- **All agree with Panda's documents**: every package of pandoc-forge names the `pandoc-api` it can work with, and each solve is held to the version Panda's own documents have.
  A lock file made elsewhere is held to the same (`Lock::agrees`), and to what `pixi.toml` asks for.
- Adding a plugin leaves the others' versions; raising them is a thing of its own.
- **What Panda did not write it does not change**: a `pixi.toml` with tasks, features or more platforms is read, and is pixi's to edit.
- **The store** is a folder of the application's data, one a device, with each package as it was fetched, named by its SHA-256.
  Nothing is unpacked there, so the one digest says all of it; it is hashed whenever it is read.
  One that no library asked for in 90 days is removed: it can be fetched again.
  There is no prefix and there are no links: a filter is run from its bytes.
  So one library cannot change what another runs.
- Everything read is a stranger's: sizes are bounded, only https addresses with a SHA-256 are taken, and no name in a package becomes a path.

## The Site view

A second view of a note that is in a **para site** (a folder with a `parasite.toml`): the page [parasite](https://github.com/ickc/parasite) makes of the note's text now, saved or not, with the site's theme, filters and links, and behind it the whole site as saved.
The preview is not changed and stays the same for every note.
A notebook has the view too, with its page as saved ("A notebook's page"); no other kind of file has it.

**Finding and opening.**
The site is the nearest folder at or above the note, within the library, that holds `parasite.toml`.
It is opened at the first Site view of one of its notes, again when the editor saves a file of the site that is not a note, and when the library's trust changes.
Its cache is in the data folder, and so is what is built of it; its own output folder is never written.

**Rendering.**
500 ms after the last change; **one render at a time a site**, the newest text waiting and older ones dropped, so a slow page throttles itself.
A render past 10 s is stopped and said, the last page staying; a worker's first page has 120 s.
The text whose render was stopped is not made again at the end of a build that ran beside it.

### The whole site

`site/whole.rs`, `Slot::build` in `site.rs`.
The note's page comes first and waits for nothing.
Then the whole site is built behind it into the cache's `output` folder, and built again 2 s after the last save in the site (`SITE_BUILD_PAUSE`), at a new Site view of it, and when it is opened again.
para writes only what changed.

**Why a build and not pages made when asked for**: a list of posts, a tag's page, a sidebar and search need every page read, which is most of a build's work.
First builds, on 32 threads trusted and 16 restricted:

| site | trusted | restricted, pandoc compiled before | nothing changed since |
|---|---|---|---|
| 55 sources, 72 files of search | 2.4 s | 2.6 s | 0.1 s |
| 90 sources, 261 images | 2.4 s | 3.5 s | 0.4 s |
| 127 sources | 1.2 s | 1.7 s | 0.02 s |
| Panda's manual, 11 sources | | 0.4 s | |

- **A build opens the site anew and takes the old one's place when it ends**, so that no page of the note's waits for one, and the note's page then has the new build's lists and links.
  It is made again only if the build wrote something, and sent only if it differs.
- **What is served from it**: whatever para's `resource` does not name (a sidebar's file, the graph's data, search), and a page shown in the frame that is not the note's, under the same policy and with the same script as the note's.
  Nothing left by an earlier run is served before the first build ends; a page's request for such a file waits for that, 10 s at most.
- **A link to a page only the build makes** is followed in the frame (`site-link` answers `page`), with a strip above it: the way back and the address.
  A link to a note opens the note.
  Followed before the first build ended, it opens when that ends.
- **A page that fails stops no other**: it is said, and the rest is there.
- **A build past 10 minutes** (`SITE_BUILD_TIME`) is stopped with its worker, and none is started until `parasite.toml` is saved: it is for a filter that never ends.
- **A restricted library's search finds nothing**: Pagefind's scripts are files of the output, where a site can put files too, so the rule of "Scripts in a restricted library" refuses them.
- **Disk**: a copy of the site's output, with its static files, in the data folder.

### A notebook's page

`Slot::built_page` in `site.rs`.
A notebook's page is **the file the last build of the whole site made of it**, not a preview of its text: typing sends nothing and renders nothing, and the page comes with the build after a save, the editor's or another program's (Jupyter's).

- **Why the built file**: para previews a notebook from its JSON, which the text being edited is not, and the build that follows a save makes the page anyway, so a preview of the saved file would make it twice.
  And only a build knows that a notebook is a draft.
- **Before the first build ends** there is no page, and the view says that the site is being built.
- **No page** is said with the reason: para's words where the build failed on this notebook, or that the site does not publish it (a draft, or one the config leaves out).
  The last page made stays.
- The rest is a note's: the frame and its policies, the capability, the links, the changed blocks, the headings.
  That it is the page as saved is in the globe's tooltip.

### The worker

`panda-site`, a program beside `panda`, started with the library's trust and no secret, no socket and a bare environment.
It alone links libpandoc.
It speaks frames on its standard input and output (`site/wire.rs`), which it first moves to descriptors of its own, so that nothing a filter prints meets a frame.
It is killed, with its process group, when a page passes the limit, when the trust changes, 60 s after the last view (`SITE_IDLE`), and when the server ends.
One worker a library, not a site: pandoc's wasm module is loaded once a process.

Its temporary folder is its own (`panda-site-…` in the system's, the person's alone; `TMPDIR`, `TMP` and `TEMP`, on every system: Git's tools and Python read the first on Windows too), and its filters'.
pandoc writes the note's text there and removes it at the end of a call, which a killed worker never reaches, so the server removes the folder once the worker is dead, however it ended; a server that is asked to stop waits for that, for the workers it stopped earlier too (`END_TIME` at most).
A server killed outright leaves the folder to the system's own cleaning.

### Preparing

A restricted library's pandoc runs as wasm, which has to be compiled for the machine once: 7 to 9 GB of memory and 12 s to some minutes, whatever the settings.
So `panda-site --prepare` does it in a process of its own before the first restricted worker, at the first restricted Site view and never before, and the page says so.
It is stopped at 10 minutes (`SITE_PREPARE_TIME`), about twice the slowest measured (270 s, a busy Mac), since one stopped keeps nothing.
Stopped or failed, the view says why, and it is tried again when Panda is started next: a worker started without it would compile the same over in the page's own time, at every page.
On Windows `panda-site` has mimalloc as its allocator: with the system's the compilation's threads wait for one another, 180 to 370 s on 4 processors where mimalloc's take 41 s (87 s on one).
A bundle may ship the module compiled.

### A site's environment

A site's programs (external filters, `pdf2svg`) are installed by a pixi environment beside it.
In a **trusted** library the nearest pixi manifest within the library is found by looking, pixi itself is never run, and nothing is ever installed; the environment's `bin` goes first on the `PATH` of the programs the site starts, with `CONDA_PREFIX` and the variables its packages declare as data (`site/env.rs`).
No activation script is run.
One not installed is said once.

### The frame

A site's page is the site's code: hostile in a restricted library, and never the editor's in a trusted one.
The frame is `sandbox="allow-scripts"` **without `allow-same-origin`**, said again in the page's own policy: an opaque origin, with nothing of the editor's in reach.

Its address is a **capability**, `/site/CAP/` and the page's own address, 128 random bits made when the view starts and dead when it ends or the trust changes.
It is answered outside the secret path, so it holds no secret, and grants only that site's files.
A `srcdoc` or `blob:` frame was refused: the first inherits the editor's policy and resolves no relative address, the second is of the editor's origin.

`site::serve_at` gives the page, with Panda's frame script first in its head, and the files `Site::resource` names.
A file is made canonical and, in a restricted library, must be within the site or its cache: para's own rule is the first, this is the second.

### The policies

- **Restricted**: every source is the capability's own path; no inline script, no other host, no frame, worker, object or form.
- **Trusted**: inline scripts, wasm (the site's search) and `https:` hosts too, as the live site has; still no origin, worker, form or plugin.

### Scripts in a restricted library

Only para's own scripts run, those `resource` gives as bytes.
Two rules, each enough alone: a request whose `Sec-Fetch-Dest` is a script's is not given a file of the site; and a file with a script's type is sent as `text/plain` with `nosniff`.

### Ways out

Tested in the three engines against a server that counts what reaches it, each guard also taken away to see the test fail.

| way out | stopped by |
|---|---|
| the frame sent elsewhere (`location`, a meta refresh) | the editor's own `frame-src 'self'`: a document's policy governs its frames' navigations, the frame's own cannot |
| `window.open`, top navigation, forms | the sandbox |
| pictures, media, styles, fonts, objects, frames, `fetch`, sockets, beacons, `ping` | the page's policy |
| WebRTC | no script of the site runs when restricted; `webrtc 'block'` where an engine has it |

Known: WebKit opens a connection, with no request, for `<link rel=preconnect>`; a name in a page may be looked up.

### The frame's messages

The site's scripts run beside Panda's and can post anything, so the page takes a message only from the frame's window, with the origin `"null"`, in one of a few checked shapes (`sitemsg.ts`), believes nothing the site could not say of itself, and follows a link only on the person's click.
Where the browser tells of no click, the link is not followed and the page says so, once for each page loaded, so that a script cannot fill the status line.

### The macOS application's worker and libpandoc

The bundle carries the worker (`Contents/MacOS/panda-site`), `libpandoc.1.dylib` (`Frameworks`) and `libpandoc.wasm` with its licence texts and, optionally, compiled (`Resources/libpandoc-compiled/SHA256.cwasm`); `crates/panda-app/site.sh` stages and signs them.
The worker is signed with entitlements of its own.
`cs.allow-unsigned-executable-memory` is needed by any wasm module wasmtime runs: without it the worker is killed at its first restricted page, and `cs.allow-jit` does not do instead.
Signed ad hoc, it also needs `cs.disable-library-validation`, since such a signature has no team.

**Under the App Sandbox no program of the library's can run**, by path and whatever its signature: only the system's folders and `/Applications` may start programs.
Lua and wasm filters run; an external filter of the site's fails in words.
The build outside the sandbox has no such limit.

## The Site view's page

`siteview.ts` (the view), `ui/frame/site.js` (the frame's script), `sitemsg.ts` (its messages checked).

- **The switch** is a globe beside the preview's, shown only where it works, remembered per library.
  The preview is kept, not shown, and filled from the newest rendering when it comes back.
- **Changed blocks only.** The frame keeps a parsed copy of the page last sent and compares the new one with that, never with the live page, which the site's scripts change.
  The run of children that differ is replaced, MathJax asked for the new nodes only, and an event `panda:replaced` sent for a theme's scripts.
  Another head or address, or a live page that no longer matches the copy, loads the page again at the same scroll.
- **Kept together by headings**: ids are explicit or by pandoc's `auto_identifiers` rule.
- **One address at a time**: the frame is given its next address once the last has arrived (its `load`, its script's `ready`, or 3 s).
  WebKit loses an address set while another is on its way, and the frame stays where it was, blank or on the old page, with nothing said: 20 of 4,233 tries, and none of 3,929 with the rule.
  Chromium and Firefox lost none.
- **Links**: a note or a notebook of the site opens in Panda (`site-link` names it), a page only the site's build makes shows in the frame ("The whole site"); other addresses open as the preview's do.
  The sandbox sends no form, so the frame's script tells a search box's address as a link's.

## The Site view in the App Store build

A store build may ship neither pandoc's native library nor a JIT entitlement, and wasmtime cannot run without a JIT.
WebKit can: it compiles wasm in its own process under its own entitlements.
So in the build `site-store`, para runs in the application's process and **pandoc runs as wasm in a web view that is never shown** (`site/store.rs`, `engine/`).

- **The engine page** is served under the secret, with a policy that allows its own scripts, workers and connections and `'wasm-unsafe-eval'`.
  It is given a call at a time from a queue (`parasite::webview::Broker`); para's thread waits on it with the worker's limits and answers its requests for files or for steps of para's own meanwhile.
- **The note's page goes before the site's build here too**, though both have the one engine: a page's calls, and a site's opening, are made in `Broker::first`, and a build's wait until it ends.
  So the note's page waits for the one call that runs, which is not stopped.
  First in, first out, it waited at each of its two calls or more for one call of every thread of the build: 45 calls of a build of 24 posts on 32 threads (`a_notes_page_goes_before_the_builds`).
  On a Mac, a word typed in a site of three posts showed after 6.1 to 6.7 s then, and after 1.0 to 1.2 s before there was a build behind the page.
  A build has its turn between two pages, a call at least, so it ends while someone types; its calls do not fail for having waited.
  A call past its limit ends the page's Worker, and a new one starts from the compiled module.
- **What pandoc can reach**: a read-only `/` that is the server's, through the page's Worker; in a restricted library only the site's and the theme's folders, links resolved.
  Writes go to memory.
- **A site whose every page goes through a program is not shown**, but said: in place of the page, which filters they are, all of them at once (a site is not mended of one to fail of the next), that this build cannot run them, and what the person can do.
  Its pages without the filter would be other pages than the site's.
  Those are the filters of `[read]` and of the profile `html`, the one the Site view shows; para names them as it opens the site (`Site::programs_left_out`), and nothing of such a site is built.
  A program of another profile, or one under `[filters]` that only the pages naming it go through, is a warning above the page, as in a restricted library; a page that names one is shown without it, under that warning.
  For `pandoc-xref` the remedy is in the site: para has it built in (`{ builtin = "pandoc-xref" }`), and that runs here and in a restricted library.
- **`ENGINE_IDLE`, 10 minutes**: the engine is kept that long after its last site, since WebKit keeps no compiled module between web views and a new one takes 2 to 3 s; idle, it holds about 600 MB.
  Its window is made with background throttling off, or WebKit suspends it.
- **libpandoc.wasm is not in the bundle but fetched, once**, at the first Site view (`site/fetch.rs`).
  It is GPL, which the store's terms do not allow to be distributed through the store.
  The release workflow fails if the built application holds it, by its name or as any large wasm module (`site.sh no-pandoc`).
  `PANDA_LIBPANDOC_WASM` names one to use instead, for tests.
  - **One file, pinned**: the conda package `libpandoc-wasm` on pandoc-forge, whose address, size and SHA-256 are constants of the build (`PANDOC`), so the channel's index is never read and the channel cannot give another file.
    The digest is checked before anything is unpacked, and the wasm's own after.
    A new libpandoc changes the constants with `scripts/libpandoc.sh`.
  - **Kept in the caches' folder**, written beside its place and renamed into it; the files of other versions, and what a crash left half written, are then removed.
    The kept file's digest is looked at once a process, before its first use: 28 ms for its 62 MB on a desktop (37 ms the first time), beside the 2 to 3 s that compiling takes.
    Without it, a damaged file would fail at every start, with nothing the person could do.
  - **What failed is said in place of the page**: the server not reached, the file not there, the download broken off, another file than the one expected, the disk full.
    Beside it is **Retry**. Nothing else tries again but choosing the Site view anew: not typing, and no timer.
  - **Once for the process**, whose windows are each a library with a server of its own: a second Site view waits for the first one's fetch and has its answer.
  - There is no progress bar, no mirror and no resuming: it is one download of about 17 MB.

# Words, tests and releases

## Calling it a library

**A library is a folder you open in Panda.**
It is the word in the interface, the code and the protocol; "folder" stays where an action is the file system's.
The folder's own file was `.panda/vault.toml` in early builds: it is read by that name when it is the only one, and renamed.

**A library's folder removed while it is open** comes back with the next save, as in VS Code: the typing is worth more than the removal.

## Testing and the loop

- **`scripts/ci-local [lint] [test] [ui] [licences]`** is what the checks are; it runs on Linux with no network but the package managers'.
- **`.github/workflows/ci.yml`** runs on GitHub what needs no container: the Rust tests, the Site view's among them, on linux-64, linux-aarch64, osx-64, osx-arm64, win-64 and win-arm64 (there with the worker of x86_64); `lint` and `ui` on Linux; clippy on Windows and on a Mac, with the applications' of each, and the Linux application's.
  The browser tests and the licences stay local. No test there bounds a time on an Intel Mac, whose runners are slow.
- **`.github/workflows/ios.yml`** builds the iOS application on a Mac when what it is made of changes: for the simulator, where `scripts/ios-smoke` opens it once (it stays up, its server answers, its web view loads the page, a note made and typed into through the server is on the disk with those bytes, and the page shows it at the next launch), and for a device without signing, to know that it links.
  The build in the simulator has the `bench` feature, whose log is what the check asks. No test there touches the folder picker, another program's folder, or leaving the screen.
- **`.github/workflows/android.yml`** builds the Android application on Linux when what it is made of changes: an APK for arm64, kept as the run's artifact, and one for x86_64 that `scripts/android-smoke` opens in an emulator: what `ios-smoke` asks, a tap and typing that reach the file, leaving the screen and coming back with the file changed meanwhile, and Back.
  A picture of each step is kept.
- **Rust**: unit tests beside the code, the server's over real sockets and files (`crates/panda-server/tests/`), with the crash tests killing a real process between the steps of a save, a commit and a sync.
- **`ui/tests/`**: the page's modules that need no page, by Node.
- **`e2e/`** (`scripts/e2e`): Playwright in a container, in WebKit, Chromium and Firefox, against the release build. **WebKit leads**: Safari and the applications are the first readers.
  Safari gives a clicked button no focus and Playwright's WebKit does, so `focusrule.ts` puts Safari's rule on it.
- **The soak** (`scripts/soak`): hours of typing, dropped connections, reloads, tabs and another program writing, from a seed; every character typed must be in the file or in a conflict's copy.
- **Measurements** are tests run by hand, behind a variable (`TYPING_MEASURE=1`): **a limit is set from one**, just before the slowest engine becomes unusable, not by caution, and the test says where.
- What a test found that is not evident is a comment where it is mended.

The macOS, iOS and Windows applications cannot be driven on Linux: what can be plain Rust is in `panda_server::shell`, tested here, and GitHub's machines build each and open it once.

## Deployment

`panda serve LIBRARY` is one library for one person, on the loopback address, behind `tailscale serve`.
`scripts/deploy-dev` builds it and installs it as a systemd user service with no write access but to the library and the data folder; its places come from variables that the script lists.

## Releases

`.github/workflows/release.yml` builds every platform but iOS and Android on GitHub's own machines at each change of the code on main, and puts the files, with `SHA256SUMS` and an attestation of the build, on the pre-release `continuous`, once all of them are built.
Their names do not change, so an address to one of them keeps working.
Before a stable version there are no numbered releases.

- **`scripts/pack`** makes `panda` for the platform it runs on: one folder with the program, the page, the Site view's worker and its libpandoc, and the licences, which runs from wherever it is unpacked (a `.zip` on Windows, a `.tar.gz` elsewhere).
  It then tries what it packed, unpacked elsewhere with an empty environment.
- **Linux has two builds for each processor.**
  `panda-linux-x86_64` and `-aarch64` are compiled in `manylinux_2_28`, so that they need glibc 2.28 at most (an old floor costs nothing: a program uses the system's glibc).
  The `-musl` ones are compiled in `musllinux_1_2` and are dynamic programs, since the worker loads libpandoc, a shared library; they run on musl's systems only (Alpine and the like), with its `gmp` and `libstdc++`.
  `panda` and `panda-site` have mimalloc as their allocator there, musl's own making threads wait for one another (`panda-site` on Windows too, "Preparing"); the library crates choose none.
  The containers have no Node and no pixi: `scripts/build-release` compiles in them, `scripts/pack` packs outside (`PANDA_BUILT=1`), and `scripts/try-release` tries each tarball in plain containers (AlmaLinux 8 and 9, Debian 12, Ubuntu 24.04; Alpine for musl): the glibc floor, the libraries found, a Site view page rendered restricted and trusted, and a certificate that nothing trusts refused.
- **OpenSSL is built into Linux's programs** (`native-tls`'s `vendored` feature, on in `scripts/build-release` only): RHEL 8 has OpenSSL 1.1 and the others 3, and a program linked to one fails on the other.
  The certificates trusted are the system's store, found at run time (`/etc/pki`, `/etc/ssl`; `SSL_CERT_FILE` and `SSL_CERT_DIR` override it).
  Two costs: an update of the system's OpenSSL does not reach Panda, whose releases must follow OpenSSL's; and a system's own TLS policy (RHEL's crypto policies) does not apply, Panda asking for TLS 1.2 or newer itself.
  It is in `panda` only, never in `panda-site` (`scripts/try-release` checks): the worker loads libpandoc, which holds GPL-2.0-only packages, and OpenSSL's Apache-2.0 does not combine with those.
  rustls was not taken: `native-tls` stays the one interface, the system's own TLS on macOS, iOS and Windows.
- **The Mac application**, both builds, is opened once on the machine that built it (`scripts/mac-smoke`).
  It is built for Apple silicon and, the GitHub build only, for Intel Macs, on an Intel runner: two applications, not one universal, each with one libpandoc.
  The store's build is Apple silicon's alone.
- **The Windows and Linux applications** are packed by `scripts/pack-app`, installed and opened once: each installer on the machine that built it (`scripts/windows-smoke.ps1`), the packages in plain containers of the systems they are for, under Xvfb (`scripts/try-app`).
  They are asked what the Mac's is (`scripts/mac-smoke`): the page answers, a folder and a file given open, a second start joins the first, quitting ends it.
  The applications use the system's OpenSSL on Linux; the worker has none, as above.
- **The job that writes the release runs no code of the repository's.**
- `scripts/notices` writes the licences of everything a build carries.

The Mac applications are signed ad hoc until there is a Developer ID; the Windows installer is not signed.
