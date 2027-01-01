//! The documents open on this server: for each, the core's `Document`, the
//! connections that follow it, what its file holds, and two tasks: one
//! saves it a moment after the last change, one renders its newest
//! version.
//!
//! Every message to a connection goes through that connection's outbox,
//! and the messages about a document are sent while its lock is held, so
//! each follower sees answers and events in the order the core made them.
//!
//! Integrity rule 3: an update is in the history database's journal (on
//! the disk) before its push is answered `accepted`; a document loaded
//! again (after a restart) is its journal replayed. Rule 6: the file is
//! read again before each save, when the watcher reports a change, and
//! when a page opens a document whose file's size or time changed; what
//! the core did not write is followed or merged (`outside`).
//!
//! A notebook (DESIGN, "Notebooks in the editor") is a document whose text
//! is not its file: the notebook read from the file is kept beside the
//! text (its carrier), each save puts the text into it, and the bytes
//! that gives are what is written, recorded and compared, as a note's
//! bytes are; the journal keeps the text with the file.
//!
//! Notes and folders made, renamed, moved and removed by a page (`create`,
//! `rename`, `remove`...): the file system's part is the core's
//! (`panda_core::files`); here the open documents follow (a rename keeps
//! them open under the new path, a removal closes them), and the history
//! records it.
//!
//! The locks are taken in one order: `loading` (one document loaded, or
//! one operation on files, at a time), a document's `io` (several at once
//! only by an operation, in the order of their paths), its `state` (the
//! same), then the database. A document's `place` is taken alone.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use panda_core::coordinated::Coordinated;
use panda_core::files::{self, OpError};
use panda_core::history::{self, History, LinkedNote, Origin};
use panda_core::includes::Includes;
use panda_core::notebook::Notebook;
use panda_core::protocol::{
    Answer, CellShown, ErrorCode, FileEntry, FilterBy, KernelInfo, KernelState, LinkCount,
    LinksChanged, LinksMode, Message, Removal, RenameInfo, RunFrom, Trust, Update, VersionInfo,
};
use panda_core::render::{self, Extensions};
use panda_core::shown::{self, Shown};
use panda_core::site::Numbers;
use panda_core::{Document, Kind, Library, encoding, library, merge, save};
use panda_core::{links, outline, search, style, table};
use tokio::sync::{Notify, mpsc};

use crate::Lone;
use crate::kernel::Link;
use crate::kernel::runs::{self, Job, Runs};

/// The client of the updates that change a note's links for a rename
/// (and back, for its undo).
pub const LINKS_CLIENT: &str = "links";

/// What `rename` and `undo-rename` answer (protocol 0's `Made`).
#[derive(Debug)]
pub struct Renamed {
    pub path: String,
    /// `links: "ask"` and links would change: nothing was renamed.
    pub links: Option<Vec<LinkCount>>,
    pub changed: Option<LinksChanged>,
}

impl Renamed {
    fn to(path: String) -> Renamed {
        Renamed {
            path,
            links: None,
            changed: None,
        }
    }

    pub fn answer(self) -> Answer {
        Answer::Made {
            path: self.path,
            links: self.links,
            changed: self.changed,
        }
    }
}

/// How many updates a document keeps for `pull`, in memory and in the
/// journal: between this and twice this, and always every one since the
/// last save. A page further behind starts over (DESIGN, protocol 0).
pub const KEEP: usize = 1000;

/// The most a connection may have waiting to be sent, in bytes. A page that
/// reads more slowly than its documents change is disconnected rather than
/// holding the server's memory; it reconnects and catches up with `pull`.
/// 40 MB since 2026-11-28 (32 before): room for an opening at the bounds
/// below, 20 + 4 + 10 MB, and the rest.
pub const OUTBOX_LIMIT: usize = 40 << 20;

/// The most trees, in bytes, that a patch carries for the page's filters
/// (`Message::Rendered::trees`): a key's are a few kilobytes.
const TREES_MAX: usize = 1_000_000;

/// The most a document's opening may send of its text, as JSON: a 16 MB
/// file of quotes or control characters is far more as sent. Above it the
/// document is not opened, in words
/// (what cannot fit in [`OUTBOX_LIMIT`] dropped the page, which opened
/// it again for ever).
pub const OPEN_MAX: usize = 20 << 20;
/// The most a document's whole styling (`styled`) may be, as JSON; above
/// it the document has neither styling nor preview, and its pages are
/// told why (`unshown`). Measured in the three engines (DESIGN, "Security
/// rules"): every page is past usable in WebKit before its styling is
/// this large, so it stays a guard.
pub const STYLED_MAX: usize = 4 << 20;
/// The most a document's whole preview (`rendered`) may be, as JSON;
/// above it the document has no preview. 10 MB (6 at first): a notebook's
/// preview of 50 to 500 tables of outputs is 8.4 MB (its outputs' budget)
/// and stays usable. With [`OPEN_MAX`] and [`STYLED_MAX`], what an opening
/// sends fits in [`OUTBOX_LIMIT`].
pub const RENDERED_MAX: usize = 10 << 20;

/// The length of a message as JSON, counted without making it.
fn json_len(m: &Message) -> usize {
    struct Count(usize);
    impl io::Write for Count {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0 += b.len();
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut c = Count(0);
    let _ = serde_json::to_writer(&mut c, m);
    c.0
}

/// The length of a text as a JSON string, its quotes included.
fn json_str_len(text: &str) -> usize {
    2 + text
        .bytes()
        .map(|b| match b {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0c => 2,
            0..=0x1f => 6,
            _ => 1,
        })
        .sum::<usize>()
}

/// A document's styling or preview not sent, as its pages are told.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Unshown {
    styling: bool,
    preview: bool,
    message: String,
}

impl Unshown {
    /// Neither, for the styling's size (as JSON).
    fn styling(key: &str, size: usize) -> Unshown {
        Unshown {
            styling: true,
            preview: true,
            message: format!(
                "{key} is too large to colour or preview: its colours would be {} to send, more than the {} MB a page is sent at once. Its text is edited and saved as usual.",
                megabytes(size),
                STYLED_MAX >> 20
            ),
        }
    }

    /// No preview, for its size (as JSON).
    fn preview(key: &str, size: usize) -> Unshown {
        Unshown {
            styling: false,
            preview: true,
            message: format!(
                "{key} is too large to preview: its preview would be {} to send, more than the {} MB a page is sent at once. Its text is edited and saved as usual.",
                megabytes(size),
                RENDERED_MAX >> 20
            ),
        }
    }

    fn event(&self, path: &str, version: u64) -> Message {
        Message::Unshown {
            path: path.to_string(),
            version,
            styling: self.styling,
            preview: self.preview,
            message: self.message.clone(),
        }
    }
}

/// A size in megabytes, in words ("25.5 MB").
fn megabytes(n: usize) -> String {
    format!("{:.1} MB", n as f64 / (1 << 20) as f64)
}

/// A connection, as the documents know it.
pub type ConnId = u64;

/// A connection's outgoing messages, as JSON, bounded by [`OUTBOX_LIMIT`].
#[derive(Clone)]
pub struct Outbox {
    tx: mpsc::UnboundedSender<String>,
    queued: Arc<AtomicUsize>,
    overflow: Arc<Notify>,
}

/// What a message costs in the outbox: its text and some overhead, so that
/// many small messages count too.
fn cost(json: &str) -> usize {
    json.len() + 64
}

impl Outbox {
    pub fn new() -> (Outbox, mpsc::UnboundedReceiver<String>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let outbox = Outbox {
            tx,
            queued: Arc::new(AtomicUsize::new(0)),
            overflow: Arc::new(Notify::new()),
        };
        (outbox, rx)
    }

    pub fn send(&self, m: &Message) {
        let json = m.to_json();
        let size = cost(&json);
        if self.queued.fetch_add(size, Ordering::SeqCst) + size > OUTBOX_LIMIT {
            // (the connection is closed; what it missed it pulls when back)
            self.overflow.notify_one();
            return;
        }
        // (a connection that has gone has no one to tell)
        let _ = self.tx.send(json);
    }

    /// The connection's writer sent `json`.
    pub fn sent(&self, json: &str) {
        self.queued.fetch_sub(cost(json), Ordering::SeqCst);
    }

    /// Returns when the outbox overflowed.
    pub async fn overflowed(&self) {
        self.overflow.notified().await;
    }
}

/// An error to answer a request with.
pub type Refusal = (ErrorCode, String);

fn refusal(e: OpError) -> Refusal {
    (e.code, e.message)
}

fn db_failed() -> Refusal {
    (ErrorCode::Io, "the history database failed".to_string())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic while the lock was held cannot leave a document half
    // changed (changes are applied to a copy, then swapped in), so the
    // state is still good.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What is told of each file a save wrote ([`Shared::on_save`]).
pub type OnSave = Box<dyn Fn(&Path) + Send + Sync>;

/// What the documents share: the library, its format, the history database,
/// and every connection (for the events about the library).
pub struct Shared {
    pub library: Library,
    pub extensions: Extensions,
    debounce: Duration,
    db: Mutex<History>,
    /// Whether the database failed during this run (and was replaced by
    /// one in memory).
    failed: AtomicBool,
    conns: Mutex<HashMap<ConnId, Outbox>>,
    /// A file opened alone: its folders of Panda's own (canonical).
    lone: Option<Lone>,
    /// Where a save of one of the person's own files (`Library::with_own`)
    /// makes its temporary file, never in their folder.
    own_temporary: Option<PathBuf>,
    /// The documents in memory, loaded or not yet dropped by their tasks
    /// (for the tests: a document let go of is dropped).
    alive: AtomicUsize,
    /// Whether this library is trusted on this device (DESIGN, "Trusting
    /// a library"): asked by what runs code.
    pub trust: crate::trust::Gate,
    /// The library's git, read on its own thread (DESIGN, "Git in
    /// Panda"); set once the server started it.
    pub git: std::sync::OnceLock<Arc<crate::git::Git>>,
    /// Told of each file a save of the editor's wrote (the Site view opens
    /// a site again when its `parasite.toml` is saved: `site.rs`).
    pub on_save: std::sync::OnceLock<OnSave>,
    /// The library's reading format by its name and its own
    /// `format_on_save` (DESIGN, "Formatting"); set once by the server at
    /// start (unset: `pfm`, and the person's setting).
    pub formatting: std::sync::OnceLock<Formatting>,
    /// The library's plugins (DESIGN, "Plugins"); set once by the server at
    /// start (unset: none).
    #[cfg(feature = "plugins")]
    pub plugins: std::sync::OnceLock<Arc<crate::plugins::Library>>,
}

/// What Format Document needs of the library's settings.
#[derive(Clone, Debug, Default)]
pub struct Formatting {
    /// pandadown's name of the reading format (the one in force: the
    /// default when the library's was refused).
    pub format: String,
    pub format_on_save: Option<panda_core::user::OnOff>,
}

impl Shared {
    /// What formatting reads of the library.
    pub fn format_context(&self) -> panda_core::format::Context<'_> {
        panda_core::format::Context {
            library: &self.library,
            format: self
                .formatting
                .get()
                .map_or(render::DEFAULT_FORMAT, |f| f.format.as_str()),
            extensions: self.extensions,
        }
    }

    /// Refuses every write in a read-only library (`Library::read_only`;
    /// DESIGN, "The manual"): what the page asks (an edit, a note, a
    /// rename, a move, a removal, an image, a restore, a merge, a kernel's
    /// outputs) and, below it, every save of a note.
    pub fn writable(&self) -> Result<(), Refusal> {
        if self.library.is_read_only() {
            return Err((
                ErrorCode::ReadOnly,
                panda_core::library::READ_ONLY.to_string(),
            ));
        }
        Ok(())
    }

    /// The filters of the library's plugins that the note at `file` goes
    /// through; none in a para site, whose own say what its pages are.
    fn plugins_for(&self, file: &Path) -> Vec<String> {
        #[cfg(feature = "plugins")]
        if let Some(p) = self.plugins.get() {
            let run = p.now(self).run.clone();
            if !run.is_empty() && panda_core::site::site_of(&self.library, file).is_none() {
                return run;
            }
        }
        let _ = file;
        Vec::new()
    }

    /// Runs `f` on the database. When it fails, the run goes on with a
    /// database in memory (the documents are in memory and the files are
    /// the truth: nothing waits on the database), and every page is told
    /// once. `None` when it failed.
    pub fn db<T>(&self, f: impl FnOnce(&mut History) -> history::Result<T>) -> Option<T> {
        let mut db = lock(&self.db);
        match f(&mut db) {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("panda: the history database failed: {e}");
                if !self.failed.swap(true, Ordering::SeqCst) {
                    if let Ok(memory) = History::in_memory() {
                        *db = memory;
                    }
                    self.tell_all(&Message::Notice {
                        message: format!(
                            "The history database failed ({e}). Editing goes on and files are \
                             saved, but until the server restarts, history is kept in memory \
                             only, and an edit not yet saved is lost if the server stops."
                        ),
                    });
                }
                None
            }
        }
    }

    pub fn tell_all(&self, m: &Message) {
        for outbox in lock(&self.conns).values() {
            outbox.send(m);
        }
    }

    pub fn instance(&self) -> String {
        self.db(|h| h.instance()).unwrap_or_default()
    }

    /// Something changed that git may see differently (a file of the
    /// library, `.git`, the library's trust): it is read again soon, on
    /// its own thread.
    pub fn poke_git(&self) {
        if let Some(g) = self.git.get() {
            g.poke();
        }
    }

    /// The library's trust now (its list read again; call it off the async
    /// threads), and why the list is not believed if it is not. When it
    /// changed without the person asking (the list changed or damaged,
    /// another folder at the library's path), every page is told, and a
    /// running kernel's session ends.
    pub fn trust_now(&self) -> (Trust, Option<String>) {
        let (trust, note, changed) = self.trust.now();
        if changed {
            let message = if trust.trusted {
                None
            } else {
                Some(note.clone().unwrap_or_else(|| {
                    "This library is no longer trusted on this device (the list of trusted \
                     libraries changed, or another folder is at its place): Panda runs none of \
                     its code."
                        .to_string()
                }))
            };
            self.tell_all(&Message::Trust {
                trust: trust.clone(),
                message,
            });
            self.poke_git();
        }
        (trust, note)
    }

    /// What would run code asks this first (off the async threads):
    /// refused, in words, unless the library is trusted now.
    pub fn check_trust(&self) -> Result<(), Refusal> {
        let (trust, note) = self.trust_now();
        if trust.trusted {
            Ok(())
        } else {
            Err(self.trust.refusal(note))
        }
    }

    /// The person trusts this library, or restricts it again (`trust`;
    /// off the async threads): every page is told what holds after.
    pub fn set_trust(&self, trusted: bool) -> Result<(), Refusal> {
        let done = self.trust.set(trusted);
        let (trust, _, _) = self.trust.now();
        self.tell_all(&Message::Trust {
            trust,
            message: None,
        });
        self.poke_git();
        done.map(|_| ())
    }

    /// Writes `bytes` over `file` atomically (rule 2), or (`new`) where
    /// nothing is: through a temporary beside it, or, for a file opened
    /// alone, through Panda's own folder for saving (its folder is not
    /// written in); in a coordinated library, inside a coordinated write,
    /// through Panda's own folder too.
    fn replace(&self, file: &Path, bytes: &[u8], new: bool) -> io::Result<()> {
        if self.library.is_read_only() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                panda_core::library::READ_ONLY,
            ));
        }
        if let Some(key) = self.library.key(file)
            && self.library.is_own(&key)
        {
            // the person's own file: through Panda's own folder for saving,
            // nothing made beside it; never made where it is not
            let temporary = self.own_temporary.as_ref().ok_or_else(|| {
                io::Error::other("no folder of Panda’s own for saving the person’s file")
            })?;
            std::fs::create_dir_all(temporary)?;
            return if new {
                Err(io::Error::other(format!(
                    "{key} is not there: Panda does not make it here (Settings… makes it)"
                )))
            } else {
                save::write_atomic_via(file, bytes, temporary)
            };
        }
        if let Some(c) = self.library.coordinated() {
            // (DESIGN, "Coordinated reads and saves": a coordinated write,
            // its temporary in Panda's own folder)
            return c.write(file, |at| c.put(at, bytes, new));
        }
        match (&self.lone, new) {
            (Some(l), false) => save::write_atomic_via(file, bytes, &l.temporary),
            (Some(l), true) => save::write_new_via(file, bytes, &l.temporary),
            (None, false) => save::write_atomic(file, bytes),
            (None, true) => save::write_new(file, bytes),
        }
    }
}

/// Where a conflict's second file went (`keep_beside`): its path in the
/// library, or, for a file opened alone, its name in `folder`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub copy: String,
    pub folder: Option<String>,
}

pub struct Docs {
    shared: Arc<Shared>,
    /// By canonical path: two names for one file (a symbolic link inside
    /// the library) are one document.
    open: Mutex<HashMap<PathBuf, Arc<Doc>>>,
    /// One document loaded, or one operation on files, at a time: loading
    /// replays a journal and may write (a save left half done, a
    /// conflict's second file), and an operation moves documents.
    loading: Mutex<()>,
    /// The searches that may scan at once, whichever pages asked: the
    /// others wait their turn (a scan holds about five bytes for each
    /// byte of the note it reads).
    searches: Gate,
    /// The files and folders the pages were last told of (the list's
    /// answer, then each `files` message), so that the check on return
    /// ([`Docs::recheck`]) can say what went while nothing watched. `None`
    /// until a page asks for the list.
    told: Arc<Mutex<Option<Told>>>,
    /// The listing for the pages under way, if one is ([`Docs::list`]).
    walking: Arc<Walking>,
}

/// How long a page's `list` waits for the listing before it is answered
/// with what is listed so far, the rest following in parts (DESIGN, "The
/// first opening of a library, shown as it happens"): a tenth of a
/// second, what a person takes as at once; a local library of tens of
/// thousands of notes is listed whole within it (100,000 in about 40 ms),
/// so its pages get one answer, as before.
pub const ANSWER_WITHIN: Duration = Duration::from_millis(100);

/// How often the pages waiting for a listing under way are sent what was
/// listed since (DESIGN, "The first opening of a library, shown as it
/// happens": each part makes the page draw its list again, measured
/// there).
pub const PART_EVERY: Duration = Duration::from_millis(250);

/// The name of the thread of a page's listing, and of its folders'
/// readers.
pub const LISTING_THREAD: &str = "listing";

/// A listing for the pages under way, shared with the thread that walks.
#[derive(Default)]
struct Walking {
    walk: Mutex<Option<Walk>>,
    /// The walk ended.
    ended: Condvar,
}

/// What a listing under way has found, and whom it tells.
#[derive(Default)]
struct Walk {
    /// Everything listed so far (followed by what the watcher tells:
    /// [`Docs::tell_files`]), for a page that asks now.
    files: BTreeMap<String, FileEntry>,
    folders: BTreeSet<String>,
    /// Listed since the waiting pages were last told.
    fresh: Vec<FileEntry>,
    fresh_folders: Vec<String>,
    /// The `list` requests to answer when the walk ends or at
    /// [`ANSWER_WITHIN`], whichever is first.
    asked: Vec<(u64, Outbox)>,
    /// Answered `arriving` already: a later `list` is answered at once.
    answered: bool,
    /// The connections answered `arriving`, told each part.
    waiting: Vec<Outbox>,
    /// The walk's end: the whole listing, or why there is none.
    done: Option<io::Result<library::Listing>>,
}

