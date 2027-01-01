//! Protocol 0's messages (DESIGN.md, "The interface between `ui/` and the
//! core"), as types every carrier shares. The interface's TypeScript
//! (`ui/src/protocol.ts`) mirrors them by hand.
//!
//! Unknown fields are ignored, so that a field added later (the protocol is
//! additive) does not break an older reader.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::changes::ChangeSet;
use crate::keymap::KeyBlock;
pub use crate::kind::Kind;
use crate::style::Style;
use crate::user::UserSettings;

/// The protocol's version, sent in `hello`.
pub const PROTOCOL: u32 = 0;

/// One client's step: CodeMirror's `Update` without its effects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    /// The client's identifier, so that a client recognises its own updates
    /// when they come back (`@codemirror/collab`'s `clientID`).
    pub client: String,
    pub changes: ChangeSet,
}

/// Which cells a `kernel-run` takes, of the cell the cursor is in. A
/// cursor between two cells is before the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunFrom {
    /// The cells before it.
    Above,
    /// The cells after it.
    Below,
    /// It and the cells after it.
    Here,
}

/// What a client asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Request {
    Hello {
        id: u64,
        protocol: u32,
        client: String,
    },
    List {
        id: u64,
    },
    Open {
        id: u64,
        path: String,
    },
    Push {
        id: u64,
        path: String,
        version: u64,
        updates: Vec<Update>,
    },
    Pull {
        id: u64,
        path: String,
        version: u64,
    },
    Close {
        id: u64,
        path: String,
    },
    /// The whole rendering of a followed document again (a `rendered`
    /// event to this connection): for a page that got a patch of a
    /// rendering it does not have. `fresh`: the preview is made again, the
    /// files it includes read again, and sent as after a key.
    Render {
        id: u64,
        path: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        fresh: bool,
    },
    /// All the tokens of a followed document's styling again (a `styled`
    /// event to this connection): for a page that got a patch of tokens it
    /// does not have.
    Style {
        id: u64,
        path: String,
    },
    /// A file's versions in the history, newest first.
    Versions {
        id: u64,
        path: String,
    },
    /// One version's text.
    Fetch {
        id: u64,
        path: String,
        n: i64,
    },
    /// Makes an open document that version's text, as an update from the
    /// client `restore`.
    Restore {
        id: u64,
        path: String,
        n: i64,
    },
    /// A page whose typing cannot be pushed (its versions are not the
    /// core's any more) sends its text instead: `text` was made from
    /// `base`; the core merges it with the document as rule 6 merges a
    /// change from the disk.
    Merge {
        id: u64,
        path: String,
        base: String,
        text: String,
    },
    /// Makes a note at `path` (`.md` added when it has no Markdown
    /// extension; its folders made when they are not there), holding
    /// `text`; refused when anything is there.
    Create {
        id: u64,
        path: String,
        #[serde(default)]
        text: String,
    },
    /// Makes a folder at `path` (and the folders above it).
    #[serde(rename = "create-folder")]
    CreateFolder {
        id: u64,
        path: String,
    },
    /// Renames or moves a note or a folder; refused when anything is at
    /// `to`. A note keeps a Markdown extension (`.md` is added).
    Rename {
        id: u64,
        from: String,
        to: String,
        /// What becomes of the links to what moves (added 2026-11-26;
        /// `keep` when not given, as before).
        #[serde(default)]
        links: LinksMode,
    },
    /// Copies the file at `path`, as it is on disk (what is typed saved
    /// first), beside it: `a copy.md`, `a copy 2.md`…, never over anything;
    /// refused for a folder (added 2026-12-26). Answered as `create`.
    Duplicate {
        id: u64,
        path: String,
    },
    /// The renames that changed links and are not undone, newest first.
    Renames {
        id: u64,
    },
    /// Undoes the rename `n` (of `renames`): the item goes back to its
    /// old path and the notes whose links it changed get their old text
    /// there back.
    #[serde(rename = "undo-rename")]
    UndoRename {
        id: u64,
        n: i64,
    },
    /// Moves a note or a folder, with everything in it, to the library's
    /// trash (`.panda/trash/`): nothing is unlinked.
    Remove {
        id: u64,
        path: String,
    },
    /// The notes removed by Panda that are not there now, newest first.
    Removals {
        id: u64,
    },
    /// The lines of the notes that hold `query` (one phrase, case
    /// ignored), from a scan of what `list` gives (`search.rs`).
    /// The note's text in the last commit, for the changes beside the
    /// text (added 2026-12-03; DESIGN, "Git in Panda", "Reading a repository").
    #[serde(rename = "git-base")]
    GitBase {
        id: u64,
        path: String,
    },
    /// The commits that changed a note, newest first, a page at a time
    /// (`from`: the `next` of the page before; added 2026-12-03).
    #[serde(rename = "git-log")]
    GitLog {
        id: u64,
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<crate::git::Cursor>,
    },
    /// A note's text in a commit and in its parent: that commit's changes
    /// (`path`: its name in that commit, as `git-log` said; added
    /// 2026-12-03).
    #[serde(rename = "git-show")]
    GitShow {
        id: u64,
        path: String,
        commit: String,
    },
    /// What Commit… shows: the library's changed files, the branch, who
    /// commits, and why nothing can be committed now if it cannot (added
    /// 2026-12-04; DESIGN, "Git in Panda", "Commit and discard"). Reads only.
    #[serde(rename = "git-changes")]
    GitChanges {
        id: u64,
    },
    /// Commits `paths` (the library's, as `git-changes` listed them; those
    /// no longer changed are left out) with `message` (added 2026-12-04).
    /// Refused unless the server was started with `--git` (or is an
    /// application's).
    #[serde(rename = "git-commit")]
    GitCommit {
        id: u64,
        message: String,
        paths: Vec<String>,
    },
    /// A note's changes since the last commit discarded: its text there
    /// (recorded in its history first, as a restore), or a note not in git
    /// removed to the trash, or a note removed made again (added
    /// 2026-12-04). Refused unless the server was started with `--git`.
    #[serde(rename = "git-discard")]
    GitDiscard {
        id: u64,
        path: String,
    },
    /// Sync now (added 2026-12-07; DESIGN, "Git in Panda", "Sync
    /// "): fetch, bring in, push, with the branch's own upstream.
    /// Nothing of the page's reaches a command line: it has no fields.
    /// Refused unless the server was started with `--git` (`panda serve`,
    /// `panda open`; the applications do not sync yet).
    #[serde(rename = "git-sync")]
    GitSync {
        id: u64,
    },
    /// Every sync of this library asked and not ended stopped, by the
    /// person (added 2026-12-08): the connection under way ended, nothing
    /// of it believed; a sync stopped while it writes is finished by the
    /// next. Each sync's own answer says it was stopped. Refused as
    /// `git-sync` is.
    #[serde(rename = "git-sync-stop")]
    GitSyncStop {
        id: u64,
    },
    /// A notice of the conflict rule dismissed, by the conflict copy's
    /// path or the note's (added 2026-12-07). Refused as `git-sync` is.
    #[serde(rename = "git-sync-dismiss")]
    GitSyncDismiss {
        id: u64,
        path: String,
    },
    /// Panda's own SSH key's place (added 2026-12-08; DESIGN, "Panda's
    /// own SSH"): the public half, where the private half is, the line
    /// for a computer's `authorized_keys`, the known hosts. The key is made
    /// on its first use (this, or the first sync). Refused unless this
    /// Panda syncs with its own SSH (the applications).
    #[serde(rename = "git-key")]
    GitKey {
        id: u64,
    },
    /// The host the last sync met for the first time, if any: its key's
    /// fingerprint for the person's question. Refused as `git-key` is.
    #[serde(rename = "git-host")]
    GitHost {
        id: u64,
    },
    /// The person trusts the new host they were asked about: its name,
    /// port and key's fingerprint as `git-host` gave them, kept in Panda's
    /// known hosts. Refused unless all three are the host the last sync
    /// met (an answer counts only for what was asked), and as `git-key`
    /// is.
    #[serde(rename = "git-host-trust")]
    GitHostTrust {
        id: u64,
        host: String,
        port: u16,
        fingerprint: String,
    },
    /// A known host forgotten, by its name as `git-key` lists it: its next
    /// connection asks again. GitHub's, built in, are not forgotten.
    /// Refused as `git-key` is.
    #[serde(rename = "git-host-forget")]
    GitHostForget {
        id: u64,
        name: String,
    },
    Search {
        id: u64,
        query: String,
        /// Search the notes whose content is not on this device too
        /// (`remote` in the list): they are fetched first, which takes a
        /// while (added 2026-12-01; false when absent).
        #[serde(default)]
        fetch: bool,
    },
    /// An operation on the table at `at` of a followed document's text
    /// at `version` (added 2026-11-27, `table.rs`): the edit it makes, for
    /// the page to apply as its own; the document is not changed. Refused
    /// (`bad-version`) when the document is at another version.
    Table {
        id: u64,
        path: String,
        version: u64,
        #[serde(flatten)]
        request: crate::table::Request,
    },
    /// An outliner's operation on a followed TaskPaper document's text at
    /// `version` (added 2026-11-27, `outline.rs`): the edits it makes, for
    /// the page to apply as its own, as `table`; the document is not
    /// changed. Refused (`bad-version`) at another version.
    #[serde(rename = "taskpaper")]
    TaskPaper {
        id: u64,
        path: String,
        version: u64,
        #[serde(flatten)]
        request: crate::outline::Request,
    },
    /// Format Document on a followed document's text at `version` (added
    /// 2026-12-12; DESIGN, "Formatting"): the edits that format it, for the
    /// page to apply as its own, as `taskpaper`; the document is not
    /// changed. Refused (`bad-version`) at another version; `format` when
    /// the guard rejects the result; `format-refused` when the file cannot
    /// be formatted (its kind, its `.panblack.yaml`).
    Format {
        id: u64,
        path: String,
        version: u64,
    },
    /// The rows a filter by a TaskPaper 3 query shows of a followed
    /// TaskPaper document's text at `version` (added 2026-11-27): `now` is
    /// the page's (`YYYY-MM-DDTHH:MM`, the person's clock and zone).
    #[serde(rename = "taskpaper-query")]
    TaskPaperQuery {
        id: u64,
        path: String,
        version: u64,
        query: String,
        now: String,
        /// Lines (from 1) shown whatever the query, with their ancestors:
        /// those typed in while filtered.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keep: Vec<u32>,
    },
    /// Keeps one value of what the page remembers (`memory.rs`; added
    /// 2026-11-28): only the keys and values it allows.
    Remember {
        id: u64,
        key: String,
        value: String,
    },
    /// Changes the text's size or light and dark in the person's settings
    /// file (added 2026-12-23; DESIGN, "The person's settings file"): those
    /// keys alone, by name; every page is told (`settings`).
    Look {
        id: u64,
        look: crate::user::Look,
    },
    /// Opens the person's settings file in the application (added
    /// 2026-12-23): `no-libraries` when there is none that does (`hello`'s
    /// `settings-file`).
    #[serde(rename = "settings-file")]
    SettingsFile {
        id: u64,
    },
    /// Trusts this library on this device (`trusted`), or restricts it
    /// again (added 2026-11-28; DESIGN, "Trusting a library"): kept in the
    /// data folder, never in the library. Every page of the library is
    /// told (`trust`).
    Trust {
        id: u64,
        trusted: bool,
    },
    /// This library's plugins (added 2026-12-26; DESIGN, "Plugins"), where
    /// `hello` says `plugins`. Answered with [`Plugins`], as are the four
    /// after the next; every page is told what changed (`plugins`).
    Plugins {
        id: u64,
    },
    /// Those there are to add, asked of the library's channels.
    #[serde(rename = "plugins-offered")]
    PluginsOffered {
        id: u64,
    },
    /// Adds one: fetched, allowed on this device, and written in the
    /// library's `.panda/pixi.toml` and `pixi.lock`.
    #[serde(rename = "plugin-add")]
    PluginAdd {
        id: u64,
        name: String,
    },
    #[serde(rename = "plugin-remove")]
    PluginRemove {
        id: u64,
        name: String,
    },
    /// Raises them to the newest versions that agree.
    #[serde(rename = "plugins-update")]
    PluginsUpdate {
        id: u64,
    },
    /// Allows the package of this digest on this device, fetching it if it
    /// is not here, or no longer.
    #[serde(rename = "plugin-allow")]
    PluginAllow {
        id: u64,
        sha256: String,
        allowed: bool,
    },
    /// Connects an open notebook to a kernel on the Jupyter server at
    /// `address`, with `token` (added 2026-11-29; DESIGN, "Power mode: a
    /// Jupyter server"): the token is kept for this notebook's connection
    /// only, in memory, and sent in the `Authorization` header only.
    #[serde(rename = "kernel-connect")]
    KernelConnect {
        id: u64,
        path: String,
        address: String,
        token: Secret,
        /// The kernel's name; without it, the notebook's own if the server
        /// has it, else the server's default for a notebook that names none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kernel: Option<String>,
    },
    /// Queues a notebook's code cells to run on its kernel: the one whose
    /// text holds `at` (UTF-16, in the text at `version`), those `from`
    /// the cursor at `at`, or `all`. The notebook is saved first; what
    /// runs is each cell's source at that version.
    #[serde(rename = "kernel-run")]
    KernelRun {
        id: u64,
        path: String,
        version: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u32>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        all: bool,
        /// Not the cell at `at` alone, but the cells this says of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<RunFrom>,
    },
    /// Interrupts the notebook's kernel; the cells queued are not run.
    #[serde(rename = "kernel-interrupt")]
    KernelInterrupt {
        id: u64,
        path: String,
    },
    /// Restarts the notebook's kernel (its state lost, the queue emptied).
    #[serde(rename = "kernel-restart")]
    KernelRestart {
        id: u64,
        path: String,
    },
    /// Lets go of the kernel, which keeps running on its server; the token
    /// is forgotten.
    #[serde(rename = "kernel-disconnect")]
    KernelDisconnect {
        id: u64,
        path: String,
    },
    /// Stops the kernel on its server, then as `kernel-disconnect`.
    #[serde(rename = "kernel-shutdown")]
    KernelShutdown {
        id: u64,
        path: String,
    },
    /// The person's libraries, as the application around the server lists
    /// them (added 2026-12-01; DESIGN, "The library switcher"): refused
    /// (`no-libraries`) by a server with no application around it.
    Libraries {
        id: u64,
    },
    /// Shows the library of `library`, a token of the last `libraries`
    /// answer (never an address or a path): the application's business.
    Switch {
        id: u64,
        library: String,
    },
    /// The application's folder picker; with `library` (a token), "Pick it
    /// again…" of a library that cannot be reached, opened where it was.
    #[serde(rename = "open-folder")]
    OpenFolder {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        library: Option<String>,
        /// A folder of another computer: where to connect is asked instead
        /// (`hello`'s `remote`; DESIGN, "A library over SSH").
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        remote: bool,
    },
    /// Takes the library of `library` (a token) off the list.
    Forget {
        id: u64,
        library: String,
    },
    /// Opens Panda's manual (added 2026-12-02; DESIGN, "The manual"): the
    /// application's business, as `switch`; refused (`no-libraries`) where
    /// the application has none to open (`hello`'s `manual`).
    Manual {
        id: u64,
    },
    /// Shows the note or the folder `path`, selected in its folder, in the
    /// system's file manager (added 2026-12-25; DESIGN, "A file's place on
    /// the computer"): the application's business; refused
    /// (`no-libraries`) where `hello`'s `places` names no file manager.
    /// Nothing is opened or run.
    Reveal {
        id: u64,
        path: String,
    },
    /// Puts the path of the note or the folder `path` on the clipboard
    /// (added 2026-12-25): its whole path on this computer, or with
    /// `relative` its path in the library. The application does it, so
    /// that the page is never told where the library is; refused as
    /// `reveal` is.
    #[serde(rename = "copy-path")]
    CopyPath {
        id: u64,
        path: String,
        #[serde(default)]
        relative: bool,
    },
    /// What the page's menus say now (added 2026-12-02; DESIGN, "Menus
    /// that say their state"): its commands of the menu bar's table that
    /// cannot act (`off`) and its switches that are on (`on`), by name,
    /// sent when they change; the application greys and ticks its menu
    /// bar's items. Only where `hello` says `menus`; `bad-request` for a
    /// name the table does not have there.
    Menus {
        id: u64,
        #[serde(default)]
        off: Vec<String>,
        #[serde(default)]
        on: Vec<String>,
    },
    /// The Site view of an open note (added 2026-12-10; DESIGN, "The Site
    /// view"): its page as para builds it, sent as `site-page` events now
    /// and after each pause in typing, until `on` is false (or another
    /// note's Site view, `close`, or the connection's end). One per
    /// connection. Refused (`site`) where this build has none (`hello`'s
    /// `site`), for a note in no para site, a file that is neither a note
    /// nor a notebook, and a library without a data folder. A notebook's
    /// (since 2026-12-25) is the page the site's build made of its file:
    /// sent after each build that changed it, never for typing.
    Site {
        id: u64,
        path: String,
        #[serde(default = "yes")]
        on: bool,
    },
    /// Where a link of the Site view's page leads (added 2026-12-10):
    /// `url` is relative to the view's `frame`; the answer's `note` is the
    /// note whose page it is, or `""`; `page` (added 2026-12-23): it is a
    /// page only the site's build makes, which the frame shows at that
    /// address; `building`: not known until the site is built
    /// (`site-built`); none of them: nothing to follow.
    #[serde(rename = "site-link")]
    SiteLink {
        id: u64,
        url: String,
    },
}