impl Walk {
    fn add(&mut self, part: library::Listing) {
        for f in &part.files {
            self.files.insert(f.path.clone(), f.clone());
        }
        self.folders.extend(part.folders.iter().cloned());
        self.fresh.extend(part.files);
        self.fresh_folders.extend(part.folders);
    }

    /// What is listed so far, as the answer to `list` `id`; the connection
    /// is told the rest as it comes.
    fn answer_arriving(&mut self, id: u64, tx: Outbox) {
        tx.send(&Message::ok(
            id,
            Answer::List {
                files: self.files.values().cloned().collect(),
                folders: self.folders.iter().cloned().collect(),
                arriving: true,
            },
        ));
        self.waiting.push(tx);
    }

    /// The waiting connections told what was listed since (`whole`: and
    /// that the list is whole).
    fn tell_fresh(&mut self, whole: bool) {
        if self.fresh.is_empty() && self.fresh_folders.is_empty() && !whole {
            return;
        }
        let m = Message::Listing {
            files: std::mem::take(&mut self.fresh),
            folders: std::mem::take(&mut self.fresh_folders),
            whole,
        };
        for tx in &self.waiting {
            tx.send(&m);
        }
    }
}

/// What the pages were told is in the library: paths relative to its
/// root, with `/`.
struct Told {
    files: BTreeSet<String>,
    folders: BTreeSet<String>,
    /// The files told not downloaded on this device (`FileEntry::remote`).
    remote: BTreeSet<String>,
}

impl Told {
    fn of(l: &library::Listing) -> Told {
        Told {
            files: l.files.iter().map(|f| f.path.clone()).collect(),
            folders: l.folders.iter().cloned().collect(),
            remote: l
                .files
                .iter()
                .filter(|f| f.remote)
                .map(|f| f.path.clone())
                .collect(),
        }
    }

    /// Follows a `files` message as a page does: what is gone (a folder
    /// with everything under it) first, then what is there.
    fn follow(&mut self, present: &[FileEntry], gone: &[String], folders: &[String]) {
        for g in gone {
            for set in [&mut self.files, &mut self.folders, &mut self.remote] {
                set.remove(g);
                // (everything under `g/`: from "g/" to "g0", '0' following '/')
                let under: Vec<String> = set
                    .range(format!("{g}/")..format!("{g}0"))
                    .cloned()
                    .collect();
                for u in under {
                    set.remove(&u);
                }
            }
        }
        self.files.extend(present.iter().map(|f| f.path.clone()));
        for f in present {
            if f.remote {
                self.remote.insert(f.path.clone());
            } else {
                self.remote.remove(&f.path);
            }
        }
        self.folders.extend(folders.iter().cloned());
    }
}

/// What the check on return ([`Docs::recheck`]) found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rechecked {
    /// The open documents whose files were compared (their size and time).
    pub open: usize,
    /// Those whose file had changed, read again and followed.
    pub changed: usize,
    /// The files listed (the library walked); 0 when no page had asked
    /// for the list yet (nothing walked then).
    pub files: usize,
    /// Files and folders that came, and that went, since the pages were
    /// last told.
    pub came: usize,
    pub went: usize,
    /// Files the pages knew whose mark "not downloaded" changed (fetched,
    /// or let go by the system), told again.
    pub marked: usize,
}

/// How many times longer than a note's a notebook's save waits for a
/// pause in the changes (DESIGN, "Notebooks in the editor").
pub const NOTEBOOK_PAUSE: u32 = 4;

/// How many times longer than a note's pause a notebook's save that would
/// take a code cell's outputs away waits for the text to be quiet (9 s in
/// the server; DESIGN, "Notebooks in the editor").
pub const LOSSY_PAUSE: u32 = 30;

/// How long a file another program changed must be still before the saver
/// writes over it: a program that writes in place and slowly would go on
/// writing into the file the save replaced (DESIGN, rule 6).
const STILL: Duration = Duration::from_secs(1);

/// The same, for a file another program left empty: most likely it is
/// about to be written.
const STILL_EMPTY: Duration = Duration::from_secs(10);

/// How many times a save in a coordinated library starts again when
/// another program wrote the file between its read and its write
/// ([`Doc::sync_coordinated`]); then the save fails, and the saver tries
/// again in two seconds. Each round is one such write, a few milliseconds
/// apart: three in a row is a program writing without pause.
const ROUNDS: usize = 3;

/// How many searches scan the notes at once.
pub const SEARCHES_AT_ONCE: usize = 2;

/// A counted gate: at most `max` passes at once; [`Gate::enter`] waits for
/// one (on the blocking threads).
pub struct Gate {
    max: usize,
    inside: Mutex<usize>,
    freed: std::sync::Condvar,
}

/// A place in a [`Gate`], given back when dropped.
pub struct Pass<'a>(&'a Gate);

impl Gate {
    pub fn new(max: usize) -> Gate {
        Gate {
            max,
            inside: Mutex::new(0),
            freed: std::sync::Condvar::new(),
        }
    }

    /// Waits for a place.
    pub fn enter(&self) -> Pass<'_> {
        let mut n = lock(&self.inside);
        while *n >= self.max {
            n = self
                .freed
                .wait(n)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        *n += 1;
        Pass(self)
    }
}

impl Drop for Doc {
    fn drop(&mut self) {
        self.shared.alive.fetch_sub(1, Ordering::SeqCst);
    }
}

/// [`Docs::list`]'s walk, on a thread of its own: the library listed in
/// parts on another, while this one answers the `list` requests at
/// [`ANSWER_WITHIN`] and tells the waiting connections what came every
/// [`PART_EVERY`]; at the end, the whole (or why there is none) to those
/// not answered yet, the last part to the others, and the whole kept as
/// what the pages know.
fn walk(shared: &Shared, walking: &Walking, told: &Mutex<Option<Told>>) {
    let start = Instant::now();
    std::thread::scope(|s| {
        // (this thread lists, its readers named after it; the pages are
        // told on another)
        s.spawn(|| tell_walk(start, walking, told));
        // (a panic is an error: the walk ends, and the next `list` walks)
        let whole = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            shared
                .library
                .list_in_parts(library::LISTING_THREADS, &mut |part| {
                    if let Some(walk) = lock(&walking.walk).as_mut() {
                        walk.add(part);
                    }
                })
        }))
        .unwrap_or_else(|_| Err(io::Error::other("the listing stopped (a fault of Panda’s)")));
        if let Some(walk) = lock(&walking.walk).as_mut() {
            walk.done = Some(whole);
        }
        walking.ended.notify_all();
    });
}

/// [`walk`]'s telling: the answers, the parts, the end.
fn tell_walk(start: Instant, walking: &Walking, told: &Mutex<Option<Told>>) {
    let mut last = start;
    let mut w = lock(&walking.walk);
    loop {
        let Some(walk) = w.as_mut() else { return };
        let now = Instant::now();
        if let Some(done) = walk.done.take() {
            match done {
                Ok(whole) => {
                    *lock(told) = Some(Told::of(&whole));
                    for (id, tx) in walk.asked.drain(..) {
                        tx.send(&Message::ok(
                            id,
                            Answer::List {
                                files: whole.files.clone(),
                                folders: whole.folders.clone(),
                                arriving: false,
                            },
                        ));
                    }
                }
                Err(e) => {
                    for (id, tx) in walk.asked.drain(..) {
                        tx.send(&Message::error(Some(id), ErrorCode::Io, e.to_string()));
                    }
                }
            }
            walk.tell_fresh(true);
            *w = None;
            return;
        }
        if !walk.answered && now >= start + ANSWER_WITHIN {
            walk.answered = true;
            walk.fresh.clear();
            walk.fresh_folders.clear();
            for (id, tx) in std::mem::take(&mut walk.asked) {
                walk.answer_arriving(id, tx);
            }
            last = now;
        } else if walk.answered && now >= last + PART_EVERY {
            walk.tell_fresh(false);
            last = now;
        }
        let next = if walk.answered {
            last + PART_EVERY
        } else {
            start + ANSWER_WITHIN
        };
        w = walking
            .ended
            .wait_timeout(w, next.saturating_duration_since(now))
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0;
    }
}

impl Drop for Pass<'_> {
    fn drop(&mut self) {
        *lock(&self.0.inside) -= 1;
        self.0.freed.notify_one();
    }
}

pub struct Doc {
    shared: Arc<Shared>,
    /// Where its file is; a rename changes it (holding `io` and `state`).
    place: Mutex<Place>,
    state: Mutex<State>,
    /// Wakes the saver: a change, or `flush`.
    save: Notify,
    /// Save now, without waiting for a pause (the last follower left).
    flush: AtomicBool,
    /// One disk operation at a time: a save, a check for a change from
    /// outside, a restore.
    io: Mutex<()>,
    /// Wakes the renderer.
    render: Notify,
    /// Told of the same as the renderer (`wake`): what follows the text
    /// beside the preview (the Site view: `site.rs`) waits on it.
    changes: tokio::sync::watch::Sender<()>,
    /// What the preview has of other files (the renderer's; held while it
    /// renders, and never with another lock taken inside).
    includes: Mutex<Option<Includes>>,
}

#[derive(Clone)]
struct Place {
    file: PathBuf,
    /// The history's name for the file: its path in the library, symbolic
    /// links followed.
    key: String,
    /// Its kind, by its name (a rename may change it).
    kind: Kind,
}

/// A file's size and time, for the cheap check when a page opens it.
type Stamp = Option<(u64, Option<SystemTime>)>;

fn stamp(file: &Path) -> Stamp {
    fs::metadata(file)
        .ok()
        .map(|m| (m.len(), m.modified().ok()))
}

struct State {
    doc: Document,
    followers: HashMap<ConnId, Follower>,
    /// The newest preview made, and its version.
    rendered: Option<(u64, render::Rendered)>,
    /// The newest styling made (`style::styling`), and its version.
    styled: Option<(u64, style::Styling)>,
    /// What the file holds, as far as the core knows: read when loaded,
    /// written by each save, read again after a change from outside.
    disk: Vec<u8>,
    stamp: Stamp,
    /// The file was removed by something else; the next edit writes it.
    gone: bool,
    /// A page removed the file: the document is closed (no follower, no
    /// save, no render), its text in the trash and the history.
    trashed: bool,
    /// Let go of: no page followed it, its text saved; it is not in
    /// `open` any more, its tasks end, and `open` loads the file again
    /// (a rename's notes).
    unloaded: bool,
    /// A page followed it in this run (the Drafts rule:
    /// [`Docs::let_go_empty`]).
    followed: bool,
    /// When the last page that followed it let go of it (its tab closed,
    /// its connection gone); `None` while one follows, or before any did.
    left: Option<Instant>,
    /// A notebook's carrier: the notebook its file holds (read when the
    /// document was loaded, after a change from outside, a restore; made
    /// by each save), into which the next save puts the text. `None` for
    /// every other kind.
    carrier: Option<Arc<Notebook>>,
    /// When the text last changed: a notebook's save that would take a
    /// code cell's outputs away waits for a long pause ([`LOSSY_PAUSE`]).
    changed_at: Instant,
    /// When the file was last found changed by another program: a save
    /// waits until it is still ([`STILL`]).
    outside_at: Option<Instant>,
    /// A notebook's outputs as shown, of the carrier the last `styled`
    /// was made with (for `open`'s `outputs`).
    shown: Option<Arc<Shown>>,
    /// The outputs every follower was sent (`outputs`), by hash.
    sent: HashSet<String>,
    /// What the last save of a notebook said (`Saved::notes`): each is
    /// told once.
    told: Vec<String>,
    /// Why the last save of a notebook was refused (told once).
    refused: Option<String>,
    /// Power mode: the cells the notebook's kernel runs or will run, at
    /// their places in the carrier (followed through each change of it).
    runs: Runs,
    /// The kernel as the pages were last told (`None`: none connected).
    kernel: Option<KernelInfo>,
    /// The link to the kernel, while one is connected or connecting.
    link: Option<Link>,
    /// The styling must be made again though the text did not change (a
    /// cell's outputs or its run changed).
    restyle: bool,
    /// The styling or the preview is too large to send (`None`: both are
    /// sent).
    unshown: Option<Unshown>,
}

/// A notebook's text that cannot be put back: why, in the library's
/// words, and whether it may be a moment's typing (a fence opened and not
/// yet closed: [`panda_core::notebook::NotebookError::waits`]), which a save waits on as on one
/// that would take outputs away ([`LOSSY_PAUSE`]) before it tells.
struct Unsaved {
    why: String,
    waits: bool,
}

impl std::fmt::Display for Unsaved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

/// What a save writes: the file's bytes (in `snapshot`), and for a
/// notebook its text, for the journal, what putting it back said, the
/// notebook it makes (the next carrier), and whether it takes away a code
/// cell that has outputs.
struct Write {
    snapshot: panda_core::document::Snapshot,
    text: Option<Vec<u8>>,
    notes: Vec<String>,
    notebook: Option<Notebook>,
    drops: bool,
    /// A notebook's: the carrier the text was put into, and where each
    /// cell of the new notebook came from in it (`Saved::from`).
    base: Option<Arc<Notebook>>,
    from: Vec<Option<usize>>,
}

struct Follower {
    /// The name this connection opened the document by; its messages use it.
    path: String,
    tx: Outbox,
}

impl State {
    /// How long to wait still before writing over a file another program
    /// changed: it may be writing it now ([`STILL`], [`STILL_EMPTY`]).
    fn being_written(&self) -> Option<Duration> {
        let still = if self.disk.is_empty() {
            STILL_EMPTY
        } else {
            STILL
        };
        still
            .checked_sub(self.outside_at?.elapsed())
            .filter(|wait| !wait.is_zero())
    }

    fn broadcast(&self, make: impl Fn(&str) -> Message) {
        for f in self.followers.values() {
            f.tx.send(&make(&f.path));
        }
    }
}

impl Docs {
    pub fn new(
        library: Library,
        extensions: Extensions,
        history: History,
        debounce: Duration,
        lone: Option<Lone>,
        own_temporary: Option<PathBuf>,
        trust: crate::trust::Gate,
    ) -> Docs {
        Docs {
            shared: Arc::new(Shared {
                library,
                extensions,
                debounce,
                db: Mutex::new(history),
                failed: AtomicBool::new(false),
                conns: Mutex::new(HashMap::new()),
                lone,
                own_temporary,
                alive: AtomicUsize::new(0),
                trust,
                git: std::sync::OnceLock::new(),
                on_save: std::sync::OnceLock::new(),
                formatting: std::sync::OnceLock::new(),
                #[cfg(feature = "plugins")]
                plugins: std::sync::OnceLock::new(),
            }),
            open: Mutex::new(HashMap::new()),
            loading: Mutex::new(()),
            searches: Gate::new(SEARCHES_AT_ONCE),
            told: Arc::default(),
            walking: Arc::default(),
        }
    }

    pub fn library(&self) -> &Library {
        &self.shared.library
    }

    pub fn shared(&self) -> &Shared {
        &self.shared
    }

    /// The shared state, for what keeps it (the git thread keeps it
    /// weakly).
    pub fn shared_arc(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// Refuses what would make, rename, move or remove one of the person's
    /// own files (`Library::with_own`: the settings file the application's
    /// Drafts shows): it stays where Panda reads it.
    fn not_own(&self, rel: &str) -> Result<(), Refusal> {
        if self.library().is_own(rel) {
            return Err((
                ErrorCode::BadName,
                format!(
                    "{rel} is your own file, where Panda reads it: it is edited here, and is not \
                     made, renamed, moved or removed from here"
                ),
            ));
        }
        Ok(())
    }

    /// Refuses `to` (what was asked, as a verb) for a file opened alone:
    /// nothing but that file is written; and anything in a read-only
    /// library (DESIGN, "The manual").
    fn alone(&self, to: &str) -> Result<(), Refusal> {
        self.shared.writable()?;
        match self.library().alone(to) {
            Some(why) => Err((ErrorCode::Alone, why)),
            None => Ok(()),
        }
    }

    /// A connection that said hello: it hears the events about the library.
    pub fn register(&self, conn: ConnId, tx: &Outbox) {
        lock(&self.shared.conns).insert(conn, tx.clone());
    }

    pub fn unregister(&self, conn: ConnId) {
        lock(&self.shared.conns).remove(&conn);
    }

    /// `open`: loads the document if it is not loaded (reading the file:
    /// call it off the async threads), checks a loaded one's file, makes
    /// `conn` a follower, and sends the answer, then the newest preview.
    pub fn open(
        &self,
        conn: ConnId,
        id: u64,
        path: &str,
        tx: &Outbox,
    ) -> Result<Arc<Doc>, Refusal> {
        let (file, _) = self
            .library()
            .resolve_document(path)
            .map_err(|e| (e.code(), e.to_string()))?;
        let existing = lock(&self.open).get(&file).cloned();
        let doc = match existing {
            Some(doc) => {
                // the fallback where watching does not work
                doc.check_if_touched();
                doc.refresh_if_reads(&[self.library().root().to_path_buf()]);
                doc
            }
            None => {
                let _one = lock(&self.loading);
                let loaded = lock(&self.open).get(&file).cloned();
                match loaded {
                    Some(doc) => doc,
                    None => {
                        let doc = Doc::load(self.shared.clone(), file.clone())?;
                        lock(&self.open).insert(file.clone(), doc.clone());
                        doc
                    }
                }
            }
        };
        // whether Format Document can act on it (a few `stat`s, and its
        // `.panblack.yaml` read when there is one)
        let format_refused =
            panda_core::format::cannot(&self.shared.format_context(), path, doc.kind());
        // the para site it is in, if this build shows one (a few `stat`s)
        #[cfg(feature = "site-view")]
        let site = crate::site::site_of(self.library(), &file);
        #[cfg(not(feature = "site-view"))]
        let site: Option<String> = None;
        {
            let mut s = lock(&doc.state);
            if s.unloaded {
                // (let go of meanwhile: loaded again)
                drop(s);
                return self.open(conn, id, path, tx);
            }
            if s.trashed || doc.file() != file {
                return Err((
                    ErrorCode::NotFound,
                    format!("{path} was renamed or removed just now"),
                ));
            }
            let text = s.doc.text();
            let size = json_str_len(&text);
            if size > OPEN_MAX {
                return Err((
                    ErrorCode::Io,
                    format!(
                        "{path} is too large to send to a page ({} as sent, up to {} MB): it is not opened for editing",
                        megabytes(size),
                        OPEN_MAX >> 20
                    ),
                ));
            }
            let answer = Answer::Open {
                path: path.to_string(),
                version: s.doc.version(),
                text,
                kind: doc.kind(),
                site: site.clone(),
                format_refused,
            };
            tx.send(&Message::ok(id, answer));
            if let Some(u) = &s.unshown {
                tx.send(&u.event(path, s.doc.version()));
            }
            if let Some((version, tokens)) = &s.styled {
                // (a notebook's outputs before the cells that name them)
                if let Some(shown) = &s.shown
                    && !tokens.cells.is_empty()
                {
                    tx.send(&Message::Outputs {
                        path: path.to_string(),
                        outputs: shown.for_page(hashes(&tokens.cells)),
                    });
                }
                tx.send(&all_tokens(path, *version, tokens));
            }
            if let Some((version, r)) = &s.rendered {
                tx.send(&whole(path, *version, r));
            }
            if s.gone {
                tx.send(&Message::Removed {
                    path: path.to_string(),
                });
            } else if !s.doc.unsaved() {
                // what is on disk: a page whose `saved` was lost with its
                // connection would say Saving… until the next save (found
                // by the soak, seed 303)
                tx.send(&Message::Saved {
                    path: path.to_string(),
                    version: s.doc.saved_version(),
                    endings: None,
                });
            }
            if let Some(kernel) = &s.kernel {
                // (the kernel's state, never what it said before)
                tx.send(&Message::Kernel {
                    path: path.to_string(),
                    kernel: kernel.clone(),
                    message: None,
                });
            }
            // (`restyle`: a notebook's outputs changed while no page
            // followed it, which the renderer leaves until one does)
            if s.rendered.as_ref().map(|r| r.0) != Some(s.doc.version()) || s.restyle {
                doc.wake();
            }
            s.followers.insert(
                conn,
                Follower {
                    path: path.to_string(),
                    tx: tx.clone(),
                },
            );
            s.followed = true;
            s.left = None;
        }
        Ok(doc)
    }

    /// `versions`: a file's versions in the history.
    pub fn versions(&self, path: &str) -> Result<Vec<VersionInfo>, Refusal> {
        let key = self.key(path)?;
        self.shared.db(|h| h.versions(&key)).ok_or_else(db_failed)
    }

    /// `fetch`: one version's text; a notebook's, the text of the
    /// notebook that version's bytes are (refused in words when they are
    /// not one).
    pub fn fetch(&self, path: &str, n: i64) -> Result<String, Refusal> {
        let key = self.key(path)?;
        let bytes = self
            .shared
            .db(|h| h.fetch(&key, n))
            .ok_or_else(db_failed)?
            .ok_or((ErrorCode::NotFound, format!("{path} has no version {n}")))?;
        if panda_core::kind_of(&key) == Some(Kind::Notebook) {
            return Notebook::read(bytes)
                .map(|nb| nb.text().to_string())
                .map_err(|e| {
                    (
                        ErrorCode::Notebook,
                        format!("That version cannot be shown: {e}"),
                    )
                });
        }
        String::from_utf8(bytes).map_err(|_| {
            (
                ErrorCode::NotUtf8,
                "that version is not UTF-8 (a change from outside)".to_string(),
            )
        })
    }

    /// The history's name for a file of the library given by a client, which
    /// may have been removed since, its folders too.
    fn key(&self, path: &str) -> Result<String, Refusal> {
        self.library()
            .key_of(path)
            .map_err(|e| (e.code(), e.to_string()))
    }

    /// The previews made again, of every open document: what they go
    /// through changed, not their text.
    pub fn show_again(&self) {
        let docs: Vec<Arc<Doc>> = lock(&self.open).values().cloned().collect();
        for doc in docs {
            doc.restyle();
        }
    }

    /// The person's own files (`Library::with_own`), open as documents, are
    /// checked against their files: their folder is not the library's, so
    /// the library's watcher does not see them (the settings file's does:
    /// `user::watch`).
    pub fn own_touched(&self) {
        let docs: Vec<Arc<Doc>> = lock(&self.open).values().cloned().collect();
        for doc in docs {
            if self.library().is_own(&doc.key()) {
                doc.check_if_touched();
            }
        }
    }

    /// The watcher saw these paths change (made, written, removed,
    /// renamed): the open documents under them check their files, and the
    /// pages hear what is there now. Call it off the async threads.
    pub fn changed(&self, paths: &[PathBuf]) {
        // (any change may change what git sees, `.git`'s own too)
        if !paths.is_empty() {
            self.shared.poke_git();
        }
        let root = self.library().root().to_path_buf();
        let mut present: Vec<FileEntry> = Vec::new();
        let mut gone: Vec<String> = Vec::new();
        let mut folders: Vec<String> = Vec::new();
        let docs: Vec<Arc<Doc>> = lock(&self.open).values().cloned().collect();
        for doc in &docs {
            doc.refresh_if_reads(paths);
        }
        for path in paths {
            let Ok(rel) = path.strip_prefix(&root) else {
                continue;
            };
            let parts: Option<Vec<&str>> =
                rel.components().map(|c| c.as_os_str().to_str()).collect();
            let Some(parts) = parts else {
                continue;
            };
            if parts.is_empty() {
                // the root: the system lost track, everything is checked
                for doc in &docs {
                    let _ = doc.sync(false);
                }
                let l = self.library().list().unwrap_or_default();
                present.extend(l.files);
                folders.extend(l.folders);
                continue;
            }
            // hidden: `.git`, `.panda`, the temporary files of saves
            if parts.iter().any(|p| p.starts_with('.')) {
                continue;
            }
            // (an open document the core moved is at its new place: its
            // check, which waits for the move, finds its file there)
            for doc in docs.iter().filter(|d| d.file().starts_with(path)) {
                let _ = doc.sync(false);
            }
            let rel = parts.join("/");
            // there by its exact name: after another program renames `a.md`
            // to `A.md`, `a.md` is gone, though macOS still answers for it
            if self.library().has(&rel) {
                let l = self.library().list_under(&rel);
                present.extend(l.files);
                folders.extend(l.folders);
            } else {
                gone.push(rel);
            }
        }
        self.tell_files(present, gone, folders);
    }

    /// A page's `list` `id`, answered on `tx` (DESIGN, "The first opening
    /// of a library, shown as it happens"): the library is walked in parts
    /// ([`Library::list_in_parts`]) on a thread of its own, one walk for
    /// every page that asks while it is under way. Whole within
    /// [`ANSWER_WITHIN`], the answer is the whole list, as always; else
    /// it is what is listed so far, `arriving`, and that connection is
    /// sent the rest every [`PART_EVERY`] (`listing`), the last part
    /// `whole`. A page that asks while the walk is under way gets what is
    /// listed so far and the rest the same way. The whole is remembered
    /// as what the pages know, for [`Docs::recheck`]. It does not wait for
    /// the walk: the connection's other requests (an `open`) go on.
    pub fn list(&self, id: u64, tx: &Outbox) {
        let mut w = lock(&self.walking.walk);
        if let Some(walk) = w.as_mut() {
            if walk.answered {
                walk.answer_arriving(id, tx.clone());
            } else {
                walk.asked.push((id, tx.clone()));
            }
            return;
        }
        *w = Some(Walk {
            asked: vec![(id, tx.clone())],
            ..Walk::default()
        });
        drop(w);
        let (shared, walking, told) =
            (self.shared.clone(), self.walking.clone(), self.told.clone());
        // (named: its folders' readers take its name, `list_in_parts`)
        let spawned = std::thread::Builder::new()
            .name(LISTING_THREAD.into())
            .spawn(move || walk(&shared, &walking, &told));
        if let Err(e) = spawned {
            // (no thread to be had: those who asked are told, and the
            // next `list` tries again)
            if let Some(walk) = lock(&self.walking.walk).take() {
                for (id, tx) in walk.asked {
                    tx.send(&Message::error(Some(id), ErrorCode::Io, e.to_string()));
                }
            }
        }
    }

    /// The check on return (DESIGN, "The iOS application": the application
    /// back on the screen after iOS suspended it, when nothing watched the
    /// library). Every open document whose file's size or time is not what
    /// the core last saw reads its file again and follows it (merged by
    /// the rules of `outside`, as for a change the watcher reports); then
    /// the library is walked and the pages are told what files and
    /// folders came and went since they were last told, and which files'
    /// mark "not downloaded" changed. Nothing else is read: the other open
    /// files only have their size and time looked at, and the walk reads
    /// folders, not files (in a coordinated library it asks whether a
    /// file is downloaded only for the files that came or changed since
    /// the last listing: `Coordinated::remote_of`). Before any page has
    /// asked for the list there is no list to keep current, and nothing is
    /// walked. No lock is held across the walk, so that a flush
    /// ([`Docs::flush_all`]) never waits on it: the open documents' map
    /// only while it is copied, each document's own lock while its file is
    /// compared (and read again when it changed, which its save would wait
    /// for too). Call it off the async threads.
    pub fn recheck(&self) -> Rechecked {
        let docs: Vec<Arc<Doc>> = lock(&self.open).values().cloned().collect();
        let mut r = Rechecked {
            open: docs.len(),
            changed: docs.iter().filter(|d| d.check_if_touched()).count(),
            ..Rechecked::default()
        };
        if lock(&self.told).is_none() {
            return r;
        }
        let Ok(now) = self.library().list() else {
            return r;
        };
        r.files = now.files.len();
        let (present, gone, folders) = {
            let mut told = lock(&self.told);
            let Some(before) = told.as_ref() else {
                return r;
            };
            let after = Told::of(&now);
            // (a file the pages know is told again when its mark changed)
            let mut marked = 0;
            let present: Vec<FileEntry> = now
                .files
                .into_iter()
                .filter(|f| {
                    if !before.files.contains(&f.path) {
                        return true;
                    }
                    let changed = before.remote.contains(&f.path) != f.remote;
                    marked += usize::from(changed);
                    changed
                })
                .collect();
            r.marked = marked;
            let folders: Vec<String> = after.folders.difference(&before.folders).cloned().collect();
            let gone: Vec<String> = (before.files.difference(&after.files))
                .chain(before.folders.difference(&after.folders))
                .cloned()
                .collect();
            *told = Some(after);
            (present, gone, folders)
        };
        r.came = present.len() - r.marked + folders.len();
        r.went = gone.len();
        self.send_files(present, gone, folders);
        r
    }

    /// Tells every page what files and folders are there now, and what is
    /// gone (nothing when there is nothing to tell).
    fn tell_files(&self, present: Vec<FileEntry>, gone: Vec<String>, folders: Vec<String>) {
        if let Some(told) = lock(&self.told).as_mut() {
            told.follow(&present, &gone, &folders);
        }
        // (and a listing under way, for the pages that ask meanwhile)
        if let Some(walk) = lock(&self.walking.walk).as_mut() {
            let under =
                |p: &str, g: &str| p == g || p.strip_prefix(g).is_some_and(|r| r.starts_with('/'));
            for g in &gone {
                walk.files.retain(|p, _| !under(p, g));
                walk.folders.retain(|p| !under(p, g));
            }
            for f in &present {
                walk.files.insert(f.path.clone(), f.clone());
            }
            walk.folders.extend(folders.iter().cloned());
        }
        self.send_files(present, gone, folders);
    }

    /// [`Docs::tell_files`]'s message, sent.
    fn send_files(
        &self,
        mut present: Vec<FileEntry>,
        mut gone: Vec<String>,
        mut folders: Vec<String>,
    ) {
        if present.is_empty() && gone.is_empty() && folders.is_empty() {
            return;
        }
        present.sort_by(|a, b| a.path.cmp(&b.path));
        present.dedup_by(|a, b| a.path == b.path);
        gone.sort();
        gone.dedup();
        folders.sort();
        folders.dedup();
        self.shared.tell_all(&Message::Files {
            present,
            gone,
            folders,
        });
    }

    /// Tells every page what is at `rel` now (a note or a folder made or
    /// moved there), with the folders above it, and that `gone` is not.
    fn tell_made(&self, rel: &str, gone: Vec<String>) {
        let l = self.library().list_under(rel);
        let mut folders = l.folders;
        let mut at = rel;
        while let Some((dir, _)) = at.rsplit_once('/') {
            folders.push(dir.to_string());
            at = dir;
        }
        self.tell_files(l.files, gone, folders);
    }

    /// The open documents whose file is `path` or under it (a folder), in
    /// the order of their paths (the order their locks are taken in).
    fn docs_under(&self, path: &Path) -> Vec<Arc<Doc>> {
        let mut docs: Vec<(PathBuf, Arc<Doc>)> = lock(&self.open)
            .values()
            .map(|d| (d.file(), d.clone()))
            .filter(|(f, _)| f.starts_with(path))
            .collect();
        docs.sort_by(|a, b| a.0.cmp(&b.0));
        docs.into_iter().map(|(_, d)| d).collect()
    }

    /// Refuses `file` as a place to make or move something to when an open
    /// document is there (its file removed by another program: its next
    /// edit writes it again).
    fn not_open_at(&self, file: &Path, rel: &str) -> Result<(), Refusal> {
        if lock(&self.open).contains_key(file) {
            return Err((
                ErrorCode::Exists,
                format!(
                    "{rel} is open in a page (its file was removed by another program, and the \
                     next edit there writes it again)"
                ),
            ));
        }
        Ok(())
    }

    /// `create`: a note where nothing is, holding `text`; its path.
    pub fn create(&self, path: &str, text: &str) -> Result<String, Refusal> {
        self.alone("make a note")?;
        let _one = lock(&self.loading);
        let rel = files::note_path(path);
        self.not_own(&rel)?;
        let t = self.library().target(&rel, None).map_err(refusal)?;
        self.not_open_at(&t.path, &rel)?;
        let rel = if panda_core::kind_of(&rel) == Some(Kind::Notebook) {
            // a notebook whose text is `text` (Jupytext's `--to ipynb`):
            // "Save a copy as a notebook", or a new one
            let bytes = panda_core::notebook::text_to_ipynb(text)
                .map_err(|e| (ErrorCode::Notebook, e.to_string()))?;
            self.library().create_file(&rel, &bytes).map_err(refusal)?
        } else {
            self.library().create_note(&rel, text).map_err(refusal)?
        };
        if let Some(key) = self.library().key(&t.path) {
            // a journal left by an earlier file of that name is not this
            // one's
            self.shared.db(|h| h.forget(&key));
        }
        self.tell_made(&rel, vec![]);
        Ok(rel)
    }

    /// `duplicate`: a copy of the file beside it, whose history begins with
    /// it; its path. What is typed in the file is saved first.
    pub fn duplicate(&self, path: &str) -> Result<String, Refusal> {
        self.alone("make a copy beside it")?;
        self.not_own(path)?;
        let _one = lock(&self.loading);
        let library = self.library();
        let (file, _) = library
            .resolve_document(path)
            .map_err(|e| (e.code(), format!("{path}: {e}")))?;
        let docs = self.docs_under(&file);
        let _io: Vec<_> = docs.iter().map(|d| lock(&d.io)).collect();
        let _states = docs
            .iter()
            .map(|d| d.settle())
            .collect::<Result<Vec<_>, _>>()?;
        // (never where a note is open whose file another program removed:
        // its next edit writes it again)
        let rel = library
            .duplicate(path, |at| lock(&self.open).contains_key(at))
            .map_err(refusal)?;
        if let Ok((copy, _)) = library.resolve_document(&rel)
            && let Some(key) = library.key(&copy)
        {
            // (a file over the cap is copied, not read into the history)
            let mut large = 0;
            let bytes = history_copy(&copy, &mut large);
            self.shared.db(|h| {
                // (a journal of an earlier file of that name is not this one's)
                h.forget(&key)?;
                if let Some(bytes) = &bytes {
                    h.record(&key, bytes, Origin::Saved)?;
                }
                Ok(())
            });
            said_large(large, &rel, "copied");
        }
        self.tell_made(&rel, vec![]);
        Ok(rel)
    }

    /// `POST /attach`: an image pasted or dropped into the note `note`,
    /// saved beside it (`Library::attach_image` decides its name and checks
    /// it); its path. Its bytes are a version of its history (`saved`), so
    /// that the Git export carries them.
    pub fn attach(
        &self,
        note: &str,
        suggested: Option<&str>,
        bytes: &[u8],
    ) -> Result<String, Refusal> {
        self.alone("keep an image beside it")?;
        let _one = lock(&self.loading);
        let rel = self
            .library()
            .attach_image(note, suggested, bytes)
            .map_err(refusal)?;
        if let Ok(key) = self.library().key_of(&rel) {
            self.shared.db(|h| {
                // (a journal of an earlier file of that name is not this one's)
                h.forget(&key)?;
                h.record(&key, bytes, Origin::Saved)
            });
        }
        Ok(rel)
    }

    /// `create-folder`: a folder where nothing is; its path.
    pub fn create_folder(&self, path: &str) -> Result<String, Refusal> {
        self.alone("make a folder")?;
        self.not_own(path)?;
        let _one = lock(&self.loading);
        let rel = self.library().create_folder(path).map_err(refusal)?;
        self.tell_made(&rel, vec![]);
        Ok(rel)
    }

    /// `rename`: moves a note or a folder to `to`, and does to the links
    /// that lead to it (and the relative links of the notes it moves)
    /// what `mode` says (DESIGN, "Links kept through a rename"). The
    /// server finds the links itself, from the two paths: the page only
    /// says whether to change them.
    pub fn rename(&self, from: &str, to: &str, mode: LinksMode) -> Result<Renamed, Refusal> {
        self.alone("rename or move it")?;
        self.not_own(from)?;
        self.not_own(to)?;
        if mode == LinksMode::Keep {
            let _one = lock(&self.loading);
            return Ok(Renamed::to(self.rename_locked(from, to)?));
        }
        // A place among the scans (each reads every note). The scan does
        // not hold the operations' lock, so that a page asking again and
        // again does not hold up the others' opening notes; the move and
        // the changes do, and each note's changes are made from its text
        // then (the scan only says which notes to look at, with every
        // open document added).
        let _pass = self.searches.enter();
        let library = self.library();
        let item = library.item(from).map_err(refusal)?;
        let to = if item.folder {
            to.to_string()
        } else {
            files::document_path(from, to)
        };
        if !item.folder
            && let Some(e) = files::kind_change_refused(&item.rel, &to)
        {
            return Err(refusal(e));
        }
        // (refused here as the move would refuse it, before the scan)
        let target = library.target(&to, Some(&item)).map_err(refusal)?;
        self.not_open_at(&target.path, &target.rel)?;
        let io = |e: io::Error| (ErrorCode::Io, e.to_string());
        let world = links::World::new(
            library,
            self.shared.extensions,
            links::Move::new(item.rel.clone(), target.rel.clone()),
        )
        .map_err(io)?;
        let found = links::scan(library, &world, |file| self.open_text(file)).map_err(io)?;
        if found.notes.is_empty() {
            let _one = lock(&self.loading);
            return Ok(Renamed::to(self.rename_locked(from, &to)?));
        }
        if mode == LinksMode::Ask {
            let counts = found
                .notes
                .iter()
                .map(|n| LinkCount {
                    path: n.path.clone(),
                    links: u32::try_from(n.links).unwrap_or(u32::MAX),
                })
                .collect();
            return Ok(Renamed {
                path: target.rel,
                links: Some(counts),
                changed: None,
            });
        }
        let _one = lock(&self.loading);
        let path = self.rename_locked(from, &to)?;
        world.set_moved();
        let changed = self.change_links(&world, found.notes.iter().map(|n| n.path.clone()));
        Ok(Renamed {
            path,
            links: None,
            changed: Some(changed),
        })
    }

    /// How many documents are loaded, and how many are in memory (for
    /// the tests: a rename's notes are let go of, and dropped).
    pub fn loaded_count(&self) -> (usize, usize) {
        (
            lock(&self.open).len(),
            self.shared.alive.load(Ordering::SeqCst),
        )
    }

    /// The text of an open document whose file is `file`, if one is open.
    fn open_text(&self, file: &Path) -> Option<String> {
        let doc = lock(&self.open).get(file).cloned()?;
        let s = lock(&doc.state);
        (!s.trashed).then(|| s.doc.text())
    }

    /// The document of `file`, loaded if it is not (`loading` held by the
    /// caller): an operation changes a note's text as any edit does.
    fn loaded(&self, file: &Path) -> Result<Arc<Doc>, Refusal> {
        if let Some(doc) = lock(&self.open).get(file).cloned() {
            return Ok(doc);
        }
        let doc = Doc::load(self.shared.clone(), file.to_path_buf())?;
        lock(&self.open).insert(file.to_path_buf(), doc.clone());
        Ok(doc)
    }

    /// After a rename (`world`'s move made): changes the links of `notes`
    /// (their paths before it) and of every open document, each as an
    /// update of its document from the client `links` (journaled, sent to
    /// its pages, rebased under their typing, then saved), and records
    /// the rename in the history with each note's text before and after.
    fn change_links(
        &self,
        world: &links::World,
        notes: impl Iterator<Item = String>,
    ) -> LinksChanged {
        let mv = &world.mv;
        let back = mv.back();
        let mut paths: Vec<String> = notes.collect();
        // an open note's typing since the scan is read too (only a note
        // has links)
        let open: Vec<Arc<Doc>> = lock(&self.open).values().cloned().collect();
        for doc in open.into_iter().filter(|d| d.kind() == Kind::Markdown) {
            let key = doc.key();
            paths.push(back.map(&key).unwrap_or(key));
        }
        paths.sort();
        paths.dedup();
        // the rename first, each note's texts added to it as it is changed
        let mut changed = LinksChanged {
            n: self.shared.db(|h| h.record_rename(&mv.from, &mv.to, &[])),
            ..LinksChanged::default()
        };
        // One note at a time: its
        // links changed (journaled), its texts in the history, saved now
        // (not after the pause: the library holds the rename whole), and let
        // go of when no page has it open, so that the memory is one note's.
        for old in paths {
            let now = mv.map(&old).unwrap_or_else(|| old.clone());
            let doc = self
                .library()
                .resolve_markdown(&now)
                .map_err(|e| (e.code(), e.to_string()))
                .and_then(|file| self.loaded(&file));
            let Ok(doc) = doc else {
                changed.skipped += 1;
                continue;
            };
            let mut s = lock(&doc.state);
            if s.trashed {
                continue;
            }
            let before = s.doc.text();
            let edits = links::edits(&before, &old, world);
            if edits.is_empty() {
                drop(s);
                self.let_go(&doc);
                continue;
            }
            let n = u32::try_from(edits.len()).unwrap_or(u32::MAX);
            let update = Update {
                client: LINKS_CLIENT.to_string(),
                changes: links::change_set(&before, &edits),
            };
            drop(edits);
            let version = s.doc.version();
            if !matches!(doc.change(&mut s, version, vec![update], None), Ok(true)) {
                changed.skipped += 1;
                continue;
            }
            changed.notes += 1;
            changed.links += n;
            let note = LinkedNote {
                path: now,
                links: n,
                before: before.into_bytes(),
                after: s.doc.text().into_bytes(),
            };
            drop(s);
            if let Some(r) = changed.n {
                self.shared.db(|h| h.rename_note(r, &note));
            }
            drop(note);
            let _ = doc.sync(true);
            self.let_go(&doc);
        }
        changed
    }

    /// Lets go of a document that no page follows and whose text is saved
    /// (`loading` held by the caller): out of `open`, its tasks ended; the
    /// next `open` loads its file again. Kept otherwise.
    fn let_go(&self, doc: &Arc<Doc>) {
        let mut s = lock(&doc.state);
        if !s.followers.is_empty() || s.doc.unsaved() || s.trashed || s.kernel.is_some() {
            return;
        }
        s.unloaded = true;
        let file = doc.file();
        let mut open = lock(&self.open);
        if open.get(&file).is_some_and(|d| Arc::ptr_eq(d, doc)) {
            open.remove(&file);
        }
        drop(open);
        drop(s);
        // (its tasks wake, see `unloaded` and end)
        doc.save.notify_one();
        doc.wake();
    }

    /// `renames`: the renames that changed links and are not undone.
    pub fn renames(&self) -> Result<Vec<RenameInfo>, Refusal> {
        self.shared.db(|h| h.renames()).ok_or_else(db_failed)
    }

    /// `undo-rename`: the rename `n` undone. The item goes back to its old
    /// path (refused as any rename is when it cannot: something is there
    /// now, or the item is not where the rename put it), then each note
    /// whose links it changed has its text before merged in, as a change
    /// from outside is (rule 6): the lines changed since keep their newer
    /// text. Every such change is an update of its document, as any edit.
    pub fn undo_rename(&self, n: i64) -> Result<Renamed, Refusal> {
        self.alone("undo a rename")?;
        let _one = lock(&self.loading);
        let entry = self
            .shared
            .db(|h| h.rename_entry(n))
            .ok_or_else(db_failed)?
            .ok_or((
                ErrorCode::NotFound,
                "that rename is undone already, or unknown".to_string(),
            ))?;
        let path = self.rename_locked(&entry.to, &entry.from)?;
        let back = links::Move::new(entry.to.clone(), entry.from.clone());
        let mut changed = LinksChanged::default();
        for note in &entry.notes {
            let now = back.map(&note.path).unwrap_or_else(|| note.path.clone());
            let doc = self
                .library()
                .resolve_markdown(&now)
                .map_err(|e| (e.code(), e.to_string()))
                .and_then(|file| self.loaded(&file));
            let (Ok(doc), Ok(before), Ok(after)) = (
                doc,
                std::str::from_utf8(&note.before),
                std::str::from_utf8(&note.after),
            ) else {
                changed.skipped += 1;
                continue;
            };
            let mut s = lock(&doc.state);
            if s.trashed {
                changed.skipped += 1;
                continue;
            }
            let m = merge::merge3(after, &s.doc.text(), before);
            if m.conflict {
                changed.kept += 1;
            }
            let version = s.doc.version();
            if let Some(u) = s.doc.update_to(&m.text, LINKS_CLIENT)
                && matches!(doc.change(&mut s, version, vec![u], None), Ok(true))
            {
                changed.notes += 1;
                changed.links += note.links;
                drop(s);
                // (saved now, and let go of when no page has it open, as
                // the rename's notes are)
                let _ = doc.sync(true);
                self.let_go(&doc);
            } else {
                drop(s);
                self.let_go(&doc);
            }
        }
        self.shared.db(|h| h.rename_undone(n));
        Ok(Renamed {
            path,
            links: None,
            changed: Some(changed),
        })
    }

    /// The move itself (`loading` held by the caller): a note or a folder
    /// to `to`; its new path. Every open document there is saved first,
    /// then follows, open in every page under its new path with its text,
    /// its versions and its followers; its history and its journal follow
    /// too.
    fn rename_locked(&self, from: &str, to: &str) -> Result<String, Refusal> {
        let library = self.library();
        let item = library.item(from).map_err(refusal)?;
        // a document stays a document (a name that says another kind
        // changes its kind: `files::document_path`)
        let to = if item.folder {
            to.to_string()
        } else {
            files::document_path(from, to)
        };
        // (a notebook stays one, and nothing else becomes one)
        if !item.folder
            && let Some(e) = files::kind_change_refused(&item.rel, &to)
        {
            return Err(refusal(e));
        }
        let target = library.target(&to, Some(&item)).map_err(refusal)?;
        self.not_open_at(&target.path, &target.rel)?;
        let docs = self.docs_under(&item.path);
        let _io: Vec<_> = docs.iter().map(|d| lock(&d.io)).collect();
        let mut states = docs
            .iter()
            .map(|d| d.settle())
            .collect::<Result<Vec<_>, _>>()?;
        library.move_item(&item, &target).map_err(refusal)?;
        let (Some(from_key), Some(to_key)) = (library.key(&item.path), library.key(&target.path))
        else {
            return Err((
                ErrorCode::OutsideLibrary,
                "not a path of the library".into(),
            ));
        };
        for (doc, s) in docs.iter().zip(states.iter_mut()) {
            let old = doc.file();
            let rest = old.strip_prefix(&item.path).unwrap_or(Path::new(""));
            let file = if rest.as_os_str().is_empty() {
                target.path.clone()
            } else {
                target.path.join(rest)
            };
            let key = library.key(&file).unwrap_or_default();
            let kind = panda_core::kind_of(&key).unwrap_or(doc.kind());
            if kind != doc.kind() {
                // another kind: styled and rendered from nothing, or not
                s.styled = None;
            }
            *lock(&doc.place) = Place {
                file: file.clone(),
                key: key.clone(),
                kind,
            };
            s.stamp = stamp(&file);
            // rendered again under the new path: the page resolves the
            // preview's relative images and links from the note's folder
            // (`restyle`: also when one is being made under the old path)
            s.rendered = None;
            s.restyle = true;
            doc.wake();
            for f in s.followers.values_mut() {
                f.tx.send(&Message::Renamed {
                    path: std::mem::replace(&mut f.path, key.clone()),
                    to: key.clone(),
                    kind: Some(kind),
                });
            }
            let mut open = lock(&self.open);
            open.remove(&old);
            open.insert(file, doc.clone());
        }
        // the history: each Markdown file moved, with what it holds
        // (a file over the cap is moved, not copied into the history)
        let mut large = 0;
        let moved = files::document_files(&target.path, &to_key)
            .into_iter()
            .map(|(rest, path)| {
                let bytes = history_copy(&path, &mut large);
                (
                    files::join(&from_key, &rest),
                    files::join(&to_key, &rest),
                    bytes,
                )
            });
        self.shared.db(|h| h.renamed(moved));
        said_large(large, &to_key, "moved");
        drop(states);
        self.tell_made(&to_key, vec![from_key]);
        Ok(to_key)
    }

    /// `remove`: moves a note or a folder to the trash; where it went.
    /// Every open document there is saved first, then closed for every
    /// page; each Markdown file's bytes are a version of its history
    /// (`removed`), and its journal is dropped.
    pub fn remove(&self, path: &str) -> Result<String, Refusal> {
        // (nothing is left by this test: always some)
        Ok(self.remove_if(path, |_, _, _| true)?.unwrap_or_default())
    }

    /// [`Docs::remove`] of `path` when `only` says so of the item's path,
    /// the open documents there and their states, saved first (`settle`)
    /// and with every lock `remove` takes held: a page that opens one of
    /// them meanwhile waits, then finds it removed. `None`: left as it
    /// was.
    fn remove_if(
        &self,
        path: &str,
        only: impl FnOnce(&Path, &[Arc<Doc>], &[MutexGuard<'_, State>]) -> bool,
    ) -> Result<Option<String>, Refusal> {
        self.alone("remove it")?;
        self.not_own(path)?;
        let _one = lock(&self.loading);
        let library = self.library();
        let item = library.item(path).map_err(refusal)?;
        let docs = self.docs_under(&item.path);
        let _io: Vec<_> = docs.iter().map(|d| lock(&d.io)).collect();
        let mut states = docs
            .iter()
            .map(|d| d.settle())
            .collect::<Result<Vec<_>, _>>()?;
        if !only(&item.path, &docs, &states) {
            return Ok(None);
        }
        let (trash, at) = library.trash(&item).map_err(refusal)?;
        let key = library.key(&item.path).unwrap_or_else(|| item.rel.clone());
        // (a file over the cap goes to the trash, not into the history)
        let mut large = 0;
        let removed = files::document_files(&at, &key)
            .into_iter()
            .filter_map(|(rest, path)| {
                Some((files::join(&key, &rest), history_copy(&path, &mut large)?))
            });
        self.shared.db(|h| h.removed(removed));
        said_large(large, &trash, "moved to the trash");
        for (doc, s) in docs.iter().zip(states.iter_mut()) {
            let old = doc.file();
            let rest = old.strip_prefix(&item.path).unwrap_or(Path::new(""));
            let rest = rest
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/");
            let in_trash = files::join(&trash, &rest);
            s.trashed = true;
            // a kernel connected to it is let go of (it keeps running on
            // its server)
            doc.let_go(s);
            s.broadcast(|path| Message::Trashed {
                path: path.to_string(),
                trash: in_trash.clone(),
            });
            s.followers.clear();
            lock(&self.open).remove(&old);
            // (their tasks see `trashed` and end)
            doc.save.notify_one();
            doc.wake();
        }
        drop(states);
        self.tell_files(vec![], vec![key], vec![]);
        Ok(Some(trash))
    }

    /// The Drafts rule (DESIGN, "Windows, tabs and drafts"; the macOS
    /// application's Drafts library only: `shell::start_drafts`): a note
    /// a page followed and let go of at least `idle` ago, which no page
    /// follows and which is empty once saved, is removed as [`Docs::remove`]
    /// removes it (to the library's trash, its versions in the history).
    /// `None` is the server's stop, when no page can follow any more (its
    /// connections are closed): every note a page followed in this run,
    /// empty once saved. Checked again with every lock of the removal held
    /// (`remove_if`), so typing that arrives first keeps the note, and a
    /// page that opens it meanwhile finds it removed rather than lost. Never
    /// a note with any text, never a folder, never one a page follows (but
    /// at the stop). The paths removed.
    pub fn let_go_empty(&self, idle: Option<Duration>) -> Vec<String> {
        let goes = |s: &State| {
            s.followed
                && !s.trashed
                && !s.unloaded
                && !s.gone
                && s.kernel.is_none()
                && match idle {
                    Some(idle) => {
                        s.followers.is_empty() && s.left.is_some_and(|t| t.elapsed() >= idle)
                    }
                    None => true,
                }
                && s.disk.is_empty()
                && !s.doc.unsaved()
                && s.doc.text().is_empty()
        };
        // (the documents first, then each one's state: `let_go` locks a
        // state, then `open`)
        let docs: Vec<Arc<Doc>> = lock(&self.open).values().cloned().collect();
        let keys: Vec<String> = docs
            .iter()
            .filter(|d| goes(&lock(&d.state)))
            .map(|d| d.key())
            // (never the person's own file, however empty)
            .filter(|key| !self.library().is_own(key))
            .collect();
        keys.into_iter()
            .filter(|key| {
                let removed = self.remove_if(key, |at, docs, states| {
                    matches!((docs, states), ([doc], [s]) if doc.file() == at && goes(s))
                });
                matches!(removed, Ok(Some(_)))
            })
            .collect()
    }

    /// `search` (off the async threads: it reads every note): the lines
    /// that hold `query`, an open document's from its text in the core;
    /// with `fetch`, the notes whose content is not on this device too,
    /// fetched first (`search::search`).
    pub fn search(&self, query: &str, fetch: bool) -> Result<search::Found, Refusal> {
        if query.chars().count() > search::QUERY_MAX {
            return Err((
                ErrorCode::BadRequest,
                format!("a query has at most {} characters", search::QUERY_MAX),
            ));
        }
        // (a place among the scans: others wait, rather than add memory)
        let _pass = self.searches.enter();
        let open_text = |file: &Path| {
            let doc = lock(&self.open).get(file).cloned()?;
            let s = lock(&doc.state);
            (!s.trashed).then(|| s.doc.text())
        };
        search::search(self.library(), query, fetch, open_text)
            .map_err(|e| (ErrorCode::Io, e.to_string()))
    }

    /// An image of the outputs of the open notebook whose file is `file`
    /// (`GET /output/`): see [`Doc::output_image`]; `None` when it is not
    /// open.
    pub fn output_image(
        &self,
        file: &Path,
        cell: usize,
        output: usize,
        mime: &str,
        hash: &str,
    ) -> Option<Vec<u8>> {
        let doc = lock(&self.open).get(file).cloned()?;
        doc.output_image(cell, output, mime, hash)
    }

    /// The trees of the pieces of the open note `file` as last rendered,
    /// a line for each, and the version they are of (`GET /tree/`; DESIGN,
    /// "Filters in the preview"); `None` when it is not open or goes
    /// through no filter.
    pub fn trees(&self, file: &Path) -> Option<(u64, String)> {
        let doc = lock(&self.open).get(file).cloned()?;
        let s = lock(&doc.state);
        let (version, r) = s.rendered.as_ref()?;
        Some((*version, r.filtered.as_ref()?.trees.join("\n")))
    }

    /// What a live opening of a cell of the open notebook `file` hands
    /// its frame (`GET /live/`; DESIGN, "Live outputs"): refused, before
    /// anything is read, in a library that is not trusted; `Ok(None)` when
    /// the notebook is not open, or its cell `cell` has no output with the
    /// hash `hash` that brings its own scripts.
    pub fn live(
        &self,
        file: &Path,
        cell: usize,
        hash: &str,
    ) -> Result<Option<panda_core::notebook::Live>, Refusal> {
        self.shared().check_trust()?;
        let Some(doc) = lock(&self.open).get(file).cloned() else {
            return Ok(None);
        };
        let carrier = lock(&doc.state).carrier.clone();
        Ok(carrier.and_then(|c| c.live(cell, hash)))
    }

    /// The gate every search passes (for the tests: holding its places
    /// makes searches wait).
    pub fn searches(&self) -> &Gate {
        &self.searches
    }

    /// `removals`: the notes Panda removed that are not there now.
    pub fn removals(&self) -> Result<Vec<Removal>, Refusal> {
        let all = self.shared.db(|h| h.removals()).ok_or_else(db_failed)?;
        Ok(all
            .into_iter()
            .filter(|r| !self.library().has(&r.path))
            .collect())
    }

    /// `restore` of a note that is not open and not there (removed): the
    /// file is made again with that version's bytes, recorded as
    /// `restored`.
    pub fn revive(&self, path: &str, n: i64) -> Result<(), Refusal> {
        self.alone("restore a removed note")?;
        let _one = lock(&self.loading);
        let t = self
            .library()
            .target(path, None)
            .map_err(|e| match e.code {
                ErrorCode::Exists => (
                    ErrorCode::NotOpen,
                    format!("{path} is there: open it to restore a version"),
                ),
                _ => refusal(e),
            })?;
        self.not_open_at(&t.path, path)?;
        let key = self.key(path)?;
        let bytes = self
            .shared
            .db(|h| h.fetch(&key, n))
            .ok_or_else(db_failed)?
            .ok_or((ErrorCode::NotFound, format!("{path} has no version {n}")))?;
        let rel = self.library().create_file(path, &bytes).map_err(refusal)?;
        self.shared.db(|h| {
            h.forget(&key)?;
            h.record(&key, &bytes, Origin::Restored)
        });
        self.tell_made(&rel, vec![]);
        Ok(())
    }

    /// A note's changes since the last commit discarded (DESIGN, "Git in
    /// Panda", "Commit and discard"), as the git thread planned it: its text
    /// in the last commit put back as a restore puts a version back (what
    /// it holds now, unsaved typing included, saved to its history first;
    /// every page that has it open receives the change; a notebook as a
    /// notebook); a note not in git removed to the trash, as `remove`; a
    /// note removed since made again, recorded `restored`. Call it off the
    /// async threads.
    pub fn discard(&self, path: &str, plan: panda_core::git::Discard) -> Result<(), Refusal> {
        use panda_core::git::Discard;
        self.shared.writable()?;
        match plan {
            Discard::Remove => self.remove(path).map(|_| ()),
            Discard::Revive(bytes, executable) => {
                self.alone("make a note again")?;
                let _one = lock(&self.loading);
                let t = self.library().target(path, None).map_err(refusal)?;
                self.not_open_at(&t.path, path)?;
                let key = self.key(path)?;
                let rel = self.library().create_file(path, &bytes).map_err(refusal)?;
                // (its mode in the last commit: git's `100755`, executable
                // where it may be read)
                #[cfg(unix)]
                if executable && self.library().coordinated().is_none() {
                    use std::os::unix::fs::PermissionsExt;
                    if let Ok(m) = fs::metadata(&t.path) {
                        let mode = m.permissions().mode();
                        let _ = fs::set_permissions(
                            &t.path,
                            fs::Permissions::from_mode(mode | ((mode & 0o444) >> 2)),
                        );
                    }
                }
                #[cfg(not(unix))]
                let _ = executable;
                self.shared.db(|h| {
                    h.forget(&key)?;
                    h.record(&key, &bytes, Origin::Restored)
                });
                self.tell_made(&rel, vec![]);
                Ok(())
            }
            Discard::Restore(bytes) => {
                let (file, _) = self.library().resolve_document(path).map_err(|e| {
                    match e.code() {
                        ErrorCode::NotMarkdown => (
                            ErrorCode::NotMarkdown,
                            format!(
                                "Panda discards the changes of the files it opens: discard those \
                                 of {path} with git (git restore)."
                            ),
                        ),
                        code => (code, e.to_string()),
                    }
                })?;
                let doc = {
                    let _one = lock(&self.loading);
                    self.loaded(&file)?
                };
                let done = doc.restore_bytes(bytes);
                // (a note no page has open is let go of again once saved)
                let _ = doc.sync(true);
                let _one = lock(&self.loading);
                self.let_go(&doc);
                done
            }
        }
    }

    /// Saves every document with unsaved changes (at shutdown). Call it off
    /// the async threads.
    pub fn flush_all(&self) {
        let docs: Vec<Arc<Doc>> = lock(&self.open).values().cloned().collect();
        for doc in docs {
            let _ = doc.sync(true);
        }
    }
}

/// A free name beside `file` for the text a merge could not take:
/// `name (conflict 2026-11-22 13-05-07).md`, with the file's own
/// extension, or `.txt` for a name with none (`Makefile`), so that it is
/// listed and opened as the file is.
fn conflict_path(file: &Path) -> PathBuf {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, ext),
        _ => (name.as_str(), "txt"),
    };
    let when = files::utc(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    );
    let mut i = 1;
    loop {
        let n = if i == 1 {
            format!("{stem} (conflict {when}).{ext}")
        } else {
            format!("{stem} (conflict {when} {i}).{ext}")
        };
        let p = file.with_file_name(n);
        if !p.exists() {
            return p;
        }
        i += 1;
    }
}

/// A file's bytes for the history, when a rename or a removal moves it:
/// `None` when it cannot be read or has more than [`library::FILE_MAX`]
/// bytes (counted in `large`), which are never read whole.
fn history_copy(path: &Path, large: &mut usize) -> Option<Vec<u8>> {
    match library::read_capped(path) {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            if e.kind() == io::ErrorKind::FileTooLarge {
                *large += 1;
            }
            None
        }
    }
}