fn yes() -> bool {
    true
}

/// A secret a page sends (a Jupyter server's token): never written by
/// `Debug`, and its bytes overwritten when it is dropped. It is serialized
/// (for a client's request) but never sent back by the core.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(s: impl Into<String>) -> Secret {
        Secret(s.into())
    }

    /// The secret itself, for the one place that sends it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.fill(0);
        std::hint::black_box(&bytes);
    }
}

impl Request {
    pub fn id(&self) -> u64 {
        match self {
            Request::Hello { id, .. }
            | Request::List { id }
            | Request::Open { id, .. }
            | Request::Push { id, .. }
            | Request::Pull { id, .. }
            | Request::Close { id, .. }
            | Request::Render { id, .. }
            | Request::Style { id, .. }
            | Request::Versions { id, .. }
            | Request::Fetch { id, .. }
            | Request::Restore { id, .. }
            | Request::Merge { id, .. }
            | Request::Create { id, .. }
            | Request::CreateFolder { id, .. }
            | Request::Duplicate { id, .. }
            | Request::Rename { id, .. }
            | Request::Remove { id, .. }
            | Request::Removals { id }
            | Request::Renames { id }
            | Request::UndoRename { id, .. }
            | Request::GitBase { id, .. }
            | Request::GitLog { id, .. }
            | Request::GitShow { id, .. }
            | Request::GitChanges { id }
            | Request::GitCommit { id, .. }
            | Request::GitDiscard { id, .. }
            | Request::GitSync { id }
            | Request::GitSyncStop { id }
            | Request::GitSyncDismiss { id, .. }
            | Request::GitKey { id }
            | Request::GitHost { id }
            | Request::GitHostTrust { id, .. }
            | Request::GitHostForget { id, .. }
            | Request::Search { id, .. }
            | Request::Table { id, .. }
            | Request::TaskPaper { id, .. }
            | Request::Format { id, .. }
            | Request::TaskPaperQuery { id, .. }
            | Request::Remember { id, .. }
            | Request::Look { id, .. }
            | Request::SettingsFile { id }
            | Request::Trust { id, .. }
            | Request::Plugins { id }
            | Request::PluginsOffered { id }
            | Request::PluginAdd { id, .. }
            | Request::PluginRemove { id, .. }
            | Request::PluginsUpdate { id }
            | Request::PluginAllow { id, .. }
            | Request::KernelConnect { id, .. }
            | Request::KernelRun { id, .. }
            | Request::KernelInterrupt { id, .. }
            | Request::KernelRestart { id, .. }
            | Request::KernelDisconnect { id, .. }
            | Request::KernelShutdown { id, .. }
            | Request::Libraries { id }
            | Request::Switch { id, .. }
            | Request::OpenFolder { id, .. }
            | Request::Forget { id, .. }
            | Request::Manual { id }
            | Request::Reveal { id, .. }
            | Request::CopyPath { id, .. }
            | Request::Menus { id, .. }
            | Request::Site { id, .. }
            | Request::SiteLink { id, .. } => *id,
        }
    }
}