/// Says in the server's log how many files a rename or a removal did not
/// copy into the history for their size (they are where they were moved).
fn said_large(large: usize, to: &str, done: &str) {
    if large > 0 {
        eprintln!(
            "panda: {large} files larger than {} MB ({} MB for a notebook) were {done} ({to}) \
             but not copied into the history",
            library::FILE_MAX >> 20,
            library::NOTEBOOK_MAX >> 20
        );
    }
}

/// A removed document's file not made again, in words: another file
/// answers to its name now.
fn name_taken(e: io::Error) -> io::Error {
    if e.kind() == io::ErrorKind::AlreadyExists {
        io::Error::new(
            e.kind(),
            "another file answers to this name now (renamed by another program to another \
             case or normalization?): it is not written over; the text stays here",
        )
    } else {
        e
    }
}

/// Why the document must not be written over its file, from what reading
/// the file found: another program made it larger than
/// [`library::FILE_MAX`], so it is neither read nor replaced.
fn write_refused(file: &Path, read: &io::Result<Vec<u8>>) -> Option<io::Error> {
    match read {
        Err(e) if e.kind() == io::ErrorKind::FileTooLarge => Some(io::Error::other(format!(
            "the file on disk is larger than {} MB now (another program changed it): Panda \
             neither reads nor replaces it",
            library::cap_of(file) >> 20
        ))),
        _ => None,
    }
}

impl Doc {
    /// Loads a document: its journal replayed if it has one (rule 3),
    /// otherwise its file, which the history then records as opened. The
    /// file is then compared with what the journal says it holds (rule 6).
    fn load(shared: Arc<Shared>, file: PathBuf) -> Result<Arc<Doc>, Refusal> {
        let kind = file
            .file_name()
            .and_then(|n| panda_core::kind_of(&n.to_string_lossy()))
            .ok_or((
                ErrorCode::NotMarkdown,
                library::PathError::NotADocument.to_string(),
            ))?;
        let io_error = |e: io::Error| (ErrorCode::Io, e.to_string());
        let not_utf8 = || {
            (
                ErrorCode::NotUtf8,
                "the file is not UTF-8: it is not opened for editing".to_string(),
            )
        };
        let key = shared.library.key(&file).ok_or((
            ErrorCode::OutsideLibrary,
            "not a file of the library".to_string(),
        ))?;
        // (opening a note: a coordinated read where the library is
        // coordinated, which waits while iCloud fetches a note not on the
        // device)
        let bytes = match shared.library.coordinated() {
            None => library::read_capped(&file),
            Some(c) => c.read(&file, library::read_capped),
        };
        let bytes = bytes.map_err(|e| {
            if e.kind() == io::ErrorKind::FileTooLarge {
                (
                    ErrorCode::Io,
                    format!(
                        "{key} is larger than {} MB: it is not opened for editing",
                        library::cap_of(&file) >> 20
                    ),
                )
            } else {
                io_error(e)
            }
        })?;
        let notebook = kind == Kind::Notebook;
        let journal = shared.db(|h| h.journal(&key)).flatten();
        let mut resumed = None;
        // a version never used before, if the journal cannot be replayed
        let mut fresh_at = 0;
        if let Some(j) = journal {
            fresh_at = j.first + j.updates.len() as u64 + 1;
            // (a notebook's journal has its text, and the file beside it;
            // one without the file is not a notebook's: the file is read)
            let base_file = match (notebook, j.file) {
                (false, _) => Some(j.bytes.clone()),
                (true, file) => file,
            };
            let previous = j.previous;
            let replayed = base_file.ok_or(panda_core::ResumeError::Gap).and_then(|f| {
                Document::resume(&j.bytes, j.base, j.first, j.updates).map(|d| (d, f))
            });
            match replayed {
                Ok((d, base_bytes)) => {
                    let mut disk = base_bytes;
                    if bytes != disk && history::hash(&bytes) == previous {
                        // the save of the base was recorded, but the
                        // process stopped before the file was replaced:
                        // finish it
                        if let Err(e) = shared.replace(&file, &disk, false) {
                            eprintln!("panda: {key}: finishing a save failed: {e}");
                            disk = bytes.clone();
                        }
                    }
                    resumed = Some((d, disk));
                }
                Err(e) => eprintln!(
                    "panda: {key}: the journal cannot be replayed ({e:?}); the file is loaded"
                ),
            }
        }
        // a notebook's carrier: what the journal says the file holds (it
        // is checked against the file below), else the file
        let resumed = match resumed {
            Some((d, disk)) if notebook => match Notebook::read(disk.clone()) {
                Ok(nb) => Some((d, disk, Some(Arc::new(nb)))),
                Err(e) => {
                    eprintln!(
                        "panda: {key}: the journal's notebook cannot be read ({e}); the file is loaded"
                    );
                    None
                }
            },
            Some((d, disk)) => Some((d, disk, None)),
            None => None,
        };
        let (doc, disk, carrier) = match resumed {
            Some(r) => r,
            None if notebook => {
                // refused in the library's words; the file is not touched
                let nb = Notebook::read(bytes.clone())
                    .map_err(|e| (ErrorCode::Notebook, e.to_string()))?;
                let text = nb.text().as_bytes();
                let d = Document::at(text, fresh_at).map_err(|_| not_utf8())?;
                shared.db(|h| {
                    h.checkpoint_carried(&key, fresh_at, &bytes, Some(text), Origin::Opened, &bytes)
                });
                (d, bytes, Some(Arc::new(nb)))
            }
            None => {
                let d = Document::at(&bytes, fresh_at).map_err(|_| not_utf8())?;
                shared.db(|h| h.checkpoint(&key, fresh_at, &bytes, Origin::Opened, &bytes));
                (d, bytes, None)
            }
        };
        let unsaved = doc.unsaved();
        let doc = Arc::new(Doc {
            shared,
            place: Mutex::new(Place { file, key, kind }),
            state: Mutex::new(State {
                doc,
                followers: HashMap::new(),
                rendered: None,
                styled: None,
                disk,
                stamp: None,
                gone: false,
                trashed: false,
                unloaded: false,
                followed: false,
                left: None,
                carrier,
                changed_at: Instant::now(),
                outside_at: None,
                shown: None,
                sent: HashSet::new(),
                told: Vec::new(),
                refused: None,
                runs: Runs::default(),
                kernel: None,
                link: None,
                restyle: false,
                unshown: None,
            }),
            save: Notify::new(),
            flush: AtomicBool::new(false),
            io: Mutex::new(()),
            render: Notify::new(),
            changes: tokio::sync::watch::Sender::new(()),
            includes: Mutex::new(None),
        });
        doc.shared.alive.fetch_add(1, Ordering::SeqCst);
        // (must run within the runtime: `open` runs on its blocking threads)
        tokio::spawn(doc.clone().saver());
        tokio::spawn(doc.clone().renderer());
        // what the file holds now against what the journal says
        let _ = doc.sync(false);
        if unsaved {
            // the journal's updates after the last save
            doc.save.notify_one();
        }
        Ok(doc)
    }

    pub(crate) fn file(&self) -> PathBuf {
        lock(&self.place).file.clone()
    }

    pub(crate) fn key(&self) -> String {
        lock(&self.place).key.clone()
    }

    /// The renderer is woken (a change, a page that needs a rendering), and
    /// so is what follows the text's changes ([`Doc::changes`]).
    fn wake(&self) {
        self.render.notify_one();
        self.changes.send_replace(());
    }

    /// Follows the text's changes (and more: whatever wakes the renderer;
    /// the version says whether the text changed).
    #[cfg_attr(not(feature = "site-view"), allow(dead_code))]
    pub(crate) fn changes(&self) -> tokio::sync::watch::Receiver<()> {
        self.changes.subscribe()
    }

    /// The text now and its version; `None` once the document is closed
    /// (removed, or let go of).
    #[cfg_attr(not(feature = "site-view"), allow(dead_code))]
    pub(crate) fn text_now(&self) -> Option<(u64, String)> {
        let s = lock(&self.state);
        (!s.trashed && !s.unloaded).then(|| (s.doc.version(), s.doc.text()))
    }

    /// The version its file holds and whether the text now is newer; `None`
    /// once the document is closed.
    #[cfg_attr(not(feature = "site-view"), allow(dead_code))]
    pub(crate) fn saved_now(&self) -> Option<(u64, bool)> {
        let s = lock(&self.state);
        (!s.trashed && !s.unloaded).then(|| (s.doc.saved_version(), s.doc.unsaved()))
    }

    /// Its kind (a rename may change it).
    pub fn kind(&self) -> Kind {
        lock(&self.place).kind
    }

    /// Refuses what only a note has (the preview, the styled spans, a
    /// table) for a document of another kind.
    fn markdown_only(&self) -> Result<(), Refusal> {
        match self.kind() {
            // (a notebook's Markdown cells are Markdown: a table there is
            // found in its text as in a note's)
            Kind::Markdown | Kind::Notebook => Ok(()),
            _ => Err((
                ErrorCode::NotMarkdown,
                format!(
                    "{} is not Markdown: it has no preview, styling or tables",
                    self.key()
                ),
            )),
        }
    }

    /// Refuses the styled spans and the preview for a document that has
    /// none (a file of text).
    fn styled_kind(&self) -> Result<(), Refusal> {
        match self.kind() {
            Kind::Markdown | Kind::TaskPaper | Kind::Notebook => Ok(()),
            Kind::Text | Kind::Csv => Err((
                ErrorCode::NotMarkdown,
                format!(
                    "{} is code or plain text: it has no preview or styling",
                    self.key()
                ),
            )),
        }
    }

    /// Refuses what only a TaskPaper document has (the outliner's edits,
    /// its queries) for a document of another kind.
    fn taskpaper_only(&self) -> Result<(), Refusal> {
        match self.kind() {
            Kind::TaskPaper => Ok(()),
            _ => Err((
                ErrorCode::TaskPaper,
                format!("{} is not a TaskPaper outline", self.key()),
            )),
        }
    }

    /// The text at `version`; refused at another version.
    fn text_at(&self, version: u64) -> Result<String, Refusal> {
        let s = lock(&self.state);
        if s.doc.version() != version {
            return Err((
                ErrorCode::BadVersion,
                format!("the document is at version {}", s.doc.version()),
            ));
        }
        Ok(s.doc.text())
    }

    /// The name `conn` follows the document by, if it does.
    pub fn followed_as(&self, conn: ConnId) -> Option<String> {
        lock(&self.state)
            .followers
            .get(&conn)
            .map(|f| f.path.clone())
    }

    /// Applies updates made against `version`: in the journal first (on
    /// the disk: rule 3), then to the document; then the answer, if a push
    /// asked, and the event to every follower. `Ok(false)` when `version`
    /// is not the document's.
    fn change(
        &self,
        s: &mut State,
        version: u64,
        updates: Vec<Update>,
        answer: Option<(&Outbox, u64)>,
    ) -> Result<bool, panda_core::ChangeError> {
        let Some(text) = s.doc.prepare(version, &updates)? else {
            return Ok(false);
        };
        let key = self.key();
        self.shared.db(|h| h.append(&key, version, &updates));
        s.doc.apply(text, updates.clone());
        s.changed_at = Instant::now();
        if let Some((tx, id)) = answer {
            tx.send(&Message::ok(id, Answer::Push { accepted: true }));
        }
        s.broadcast(|path| Message::Updates {
            path: path.to_string(),
            version,
            updates: updates.clone(),
        });
        if let Some(first) = s.doc.trim(KEEP) {
            self.shared.db(|h| h.trim(&key, first));
        }
        self.save.notify_one();
        self.wake();
        Ok(true)
    }

    /// `push` (call it off the async threads: it waits for the disk).
    pub fn push(&self, id: u64, version: u64, updates: Vec<Update>, tx: &Outbox) {
        if let Err((code, why)) = self.shared.writable() {
            return tx.send(&Message::error(Some(id), code, why));
        }
        let mut s = lock(&self.state);
        match self.change(&mut s, version, updates, Some((tx, id))) {
            Ok(true) => {}
            Ok(false) => tx.send(&Message::ok(id, Answer::Push { accepted: false })),
            Err(e) => tx.send(&Message::error(
                Some(id),
                ErrorCode::BadChanges,
                e.to_string(),
            )),
        }
    }

    /// `render`: the whole rendering again, to this connection (a page
    /// that could not use a patch). With none made yet, the one on its way
    /// is sent whole to everyone.
    pub fn render_whole(&self, id: u64, path: &str, tx: &Outbox) {
        if let Err((code, message)) = self.styled_kind() {
            return tx.send(&Message::error(Some(id), code, message));
        }
        let s = lock(&self.state);
        tx.send(&Message::ok(id, Answer::Done {}));
        if let Some(u) = &s.unshown {
            return tx.send(&u.event(path, s.doc.version()));
        }
        match &s.rendered {
            Some((version, r)) => tx.send(&whole(path, *version, r)),
            None => self.wake(),
        }
    }

    /// `render` with `fresh`: the preview made again, the files it includes
    /// read again (DESIGN, "Included files and CSV tables"). What changed is
    /// sent to every page that follows it. Call it off the async threads: it
    /// waits for a rendering under way.
    pub fn refresh(&self, id: u64, tx: &Outbox) {
        if let Err((code, message)) = self.styled_kind() {
            return tx.send(&Message::error(Some(id), code, message));
        }
        tx.send(&Message::ok(id, Answer::Done {}));
        if let Some(f) = &mut *lock(&self.includes) {
            f.refresh();
        }
        self.restyle();
    }

    /// [`Doc::refresh`], if the preview has any of these files (each may be
    /// a folder, whose files changed).
    fn refresh_if_reads(&self, paths: &[PathBuf]) {
        match &mut *lock(&self.includes) {
            Some(f) if f.reads(paths) => f.refresh(),
            _ => return,
        }
        self.restyle();
    }

    /// `style`: all the styling's tokens again, to this connection (a
    /// page that could not use a patch). With none made yet, those on
    /// their way are sent whole to everyone.
    pub fn style_whole(&self, id: u64, path: &str, tx: &Outbox) {
        if let Err((code, message)) = self.styled_kind() {
            return tx.send(&Message::error(Some(id), code, message));
        }
        let s = lock(&self.state);
        tx.send(&Message::ok(id, Answer::Done {}));
        if let Some(u) = &s.unshown {
            return tx.send(&u.event(path, s.doc.version()));
        }
        match &s.styled {
            Some((version, tokens)) => tx.send(&all_tokens(path, *version, tokens)),
            None => self.wake(),
        }
    }

    /// `table` (off the async threads): the edit an operation on a table
    /// of the text at `version` makes (`panda_core::table`); the document
    /// is not changed (the page applies the edit as its own typing).
    /// Refused when the document is at another version. A CSV or TSV
    /// file is one table, its whole text (`panda_core::csv`; DESIGN, "CSV
    /// files in the table editor").
    pub fn table(&self, version: u64, request: &table::Request) -> Result<table::Answer, Refusal> {
        let csv = self.kind() == Kind::Csv;
        if !csv {
            self.markdown_only()?;
        }
        let text = {
            let s = lock(&self.state);
            if s.doc.version() != version {
                return Err((
                    ErrorCode::BadVersion,
                    format!("the document is at version {}", s.doc.version()),
                ));
            }
            s.doc.text()
        };
        if csv {
            let d = panda_core::csv::Delimiter::of(&self.key());
            return panda_core::csv::answer(&text, d, request).map_err(refused);
        }
        table::answer(&text, self.shared.extensions, request).map_err(refused)
    }

    /// `taskpaper` (off the async threads): the edits an outliner's
    /// operation makes on the text at `version` (`panda_core::outline`);
    /// the document is not changed (the page applies them as its own
    /// typing). Refused when the document is at another version.
    pub fn taskpaper(
        &self,
        version: u64,
        request: &outline::Request,
    ) -> Result<outline::Answer, Refusal> {
        self.taskpaper_only()?;
        let text = self.text_at(version)?;
        outline::answer(&text, request).map_err(|r| (ErrorCode::TaskPaper, r.0))
    }

    /// `format` (off the async threads): the edits Format Document makes
    /// on the text at `version` (`panda_core::format`: pandablack for a
    /// note, pandadown's TaskPaper formatter for an outline); the document
    /// is not changed (the page applies them as its own typing). Refused
    /// when the document is at another version.
    pub fn format(&self, version: u64) -> Result<panda_core::format::Answer, Refusal> {
        let text = self.text_at(version)?;
        let cx = self.shared.format_context();
        panda_core::format::format(&cx, &self.key(), self.kind(), &text, version).map_err(|r| {
            match r {
                panda_core::format::Refused::Rejected(m) => (ErrorCode::Format, m),
                panda_core::format::Refused::Cannot(m) => (ErrorCode::FormatRefused, m),
            }
        })
    }

    /// `taskpaper-query` (off the async threads): the lines a filter by
    /// `query` shows of the text at `version`.
    pub fn taskpaper_query(
        &self,
        version: u64,
        query: &str,
        now: &str,
        keep: &[u32],
    ) -> Result<outline::Shown, Refusal> {
        self.taskpaper_only()?;
        let text = self.text_at(version)?;
        outline::query(&text, query, now, keep).map_err(|r| match r {
            outline::QueryRefused::BadNow => (
                ErrorCode::BadRequest,
                "`now` is not a time (YYYY-MM-DDTHH:MM)".to_string(),
            ),
            outline::QueryRefused::Query(m) => (ErrorCode::Query, m),
        })
    }