/// What the core sends: answers (`ok`, `error`) and events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Message {
    Ok {
        id: u64,
        #[serde(flatten)]
        answer: Answer,
    },
    /// The answer to a request that failed; without `id` when the request
    /// could not be read far enough to know it, or when no request caused
    /// it (a save that failed).
    Error {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        code: ErrorCode,
        message: String,
    },
    /// The document went from `version` to `version + updates.len()`.
    Updates {
        path: String,
        version: u64,
        updates: Vec<Update>,
    },
    /// Where a version's syntax is, for the editor to style its text
    /// (`style`): tokens in the text's order, two numbers each: how far
    /// the token is past the one before, in UTF-16 code units, and what it
    /// is (0 ends the span opened last; `n + 1` opens a span of style `n`
    /// of `hello`'s `styles`).
    Styled {
        path: String,
        version: u64,
        tokens: Vec<u32>,
        /// With `keep`, this is a patch (`style::Patch`) of the `styled`
        /// of version `base`, which every follower was sent: `keep[0]` of
        /// its tokens, then `tokens`, then its last `keep[1]` tokens.
        /// Without `keep`, all the tokens.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keep: Option<[u32; 2]>,
        /// The language of each code block (`style::Styling::languages`):
        /// in all the tokens, absent when there is none; in a patch, absent
        /// when they are those of `base`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        languages: Option<Vec<String>>,
        /// A notebook's code cells (added 2026-11-27; DESIGN, "Notebooks in
        /// the editor"): for each `cell-code` span of `tokens`, in order,
        /// what is shown under it (`null`: nothing), the nulls at the end
        /// left out; absent when there is none. In a patch, absent when
        /// they are those of `base`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cells: Option<Vec<Option<CellShown>>>,
        /// Each heading's words, for the contents (added 2026-11-28;
        /// `style::Styling::headings`): one for each heading span of
        /// `tokens`, in order; absent when there is none. In a patch,
        /// absent when they are those of `base`; else, with
        /// `headings-keep`, the words between the first `headings-keep[0]`
        /// of `base`'s and its last `headings-keep[1]`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        headings: Option<Vec<String>>,
        #[serde(
            rename = "headings-keep",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        headings_keep: Option<[u32; 2]>,
    },
    /// A notebook's outputs, for the page to show under its code cells
    /// (added 2026-11-27): each output once, by its hash, sent before the
    /// `styled` that first names it to this document's followers. Only
    /// text and what an image's address needs: an output's HTML is the
    /// preview's (in `rendered`), never the page's.
    Outputs {
        path: String,
        outputs: Vec<ShownOutput>,
    },
    /// The preview of a version, as pandoc's HTML, and where its
    /// top-level blocks came from (`render::Rendered::blocks`: for each
    /// piece of `html`, its length in UTF-16 code units, how far its first
    /// line is past the piece before's last, and its lines after the
    /// first; `0, 0` for none).
    Rendered {
        path: String,
        version: u64,
        html: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        blocks: Vec<u32>,
        /// Where blocks inside the pieces begin (`render::Rendered::inner`,
        /// added 2026-12-04): for each piece, a count, then one number a
        /// block (`gap << 3 | kind`); absent when no piece has one.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        inner: Vec<u32>,
        /// With `keep`, this is a patch (`render::Patch`) of the `rendered`
        /// of version `base`, which every follower was sent: `keep[0]`
        /// of its pieces, then `html` and `blocks` (the pieces between),
        /// then its last `keep[1]` pieces, the first of those at the
        /// distance `gap`. Without `keep`, the whole rendering.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keep: Option<[u32; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gap: Option<u32>,
        /// The filters the page puts the note through before it shows it
        /// (DESIGN, "Filters in the preview"; added 2026-12-26); absent:
        /// none, and in a patch, the same as before. The trees of a whole
        /// rendering's pieces are `GET /tree/PATH`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        filter: Option<FilterBy>,
        /// In a patch of a note that has filters, the trees of the pieces
        /// between (`render::Filtered`); absent when they are too large to
        /// send here: the page then asks for them all.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        trees: Vec<String>,
    },
    /// That version is on disk. `endings` is there when this save wrote a
    /// file of mixed line endings with one ending (integrity rule 4: "the
    /// client is told").
    Saved {
        path: String,
        version: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        endings: Option<LineEnding>,
    },
    /// Files of the library made, changed, removed or renamed (by a page or
    /// by something else): `present` are there now (made or changed),
    /// `gone` are no longer, with everything under them if they were
    /// folders; `folders` are folders that are there now (made, or
    /// holding what was made), so that an empty one is shown too.
    Files {
        present: Vec<FileEntry>,
        gone: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        folders: Vec<String>,
    },
    /// The next part of a listing under way (added 2026-12-02; DESIGN,
    /// "The first opening of a library, shown as it happens"), to a
    /// connection whose `list` was answered `arriving`: files and folders
    /// listed since (each folder read; an empty one too). `whole`: the
    /// last part, the list is whole now.
    Listing {
        files: Vec<FileEntry>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        folders: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        whole: bool,
    },
    /// A page renamed or moved an open document's file (or a folder above
    /// it): the document is now `to`, with its text, its versions and its
    /// typing not yet saved; messages about it use `to`.
    ///
    /// `kind` (added 2026-11-27): the document's kind under its new name,
    /// which a name of another kind changes (the page opens it again as
    /// that kind).
    Renamed {
        path: String,
        to: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<Kind>,
    },
    /// A page removed an open document's file (or a folder above it): its
    /// text was saved first and the file moved to `trash` (a path of the
    /// library); the document is closed for every page. Its versions stay in
    /// the history.
    Trashed { path: String, trash: String },
    /// An open document's file was removed by something else. The
    /// document stays open, and the next edit writes the file again.
    Removed { path: String },
    /// An open document's file changed on disk while it had edits not yet
    /// saved, and some lines changed on both sides: the document kept its
    /// own, and the file's text as it was on disk is kept whole in `copy`
    /// (rule 6).
    ///
    /// `folder` (added 2026-11-28): for a file opened alone, whose folder
    /// Panda does not write in, the copy is kept in another folder, named
    /// here as the person knows it (the application's Drafts): `copy` is
    /// then the file's name there, not a path of this library, and is not
    /// opened here.
    Conflict {
        path: String,
        copy: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
    },
    /// Something the person should know that answers no request (the
    /// history database failed and this run keeps it in memory).
    Notice { message: String },
    /// A document's styling (and with it its preview), or its preview, is
    /// too large to send to a page: not sent, and `message` says why; both
    /// false, they are sent again (added 2026-11-28).
    Unshown {
        path: String,
        version: u64,
        styling: bool,
        preview: bool,
        message: String,
    },
    /// The person's settings file changed (`user.rs`): the settings now in
    /// force, and a sentence for each thing in the file that was not used.
    Settings {
        settings: Box<Settings>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<String>,
    },
    /// This library's trust changed (added 2026-11-28; DESIGN, "Trusting
    /// a library"): told to every page of it. `message`: why, when the
    /// person did not ask (the list in the data folder found damaged).
    Trust {
        #[serde(flatten)]
        trust: Trust,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// This library's plugins changed (added 2026-12-26; DESIGN,
    /// "Plugins"): told to every page of it.
    Plugins(Plugins),
    /// A notebook's kernel (added 2026-11-29; DESIGN, "Power mode: a
    /// Jupyter server"): its state whenever it changes, and after `open`
    /// when one is connected. `message`, in live events only: something
    /// the person should know, once.
    Kernel {
        path: String,
        #[serde(flatten)]
        kernel: KernelInfo,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// What git is to this library (added 2026-12-03; DESIGN, "Git in
    /// Panda"): after `hello` when the library is in a repository, and to
    /// every page whenever it changes (the branch, the files' marks, the
    /// library trusted or restricted).
    Git {
        #[serde(flatten)]
        view: crate::git::View,
    },
    /// The Site view's page of a version (added 2026-12-10; DESIGN, "The
    /// Site view"), to the connection that asked (`site`). `frame` is the
    /// address its sealed frame loads pages from (a capability: it ends
    /// with the view, and changes with the library's trust), `url` the
    /// page's address under it, as the site has it. With `html`, the page
    /// para made of that version's text (a notebook's: the version last
    /// saved when it was asked for); with `failed` instead, why it
    /// could not (para's words; `slow`: it is taking longer than the limit,
    /// and its page will come when it ends unless a newer text came), the
    /// last page shown kept. `warnings`: what para
    /// left out of the site, and why, with the view's first page and after
    /// the site is opened again.
    #[serde(rename = "site-page")]
    SitePage {
        path: String,
        version: u64,
        frame: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        html: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failed: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        slow: bool,
        /// `failed` is all there is to say: this build shows no page of
        /// the site (the App Store build's, of a site with a filter that is
        /// a program), so none shown before stays.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        alone: bool,
        /// With `failed`: trying again may mend it, and nothing does until
        /// this connection asks for the Site view again (`site`; added
        /// 2027-01-01: pandoc could not be fetched, the App Store build's).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        retry: bool,
        /// The site is being opened (its config and theme read, the first
        /// time or after a change): no page yet, one follows.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        opening: bool,
        /// The Site view of a restricted library is being prepared
        /// (added 2026-12-11: libpandoc.wasm compiled for this computer,
        /// once; DESIGN, "The Site view", "Preparing"): no page yet, one
        /// follows.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        preparing: bool,
        /// With `preparing`: it is pandoc being fetched, once, a download
        /// of so many bytes (added 2027-01-01; DESIGN, "The Site view in
        /// the App Store build").
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fetching: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warnings: Option<Vec<String>>,
    },
    /// The whole site of the Site view's note was built (added 2026-12-23;
    /// DESIGN, "The whole site"), or (`building`) is being built for the
    /// first time since it was opened. `changed`: something of it was
    /// written, so a page of it that is shown is out of date. `failed`:
    /// what could not be built; the rest was.
    #[serde(rename = "site-built")]
    SiteBuilt {
        path: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        building: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        changed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failed: Option<String>,
    },
}

/// Whether this library is trusted on this device (`hello`, the `trust`
/// event; DESIGN, "Trusting a library"). Restricted, no code runs from it
/// (power mode is refused).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trust {
    pub trusted: bool,
    /// Why the person cannot change it here, in a sentence, when they
    /// cannot: a file opened alone (never trusted), the application's
    /// Drafts or a library started trusted (always). Empty otherwise.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fixed: String,
}