    /// `pull`: the updates after `version`.
    pub fn pull(&self, id: u64, version: u64, tx: &Outbox) {
        let s = lock(&self.state);
        let m = match s.doc.updates_since(version) {
            Some(updates) => Message::ok(
                id,
                Answer::Pull {
                    version,
                    updates: updates.to_vec(),
                },
            ),
            None => Message::error(
                Some(id),
                ErrorCode::BadVersion,
                format!(
                    "the document is at version {} and keeps updates from version {}",
                    s.doc.version(),
                    s.doc.first()
                ),
            ),
        };
        tx.send(&m);
    }

    /// `restore` (off the async threads): the current text goes to the
    /// history (saved), then the version's text becomes the document's, as
    /// an update from `restore` that every follower receives, and is
    /// recorded as restored.
    pub fn restore(&self, n: i64) -> Result<(), Refusal> {
        self.shared.writable()?;
        // (held from here: a rename waits, so the key stays the file's)
        let _io = lock(&self.io);
        let key = self.key();
        let bytes = self
            .shared
            .db(|h| h.fetch(&key, n))
            .ok_or_else(db_failed)?
            .ok_or((ErrorCode::NotFound, format!("no version {n} of this file")))?;
        self.restore_locked(&key, bytes)
    }

    /// The document's text made `bytes`, as `restore` makes a version's:
    /// what it holds now saved to the history first, then `bytes` as an
    /// update from `restore` and recorded `restored` (a note's changes
    /// discarded: DESIGN, "Git in Panda", "Commit
    /// and discard").
    pub fn restore_bytes(&self, bytes: Vec<u8>) -> Result<(), Refusal> {
        self.shared.writable()?;
        let _io = lock(&self.io);
        let key = self.key();
        self.restore_locked(&key, bytes)
    }

    /// `restore`'s work, its `io` lock held.
    fn restore_locked(&self, key: &str, bytes: Vec<u8>) -> Result<(), Refusal> {
        let key = key.to_string();
        if self.kind() == Kind::Notebook {
            return self.restore_notebook(&key, bytes);
        }
        let (text, _) = encoding::decode(&bytes).map_err(|_| {
            (
                ErrorCode::NotUtf8,
                "that version is not UTF-8 (a change from outside)".to_string(),
            )
        })?;
        // so that the restore can be undone by restoring what was there
        self.sync_locked(true).map_err(|e| {
            (
                ErrorCode::Io,
                format!("the current text could not be saved first: {e}"),
            )
        })?;
        let mut s = lock(&self.state);
        let version = s.doc.version();
        if let Some(u) = s.doc.update_to(&text, "restore") {
            let _ = self.change(&mut s, version, vec![u], None);
        }
        let _ = s.doc.adopt(&bytes);
        let snapshot = s.doc.snapshot();
        let on_disk = s.disk.clone();
        self.shared.db(|h| {
            h.checkpoint(
                &key,
                snapshot.version,
                &snapshot.bytes,
                Origin::Restored,
                &on_disk,
            )
        });
        // (also when only the line endings or the byte order mark differ)
        self.save.notify_one();
        Ok(())
    }

    /// `restore` of a notebook's version (its `io` lock held): the version
    /// is read as a notebook (refused in words when it is not one), the
    /// current text saved first, then the document becomes the version's
    /// text and the carrier the version's notebook, so that the save after
    /// it writes the version's bytes exactly, outputs and all.
    fn restore_notebook(&self, key: &str, bytes: Vec<u8>) -> Result<(), Refusal> {
        let nb = Notebook::read(bytes.clone()).map_err(|e| {
            (
                ErrorCode::Notebook,
                format!("That version cannot be restored: {e}"),
            )
        })?;
        self.sync_locked(true).map_err(|e| {
            (
                ErrorCode::Io,
                format!("the current text could not be saved first: {e}"),
            )
        })?;
        let mut s = lock(&self.state);
        let text = nb.text().to_string();
        let version = s.doc.version();
        if let Some(u) = s.doc.update_to(&text, "restore") {
            let _ = self.change(&mut s, version, vec![u], None);
        }
        if let Some(old) = s.carrier.clone() {
            s.runs.follow_file(&old, &nb);
        }
        s.carrier = Some(Arc::new(nb));
        let version = s.doc.version();
        let on_disk = s.disk.clone();
        self.shared.db(|h| {
            h.checkpoint_carried(
                key,
                version,
                &bytes,
                Some(text.as_bytes()),
                Origin::Restored,
                &on_disk,
            )
        });
        s.rendered = None;
        self.wake();
        self.save.notify_one();
        Ok(())
    }

    /// `merge` (off the async threads): a page's `text`, made from `base`,
    /// merged into the document; what cannot be merged is kept whole in a
    /// second file. Returns whether it merged with no conflict, and where
    /// that file went.
    pub fn merge(&self, base: &str, text: &str) -> Result<(bool, Option<Kept>), Refusal> {
        self.shared.writable()?;
        if base.contains('\r') || text.contains('\r') {
            return Err((
                ErrorCode::BadRequest,
                "texts have line breaks of \\n only".to_string(),
            ));
        }
        let _io = lock(&self.io);
        let mut s = lock(&self.state);
        let m = merge::merge3(base, &s.doc.text(), text);
        let version = s.doc.version();
        if let Some(u) = s.doc.update_to(&m.text, "merge") {
            let _ = self.change(&mut s, version, vec![u], None);
            let on_disk = s.disk.clone();
            let key = self.key();
            // (a notebook's text that cannot be put back is recorded by its
            // journal's updates only)
            if let Ok(w) = self.to_file(&s) {
                self.shared.db(|h| {
                    h.checkpoint_carried(
                        &key,
                        w.snapshot.version,
                        &w.snapshot.bytes,
                        w.text.as_deref(),
                        Origin::Merged,
                        &on_disk,
                    )
                });
            }
        }
        if !m.conflict {
            return Ok((true, None));
        }
        if let Some(carrier) = &s.carrier {
            // the page's text put into the notebook as it is: a second
            // notebook; or, if it cannot be, the text as Markdown
            return Ok(match carrier.with_text(text) {
                Ok(saved) => (false, self.keep_beside(&s, saved.notebook.bytes())),
                Err(_) => (false, self.keep_beside_as(&s, text.as_bytes(), Some("md"))),
            });
        }
        let format = s.doc.format();
        let ending = match format.endings {
            encoding::Endings::Uniform(e) | encoding::Endings::Mixed { most: e } => e,
        };
        let bytes = encoding::encode(text, format.bom, ending);
        Ok((false, self.keep_beside(&s, &bytes)))
    }

    /// `conn` no longer follows; with no follower left, save now.
    pub fn unfollow(&self, conn: ConnId) {
        let mut s = lock(&self.state);
        if s.followers.remove(&conn).is_some() && s.followers.is_empty() {
            s.left = Some(Instant::now());
        }
        if s.followers.is_empty() && s.doc.unsaved() {
            self.flush.store(true, Ordering::SeqCst);
            self.save.notify_one();
        }
    }

    /// When the file's size or time is not what the core last saw, checks
    /// it (the fallback where watching does not work); whether it did.
    fn check_if_touched(&self) -> bool {
        let known = lock(&self.state).stamp;
        let touched = stamp(&self.file()) != known;
        if touched {
            let _ = self.sync(false);
        }
        touched
    }

    /// Reads the file and reacts to a change from outside; with `save`,
    /// then writes the document if the file does not hold it. Call it off
    /// the async threads.
    pub fn sync(&self, save: bool) -> io::Result<()> {
        let _io = lock(&self.io);
        self.sync_locked(save)
    }

    fn sync_locked(&self, save: bool) -> io::Result<()> {
        self.sync_or_hold(save, false).map(|_| ())
    }

    /// The saver's save, after a pause: a notebook's save that would take a
    /// code cell's outputs away (a cell removed, or a fence opened and not
    /// yet closed, which reads the cells after it into it) waits until the
    /// text has not changed for [`LOSSY_PAUSE`] times the pause, so that a
    /// moment's typing (a fence being typed, a cell cut to be pasted
    /// elsewhere) does not cost the file its outputs; a flush (the last
    /// page left, the server stopping) and every operation save at once.
    /// Returns how long it waits, when it does.
    fn save_or_hold(&self, flushing: bool) -> io::Result<Option<Duration>> {
        let _io = lock(&self.io);
        self.sync_or_hold(true, !flushing)
    }

    fn sync_or_hold(&self, save: bool, may_hold: bool) -> io::Result<Option<Duration>> {
        match self.shared.library.coordinated() {
            None => self.sync_plain(save, may_hold),
            Some(c) => self.sync_coordinated(c, save, may_hold),
        }
    }

    /// [`Doc::sync_or_hold`] in a library that is not coordinated: every
    /// read and write plain.
    fn sync_plain(&self, save: bool, may_hold: bool) -> io::Result<Option<Duration>> {
        // (the `io` lock is held: the place does not change meanwhile)
        let file = self.file();
        let (read, refused) = self.read_disk(&file);
        let mut s = lock(&self.state);
        if s.trashed || s.unloaded {
            return Ok(None);
        }
        self.follow_disk(&mut s, read);
        s.stamp = stamp(&file);
        if !save {
            return Ok(None);
        }
        let w = match self.to_write(&mut s) {
            Ok(Some(w)) => w,
            Ok(None) => return Ok(None),
            Err(why) => {
                // a notebook's text that cannot be put back: nothing is
                // written, the text stays (in the journal), the pages are
                // told once; the next edit tries again. A fence being
                // typed is told only after the long pause.
                let long = self.shared.debounce * LOSSY_PAUSE;
                let quiet = s.changed_at.elapsed();
                if may_hold && why.waits && quiet < long {
                    return Ok(Some(long - quiet));
                }
                self.refuse_save(&mut s, why.why);
                return Ok(None);
            }
        };
        let long = self.shared.debounce * LOSSY_PAUSE;
        let quiet = s.changed_at.elapsed();
        if may_hold && let Some(wait) = s.being_written() {
            return Ok(Some(wait));
        }
        if may_hold && w.drops && quiet < long {
            // the saver asks again when the text has been quiet that long
            return Ok(Some(long - quiet));
        }
        if let Some(why) = refused {
            // not written, not recorded: the pages are told, and keep
            // the text (the saver tries again)
            return self.saved(&mut s, &file, w, Err(why)).map(|()| None);
        }
        let on_disk = s.disk.clone();
        let gone = s.gone;
        drop(s);
        // recorded before the file is written: after a crash between the
        // two, the journal knows the file holds this or what it held
        self.record_save(&w, &on_disk);
        let written = self.write(&file, &w.snapshot.bytes, gone);
        let mut s = lock(&self.state);
        self.saved(&mut s, &file, w, written).map(|()| None)
    }