/// A library's plugins (the answers to the `plugins` requests, the
/// `plugins` event; DESIGN, "Plugins").
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plugins {
    /// Those `.panda/pixi.toml` asks for, in its order, which is the order
    /// they run in.
    pub plugins: Vec<Plugin>,
    /// Why none of them runs, in words, when none does for one reason.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Why Panda does not change them, when it does not.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub fixed: String,
}

/// One of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plugin {
    pub name: String,
    pub version: String,
    /// The SHA-256 of its package, which is what the person allows.
    pub sha256: String,
    /// The address it is fetched from.
    pub from: String,
    pub state: PluginState,
    /// Why it cannot run (`unusable`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// What its package says of it, once it is here.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub home: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub licence: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginState {
    /// Notes go through it.
    On,
    /// The person did not allow it on this device.
    NotAllowed,
    /// Allowed, and its package is not on this device.
    Missing,
    /// It has no filter that Panda can run.
    Unusable,
}

/// A plugin there is to add (`plugins-offered`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginOffer {
    pub name: String,
    pub version: String,
    /// What it says of itself, where its channel tells.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
}

/// A notebook's kernel as the page is told of it (`kernel`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelInfo {
    pub state: KernelState,
    /// The kernel's name on its server, and its name for a person.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub display: String,
    /// The server's address as typed (never the token).
    #[serde(default)]
    pub address: String,
    /// How many cells are running (0 or 1) and queued.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub running: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub queued: u32,
}

/// A kernel's state, as Jupyter's `status` says it, and the core's own:
/// `connecting` (before a kernel is started) and `disconnected` (sent once:
/// the notebook has no kernel from then on).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KernelState {
    Connecting,
    Starting,
    Idle,
    Busy,
    Restarting,
    Dead,
    Disconnected,
}

/// A kernel a Jupyter server offers (`kernel-connect`'s choice).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KernelSpec {
    pub name: String,
    #[serde(default)]
    pub display: String,
    #[serde(default)]
    pub language: String,
}

/// What the connected kernel does with a notebook's code cell
/// (`styled`'s `cells`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CellRun {
    Running,
    Queued,
}

/// The person's settings as the page gets them: in `hello` and in the
/// `settings` event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// The file they are read from, for the person to find it; empty when
    /// there is none (no configuration folder is known).
    pub file: String,
    #[serde(flatten)]
    pub values: UserSettings,
    /// The person's keys (`keymap.rs`; added 2026-11-25): the blocks of the
    /// `keymap.json` beside that file, which follow the interface's own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keymap: Vec<KeyBlock>,
}

/// The fields of an `ok`, by request. Untagged: the request's `id` says
/// which it answers; when reading, the variants are tried in this order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Answer {
    Hello {
        protocol: u32,
        library: String,
        /// The library's identifier (its settings file's `id`; added
        /// 2026-11-25). A page that reconnects and finds another one is
        /// at an address that now serves another folder: what it holds
        /// belongs to the first, and is merged into nothing here.
        #[serde(
            rename = "library-id",
            default,
            skip_serializing_if = "String::is_empty"
        )]
        library_id: String,
        /// This run of the server. Versions count updates since the server
        /// loaded a document, so they mean something only within one
        /// instance: a client that reconnects to another one must not
        /// `pull` with its old version.
        instance: String,
        /// What the person should know about the library or its history (a
        /// format pandadown refuses, the library's settings file that could
        /// not be read or written, a database that could not be opened).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<String>,
        /// What the person's own settings file (and keymap) holds that was
        /// not used, apart from `notes` (added 2026-11-28): the `settings`
        /// event replaces these, and the page's state of them with them.
        #[serde(
            rename = "settings-notes",
            default,
            skip_serializing_if = "Vec::is_empty"
        )]
        settings_notes: Vec<String>,
        /// The styles that `styled` events' tokens number (`style::STYLES`).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        styles: Vec<Style>,
        /// The person's settings (added 2026-11-25); what in their file was
        /// not used is in `notes`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        settings: Option<Box<Settings>>,
        /// What the page remembers on this device and for this library
        /// (`memory.rs`; added 2026-11-28); not there when the server
        /// keeps none (`panda serve --no-memory`), and the page then keeps
        /// it in the browser.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory: Option<BTreeMap<String, String>>,
        /// The names of each kind of document (added 2026-11-27): the page
        /// says what a name typed would make. The core decides the kind of
        /// every file (`list`, `open`).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        kinds: Vec<crate::kind::KindNames>,
        /// This build can run a notebook's cells through a Jupyter server
        /// (added 2026-11-29; DESIGN, "Power mode: a Jupyter server"); a
        /// restricted build leaves it out.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        power: bool,
        /// Whether this library is trusted on this device (added
        /// 2026-11-28; DESIGN, "Trusting a library"); missing, it is not.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trust: Option<Trust>,
        /// A library's plugins can be added, allowed and run here (added
        /// 2026-12-26; DESIGN, "Plugins"): the page asks for them.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        plugins: bool,
        /// An application around this server lists the person's libraries
        /// and switches between them (added 2026-12-01; DESIGN, "The
        /// library switcher"): the page then offers the switcher.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        libraries: bool,
        /// It opens folders of other computers too (`open-folder`'s
        /// `remote`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        remote: bool,
        /// The application opens Panda's manual (`manual`; added
        /// 2026-12-02): the page offers its command.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        manual: bool,
        /// The application opens the person's settings file
        /// (`settings-file`; added 2026-12-23).
        #[serde(
            rename = "settings-file",
            default,
            skip_serializing_if = "std::ops::Not::not"
        )]
        settings_file: bool,
        /// What can be done with a file's place on the computer (added
        /// 2026-12-25; DESIGN, "A file's place on the computer"): absent,
        /// nothing (a phone's application).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        places: Option<Places>,
        /// The application around the server has menus that say the page's
        /// state (`menus`; added 2026-12-02, DESIGN, "Menus that say their
        /// state"): the page tells it when it changes.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        menus: bool,
        /// Nothing in this library can be changed (added 2026-12-02;
        /// DESIGN, "The manual"): the server refuses every write
        /// (`read-only`), and the page's text takes no typing.
        #[serde(
            rename = "read-only",
            default,
            skip_serializing_if = "std::ops::Not::not"
        )]
        read_only: bool,
        /// This build has the Site view (added 2026-12-10; DESIGN, "The
        /// Site view"): a note or a notebook in a para site (`open`'s
        /// `site`) can be shown
        /// as para builds it (`site`). Absent, it has none.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        site: bool,
        /// The library's own `format_on_save` (added 2026-12-12; DESIGN,
        /// "Formatting"), over the person's: absent when its
        /// `.panda/library.toml` does not say.
        #[serde(
            rename = "format-on-save",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        format_on_save: Option<crate::user::OnOff>,
    },
    List {
        files: Vec<FileEntry>,
        /// Every folder of the library that the list shows (not hidden), so
        /// that one with no note is shown too.
        #[serde(default)]
        folders: Vec<String>,
        /// The listing is still under way (added 2026-12-02; DESIGN, "The
        /// first opening of a library, shown as it happens"): `files` and
        /// `folders` are what is listed so far (every folder in `folders`
        /// read), and the rest comes in `listing` messages, the last
        /// `whole`. Absent when false: the list is whole.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        arriving: bool,
    },
    Open {
        path: String,
        version: u64,
        text: String,
        /// The document's kind (added 2026-11-27).
        #[serde(default)]
        kind: Kind,
        /// The para site the note is in (added 2026-12-10, where `hello`
        /// says `site`): the nearest folder at or above it, within the
        /// library, that holds `parasite.toml` (`""`: the library's root).
        /// Absent: in none. Found by looking for that file when the note
        /// is opened, nothing watched.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        site: Option<String>,
        /// Why Format Document cannot act on it (added 2026-12-12; DESIGN,
        /// "Formatting"): no formatter for its kind, or its `.panblack.yaml`
        /// cannot be honoured, in words; the page greys the command. Absent:
        /// it can. Looked at when the note is opened and at each `format`.
        #[serde(
            rename = "format-refused",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        format_refused: Option<String>,
    },
    Push {
        accepted: bool,
    },
    Pull {
        version: u64,
        updates: Vec<Update>,
    },
    Versions {
        versions: Vec<VersionInfo>,
    },
    Fetch {
        n: i64,
        /// The version's bytes exactly (it is UTF-8: a version that is not
        /// is answered `not-utf8`).
        text: String,
    },
    Merge {
        /// Whether `text` merged with no conflict.
        clean: bool,
        /// When it did not: the second file that keeps `text` whole.
        copy: Option<String>,
        /// As `conflict`'s (added 2026-11-28): the folder `copy` is in,
        /// for a file opened alone; `copy` is then a name there.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
    },
    /// `remove`: where the file or folder went, a path of the library.
    Trashed {
        trash: String,
    },
    /// `removals`: the notes removed.
    Removals {
        removals: Vec<Removal>,
    },
    /// `create`, `create-folder`, `duplicate`, `rename`, `undo-rename`: the path made
    /// (the note's with its extension).
    Made {
        path: String,
        /// `rename` with `links: "ask"` when links would change: nothing
        /// was renamed (`path` is where it would go); these notes' links
        /// would change.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        links: Option<Vec<LinkCount>>,
        /// `rename` that changed links, and `undo-rename`: what it did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        changed: Option<LinksChanged>,
    },
    /// `renames`: the renames that changed links and are not undone.
    Renames {
        renames: Vec<RenameInfo>,
    },
    /// `search`: the lines found, in the order of the notes' paths and
    /// their lines; `more` when there were more than those given; `skipped`
    /// the files not searched (not UTF-8, or too large).
    /// `git-base`: the last commit (8 digits), and the note's text in it
    /// (absent: not in it, new).
    GitBase {
        #[serde(rename = "git-commit")]
        commit: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// `git-log`: a page of the note's commits.
    GitLog {
        commits: Vec<crate::git::CommitInfo>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<crate::git::Cursor>,
    },
    /// `git-show`: the note's text in the commit and in its parent (absent
    /// where it is not: added there, or removed); `shown` is always true.
    GitShow {
        #[serde(rename = "git-shown")]
        shown: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    /// `git-changes`: what Commit… shows.
    GitChanges {
        #[serde(rename = "git-changes")]
        changes: crate::git::Changes,
    },
    /// `git-commit`: the commit made.
    GitCommitted {
        #[serde(rename = "git-committed")]
        committed: crate::git::Committed,
    },
    /// `git-sync`: what the sync did.
    GitSynced {
        #[serde(rename = "git-synced")]
        synced: crate::git::sync::Synced,
    },
    /// `git-key`: Panda's own SSH key, its public half.
    GitKey {
        #[serde(rename = "git-key")]
        key: crate::git::sync::KeyView,
    },
    /// `git-host`: the host waiting for the person's word (`{}`: none).
    GitHost {
        #[serde(rename = "git-host")]
        waiting: crate::git::sync::HostWaiting,
    },
    Search {
        hits: Vec<SearchHit>,
        more: bool,
        #[serde(default, skip_serializing_if = "is_zero")]
        skipped: u32,
        /// The notes not searched because their content is not on this
        /// device (iCloud Drive has not downloaded them) and `fetch` was
        /// not asked (added 2026-12-01; absent when none).
        #[serde(default, skip_serializing_if = "is_zero")]
        remote: u32,
    },
    /// `table`: the edit and the cursor after it, or the table as cells.
    Table {
        #[serde(flatten)]
        answer: crate::table::Answer,
    },
    /// `format`: the version the edits were worked out on, the edits, and
    /// a sentence for the person when there is one (before `TaskPaper`,
    /// which has no `version`, for the tests' clients that read answers).
    Format {
        #[serde(flatten)]
        answer: crate::format::Answer,
    },
    /// `taskpaper`: the edits, and the selection after them when they do
    /// not carry it; or the text as Markdown.
    TaskPaper {
        #[serde(flatten)]
        answer: crate::outline::Answer,
    },
    /// `taskpaper-query`: the lines shown (from 1), the matches and their
    /// ancestors.
    TaskPaperQuery {
        #[serde(flatten)]
        shown: crate::outline::Shown,
    },
    /// `kernel-connect`: the kernel started and followed.
    Kernel {
        kernel: KernelInfo,
    },
    /// `kernel-connect` when the person must choose: the server's kernels,
    /// its default, and the notebook's own that it does not have. Nothing
    /// was started.
    Kernels {
        kernels: Vec<KernelSpec>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wanted: Option<String>,
    },
    /// `kernel-run`: how many cells were queued.
    Queued {
        queued: u32,
    },
    /// `libraries`, `forget`: the person's libraries, in the application's
    /// order (the current one first).
    Libraries {
        libraries: Vec<LibraryRow>,
    },
    /// The `plugins` requests (added 2026-12-26).
    Plugins(Plugins),
    /// `plugins-offered`.
    PluginsOffered {
        offered: Vec<PluginOffer>,
    },
    /// `site` (added 2026-12-10): the site's folder in the library (`""`:
    /// its root); its pages follow as `site-page` events. `site` with `on`
    /// false: `Done`.
    Site {
        site: String,
    },
    /// `site-link`: the note whose page `url` is, or `""` and what it is
    /// instead.
    SiteLink {
        note: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        page: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        building: bool,
    },
    /// `close`, `restore`: nothing more to say.
    Done {},
}

/// A library of the switcher's list (`libraries`; DESIGN, "The library
/// switcher"): what the page shows of it, and the token it names it by.
/// Never its address, its path or its server's secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryRow {
    /// Random, made for this run of the server: what `switch`, `forget`
    /// and `open-folder` name the library by.
    pub token: String,
    pub name: String,
    /// Where it is, in words for the person (the application's: `~/Notes`,
    /// "On My iPhone › …"); empty when it does not say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub place: String,
    pub kind: LibraryKind,
    /// The library this page shows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub current: bool,
    /// A window of the application shows it (the Mac says so; iOS does
    /// not).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    /// It can be forgotten (`forget`): never the current library, nor
    /// Panda's own folder.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forget: bool,
}

/// What the page can do with the place of a note or a folder on the
/// computer (`hello`'s `places`; DESIGN, "A file's place on the computer").
/// Its path in the library can be copied wherever this is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Places {
    /// The file manager the application shows a file in (`reveal`); the
    /// application copies paths too then (`copy-path`). Absent: a page in
    /// a browser, whose server may be on another computer.
    #[serde(
        rename = "file-manager",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub file_manager: Option<FileManager>,
    /// What is between the names of a path on the library's computer.
    pub separator: char,
}

/// A system's file manager, which the page's words name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileManager {
    /// macOS's.
    Finder,
    /// Windows' File Explorer.
    Explorer,
    /// A Linux desktop's, whichever it is.
    Other,
}

impl FileManager {
    /// That of the system this program is built for.
    pub const HERE: FileManager = if cfg!(windows) {
        FileManager::Explorer
    } else if cfg!(target_os = "macos") {
        FileManager::Finder
    } else {
        FileManager::Other
    };

    /// What is between the names of a path there.
    pub fn separator(self) -> char {
        match self {
            FileManager::Explorer => '\\',
            FileManager::Finder | FileManager::Other => '/',
        }
    }
}

/// What a library of the switcher's list is: a folder, Panda's own folder
/// (the Mac's Drafts, iOS's folder of Panda's own), a file opened alone, or
/// a folder of another computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryKind {
    Folder,
    Panda,
    File,
    Remote,
}

/// What is shown under a notebook's code cell (`styled`'s `cells`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellShown {
    /// The cell's place in the notebook (from 0), for an image's address.
    pub n: usize,
    /// Its execution count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i64>,
    /// Its outputs' hashes, in order (`outputs` gives each).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<String>,
    /// The connected kernel runs it, or will (added 2026-11-29).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<CellRun>,
}

/// The filters a note's preview goes through (DESIGN, "Filters in the
/// preview").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterBy {
    /// Their names, in their order.
    pub run: Vec<String>,
    /// The note's metadata, as pandoc's JSON.
    pub meta: String,
}

/// One output of a code cell, as the page shows it (`outputs`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownOutput {
    /// The library's SHA-256 of its bytes in the file.
    pub hash: String,
    /// `stream`, `error`, `result`, `display`, or `other` (a type
    /// nbformat 4 does not have, named in `name`).
    pub kind: String,
    /// A stream's name (`stdout`, `stderr`), or the unknown type's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// An error's name and value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ename: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evalue: Option<String>,
    /// Its place among the cell's outputs, for an image's address.
    pub index: usize,
    pub items: Vec<ShownItem>,
    /// It brings its own scripts (JavaScript, or HTML with a script, a
    /// handler or a frame): its cell can be opened live, in a trusted
    /// library only (DESIGN, "Live outputs"; added 2026-11-28).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scripts: bool,
}

/// One representation of an output, by its MIME type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownItem {
    pub mime: String,
    /// `text` (`text`), `image` (fetched by its address), `figure` (a
    /// plotly figure: its JSON fetched by its address and drawn by the
    /// page), `html` (shown in the preview only), `large` (too large to
    /// show: `size`), `none` (a type Panda does not show).
    pub how: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The text is cut: the whole is longer (the preview shows more).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
    /// Its size in the file, in bytes (an image, a figure, one too large).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<usize>,
    /// A figure's picture's size, in pixels (its layout's, or plotly's
    /// own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

/// A version of a file in the history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionInfo {
    /// Its number in the history (increasing in time across the library).
    pub n: i64,
    /// The file's path at that version: another than the one asked for
    /// when the file was renamed since.
    #[serde(default)]
    pub path: String,
    /// Milliseconds since 1970.
    pub time: i64,
    /// `opened`, `saved`, `disk`, `merged`, `restored`, `removed` (the
    /// file's bytes when Panda moved it to the trash) or `renamed` (the
    /// file's bytes when Panda gave it this path).
    pub origin: String,
    /// In bytes.
    pub size: i64,
}

/// A line that `search` found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub path: String,
    /// From 1, in the document's own lines (the editor's).
    pub line: u32,
    /// Where the match begins in its line, in UTF-16 code units.
    pub col: u32,
    /// The line around the match: at most about `search::TEXT_MAX`
    /// characters, with `…` where it was cut.
    pub text: String,
    /// Where the match is in `text`, in UTF-16 code units.
    pub at: u32,
    pub len: u32,
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A note Panda removed, as `removals` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removal {
    pub path: String,
    /// The removal's version: its bytes are the note's when removed.
    pub n: i64,
    /// Milliseconds since 1970.
    pub time: i64,
    /// In bytes.
    pub size: i64,
}

/// A rename that changed links (`links.rs`), as `renames` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenameInfo {
    /// Its number, for `undo-rename`.
    pub n: i64,
    pub from: String,
    pub to: String,
    /// Milliseconds since 1970.
    pub time: i64,
    /// How many notes' links it changed, and how many links.
    pub notes: u32,
    pub links: u32,
}

/// A note whose links a rename would change, as `rename` with `links:
/// "ask"` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkCount {
    /// Its path now.
    pub path: String,
    pub links: u32,
}

/// What a rename did to links, or what its undo did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinksChanged {
    /// The notes changed and their links.
    pub notes: u32,
    pub links: u32,
    /// The rename's number in the history, to undo it (`undo-rename`); not
    /// there for an undo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<i64>,
    /// An undo: the notes whose lines around a link changed since, which
    /// kept their newer text there.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub kept: u32,
    /// The notes that could not be changed: no longer there, not UTF-8, or
    /// too large.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub skipped: u32,
}

/// What a rename does to the links that lead to what it moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinksMode {
    /// Leaves them (as before links were kept).
    #[default]
    Keep,
    /// Changes them.
    Change,
    /// Renames only when no link would change; otherwise renames nothing
    /// and answers with the notes that would change.
    Ask,
}