    /// Before a page's operation moves the document's file (its `io` lock
    /// held): the file is read, and if another program changed it since
    /// the core last saw it, the change is followed or merged (rule 6) and
    /// the operation refused rather than forced; otherwise the typing not
    /// yet saved is saved. Returns the state's lock, to hold until the
    /// move is recorded, so that nothing is typed between the save and
    /// the move: the file then holds the whole document, and the journal
    /// nothing more, so a crash at any moment loses nothing acknowledged,
    /// wherever it leaves the file.
    fn settle(&self) -> Result<MutexGuard<'_, State>, Refusal> {
        if let Some(c) = self.shared.library.coordinated() {
            return self.settle_coordinated(c);
        }
        let file = self.file();
        let (read, refused) = self.read_disk(&file);
        if let Some(why) = refused {
            return Err((ErrorCode::Io, format!("{}: {why}", self.key())));
        }
        let mut s = lock(&self.state);
        let changed = matches!(&read, Ok(bytes) if *bytes != s.disk);
        self.follow_disk(&mut s, read);
        s.stamp = stamp(&file);
        if changed {
            return Err(self.changed_refusal());
        }
        let w = self.to_write(&mut s).map_err(|why| {
            (
                ErrorCode::Notebook,
                format!("{} could not be saved first: {why}", self.key()),
            )
        })?;
        if let Some(w) = w {
            let on_disk = s.disk.clone();
            self.record_save(&w, &on_disk);
            let written = self.write(&file, &w.snapshot.bytes, s.gone);
            self.saved(&mut s, &file, w, written).map_err(|e| {
                (
                    ErrorCode::Io,
                    format!("{} could not be saved first: {e}", self.key()),
                )
            })?;
        }
        Ok(s)
    }

    /// [`Doc::sync_or_hold`] in a coordinated library (DESIGN, "Coordinated
    /// reads and saves"). The file is read in a coordinated read and
    /// followed (rule 6: a change from outside merged, a second file kept),
    /// as [`Doc::sync_plain`] does; when the document must then be written,
    /// it is written in a coordinated write of the file, inside which the
    /// file is read again, plainly: if it still holds what the document was
    /// merged with, the save is recorded and the file replaced, through
    /// Panda's own folder; if another program wrote it meanwhile (its
    /// coordinated write served first), nothing is written or recorded, and
    /// it all starts again from the read, so that the change is merged, not
    /// overwritten. The merge and a conflict's second file happen between
    /// the two coordinated operations, never inside one (they are not
    /// nested). A change that keeps coming, [`ROUNDS`] times, is a failed
    /// save, tried again by the saver.
    fn sync_coordinated(
        &self,
        c: &Coordinated,
        save: bool,
        may_hold: bool,
    ) -> io::Result<Option<Duration>> {
        // (the `io` lock is held: the place does not change meanwhile)
        let file = self.file();
        for _ in 0..ROUNDS {
            let (read, refused) = self.read_disk(&file);
            let mut s = lock(&self.state);
            if s.trashed || s.unloaded {
                return Ok(None);
            }
            self.follow_disk(&mut s, read);
            s.stamp = stamp(&file);
            if !save {
                return Ok(None);
            }
            let w = match self.to_write(&mut s) {
                Ok(Some(w)) => w,
                Ok(None) => return Ok(None),
                Err(why) => {
                    let long = self.shared.debounce * LOSSY_PAUSE;
                    let quiet = s.changed_at.elapsed();
                    if may_hold && why.waits && quiet < long {
                        return Ok(Some(long - quiet));
                    }
                    self.refuse_save(&mut s, why.why);
                    return Ok(None);
                }
            };
            let long = self.shared.debounce * LOSSY_PAUSE;
            let quiet = s.changed_at.elapsed();
            if may_hold && w.drops && quiet < long {
                return Ok(Some(long - quiet));
            }
            if let Some(why) = refused {
                return self.saved(&mut s, &file, w, Err(why)).map(|()| None);
            }
            let on_disk = s.disk.clone();
            let gone = s.gone;
            drop(s);
            let written = c.write(&file, |at| {
                self.write_if_unchanged(c, at, &w, &on_disk, gone)
            });
            if matches!(written, Ok(false)) {
                // another program wrote it since the read: read and merge
                // again
                continue;
            }
            let mut s = lock(&self.state);
            return self
                .saved(&mut s, &file, w, written.map(|_| ()))
                .map(|()| None);
        }
        let e = io::Error::other(
            "the file kept changing (another program is writing it) as Panda went to save it; \
             the text is kept, and saved when it settles",
        );
        Self::not_saved(&lock(&self.state), &file, &e);
        Err(e)
    }

    /// Inside a coordinated write of the document's file `file`: the file
    /// read again (plainly: coordination is never nested); if it holds
    /// `on_disk` (or, `gone`, is still not there), the save recorded and
    /// `w` written through Panda's own folder: `true`. `false` when
    /// another program changed it since: nothing written or recorded.
    fn write_if_unchanged(
        &self,
        c: &Coordinated,
        file: &Path,
        w: &Write,
        on_disk: &[u8],
        gone: bool,
    ) -> io::Result<bool> {
        let (again, refused) = self.read_disk_by(file, None);
        if let Some(why) = refused {
            return Err(why);
        }
        let unchanged = match &again {
            Ok(bytes) => !gone && bytes.as_slice() == on_disk,
            Err(e) if e.kind() == io::ErrorKind::NotFound => gone,
            // (it cannot be told unchanged, so it is not written over)
            Err(e) => return Err(io::Error::new(e.kind(), e.to_string())),
        };
        if !unchanged {
            return Ok(false);
        }
        // recorded before the file is written, as everywhere
        self.record_save(w, on_disk);
        // (rule 7: confined again, just before)
        self.shared.library.still_inside(file)?;
        // (a file opened alone: its folder is neither looked at nor made,
        // as in `Doc::write`)
        if self.shared.lone.is_none()
            && let Some(dir) = file.parent()
            && !dir.is_dir()
        {
            // (made plainly, inside the file's coordinated write)
            self.shared.library.make_folder(dir)?;
        }
        let put = c.put(file, &w.snapshot.bytes, gone);
        if gone { put.map_err(name_taken) } else { put }.map(|()| true)
    }

    /// [`Doc::settle`] in a coordinated library: the file read in a
    /// coordinated read; what is not saved yet written as
    /// [`Doc::sync_coordinated`] writes it, the file read again inside the
    /// write. A change found there is followed (read again, merged) and the
    /// operation refused, as one found by the first read is.
    fn settle_coordinated(&self, c: &Coordinated) -> Result<MutexGuard<'_, State>, Refusal> {
        let file = self.file();
        let (read, refused) = self.read_disk(&file);
        if let Some(why) = refused {
            return Err((ErrorCode::Io, format!("{}: {why}", self.key())));
        }
        let mut s = lock(&self.state);
        let changed = matches!(&read, Ok(bytes) if *bytes != s.disk);
        self.follow_disk(&mut s, read);
        s.stamp = stamp(&file);
        if changed {
            return Err(self.changed_refusal());
        }
        let w = self.to_write(&mut s).map_err(|why| {
            (
                ErrorCode::Notebook,
                format!("{} could not be saved first: {why}", self.key()),
            )
        })?;
        if let Some(w) = w {
            let on_disk = s.disk.clone();
            let gone = s.gone;
            let written = c.write(&file, |at| {
                self.write_if_unchanged(c, at, &w, &on_disk, gone)
            });
            if matches!(written, Ok(false)) {
                let (read, _) = self.read_disk(&file);
                self.follow_disk(&mut s, read);
                s.stamp = stamp(&file);
                return Err(self.changed_refusal());
            }
            self.saved(&mut s, &file, w, written.map(|_| ()))
                .map_err(|e| {
                    (
                        ErrorCode::Io,
                        format!("{} could not be saved first: {e}", self.key()),
                    )
                })?;
        }
        Ok(s)
    }

    /// Why a page's operation on the document is refused when another
    /// program changed its file since the core last saw it.
    fn changed_refusal(&self) -> Refusal {
        (
            ErrorCode::Changed,
            format!(
                "{} changed on disk (another program) since the page saw it; the page has \
                 its new text now: look at it, then try again",
                self.key()
            ),
        )
    }

    /// What the document's file holds, read as a change from outside is
    /// (at most [`library::FILE_MAX`] bytes, its folder confined again: rule
    /// 7), and why the document must not be written over it, if it must
    /// not. In a coordinated library, a coordinated read.
    fn read_disk(&self, file: &Path) -> (io::Result<Vec<u8>>, Option<io::Error>) {
        self.read_disk_by(file, self.shared.library.coordinated())
    }

    /// [`Doc::read_disk`], coordinated by `c` or plain (inside a coordinated
    /// write, which must not be nested).
    fn read_disk_by(
        &self,
        file: &Path,
        c: Option<&Coordinated>,
    ) -> (io::Result<Vec<u8>>, Option<io::Error>) {
        if let Err(e) = self.shared.library.still_inside(file) {
            let read = Err(io::Error::other(e.to_string()));
            return (read, Some(e));
        }
        if !self.shared.library.named_exactly(file) {
            // renamed to another case or normalization by another program:
            // gone from this path, as on Linux (a file system that ignores
            // case would read the renamed file through it)
            let gone = io::Error::new(io::ErrorKind::NotFound, "not there by this name");
            return (Err(gone), None);
        }
        let read = match c {
            None => library::read_capped(file),
            Some(c) => c.read(file, library::read_capped),
        };
        let refused = write_refused(file, &read);
        (read, refused)
    }

    /// What the file holds now (`read`), against what the core knows: a
    /// change from outside is followed or merged, a removal noticed.
    fn follow_disk(&self, s: &mut State, read: io::Result<Vec<u8>>) {
        match read {
            Ok(bytes) if bytes != s.disk => {
                s.outside_at = Some(Instant::now());
                self.outside(s, bytes);
                if s.doc.unsaved() {
                    // (a save that waits for the file may wait less now)
                    self.save.notify_one();
                }
            }
            Ok(_) => s.gone = false,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if !s.gone {
                    s.gone = true;
                    s.broadcast(|path| Message::Removed {
                        path: path.to_string(),
                    });
                }
            }
            // (a save reports it)
            Err(_) => {}
        }
    }

    /// What the file must hold for the document's text now: its bytes; a
    /// notebook's, its text put into its carrier (`with_text`), or why it
    /// could not be (in the library's words).
    fn to_file(&self, s: &State) -> Result<Write, Unsaved> {
        let snapshot = s.doc.snapshot();
        let Some(carrier) = &s.carrier else {
            return Ok(Write {
                snapshot,
                text: None,
                notes: Vec::new(),
                notebook: None,
                drops: false,
                base: None,
                from: Vec::new(),
            });
        };
        // (the text of a document is UTF-8 with `\n` only: its snapshot is
        // the text itself)
        let text = String::from_utf8_lossy(&snapshot.bytes);
        let saved = carrier.with_text(&text).map_err(|e| Unsaved {
            why: e.to_string(),
            waits: e.waits(),
        })?;
        // the code cells with outputs the text no longer has (a cell
        // removed, or read into another: a fence opened and not closed yet)
        let drops = saved.changed && {
            let kept: HashSet<usize> = carrier
                .layout(&text)
                .cells
                .iter()
                .filter_map(|c| c.notebook_cell)
                .collect();
            (0..carrier.len())
                .filter(|i| !kept.contains(i))
                .any(|i| carrier.outputs(i).is_some_and(|o| !o.outputs.is_empty()))
        };
        Ok(Write {
            snapshot: panda_core::document::Snapshot {
                version: snapshot.version,
                bytes: saved.notebook.bytes().to_vec(),
                normalized: None,
            },
            notes: saved.notes,
            text: Some(snapshot.bytes),
            notebook: Some(saved.notebook),
            drops,
            base: Some(carrier.clone()),
            from: saved.from,
        })
    }

    /// The document's bytes when the file must be written: when it does
    /// not hold them, and, for a removed file, only after an edit (it is
    /// not brought back by itself). A notebook's text that cannot be put
    /// back is an error, in words.
    fn to_write(&self, s: &mut State) -> Result<Option<Write>, Unsaved> {
        let w = self.to_file(s)?;
        // what putting a notebook's text back said, each once (whether
        // the file then changes or not)
        // (as an error of the notebook's, without a request: the page
        // shows it as something that happened to the text)
        for note in w.notes.iter().filter(|n| !s.told.contains(n)) {
            s.broadcast(|path| {
                Message::error(None, ErrorCode::Notebook, format!("{path}: {note}"))
            });
        }
        s.told.clone_from(&w.notes);
        let write = if s.gone {
            s.doc.unsaved()
        } else {
            w.snapshot.bytes != s.disk
        };
        if !write && s.doc.unsaved() {
            // typed and undone: the file already holds it
            s.doc.saved(&w.snapshot);
            s.broadcast(|path| Message::Saved {
                path: path.to_string(),
                version: w.snapshot.version,
                endings: None,
            });
        }
        Ok(write.then_some(w))
    }

    /// A notebook's save refused (the text cannot be put back): the pages
    /// are told, once for each reason.
    fn refuse_save(&self, s: &mut State, why: String) {
        if s.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        eprintln!("panda: saving {} refused: {why}", self.key());
        s.broadcast(|path| {
            Message::error(
                None,
                ErrorCode::Notebook,
                format!("{path} was not saved: {why} Your text is kept, and saved at the next change that can be."),
            )
        });
        s.refused = Some(why);
    }

    fn record_save(&self, w: &Write, on_disk: &[u8]) {
        let key = self.key();
        self.shared.db(|h| {
            h.checkpoint_carried(
                &key,
                w.snapshot.version,
                &w.snapshot.bytes,
                w.text.as_deref(),
                Origin::Saved,
                on_disk,
            )
        });
    }

    /// After a save's write: the pages hear that it is saved, or that it
    /// failed; what putting a notebook's text back said, each once.
    fn saved(
        &self,
        s: &mut State,
        file: &Path,
        w: Write,
        written: io::Result<()>,
    ) -> io::Result<()> {
        let snapshot = w.snapshot;
        match written {
            Ok(()) => {
                s.doc.saved(&snapshot);
                s.gone = false;
                s.stamp = stamp(file);
                s.broadcast(|path| Message::Saved {
                    path: path.to_string(),
                    version: snapshot.version,
                    endings: snapshot.normalized,
                });
                s.disk = snapshot.bytes;
                // the notebook now on disk is the next save's carrier, and
                // a running cell is followed into it; unless the carrier
                // took a running cell's outputs while the file was written:
                // it stays (the cells' places are its own), and is saved next
                if let Some(nb) = w.notebook {
                    let same = match (&s.carrier, &w.base) {
                        (Some(c), Some(b)) => Arc::ptr_eq(c, b),
                        _ => true,
                    };
                    if same {
                        s.runs.follow_save(&w.from);
                        s.carrier = Some(Arc::new(nb));
                    } else {
                        self.save.notify_one();
                    }
                }
                s.refused = None;
                Ok(())
            }
            Err(e) => {
                Self::not_saved(s, file, &e);
                Err(e)
            }
        }
    }

    /// A save failed: the server's log and the pages say so (the pages keep
    /// the text; the saver tries again).
    fn not_saved(s: &State, file: &Path, e: &io::Error) {
        eprintln!("panda: saving {} failed: {e}", file.display());
        s.broadcast(|path| {
            Message::error(None, ErrorCode::Io, format!("{path} was not saved: {e}"))
        });
    }

    /// Writes the file atomically (rule 2), making its folder again if
    /// something removed it. A file that was `gone` is made again only
    /// where nothing is: on a file system that ignores case, its old name
    /// may now answer for the file another program renamed it to, which a
    /// replacing write would overwrite.
    ///
    /// A file opened alone: its folder is neither looked at nor made (it
    /// is not Panda's; with it gone, the save fails), and the file is
    /// written through Panda's own folder for saving.
    fn write(&self, file: &Path, bytes: &[u8], gone: bool) -> io::Result<()> {
        // (rule 7: confined again, just before)
        self.shared.library.still_inside(file)?;
        if self.shared.lone.is_none()
            && let Some(dir) = file.parent()
            && !dir.is_dir()
        {
            self.shared.library.make_folder(dir)?;
        }
        if !gone {
            return self.shared.replace(file, bytes, false);
        }
        self.shared.replace(file, bytes, true).map_err(name_taken)
    }

    /// The file holds `bytes`, which the core did not write (rule 6). The
    /// history records them. With no unsaved edits, the document follows
    /// them: an update from `disk`. With unsaved edits, the two are merged
    /// from what the file held before (the last save); lines changed on
    /// both sides keep the document's, and the file's text is kept whole in
    /// a second file. A file that is not UTF-8 any more is kept so too.
    fn outside(&self, s: &mut State, bytes: Vec<u8>) {
        let key = self.key();
        self.shared.db(|h| h.record(&key, &bytes, Origin::Disk));
        if s.carrier.is_some() {
            return self.outside_notebook(s, bytes);
        }
        let Ok((theirs, _)) = encoding::decode(&bytes) else {
            let _ = self.keep_beside(s, &bytes);
            s.disk = bytes;
            return;
        };
        let version = s.doc.version();
        let (target, conflict) = if s.doc.unsaved() {
            let base = encoding::decode(&s.disk)
                .map(|(t, _)| t)
                .unwrap_or_default();
            let m = merge::merge3(&base, &s.doc.text(), &theirs);
            (m.text, m.conflict)
        } else {
            (theirs.clone(), false)
        };
        if let Some(u) = s.doc.update_to(&target, "disk") {
            let _ = self.change(s, version, vec![u], None);
        }
        let _ = s.doc.adopt(&bytes);
        if target == theirs {
            // the file holds the document
            s.doc.mark_saved();
            let version = s.doc.version();
            self.shared
                .db(|h| h.checkpoint(&key, version, &bytes, Origin::Disk, &bytes));
            s.broadcast(|path| Message::Saved {
                path: path.to_string(),
                version,
                endings: None,
            });
        } else {
            let snapshot = s.doc.snapshot();
            self.shared.db(|h| {
                h.checkpoint(
                    &key,
                    snapshot.version,
                    &snapshot.bytes,
                    Origin::Merged,
                    &bytes,
                )
            });
        }
        if conflict {
            let _ = self.keep_beside(s, &bytes);
        }
        s.disk = bytes;
        self.wake();
    }

    /// A notebook's file changed by something else (Jupyter saved it, with
    /// new outputs or new sources): as [`Doc::outside`], with the texts
    /// made from the files. The new file is read; its text merged with the
    /// document's from the text of what the file held before (rule 6's
    /// merge, lines changed on both sides keeping the document's); the
    /// carrier replaced, so that the outputs shown are the new file's and
    /// the next save puts the text into it. On a conflict the file's bytes,
    /// whole, go beside the document (`name (conflict …).ipynb`: a notebook
    /// Jupyter wrote, with its outputs). A file that is no longer a
    /// notebook is kept beside it so too, and the document keeps its text
    /// and its carrier.
    fn outside_notebook(&self, s: &mut State, bytes: Vec<u8>) {
        let key = self.key();
        let Ok(new) = Notebook::read(bytes.clone()) else {
            let _ = self.keep_beside(s, &bytes);
            s.disk = bytes;
            return;
        };
        let theirs = new.text().to_string();
        let version = s.doc.version();
        let (target, conflict) = if s.doc.unsaved() {
            // what the file held, as a text (the carrier's when that is it)
            let base = match &s.carrier {
                Some(c) if c.bytes() == s.disk.as_slice() => c.text().to_string(),
                _ => Notebook::read(s.disk.clone())
                    .map(|nb| nb.text().to_string())
                    .unwrap_or_default(),
            };
            let m = merge::merge3(&base, &s.doc.text(), &theirs);
            (m.text, m.conflict)
        } else {
            (theirs.clone(), false)
        };
        if let Some(u) = s.doc.update_to(&target, "disk") {
            let _ = self.change(s, version, vec![u], None);
        }
        let new = Arc::new(new);
        if let Some(old) = s.carrier.clone() {
            s.runs.follow_file(&old, &new);
        }
        s.carrier = Some(new.clone());
        if target == theirs {
            // the file holds the document
            s.doc.mark_saved();
            let version = s.doc.version();
            self.shared.db(|h| {
                h.checkpoint_carried(
                    &key,
                    version,
                    &bytes,
                    Some(theirs.as_bytes()),
                    Origin::Disk,
                    &bytes,
                )
            });
            s.broadcast(|path| Message::Saved {
                path: path.to_string(),
                version,
                endings: None,
            });
        } else if let Ok(merged) = new.with_text(&target) {
            let version = s.doc.version();
            self.shared.db(|h| {
                h.checkpoint_carried(
                    &key,
                    version,
                    merged.notebook.bytes(),
                    Some(target.as_bytes()),
                    Origin::Merged,
                    &bytes,
                )
            });
        }
        if conflict {
            let _ = self.keep_beside(s, &bytes);
        }
        s.disk = bytes;
        // (shown again, its outputs too, even when the text is the same)
        s.rendered = None;
        self.wake();
    }

    /// Writes `bytes` to a new file beside the document and tells the
    /// followers (rule 6: what cannot be merged is never dropped). Returns
    /// where it went. For a file opened alone, the file goes into Panda's
    /// own folder for copies (the application's Drafts), named as it
    /// would be beside it, made where nothing is.
    fn keep_beside(&self, s: &State, bytes: &[u8]) -> Option<Kept> {
        self.keep_beside_as(s, bytes, None)
    }

    /// [`Doc::keep_beside`], the copy named with the extension `ext` (a
    /// notebook's text that could not be put into a notebook: `md`).
    fn keep_beside_as(&self, s: &State, bytes: &[u8], ext: Option<&str>) -> Option<Kept> {
        // (a read-only library takes no typing: nothing to keep, and
        // nothing is written in it)
        if self.shared.library.is_read_only() {
            return None;
        }
        // (the person's own file's copy goes to the library's root, never
        // into its folder)
        let here = self.file();
        let here = match self.shared.library.key(&here) {
            Some(key) if self.shared.library.is_own(&key) => self.shared.library.root().join(key),
            _ => here,
        };
        let file = match ext {
            Some(ext) => here.with_extension(ext),
            None => here,
        };
        let (copy, written, kept) = match &self.shared.lone {
            Some(l) => {
                let copy = conflict_path(&l.copies.join(file.file_name()?));
                let written = save::write_new(&copy, bytes);
                let kept = copy.file_name().map(|name| Kept {
                    copy: name.to_string_lossy().into_owned(),
                    folder: Some(l.copies_name.clone().unwrap_or_else(|| {
                        l.copies
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| l.copies.display().to_string())
                    })),
                });
                (copy, written, kept)
            }
            None => {
                let copy = conflict_path(&file);
                let written = self.shared.library.still_inside(&copy).and_then(|()| {
                    match self.shared.library.coordinated() {
                        None => save::write_atomic(&copy, bytes),
                        Some(c) => c.write(&copy, |at| c.put(at, bytes, false)),
                    }
                });
                let kept = self
                    .shared
                    .library
                    .key(&copy)
                    .map(|copy| Kept { copy, folder: None });
                (copy, written, kept)
            }
        };
        match (written, kept) {
            (Ok(()), Some(kept)) => {
                s.broadcast(|path| Message::Conflict {
                    path: path.to_string(),
                    copy: kept.copy.clone(),
                    folder: kept.folder.clone(),
                });
                Some(kept)
            }
            (written, _) => {
                eprintln!(
                    "panda: keeping a conflict of {} in {} failed: {written:?}",
                    self.key(),
                    copy.display()
                );
                s.broadcast(|path| {
                    Message::error(
                        None,
                        ErrorCode::Io,
                        format!(
                            "{path} changed on disk and the change could not be merged or kept \
                             beside it; it is in the file’s history"
                        ),
                    )
                });
                None
            }
        }
    }

    async fn saver(self: Arc<Self>) {
        loop {
            self.save.notified().await;
            {
                let s = lock(&self.state);
                if s.trashed || s.unloaded {
                    return;
                }
            }
            // A notebook waits longer for a pause (its every save is the
            // whole file in the history, and Jupyter may be reading it);
            // the journal keeps the typing meanwhile (rule 3).
            let debounce = match self.kind() {
                Kind::Notebook => self.shared.debounce * NOTEBOOK_PAUSE,
                _ => self.shared.debounce,
            };
            // wait for a pause in the changes, unless asked to flush
            let mut flushing = false;
            loop {
                if self.flush.swap(false, Ordering::SeqCst) {
                    flushing = true;
                    break;
                }
                if tokio::time::timeout(debounce, self.save.notified())
                    .await
                    .is_err()
                {
                    break;
                }
            }
            let doc = self.clone();
            let saved = tokio::task::spawn_blocking(move || doc.save_or_hold(flushing)).await;
            {
                // (let go of or removed meanwhile: the wake-up that said so
                // was taken by the pause above)
                let s = lock(&self.state);
                if s.trashed || s.unloaded {
                    return;
                }
            }
            if let (Ok(Ok(None)), Some(tell)) = (&saved, self.shared.on_save.get()) {
                tell(&self.file());
            }
            if let Ok(Ok(Some(wait))) = saved {
                // held (it would take outputs away): asked again after the
                // text has been quiet long enough
                let again = self.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(wait).await;
                    again.save.notify_one();
                });
            } else if !matches!(saved, Ok(Ok(None))) {
                // try again in a while, changes or not
                let again = self.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    again.save.notify_one();
                });
            }
        }
    }

    async fn renderer(self: Arc<Self>) {
        let extensions = self.shared.extensions;
        // a notebook's outputs as shown, made once for each carrier and
        // path (they do not change with typing)
        let mut made: Option<(Arc<Notebook>, String, Arc<Shown>)> = None;
        loop {
            self.render.notified().await;
            let (version, text, carrier) = {
                let mut s = lock(&self.state);
                if s.trashed || s.unloaded {
                    return;
                }
                if s.rendered.as_ref().map(|r| r.0) == Some(s.doc.version()) && !s.restyle {
                    continue;
                }
                // no page to show it to (a rename's change of a note's
                // links): `open` asks for it when a page comes
                if s.followers.is_empty() {
                    continue;
                }
                // a file of text has no styling and no preview: the page
                // shows its text alone (DESIGN, "Kinds, and files of text")
                if matches!(self.kind(), Kind::Text | Kind::Csv) {
                    continue;
                }
                s.restyle = false;
                (s.doc.version(), Arc::new(s.doc.text()), s.carrier.clone())
            };
            // (power mode: what the kernel does with each cell)
            let marks = lock(&self.state).runs.marks();
            // (a TaskPaper outline is styled and rendered by pandadown's
            // `taskpaper`: DESIGN, "TaskPaper"; a notebook cell by cell:
            // DESIGN, "Notebooks in the editor")
            let outline = self.kind() == Kind::TaskPaper;
            let path = self.key();
            // Changes that come meanwhile leave a wake-up behind, so the
            // loop renders again, from the newest text: versions between
            // are never rendered.
            //
            // The styling first: it is what the person typing looks at,
            // and takes less time than the preview.
            let read = text.clone();
            let was = made.take();
            let made_now = tokio::task::spawn_blocking(move || {
                let Some(nb) = carrier else {
                    let styling = match outline {
                        true => style::taskpaper(&read),
                        false => style::styling(&read, extensions),
                    };
                    return (styling, None, was);
                };
                let shown = match was {
                    Some((n, p, shown)) if Arc::ptr_eq(&n, &nb) && p == path => shown,
                    _ => Arc::new(Shown::of(&nb)),
                };
                let layout = nb.layout(&read);
                let cell = |n: usize| -> Option<CellShown> {
                    let mut c = shown.cell(n);
                    if let Some((_, run)) = marks.iter().find(|(m, _)| *m == n) {
                        let c = c.get_or_insert(CellShown {
                            n,
                            count: None,
                            outputs: Vec::new(),
                            run: None,
                        });
                        c.run = Some(*run);
                    }
                    c
                };
                let styling = style::notebook(&read, &layout, &cell, extensions);
                (styling, Some(layout), Some((nb, path, shown)))
            })
            .await;
            let (mut styling, layout, now) = match made_now {
                Ok(m) => m,
                // the runtime is ending
                Err(e) if e.is_cancelled() => return,
                Err(_) => {
                    eprintln!("panda: styling {} failed", self.file().display());
                    continue;
                }
            };
            made = now;
            // (where the blocks inside blocks begin: for the preview's map)
            let anchors = std::mem::take(&mut styling.anchors);
            let shown = made.as_ref().map(|(_, _, shown)| shown.clone());
            // (too large to send: neither styling nor preview)
            let size = json_len(&all_tokens(&self.key(), version, &styling));
            if size > STYLED_MAX {
                let mut s = lock(&self.state);
                s.styled = None;
                s.rendered = None;
                self.unshown(&mut s, Some(Unshown::styling(&self.key(), size)));
                continue;
            }
            {
                let mut s = lock(&self.state);
                if s.unshown.as_ref().is_some_and(|u| u.styling) {
                    // (small enough again: sent whole, the preview below)
                    self.unshown(&mut s, None);
                }
                // A notebook's outputs the followers were not sent, before
                // the cells that name them: each once.
                if let Some(shown) = &shown {
                    let new: Vec<&str> = hashes(&styling.cells)
                        .filter(|h| !s.sent.contains(*h))
                        .collect();
                    if !new.is_empty() {
                        let outputs = shown.for_page(new.into_iter());
                        s.sent.extend(outputs.iter().map(|o| o.hash.clone()));
                        s.broadcast(|path| Message::Outputs {
                            path: path.to_string(),
                            outputs: outputs.clone(),
                        });
                    }
                }
                // As the preview below: every follower was sent the last
                // tokens, so what changed since is enough.
                let patch = s.styled.as_ref().and_then(|(base, old)| {
                    style::patch(&old.tokens, &styling.tokens).map(|p| {
                        // (the languages and cells only when they changed)
                        let languages =
                            (old.languages != styling.languages).then(|| styling.languages.clone());
                        let cells = (old.cells != styling.cells).then(|| styling.cells.clone());
                        // (the headings only when they changed, and then
                        // only those between the ones kept: a key in a
                        // heading of a long note sends that one)
                        let headings = headings_patch(&old.headings, &styling.headings);
                        (*base, p, languages, cells, headings)
                    })
                });
                s.broadcast(|path| match &patch {
                    Some((base, p, languages, cells, headings)) => Message::Styled {
                        path: path.to_string(),
                        version,
                        tokens: p.tokens.clone(),
                        base: Some(*base),
                        keep: Some(p.keep),
                        languages: languages.clone(),
                        cells: cells.clone(),
                        headings: headings.as_ref().map(|h| h.1.clone()),
                        headings_keep: headings.as_ref().map(|h| h.0),
                    },
                    None => all_tokens(path, version, &styling),
                });
                s.styled = Some((version, styling));
                s.shown = shown.clone();
            }
            let path = self.key();
            let (this, shared, file) = (self.clone(), self.shared.clone(), self.file());
            let r = match tokio::task::spawn_blocking(move || {
                let r = match (layout, shown) {
                    (Some(layout), Some(shown)) => {
                        let mut budget = shown::PREVIEW_BUDGET;
                        render::render_notebook(
                            &text,
                            &layout,
                            &mut |n| {
                                let html = shown.preview(n, &path, extensions)?;
                                if html.len() > budget {
                                    budget = 0;
                                    return Some(shown::NOT_SHOWN.to_string());
                                }
                                budget -= html.len();
                                Some(html.to_string())
                            },
                            extensions,
                        )
                    }
                    _ if outline => render::render_taskpaper(&text),
                    _ => {
                        let site = Numbers::of(&shared.library, &file, extensions);
                        let plugins = shared.plugins_for(&file);
                        let files = &mut *lock(&this.includes);
                        if !files.as_ref().is_some_and(|f| f.is_of(&file)) {
                            *files = Includes::new(&shared.library, &file, extensions)
                                .inspect_err(|e| eprintln!("panda: no includes: {e}"))
                                .ok();
                        }
                        let files = files.as_mut().map(|f| (&shared.library, f));
                        render::render_note(&text, extensions, site.as_ref(), &plugins, files)
                    }
                };
                render::with_inner(r, &anchors)
            })
            .await
            {
                Ok(r) => r,
                // the runtime is ending
                Err(e) if e.is_cancelled() => return,
                Err(_) => {
                    eprintln!("panda: rendering {} failed", self.file().display());
                    continue;
                }
            };
            let size = json_len(&whole(&self.key(), version, &r));
            let mut s = lock(&self.state);
            if size > RENDERED_MAX {
                s.rendered = None;
                self.unshown(&mut s, Some(Unshown::preview(&self.key(), size)));
                continue;
            }
            if s.unshown.is_some() {
                self.unshown(&mut s, None);
            }
            // Every follower was sent the last rendering (on opening the
            // document, or when it was made), so what changed since is
            // enough: typing changes a block or two of a long document.
            let mut patch = s
                .rendered
                .as_ref()
                .and_then(|(base, old)| render::patch(old, &r).map(|p| (*base, p)));
            // (its filters' metadata only when it changed)
            let was = s.rendered.as_ref().and_then(|(_, old)| filter_by(old));
            let meta = filter_by(&r).filter(|now| Some(now) != was.as_ref());
            // (a paste of a book: the page asks for the trees instead)
            let trees = (patch.as_mut())
                .map(|(_, p)| std::mem::take(&mut p.trees))
                .filter(|t| t.iter().map(String::len).sum::<usize>() <= TREES_MAX)
                .unwrap_or_default();
            s.broadcast(|path| match &patch {
                Some((base, p)) => Message::Rendered {
                    path: path.to_string(),
                    version,
                    html: p.html.clone(),
                    blocks: p.blocks.clone(),
                    inner: p.inner.clone(),
                    base: Some(*base),
                    keep: Some(p.keep),
                    gap: Some(p.gap),
                    filter: meta.clone(),
                    trees: trees.clone(),
                },
                None => whole(path, version, &r),
            });
            s.rendered = Some((version, r));
        }
    }

    /// What is not sent of the document now (`None`: everything), told to
    /// its pages when it changes.
    fn unshown(&self, s: &mut State, now: Option<Unshown>) {
        if s.unshown == now {
            return;
        }
        let told = now.clone().unwrap_or(Unshown {
            styling: false,
            preview: false,
            message: String::new(),
        });
        s.unshown = now;
        let version = s.doc.version();
        s.broadcast(|path| told.event(path, version));
    }

    /// The bytes of an output's image (`GET /output/`): only when the
    /// document is a notebook, its cell `cell`'s output `output` is there
    /// with that hash, and has an image of the type `mime` (one of the
    /// image types); decoded from the carrier, never from the disk.
    pub fn output_image(
        &self,
        cell: usize,
        output: usize,
        mime: &str,
        hash: &str,
    ) -> Option<Vec<u8>> {
        let carrier = lock(&self.state).carrier.clone()?;
        let outputs = carrier.outputs(cell)?;
        if outputs.outputs.get(output)?.hash != hash {
            return None;
        }
        carrier.image(cell, output, mime)
    }
}