/// A file of the library that Panda opens, as `list` gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Relative to the library's root, with `/`.
    pub path: String,
    /// In bytes.
    pub size: u64,
    /// Seconds since 1970 (0 when the system does not say).
    pub modified: u64,
    /// Its kind (added 2026-11-27; `markdown` when absent).
    #[serde(default)]
    pub kind: Kind,
    /// Its content is not on this device yet: iCloud Drive has not
    /// downloaded it, and opening it waits while it is fetched (added
    /// 2026-12-01, DESIGN, "Coordinated reads and saves"; only where the
    /// application says so, and absent when false).
    #[serde(default, skip_serializing_if = "is_false")]
    pub remote: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    /// Not a request of protocol 0 (not JSON, a field missing or of the
    /// wrong type, an unknown `t`).
    BadRequest,
    /// No `hello` first, or a protocol this core does not speak.
    Protocol,
    /// A path that is not relative, has `..`, or leaves the library through a
    /// symbolic link (integrity rule 7).
    OutsideLibrary,
    NotFound,
    /// A file of no kind is not opened (its name says no kind Panda
    /// edits); a request only Markdown has (a table, an image pasted, the
    /// preview) on a file of another kind.
    NotMarkdown,
    /// Integrity rule 5.
    NotUtf8,
    /// `push` or `pull` on a document this connection has not opened.
    NotOpen,
    /// `pull` from a version the document has not reached.
    BadVersion,
    /// A change set whose lengths do not fit the document, or that cuts a
    /// character in two.
    BadChanges,
    /// The disk refused (a read or a save).
    Io,
    /// Something is already where a note or a folder would be made, or
    /// moved to (or a document is open there).
    Exists,
    /// A name the rules refuse (DESIGN, "The rules for names"); the
    /// message says why.
    BadName,
    /// The file changed on disk since the page saw it (another program):
    /// the operation is refused rather than forced; the page has the new
    /// text.
    Changed,
    /// A table's operation that could not be done (added 2026-11-27): the
    /// message says why, in words for the person.
    Table,
    /// A table's operation refused for the table's size (added
    /// 2026-11-28): the page shows the text, with
    /// the message.
    TableTooLarge,
    /// A TaskPaper operation that could not be done (added 2026-11-27):
    /// the message says why, in words for the person.
    #[serde(rename = "taskpaper")]
    TaskPaper,
    /// A TaskPaper query that could not be read, or that would cost too
    /// much (added 2026-11-27): the message says where and what.
    Query,
    /// Format Document did not format the note (added 2026-12-12): the
    /// result would read differently (the guard); the message names the
    /// line.
    Format,
    /// Format Document cannot act on this file (added 2026-12-12): no
    /// formatter for its kind, a `.panblack.yaml` that cannot be honoured
    /// or read, no profile covering it; the message says why.
    FormatRefused,
    /// A file opened alone, with no folder (added 2026-11-28): only that
    /// file is written, so making, renaming, moving or removing anything,
    /// or keeping an image beside it, is refused; the message says so and
    /// how to open its folder instead.
    Alone,
    /// A notebook that cannot be read (not JSON, not nbformat 4), or a
    /// text that cannot be put back into it (added 2026-11-27): the
    /// library's sentence, for the person.
    Notebook,
    /// A Jupyter server or kernel that cannot be reached or used, no
    /// kernel connected, a build that cannot run code (added 2026-11-29):
    /// in words for the person, never with the token.
    Kernel,
    /// A library's plugins could not be listed, fetched or changed (added
    /// 2026-12-26; DESIGN, "Plugins"): the message says why.
    Plugin,
    /// What runs code, asked in a library that is restricted on this
    /// device (added 2026-11-28; DESIGN, "Trusting a library"); or a
    /// change of trust that cannot be made here (a file opened alone): the
    /// message says why and how to trust it.
    Restricted,
    /// Git is not read here (added 2026-12-03, "Git in Panda"): no
    /// repository, a restricted library, a repository refused, a note's
    /// text that is not UTF-8 in a commit; the message says which.
    Git,
    /// The switcher's requests to a server with no application around it
    /// (added 2026-12-01; DESIGN, "The library switcher"): a browser's page
    /// serves one library.
    NoLibraries,
    /// A library the application cannot reach (moved, removed, its access
    /// taken back; added 2026-12-01): the application's sentence.
    Unreachable,
    /// A write of any kind (an edit, a note or folder made, a rename, a
    /// move, a removal, an image, a restore) in a read-only library
    /// (added 2026-12-02; DESIGN, "The manual"): the message says so.
    ReadOnly,
    /// The Site view cannot be shown (added 2026-12-10; DESIGN, "The Site
    /// view"): a build without it, a note in no para site, a file of
    /// neither a note's kind nor a notebook's, no data folder for para's cache, no Site view for `site-link`; the
    /// message says which.
    Site,
}

/// A file's line ending (integrity rule 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineEnding {
    Lf,
    Crlf,
    /// A lone carriage return, as old Mac files have. CodeMirror reads it as
    /// a line break, so the core must too, or positions would disagree.
    Cr,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::Crlf => "\r\n",
            LineEnding::Cr => "\r",
        }
    }
}

impl Message {
    pub fn ok(id: u64, answer: Answer) -> Message {
        Message::Ok { id, answer }
    }

    pub fn error(id: Option<u64>, code: ErrorCode, message: impl Into<String>) -> Message {
        Message::Error {
            id,
            code,
            message: message.into(),
        }
    }

    pub fn to_json(&self) -> String {
        // (serialising these types cannot fail: no maps with non-string
        // keys, no floats)
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// Reads a request; on failure, the error to send back, with the request's
/// `id` when one can be found in it (boxed: a message is large beside a
/// request).
pub fn parse_request(text: &str) -> Result<Request, Box<Message>> {
    serde_json::from_str(text).map_err(|e| {
        let id = serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|v| v.get("id").and_then(serde_json::Value::as_u64));
        Box::new(Message::error(id, ErrorCode::BadRequest, e.to_string()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_of_design_read() {
        let cases = [
            r#"{"t":"hello","id":1,"protocol":0,"client":"c1"}"#,
            r#"{"t":"list","id":2}"#,
            r#"{"t":"open","id":3,"path":"a/b.md"}"#,
            r#"{"t":"push","id":4,"path":"a/b.md","version":7,"updates":[{"client":"c1","changes":[5,[0,"ab"],5]}]}"#,
            r#"{"t":"pull","id":5,"path":"a/b.md","version":7}"#,
            r#"{"t":"close","id":6,"path":"a/b.md"}"#,
            r#"{"t":"versions","id":7,"path":"a/b.md"}"#,
            r#"{"t":"fetch","id":8,"path":"a/b.md","n":12}"#,
            r#"{"t":"restore","id":9,"path":"a/b.md","n":12}"#,
            r#"{"t":"merge","id":10,"path":"a/b.md","base":"a","text":"ab"}"#,
            r#"{"t":"create","id":11,"path":"a/c","text":"C\n"}"#,
            r#"{"t":"create-folder","id":12,"path":"a/d"}"#,
            r#"{"t":"rename","id":13,"from":"a/c.md","to":"e/c.md"}"#,
            r#"{"t":"remove","id":14,"path":"e"}"#,
            r#"{"t":"removals","id":15}"#,
            r#"{"t":"search","id":16,"query":"a phrase"}"#,
            r#"{"t":"rename","id":17,"from":"a/c.md","to":"e/c.md","links":"ask"}"#,
            r#"{"t":"renames","id":18}"#,
            r#"{"t":"undo-rename","id":19,"n":7}"#,
            r#"{"t":"table","id":20,"path":"a/b.md","version":7,"at":12,"op":{"do":"realign"}}"#,
            r#"{"t":"remember","id":21,"key":"left","value":"hidden"}"#,
            r#"{"t":"taskpaper","id":22,"path":"a/b.taskpaper","version":7,"op":"done","at":[3,3],"today":"2026-11-27"}"#,
            r#"{"t":"taskpaper-query","id":23,"path":"a/b.taskpaper","version":7,"query":"@due < today","now":"2026-11-27T09:30"}"#,
            r#"{"t":"kernel-connect","id":24,"path":"a/n.ipynb","address":"http://127.0.0.1:8888","token":"t0k","kernel":"python3"}"#,
            r#"{"t":"kernel-run","id":25,"path":"a/n.ipynb","version":7,"at":120}"#,
            r#"{"t":"kernel-interrupt","id":26,"path":"a/n.ipynb"}"#,
            r#"{"t":"kernel-restart","id":27,"path":"a/n.ipynb"}"#,
            r#"{"t":"kernel-disconnect","id":28,"path":"a/n.ipynb"}"#,
            r#"{"t":"kernel-shutdown","id":29,"path":"a/n.ipynb"}"#,
            r#"{"t":"kernel-run","id":30,"path":"a/n.ipynb","version":7,"all":true}"#,
            r#"{"t":"trust","id":31,"trusted":true}"#,
            r#"{"t":"libraries","id":32}"#,
            r#"{"t":"switch","id":33,"library":"0a1b"}"#,
            r#"{"t":"open-folder","id":34}"#,
            r#"{"t":"open-folder","id":35,"library":"0a1b"}"#,
            r#"{"t":"forget","id":36,"library":"0a1b"}"#,
            r#"{"t":"menus","id":37,"off":["view.whitespace"],"on":["view.spelling"]}"#,
            r#"{"t":"git-base","id":38,"path":"a.md"}"#,
            r#"{"t":"git-log","id":39,"path":"a.md"}"#,
            r#"{"t":"git-log","id":40,"path":"a.md","from":{"after":"0a1b","path":"b.md"}}"#,
            r#"{"t":"git-show","id":41,"path":"a.md","commit":"0a1b"}"#,
            r#"{"t":"git-changes","id":42}"#,
            r#"{"t":"git-commit","id":43,"message":"m","paths":["a.md"]}"#,
            r#"{"t":"git-discard","id":44,"path":"a.md"}"#,
            r#"{"t":"format","id":45,"path":"a/b.md","version":7}"#,
            r#"{"t":"look","id":46,"look":"larger"}"#,
            r#"{"t":"look","id":47,"look":{"ground":"paper"}}"#,
            r#"{"t":"settings-file","id":48}"#,
            r#"{"t":"reveal","id":49,"path":"a/b.md"}"#,
            r#"{"t":"copy-path","id":50,"path":"a","relative":true}"#,
            r#"{"t":"open-folder","id":51,"remote":true}"#,
            r#"{"t":"duplicate","id":52,"path":"a/c.md"}"#,
            r#"{"t":"kernel-run","id":53,"path":"a/n.ipynb","version":7,"at":3,"from":"above"}"#,
        ];
        for (i, c) in cases.iter().enumerate() {
            let r = parse_request(c).unwrap();
            assert_eq!(r.id(), i as u64 + 1);
        }
    }

    #[test]
    fn answers_are_written_as_design_shows() {
        let m = Message::ok(
            1,
            Answer::Hello {
                protocol: 0,
                library: "v".into(),
                library_id: "0a1b".into(),
                instance: "x".into(),
                notes: vec![],
                settings_notes: vec![],
                styles: vec![],
                settings: None,
                memory: None,
                kinds: vec![],
                power: false,
                trust: None,
                plugins: false,
                libraries: false,
                remote: false,
                manual: false,
                settings_file: false,
                places: None,
                menus: false,
                read_only: false,
                site: false,
                format_on_save: None,
            },
        );
        assert_eq!(
            m.to_json(),
            r#"{"t":"ok","id":1,"protocol":0,"library":"v","library-id":"0a1b","instance":"x"}"#
        );
        let m = Message::Settings {
            settings: Box::new(Settings {
                file: "s.json".into(),
                values: UserSettings::default(),
                keymap: vec![],
            }),
            notes: vec![],
        };
        assert_eq!(
            m.to_json(),
            r#"{"t":"settings","settings":{"file":"s.json","write":{"ground":"auto","font":"","size":16,"ligatures":false},"read":{"ground":"auto","font":"","size":17,"ligatures":true},"code":{"font":"","ligatures":false},"math":{"font":"tex"},"indent":4,"paste":"markdown","format_on_save":"off"}}"#
        );
        let m = Message::ok(4, Answer::Push { accepted: true });
        assert_eq!(m.to_json(), r#"{"t":"ok","id":4,"accepted":true}"#);
        assert_eq!(
            Message::ok(6, Answer::Done {}).to_json(),
            r#"{"t":"ok","id":6}"#
        );
        let m = Message::Rendered {
            path: "a.md".into(),
            version: 9,
            html: "<p>x</p>\n".into(),
            blocks: vec![8, 1, 0, 1, 0, 0],
            inner: Vec::new(),
            base: None,
            keep: None,
            gap: None,
            filter: None,
            trees: Vec::new(),
        };
        assert_eq!(
            m.to_json(),
            r#"{"t":"rendered","path":"a.md","version":9,"html":"<p>x</p>\n","blocks":[8,1,0,1,0,0]}"#
        );
        let m = Message::Styled {
            path: "a.md".into(),
            version: 9,
            tokens: vec![0, 16, 3, 0],
            base: None,
            keep: None,
            languages: None,
            cells: None,
            headings: None,
            headings_keep: None,
        };
        assert_eq!(
            m.to_json(),
            r#"{"t":"styled","path":"a.md","version":9,"tokens":[0,16,3,0]}"#
        );
        let m = Message::Saved {
            path: "a.md".into(),
            version: 9,
            endings: None,
        };
        assert_eq!(m.to_json(), r#"{"t":"saved","path":"a.md","version":9}"#);
        // and read back, as the tests' clients do
        for m in [
            Message::ok(4, Answer::Push { accepted: false }),
            Message::ok(
                3,
                Answer::Open {
                    path: "a.md".into(),
                    version: 0,
                    text: "x".into(),
                    kind: Kind::Markdown,
                    site: None,
                    format_refused: None,
                },
            ),
            Message::ok(
                3,
                Answer::Open {
                    path: "a.py".into(),
                    version: 0,
                    text: "x".into(),
                    kind: Kind::Text,
                    site: None,
                    format_refused: Some(
                        "Panda has no formatter for a file of code or plain text.".into(),
                    ),
                },
            ),
            Message::ok(
                5,
                Answer::Pull {
                    version: 0,
                    updates: vec![],
                },
            ),
            Message::ok(6, Answer::Done {}),
            Message::ok(
                7,
                Answer::Versions {
                    versions: vec![VersionInfo {
                        n: 1,
                        path: "a.md".into(),
                        time: 2,
                        origin: "saved".into(),
                        size: 3,
                    }],
                },
            ),
            Message::ok(
                8,
                Answer::Fetch {
                    n: 1,
                    text: "x".into(),
                },
            ),
            Message::ok(
                10,
                Answer::Merge {
                    clean: false,
                    copy: Some("c.md".into()),
                    folder: None,
                },
            ),
            Message::Files {
                present: vec![],
                gone: vec!["a".into()],
                folders: vec!["b".into()],
            },
            Message::Listing {
                files: vec![],
                folders: vec!["b".into()],
                whole: false,
            },
            Message::Listing {
                files: vec![],
                folders: vec![],
                whole: true,
            },
            Message::Renamed {
                path: "a.md".into(),
                to: "b/a.md".into(),
                kind: Some(Kind::Markdown),
            },
            Message::Renamed {
                path: "a.md".into(),
                to: "b/a.py".into(),
                kind: Some(Kind::Text),
            },
            Message::Trashed {
                path: "a.md".into(),
                trash: ".panda/trash/x/a.md".into(),
            },
            Message::ok(
                11,
                Answer::Made {
                    path: "a.md".into(),
                    links: None,
                    changed: None,
                },
            ),
            Message::ok(
                11,
                Answer::Made {
                    path: "b.md".into(),
                    links: Some(vec![LinkCount {
                        path: "c.md".into(),
                        links: 2,
                    }]),
                    changed: None,
                },
            ),
            Message::ok(
                11,
                Answer::Made {
                    path: "b.md".into(),
                    links: None,
                    changed: Some(LinksChanged {
                        notes: 1,
                        links: 2,
                        n: Some(7),
                        kept: 0,
                        skipped: 1,
                    }),
                },
            ),
            Message::ok(
                17,
                Answer::Renames {
                    renames: vec![RenameInfo {
                        n: 7,
                        from: "a.md".into(),
                        to: "b.md".into(),
                        time: 9,
                        notes: 1,
                        links: 2,
                    }],
                },
            ),
            Message::ok(
                12,
                Answer::Trashed {
                    trash: ".panda/trash/x/a.md".into(),
                },
            ),
            Message::ok(
                13,
                Answer::Removals {
                    removals: vec![Removal {
                        path: "a.md".into(),
                        n: 3,
                        time: 4,
                        size: 5,
                    }],
                },
            ),
            Message::Conflict {
                path: "a.md".into(),
                copy: "b.md".into(),
                folder: None,
            },
            Message::Conflict {
                path: "a.md".into(),
                copy: "a (conflict 2026-11-28 10-00-00).md".into(),
                folder: Some("Drafts".into()),
            },
            Message::ok(
                17,
                Answer::TaskPaper {
                    answer: crate::outline::Answer {
                        edits: vec![crate::outline::Edit {
                            from: 3,
                            to: 3,
                            insert: " @done(2026-11-27)".into(),
                        }],
                        selection: Some([4, 4]),
                        markdown: None,
                    },
                },
            ),
            Message::ok(
                17,
                Answer::TaskPaper {
                    answer: crate::outline::Answer {
                        edits: vec![],
                        selection: None,
                        markdown: Some("# A\n".into()),
                    },
                },
            ),
            Message::ok(
                18,
                Answer::TaskPaperQuery {
                    shown: crate::outline::Shown {
                        matches: vec![2, 5],
                        context: vec![1],
                    },
                },
            ),
            Message::ok(
                16,
                Answer::GitBase {
                    commit: "0a1b2c3d".into(),
                    text: Some("a\n".into()),
                },
            ),
            Message::ok(
                16,
                Answer::GitBase {
                    commit: String::new(),
                    text: None,
                },
            ),
            Message::ok(
                16,
                Answer::GitLog {
                    commits: vec![crate::git::CommitInfo {
                        id: "0a1b".into(),
                        time: 1_790_000_000_000,
                        author: "Made Up".into(),
                        summary: "First".into(),
                        path: "a.md".into(),
                    }],
                    next: Some(crate::git::Cursor {
                        after: "0a1b".into(),
                        path: "b.md".into(),
                    }),
                },
            ),
            Message::ok(
                16,
                Answer::GitLog {
                    commits: vec![],
                    next: None,
                },
            ),
            Message::ok(
                16,
                Answer::GitShow {
                    shown: true,
                    text: Some("b".into()),
                    before: None,
                },
            ),
            Message::ok(
                16,
                Answer::GitChanges {
                    changes: crate::git::Changes {
                        files: vec![crate::git::Change {
                            path: "a.md".into(),
                            mark: crate::git::Mark::Removed,
                            link: false,
                            no_discard: true,
                        }],
                        branch: Some("main".into()),
                        author: Some("Made Up <made-up@example.invalid>".into()),
                        ..crate::git::Changes::default()
                    },
                },
            ),
            Message::ok(
                16,
                Answer::GitChanges {
                    changes: crate::git::Changes::default(),
                },
            ),
            Message::ok(
                16,
                Answer::GitCommitted {
                    committed: crate::git::Committed {
                        id: "0a1b".into(),
                        count: 2,
                        branch: "main".into(),
                    },
                },
            ),
            Message::ok(
                16,
                Answer::Search {
                    hits: vec![SearchHit {
                        path: "a.md".into(),
                        line: 3,
                        col: 4,
                        text: "The cat".into(),
                        at: 4,
                        len: 3,
                    }],
                    more: true,
                    skipped: 0,
                    remote: 0,
                },
            ),
            Message::Rendered {
                path: "a.md".into(),
                version: 3,
                html: "<p>x</p>\n".into(),
                blocks: vec![8, 1, 0, 1, 0, 0],
                inner: Vec::new(),
                base: None,
                keep: None,
                gap: None,
                filter: None,
                trees: Vec::new(),
            },
            Message::Rendered {
                path: "a.md".into(),
                version: 4,
                html: "\n<p>y</p>".into(),
                blocks: vec![9, 2, 0],
                inner: vec![1, 8],
                base: Some(3),
                keep: Some([1, 1]),
                gap: Some(0),
                filter: None,
                trees: Vec::new(),
            },
            Message::Styled {
                path: "a.md".into(),
                version: 4,
                tokens: vec![4, 0],
                base: Some(3),
                keep: Some([1, 0]),
                languages: Some(vec!["".into(), "python".into()]),
                cells: Some(vec![
                    None,
                    Some(CellShown {
                        n: 3,
                        count: Some(5),
                        outputs: vec!["ab".into()],
                        run: None,
                    }),
                ]),
                headings: Some(vec!["A b".into()]),
                headings_keep: Some([2, 3]),
            },
            Message::Outputs {
                path: "a.ipynb".into(),
                outputs: vec![ShownOutput {
                    hash: "ab".into(),
                    kind: "stream".into(),
                    name: Some("stdout".into()),
                    ename: None,
                    evalue: None,
                    index: 0,
                    items: vec![ShownItem {
                        mime: "text/plain".into(),
                        how: "text".into(),
                        text: Some("<b>x</b>".into()),
                        more: true,
                        size: None,
                        width: None,
                        height: None,
                    }],
                    scripts: false,
                }],
            },
            Message::ok(
                1,
                Answer::Hello {
                    protocol: 0,
                    library: "v".into(),
                    library_id: "0a1b".into(),
                    instance: "x".into(),
                    notes: vec![],
                    settings_notes: vec![],
                    styles: crate::style::STYLES[..2].to_vec(),
                    settings: Some(Box::new(Settings {
                        file: "/home/x/.config/panda/settings.json".into(),
                        values: UserSettings::default(),
                        keymap: vec![KeyBlock {
                            context: Some("editor".into()),
                            bindings: [("ctrl-t".to_string(), None)].into(),
                        }],
                    })),
                    memory: Some([("left".to_string(), "hidden".to_string())].into()),
                    kinds: crate::kind::all_names(),
                    power: false,
                    trust: Some(Trust {
                        trusted: false,
                        fixed: "alone".into(),
                    }),
                    plugins: true,
                    libraries: true,
                    remote: true,
                    manual: true,
                    settings_file: false,
                    places: Some(Places {
                        file_manager: Some(FileManager::Explorer),
                        separator: '\\',
                    }),
                    menus: true,
                    read_only: true,
                    site: false,
                    format_on_save: Some(crate::user::OnOff::On),
                },
            ),
            Message::ok(
                9,
                Answer::Format {
                    answer: crate::format::Answer {
                        version: 7,
                        edits: vec![crate::format::Edit {
                            from: 3,
                            to: 5,
                            insert: " ".into(),
                        }],
                        notice: None,
                    },
                },
            ),
            Message::Trust {
                trust: Trust {
                    trusted: true,
                    fixed: String::new(),
                },
                message: None,
            },
            Message::Trust {
                trust: Trust::default(),
                message: Some("the list is damaged".into()),
            },
            Message::Settings {
                settings: Box::new(Settings {
                    file: "s.json".into(),
                    values: UserSettings::default(),
                    keymap: vec![],
                }),
                notes: vec!["s.json: it is not valid JSON".into()],
            },
            Message::Kernel {
                path: "a/n.ipynb".into(),
                kernel: KernelInfo {
                    state: KernelState::Busy,
                    name: "python3".into(),
                    display: "Python 3".into(),
                    address: "http://127.0.0.1:8888".into(),
                    running: 1,
                    queued: 2,
                },
                message: Some("x".into()),
            },
            Message::Git {
                view: crate::git::View {
                    state: crate::git::State::Repository,
                    message: None,
                    head: Some(crate::git::Head {
                        branch: Some("main".into()),
                        commit: Some("0123abcd".into()),
                        doing: Some(crate::git::Doing::Rebase),
                        ..Default::default()
                    }),
                    marks: Some(crate::git::Marks {
                        files: [("a.md".to_string(), crate::git::Mark::Conflicted)].into(),
                        untracked: vec!["new".into()],
                        ignored: vec!["build".into()],
                        removed: 2,
                        too_many: false,
                    }),
                    above: true,
                    writes: true,
                    sync: Some(crate::git::sync::SyncView {
                        upstream: Some("origin/main".into()),
                        host: Some("box".into()),
                        ahead: 2,
                        behind: 1,
                        failed: Some(crate::git::sync::Failed::NotAnswering),
                        failed_since: Some(1),
                        message: Some("x".into()),
                        copies: vec![crate::git::sync::Copy {
                            path: "a.md".into(),
                            copy: "a (conflict, box, 2026-12-07 10-00).md".into(),
                            commit: "0".repeat(40),
                        }],
                        kept: vec![crate::git::sync::Kept {
                            path: "b.md".into(),
                            removed_here: true,
                        }],
                        ..Default::default()
                    }),
                },
            },
            Message::Git {
                view: crate::git::View {
                    state: crate::git::State::Refused,
                    message: Some("x".into()),
                    ..Default::default()
                },
            },
            Message::ok(
                24,
                Answer::Kernel {
                    kernel: KernelInfo {
                        state: KernelState::Idle,
                        name: "python3".into(),
                        display: "Python 3".into(),
                        address: "http://127.0.0.1:8888".into(),
                        running: 0,
                        queued: 0,
                    },
                },
            ),
            Message::ok(
                24,
                Answer::Kernels {
                    kernels: vec![KernelSpec {
                        name: "python3".into(),
                        display: "Python 3".into(),
                        language: "python".into(),
                    }],
                    default: Some("python3".into()),
                    wanted: Some("ir".into()),
                },
            ),
            Message::ok(25, Answer::Queued { queued: 3 }),
            Message::ok(
                32,
                Answer::Libraries {
                    libraries: vec![
                        LibraryRow {
                            token: "0a1b".into(),
                            name: "Notes".into(),
                            place: "~/Notes".into(),
                            kind: LibraryKind::Folder,
                            current: true,
                            open: true,
                            forget: false,
                        },
                        LibraryRow {
                            token: "2c3d".into(),
                            name: "Drafts".into(),
                            place: String::new(),
                            kind: LibraryKind::Panda,
                            current: false,
                            open: false,
                            forget: false,
                        },
                    ],
                },
            ),
            Message::ok(32, Answer::Libraries { libraries: vec![] }),
        ] {
            let back: Message = serde_json::from_str(&m.to_json()).unwrap();
            assert_eq!(back, m);
        }
    }

    #[test]
    fn trust_is_written_as_design_shows() {
        let m = Message::Trust {
            trust: Trust {
                trusted: false,
                fixed: String::new(),
            },
            message: None,
        };
        assert_eq!(m.to_json(), r#"{"t":"trust","trusted":false}"#);
        let e = Message::error(Some(3), ErrorCode::Restricted, "x");
        assert_eq!(
            e.to_json(),
            r#"{"t":"error","id":3,"code":"restricted","message":"x"}"#
        );
    }

    #[test]
    fn the_switchers_list_is_written_as_design_shows() {
        let m = Message::ok(
            5,
            Answer::Libraries {
                libraries: vec![
                    LibraryRow {
                        token: "0a1b".into(),
                        name: "Notes".into(),
                        place: "~/Notes".into(),
                        kind: LibraryKind::Folder,
                        current: true,
                        open: true,
                        forget: false,
                    },
                    LibraryRow {
                        token: "2c3d".into(),
                        name: "Letter.md".into(),
                        place: String::new(),
                        kind: LibraryKind::File,
                        current: false,
                        open: false,
                        forget: true,
                    },
                ],
            },
        );
        assert_eq!(
            m.to_json(),
            r#"{"t":"ok","id":5,"libraries":[{"token":"0a1b","name":"Notes","place":"~/Notes","kind":"folder","current":true,"open":true},{"token":"2c3d","name":"Letter.md","kind":"file","forget":true}]}"#
        );
        for (code, text) in [
            (ErrorCode::NoLibraries, "no-libraries"),
            (ErrorCode::Unreachable, "unreachable"),
            (ErrorCode::ReadOnly, "read-only"),
        ] {
            assert_eq!(
                Message::error(Some(1), code, "x").to_json(),
                format!(r#"{{"t":"error","id":1,"code":"{text}","message":"x"}}"#)
            );
        }
        // (a request names a library by its token only: anything else in
        // it is ignored, as every unknown field)
        let r = parse_request(r#"{"t":"switch","id":2,"library":"0a1b","path":"/etc"}"#).unwrap();
        assert_eq!(
            r,
            Request::Switch {
                id: 2,
                library: "0a1b".into()
            }
        );
        assert!(parse_request(r#"{"t":"switch","id":2}"#).is_err());
        assert!(parse_request(r#"{"t":"forget","id":2,"library":7}"#).is_err());
    }

    #[test]
    fn a_token_is_never_written_by_debug() {
        let r = parse_request(
            r#"{"t":"kernel-connect","id":1,"path":"n.ipynb","address":"http://h","token":"s3cr3t-t0k3n"}"#,
        )
        .unwrap();
        assert!(!format!("{r:?}").contains("s3cr3t"));
        let Request::KernelConnect { token, .. } = &r else {
            panic!("{r:?}")
        };
        assert_eq!(token.expose(), "s3cr3t-t0k3n");
        // and the kernel's event never has a field for it
        let m = Message::Kernel {
            path: "n.ipynb".into(),
            kernel: KernelInfo {
                state: KernelState::Idle,
                name: String::new(),
                display: String::new(),
                address: "http://h".into(),
                running: 0,
                queued: 0,
            },
            message: None,
        };
        assert_eq!(
            m.to_json(),
            r#"{"t":"kernel","path":"n.ipynb","state":"idle","name":"","display":"","address":"http://h"}"#
        );
    }

    #[test]
    fn a_bad_request_keeps_its_id_when_it_has_one() {
        let e = parse_request(r#"{"t":"open","id":9}"#).unwrap_err();
        assert!(matches!(
            *e,
            Message::Error {
                id: Some(9),
                code: ErrorCode::BadRequest,
                ..
            }
        ));
        let e = parse_request("not json").unwrap_err();
        assert!(matches!(*e, Message::Error { id: None, .. }));
    }
}