/// What putting a running cell's outputs into the carrier did.
#[derive(Debug, PartialEq, Eq)]
pub enum Put {
    Done,
    /// The cell is gone (removed while it ran): its outputs go nowhere.
    Gone,
    /// The notebook would be larger than it may be opened at.
    TooLarge,
    Failed(String),
}

/// Power mode (DESIGN, "Power mode: a Jupyter server"): what the kernel's
/// session asks of the document. Every run writes into the carrier's cell
/// its job is at, followed through every change of the carrier.
impl Doc {
    /// The kernel the notebook names (`kernelspec.name`), if any.
    pub fn kernel_wanted(&self) -> Option<String> {
        use panda_core::notebook::Value;
        let carrier = lock(&self.state).carrier.clone()?;
        let spec = carrier
            .metadata()
            .iter()
            .find(|(k, _)| k == "kernelspec")
            .map(|(_, v)| v)?;
        let Value::Map(spec) = spec else { return None };
        match spec.iter().find(|(k, _)| k == "name").map(|(_, v)| v) {
            Some(Value::Str(n)) if !n.is_empty() => Some(n.clone()),
            _ => None,
        }
    }

    /// A connection begins: refused for a document that is not a
    /// notebook, or one connected (or connecting) already.
    pub fn link_begin(&self) -> Result<(), Refusal> {
        if self.kind() != Kind::Notebook {
            return Err((ErrorCode::Kernel, "Only a notebook runs code.".into()));
        }
        let mut s = lock(&self.state);
        if s.trashed {
            return Err((ErrorCode::NotFound, "the notebook was removed".into()));
        }
        if s.link.is_some() {
            return Err((
                ErrorCode::Kernel,
                "This notebook is connected to a kernel already: disconnect it first.".into(),
            ));
        }
        s.link = Some(Link::Connecting);
        Ok(())
    }

    /// Whether this document's library is trusted on this device (the
    /// one place power mode asks: off the async threads).
    pub fn check_trust(&self) -> Result<(), Refusal> {
        self.shared.check_trust()
    }

    /// Follows whether the library is trusted (a kernel's session ends
    /// when it is not).
    pub fn trust_watch(&self) -> tokio::sync::watch::Receiver<bool> {
        self.shared.trust.watch()
    }

    /// The link made (or, `None`, given up).
    pub fn link_set(&self, link: Option<Link>) {
        lock(&self.state).link = link;
    }

    /// The connected session's commands, if a kernel is connected.
    #[cfg(feature = "jupyter")]
    pub fn session(&self) -> Option<crate::kernel::session::Handle> {
        match &lock(&self.state).link {
            Some(Link::Connected(h)) => Some(h.clone()),
            _ => None,
        }
    }

    /// The document is closed (removed): the kernel is let go of (it keeps
    /// running on its server), and nothing more is told.
    fn let_go(&self, s: &mut State) {
        #[cfg(feature = "jupyter")]
        if let Some(Link::Connected(h)) = &s.link {
            h.let_go();
        }
        s.link = None;
        s.runs.clear();
        s.kernel = None;
    }

    /// Tells every follower of the kernel's state (kept for a page that
    /// opens the notebook later, unless it is `disconnected`), and, once,
    /// `message`.
    pub fn tell_kernel(&self, info: KernelInfo, message: Option<String>) {
        let mut s = lock(&self.state);
        if s.trashed {
            return;
        }
        s.kernel = (info.state != KernelState::Disconnected).then(|| info.clone());
        s.broadcast(|path| Message::Kernel {
            path: path.to_string(),
            kernel: info.clone(),
            message: message.clone(),
        });
    }

    /// `kernel-run` (off the async threads): the notebook saved first,
    /// then the code cell holding `at` (UTF-16, in the text at `version`),
    /// the code cells `from` there, or every code cell, queued at their places in the carrier, each
    /// with its source at that version. A cell running or queued already is
    /// not queued again.
    pub fn queue_cells(
        &self,
        version: u64,
        at: Option<u32>,
        all: bool,
        from: Option<RunFrom>,
    ) -> Result<Vec<(Job, String)>, Refusal> {
        let bad_version = |v: u64| {
            (
                ErrorCode::BadVersion,
                format!("the document is at version {v}"),
            )
        };
        let _io = lock(&self.io);
        {
            let s = lock(&self.state);
            if s.doc.version() != version {
                return Err(bad_version(s.doc.version()));
            }
        }
        self.sync_locked(true).map_err(|e| {
            (
                ErrorCode::Io,
                format!("The notebook could not be saved first ({e}), so nothing was run."),
            )
        })?;
        let mut s = lock(&self.state);
        if s.doc.version() != version {
            return Err(bad_version(s.doc.version()));
        }
        if s.doc.unsaved() {
            return Err((
                ErrorCode::Notebook,
                "The notebook could not be saved first, so nothing was run.".into(),
            ));
        }
        let carrier = s
            .carrier
            .clone()
            .ok_or((ErrorCode::Kernel, "Only a notebook runs code.".to_string()))?;
        let text = s.doc.text();
        let layout = carrier.layout(&text);
        let code = panda_core::notebook::CellType::Code;
        let cells: Vec<usize> = if all {
            layout
                .cells
                .iter()
                .filter(|c| c.kind == code)
                .filter_map(|c| c.notebook_cell)
                .collect()
        } else {
            let at = table::byte_of(&text, at.unwrap_or(0))
                .ok_or((ErrorCode::BadRequest, "`at` is not in the text".to_string()))?;
            if let Some(from) = from {
                // (the first cell that does not end before the cursor)
                let here = layout.cells.partition_point(|c| c.range.end < at);
                let inside = layout.cells.get(here).is_some_and(|c| c.range.start <= at);
                let range = match from {
                    RunFrom::Above => 0..here,
                    RunFrom::Below => {
                        (here + usize::from(inside)).min(layout.cells.len())..layout.cells.len()
                    }
                    RunFrom::Here => here..layout.cells.len(),
                };
                layout.cells[range]
                    .iter()
                    .filter(|c| c.kind == code)
                    .filter_map(|c| c.notebook_cell)
                    .collect()
            } else {
                let cell = layout
                    .cells
                    .iter()
                    .find(|c| c.range.start <= at && at <= c.range.end && c.kind == code)
                    .and_then(|c| c.notebook_cell)
                    .ok_or((
                        ErrorCode::Kernel,
                        "Not a code cell: only code cells run.".to_string(),
                    ))?;
                vec![cell]
            }
        };
        let mut jobs = Vec::new();
        for cell in cells {
            if s.runs.has(cell) {
                continue;
            }
            let Some((_, source)) = carrier.cell(cell) else {
                continue;
            };
            let job = runs::new_job();
            s.runs.queue(job, cell);
            jobs.push((job, source.to_string()));
        }
        if !jobs.is_empty() {
            s.restyle = true;
            self.wake();
        }
        Ok(jobs)
    }

    /// `job` begins: its cell's outputs and count are cleared (as
    /// Jupyter's front ends do). `false` when its cell is gone.
    pub fn run_started(&self, job: Job) -> bool {
        let started = {
            let mut s = lock(&self.state);
            s.restyle = true;
            s.runs.start(job).is_some()
        };
        self.wake();
        started && self.put_outputs(job, "[]", None) != Put::Gone
    }

    /// Puts a running cell's outputs (nbformat's JSON list) and count into
    /// the carrier, at its cell's place now (call it off the async
    /// threads: the notebook is read again). Shown at once; saved by the
    /// save, when asked ([`Doc::ask_save`]).
    pub fn put_outputs(&self, job: Job, outputs: &str, count: Option<i64>) -> Put {
        loop {
            let (carrier, cell) = {
                let s = lock(&self.state);
                match (s.carrier.clone(), s.runs.cell_of(job)) {
                    (Some(c), Some(cell)) => (c, cell),
                    _ => return Put::Gone,
                }
            };
            // (made without the lock: typing goes on meanwhile)
            let new = match carrier.with_outputs(cell, outputs, count) {
                Ok(n) => n,
                Err(e) => return Put::Failed(e.to_string()),
            };
            if new.bytes().len() as u64 > library::NOTEBOOK_MAX {
                return Put::TooLarge;
            }
            let mut s = lock(&self.state);
            if !matches!(&s.carrier, Some(c) if Arc::ptr_eq(c, &carrier)) {
                // a save or a change from outside came between: again,
                // at the cell's place in the new carrier
                continue;
            }
            s.carrier = Some(Arc::new(new));
            s.restyle = true;
            self.wake();
            return Put::Done;
        }
    }

    /// `job` ended (or was given up): its cell is no longer marked, and
    /// the notebook is saved.
    pub fn run_ended(&self, job: Job) {
        lock(&self.state).runs.end(job);
        self.restyle();
        self.save.notify_one();
    }

    /// Forgets the jobs queued (`all`: the running one too); how many.
    pub fn clear_runs(&self, all: bool) -> usize {
        let n = {
            let mut s = lock(&self.state);
            let (running, queued) = s.runs.counts();
            if all {
                s.runs.clear();
                (running + queued) as usize
            } else {
                s.runs.clear_queued()
            }
        };
        self.restyle();
        n
    }

    /// How many cells run and wait.
    pub fn run_counts(&self) -> (u32, u32) {
        lock(&self.state).runs.counts()
    }

    fn restyle(&self) {
        lock(&self.state).restyle = true;
        self.wake();
    }

    /// Asks the saver for a save (outputs put into the carrier).
    pub fn ask_save(&self) {
        self.save.notify_one();
    }
}

/// All of a styling's tokens as their event.
fn all_tokens(path: &str, version: u64, styling: &style::Styling) -> Message {
    Message::Styled {
        path: path.to_string(),
        version,
        tokens: styling.tokens.clone(),
        base: None,
        keep: None,
        languages: (!styling.languages.is_empty()).then(|| styling.languages.clone()),
        cells: (!styling.cells.is_empty()).then(|| styling.cells.clone()),
        headings: (!styling.headings.is_empty()).then(|| styling.headings.clone()),
        headings_keep: None,
    }
}

/// What turns the headings' words `old` into `new`: how many are kept at
/// the start and at the end, and those between; None when they are the
/// same.
fn headings_patch(old: &[String], new: &[String]) -> Option<([u32; 2], Vec<String>)> {
    if old == new {
        return None;
    }
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let n = |x: usize| u32::try_from(x).unwrap_or(u32::MAX);
    Some(([n(head), n(tail)], new[head..new.len() - tail].to_vec()))
}

/// The outputs a notebook's cells name, in order.
fn hashes(cells: &[Option<panda_core::protocol::CellShown>]) -> impl Iterator<Item = &str> {
    cells
        .iter()
        .flatten()
        .flat_map(|c| c.outputs.iter().map(String::as_str))
}

/// A table's refusal as the protocol's: `table-too-large` for its size.
fn refused(r: table::Refused) -> Refusal {
    match r.1 {
        true => (ErrorCode::TableTooLarge, r.0),
        false => (ErrorCode::Table, r.0),
    }
}

/// A whole rendering as its event.
fn whole(path: &str, version: u64, r: &render::Rendered) -> Message {
    Message::Rendered {
        path: path.to_string(),
        version,
        html: r.html.clone(),
        blocks: r.blocks.clone(),
        inner: r.inner.clone(),
        base: None,
        keep: None,
        gap: None,
        filter: filter_by(r),
        trees: Vec::new(),
    }
}

/// The filters of a rendering, as its event names them.
fn filter_by(r: &render::Rendered) -> Option<FilterBy> {
    r.filtered.as_ref().map(|f| FilterBy {
        run: f.run.clone(),
        meta: f.meta.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_names_are_free() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a b.md");
        let first = conflict_path(&file);
        let name = first.file_name().unwrap().to_str().unwrap().to_string();
        assert!(
            name.starts_with("a b (conflict ") && name.ends_with(").md"),
            "{name}"
        );
        fs::write(&first, "x").unwrap();
        let second = conflict_path(&file);
        assert_ne!(first, second);
    }

    #[test]
    fn the_outbox_has_a_bound() {
        let (outbox, mut rx) = Outbox::new();
        let big = Message::Notice {
            message: "x".repeat(1 << 20),
        };
        for _ in 0..(OUTBOX_LIMIT >> 20) - 1 {
            outbox.send(&big);
        }
        let first = rx.try_recv().unwrap();
        outbox.sent(&first);
        // room again for one
        outbox.send(&big);
        let overflowed = outbox.overflow.clone();
        let fired = tokio_test_now(async move { overflowed.notified().await });
        assert!(!fired);
        outbox.send(&big);
        outbox.send(&big);
        let overflowed = outbox.overflow.clone();
        assert!(tokio_test_now(async move { overflowed.notified().await }));
    }

    /// Whether `f` completes at once.
    fn tokio_test_now(f: impl std::future::Future<Output = ()>) -> bool {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        rt.block_on(async {
            tokio::time::timeout(Duration::from_millis(20), f)
                .await
                .is_ok()
        })
    }
}
