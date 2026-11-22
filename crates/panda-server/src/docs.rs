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
//! the core did not write is followed or merged (`outside`). The locks are
//! taken in one order: a document's `io`, then its `state`, then the
//! database.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use panda_core::history::{self, History, Origin};
use panda_core::protocol::{Answer, ErrorCode, FileEntry, Message, Update, VersionInfo};
use panda_core::render::{self, Extensions};
use panda_core::{Document, Vault, encoding, merge, save};
use tokio::sync::{Notify, mpsc};

/// How many updates a document keeps for `pull`, in memory and in the
/// journal: between this and twice this, and always every one since the
/// last save. A page further behind starts over (DESIGN, protocol 0).
pub const KEEP: usize = 1000;

/// The most a connection may have waiting to be sent, in bytes. A page that
/// reads more slowly than its documents change is disconnected rather than
/// holding the server's memory; it reconnects and catches up with `pull`.
pub const OUTBOX_LIMIT: usize = 32 << 20;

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

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic while the lock was held cannot leave a document half
    // changed (changes are applied to a copy, then swapped in), so the
    // state is still good.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the documents share: the vault, its format, the history database,
/// and every connection (for the events about the vault).
pub struct Shared {
    pub vault: Vault,
    pub extensions: Extensions,
    debounce: Duration,
    db: Mutex<History>,
    /// Whether the database failed during this run (and was replaced by
    /// one in memory).
    failed: AtomicBool,
    conns: Mutex<HashMap<ConnId, Outbox>>,
}

impl Shared {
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
}

pub struct Docs {
    shared: Arc<Shared>,
    /// By canonical path: two names for one file (a symbolic link inside
    /// the vault) are one document.
    open: Mutex<HashMap<PathBuf, Arc<Doc>>>,
    /// One document loaded at a time: loading replays a journal and may
    /// write (a save left half done, a conflict's second file).
    loading: Mutex<()>,
}

pub struct Doc {
    shared: Arc<Shared>,
    file: PathBuf,
    /// The history's name for the file: its path in the vault, symbolic
    /// links followed.
    key: String,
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
    rendered: Option<(u64, String)>,
    /// What the file holds, as far as the core knows: read when loaded,
    /// written by each save, read again after a change from outside.
    disk: Vec<u8>,
    stamp: Stamp,
    /// The file was removed by something else; the next edit writes it.
    gone: bool,
}

struct Follower {
    /// The name this connection opened the document by; its messages use it.
    path: String,
    tx: Outbox,
}

impl State {
    fn broadcast(&self, make: impl Fn(&str) -> Message) {
        for f in self.followers.values() {
            f.tx.send(&make(&f.path));
        }
    }
}

impl Docs {
    pub fn new(vault: Vault, extensions: Extensions, history: History, debounce: Duration) -> Docs {
        Docs {
            shared: Arc::new(Shared {
                vault,
                extensions,
                debounce,
                db: Mutex::new(history),
                failed: AtomicBool::new(false),
                conns: Mutex::new(HashMap::new()),
            }),
            open: Mutex::new(HashMap::new()),
            loading: Mutex::new(()),
        }
    }

    pub fn vault(&self) -> &Vault {
        &self.shared.vault
    }

    pub fn shared(&self) -> &Shared {
        &self.shared
    }

    /// A connection that said hello: it hears the events about the vault.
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
        let file = self
            .vault()
            .resolve_markdown(path)
            .map_err(|e| (e.code(), e.to_string()))?;
        let existing = lock(&self.open).get(&file).cloned();
        let doc = match existing {
            Some(doc) => {
                // the fallback where watching does not work
                doc.check_if_touched();
                doc
            }
            None => {
                let _one = lock(&self.loading);
                let loaded = lock(&self.open).get(&file).cloned();
                match loaded {
                    Some(doc) => doc,
                    None => {
                        let doc = Doc::load(self.shared.clone(), file.clone())?;
                        lock(&self.open).insert(file, doc.clone());
                        doc
                    }
                }
            }
        };
        {
            let mut s = lock(&doc.state);
            let answer = Answer::Open {
                path: path.to_string(),
                version: s.doc.version(),
                text: s.doc.text(),
            };
            tx.send(&Message::ok(id, answer));
            if let Some((version, html)) = &s.rendered {
                tx.send(&Message::Rendered {
                    path: path.to_string(),
                    version: *version,
                    html: html.clone(),
                });
            }
            if s.gone {
                tx.send(&Message::Removed {
                    path: path.to_string(),
                });
            }
            if s.rendered.as_ref().map(|r| r.0) != Some(s.doc.version()) {
                doc.render.notify_one();
            }
            s.followers.insert(
                conn,
                Follower {
                    path: path.to_string(),
                    tx: tx.clone(),
                },
            );
        }
        Ok(doc)
    }

    /// `versions`: a file's versions in the history.
    pub fn versions(&self, path: &str) -> Result<Vec<VersionInfo>, Refusal> {
        let key = self.key(path)?;
        self.shared
            .db(|h| h.versions(&key))
            .ok_or((ErrorCode::Io, "the history database failed".to_string()))
    }

    /// `fetch`: one version's text.
    pub fn fetch(&self, path: &str, n: i64) -> Result<String, Refusal> {
        let key = self.key(path)?;
        let bytes = self
            .shared
            .db(|h| h.fetch(&key, n))
            .ok_or((ErrorCode::Io, "the history database failed".to_string()))?
            .ok_or((ErrorCode::NotFound, format!("{path} has no version {n}")))?;
        String::from_utf8(bytes).map_err(|_| {
            (
                ErrorCode::NotUtf8,
                "that version is not UTF-8 (a change from outside)".to_string(),
            )
        })
    }

    /// The history's name for a file of the vault given by a client, which
    /// may have been removed since (rule 7 still: its folder must be the
    /// vault's, and its name one plain name).
    fn key(&self, path: &str) -> Result<String, Refusal> {
        let refuse = |e: panda_core::PathError| (e.code(), e.to_string());
        let file = match self.vault().resolve(path) {
            Ok(file) => file,
            Err(panda_core::PathError::NotFound) => {
                let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
                if name.is_empty() || name == "." || name == ".." || name.contains(['\\', '\0']) {
                    return Err(refuse(panda_core::PathError::Outside));
                }
                let root = self.vault().root();
                let dir = if dir.is_empty() {
                    root.to_path_buf()
                } else {
                    panda_core::vault::confine(root, dir).map_err(refuse)?
                };
                dir.join(name)
            }
            Err(e) => return Err(refuse(e)),
        };
        self.vault().key(&file).ok_or((
            ErrorCode::OutsideVault,
            "not a file of the vault".to_string(),
        ))
    }

    /// The watcher saw these paths change (made, written, removed,
    /// renamed): the open documents under them check their files, and the
    /// pages hear what is there now. Call it off the async threads.
    pub fn changed(&self, paths: &[PathBuf]) {
        let root = self.vault().root().to_path_buf();
        let mut present: Vec<FileEntry> = Vec::new();
        let mut gone: Vec<String> = Vec::new();
        let docs: Vec<Arc<Doc>> = lock(&self.open).values().cloned().collect();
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
                present.extend(self.vault().list().unwrap_or_default());
                continue;
            }
            // hidden: `.git`, `.panda`, the temporary files of saves
            if parts.iter().any(|p| p.starts_with('.')) {
                continue;
            }
            for doc in docs.iter().filter(|d| d.file.starts_with(path)) {
                let _ = doc.sync(false);
            }
            let rel = parts.join("/");
            if path.exists() {
                present.extend(self.vault().list_under(&rel));
            } else {
                gone.push(rel);
            }
        }
        if !present.is_empty() || !gone.is_empty() {
            present.sort_by(|a, b| a.path.cmp(&b.path));
            present.dedup_by(|a, b| a.path == b.path);
            gone.sort();
            gone.dedup();
            self.shared.tell_all(&Message::Files { present, gone });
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

/// `YYYY-MM-DD HH-MM-SS` in UTC, for the name of a conflict's file.
fn utc(secs: u64) -> String {
    // Howard Hinnant's days-to-civil
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}-{:02}-{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// A free name beside `file` for the text a merge could not take:
/// `name (conflict 2026-11-22 13-05-07).md`.
fn conflict_path(file: &Path) -> PathBuf {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, "md"));
    let when = utc(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs()));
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

impl Doc {
    /// Loads a document: its journal replayed if it has one (rule 3),
    /// otherwise its file, which the history then records as opened. The
    /// file is then compared with what the journal says it holds (rule 6).
    fn load(shared: Arc<Shared>, file: PathBuf) -> Result<Arc<Doc>, Refusal> {
        let io_error = |e: io::Error| (ErrorCode::Io, e.to_string());
        let not_utf8 = || {
            (
                ErrorCode::NotUtf8,
                "the file is not UTF-8: it is not opened for editing".to_string(),
            )
        };
        let key = shared.vault.key(&file).ok_or((
            ErrorCode::OutsideVault,
            "not a file of the vault".to_string(),
        ))?;
        let bytes = fs::read(&file).map_err(io_error)?;
        let journal = shared.db(|h| h.journal(&key)).flatten();
        let mut resumed = None;
        // a version never used before, if the journal cannot be replayed
        let mut fresh_at = 0;
        if let Some(j) = journal {
            fresh_at = j.first + j.updates.len() as u64 + 1;
            let (base_bytes, previous) = (j.bytes.clone(), j.previous);
            match Document::resume(&j.bytes, j.base, j.first, j.updates) {
                Ok(d) => {
                    let mut disk = base_bytes;
                    if bytes != disk && history::hash(&bytes) == previous {
                        // the save of the base was recorded, but the
                        // process stopped before the file was replaced:
                        // finish it
                        if let Err(e) = save::write_atomic(&file, &disk) {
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
        let (doc, disk) = match resumed {
            Some(r) => r,
            None => {
                let d = Document::at(&bytes, fresh_at).map_err(|_| not_utf8())?;
                shared.db(|h| h.checkpoint(&key, fresh_at, &bytes, Origin::Opened, &bytes));
                (d, bytes)
            }
        };
        let unsaved = doc.unsaved();
        let doc = Arc::new(Doc {
            shared,
            key,
            state: Mutex::new(State {
                doc,
                followers: HashMap::new(),
                rendered: None,
                disk,
                stamp: None,
                gone: false,
            }),
            file,
            save: Notify::new(),
            flush: AtomicBool::new(false),
            io: Mutex::new(()),
            render: Notify::new(),
        });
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
        self.shared.db(|h| h.append(&self.key, version, &updates));
        s.doc.apply(text, updates.clone());
        if let Some((tx, id)) = answer {
            tx.send(&Message::ok(id, Answer::Push { accepted: true }));
        }
        s.broadcast(|path| Message::Updates {
            path: path.to_string(),
            version,
            updates: updates.clone(),
        });
        if let Some(first) = s.doc.trim(KEEP) {
            self.shared.db(|h| h.trim(&self.key, first));
        }
        self.save.notify_one();
        self.render.notify_one();
        Ok(true)
    }

    /// `push` (call it off the async threads: it waits for the disk).
    pub fn push(&self, id: u64, version: u64, updates: Vec<Update>, tx: &Outbox) {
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
        let bytes = self
            .shared
            .db(|h| h.fetch(&self.key, n))
            .ok_or((ErrorCode::Io, "the history database failed".to_string()))?
            .ok_or((ErrorCode::NotFound, format!("no version {n} of this file")))?;
        let (text, _) = encoding::decode(&bytes).map_err(|_| {
            (
                ErrorCode::NotUtf8,
                "that version is not UTF-8 (a change from outside)".to_string(),
            )
        })?;
        let _io = lock(&self.io);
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
                &self.key,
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

    /// `merge` (off the async threads): a page's `text`, made from `base`,
    /// merged into the document; what cannot be merged is kept whole in a
    /// second file. Returns whether it merged with no conflict, and that
    /// file's path in the vault.
    pub fn merge(&self, base: &str, text: &str) -> Result<(bool, Option<String>), Refusal> {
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
            let snapshot = s.doc.snapshot();
            let on_disk = s.disk.clone();
            self.shared.db(|h| {
                h.checkpoint(
                    &self.key,
                    snapshot.version,
                    &snapshot.bytes,
                    Origin::Merged,
                    &on_disk,
                )
            });
        }
        if !m.conflict {
            return Ok((true, None));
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
        s.followers.remove(&conn);
        if s.followers.is_empty() && s.doc.unsaved() {
            self.flush.store(true, Ordering::SeqCst);
            self.save.notify_one();
        }
    }

    /// When the file's size or time is not what the core last saw, checks
    /// it (the fallback where watching does not work).
    fn check_if_touched(&self) {
        let known = lock(&self.state).stamp;
        if stamp(&self.file) != known {
            let _ = self.sync(false);
        }
    }

    /// Reads the file and reacts to a change from outside; with `save`,
    /// then writes the document if the file does not hold it. Call it off
    /// the async threads.
    pub fn sync(&self, save: bool) -> io::Result<()> {
        let _io = lock(&self.io);
        self.sync_locked(save)
    }

    fn sync_locked(&self, save: bool) -> io::Result<()> {
        let read = fs::read(&self.file);
        let mut s = lock(&self.state);
        match read {
            Ok(bytes) if bytes != s.disk => self.outside(&mut s, bytes),
            Ok(_) => s.gone = false,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if !s.gone {
                    s.gone = true;
                    s.broadcast(|path| Message::Removed {
                        path: path.to_string(),
                    });
                }
            }
            // (a save below reports it)
            Err(_) => {}
        }
        s.stamp = stamp(&self.file);
        if !save {
            return Ok(());
        }
        let snapshot = s.doc.snapshot();
        // Written when the file does not hold the document; a removed
        // file only after an edit (it is not brought back by itself).
        let write = if s.gone {
            s.doc.unsaved()
        } else {
            snapshot.bytes != s.disk
        };
        if !write {
            if s.doc.unsaved() {
                // typed and undone: the file already holds it
                s.doc.saved(&snapshot);
                s.broadcast(|path| Message::Saved {
                    path: path.to_string(),
                    version: snapshot.version,
                    endings: None,
                });
            }
            return Ok(());
        }
        let on_disk = s.disk.clone();
        drop(s);
        // recorded before the file is written: after a crash between the
        // two, the journal knows the file holds this or what it held
        self.shared.db(|h| {
            h.checkpoint(
                &self.key,
                snapshot.version,
                &snapshot.bytes,
                Origin::Saved,
                &on_disk,
            )
        });
        let written = self.write(&snapshot.bytes);
        let mut s = lock(&self.state);
        match written {
            Ok(()) => {
                s.doc.saved(&snapshot);
                s.gone = false;
                s.stamp = stamp(&self.file);
                s.broadcast(|path| Message::Saved {
                    path: path.to_string(),
                    version: snapshot.version,
                    endings: snapshot.normalized,
                });
                s.disk = snapshot.bytes;
                Ok(())
            }
            Err(e) => {
                eprintln!("panda: saving {} failed: {e}", self.file.display());
                s.broadcast(|path| {
                    Message::error(None, ErrorCode::Io, format!("{path} was not saved: {e}"))
                });
                Err(e)
            }
        }
    }

    /// Writes the file atomically (rule 2), making its folder again if
    /// something removed it.
    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        if let Some(dir) = self.file.parent()
            && !dir.is_dir()
        {
            self.shared.vault.make_folder(dir)?;
        }
        save::write_atomic(&self.file, bytes)
    }

    /// The file holds `bytes`, which the core did not write (rule 6). The
    /// history records them. With no unsaved edits, the document follows
    /// them: an update from `disk`. With unsaved edits, the two are merged
    /// from what the file held before (the last save); lines changed on
    /// both sides keep the document's, and the file's text is kept whole in
    /// a second file. A file that is not UTF-8 any more is kept so too.
    fn outside(&self, s: &mut State, bytes: Vec<u8>) {
        self.shared
            .db(|h| h.record(&self.key, &bytes, Origin::Disk));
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
                .db(|h| h.checkpoint(&self.key, version, &bytes, Origin::Disk, &bytes));
            s.broadcast(|path| Message::Saved {
                path: path.to_string(),
                version,
                endings: None,
            });
        } else {
            let snapshot = s.doc.snapshot();
            self.shared.db(|h| {
                h.checkpoint(
                    &self.key,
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
        self.render.notify_one();
    }

    /// Writes `bytes` to a new file beside the document and tells the
    /// followers (rule 6: what cannot be merged is never dropped). Returns
    /// its path in the vault.
    fn keep_beside(&self, s: &State, bytes: &[u8]) -> Option<String> {
        let copy = conflict_path(&self.file);
        let key = self.shared.vault.key(&copy);
        match (save::write_atomic(&copy, bytes), key) {
            (Ok(()), Some(key)) => {
                s.broadcast(|path| Message::Conflict {
                    path: path.to_string(),
                    copy: key.clone(),
                });
                Some(key)
            }
            (written, _) => {
                eprintln!(
                    "panda: keeping a conflict of {} in {} failed: {written:?}",
                    self.key,
                    copy.display()
                );
                s.broadcast(|path| {
                    Message::error(
                        None,
                        ErrorCode::Io,
                        format!(
                            "{path} changed on disk and the change could not be merged or kept \
                             beside it; it is in the file's history"
                        ),
                    )
                });
                None
            }
        }
    }

    async fn saver(self: Arc<Self>) {
        let debounce = self.shared.debounce;
        loop {
            self.save.notified().await;
            // wait for a pause in the changes, unless asked to flush
            while !self.flush.swap(false, Ordering::SeqCst) {
                if tokio::time::timeout(debounce, self.save.notified())
                    .await
                    .is_err()
                {
                    break;
                }
            }
            let doc = self.clone();
            let saved = tokio::task::spawn_blocking(move || doc.sync(true)).await;
            if !matches!(saved, Ok(Ok(()))) {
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
        loop {
            self.render.notified().await;
            let (version, text) = {
                let s = lock(&self.state);
                if s.rendered.as_ref().map(|r| r.0) == Some(s.doc.version()) {
                    continue;
                }
                (s.doc.version(), s.doc.text())
            };
            // Changes that come meanwhile leave a wake-up behind, so the
            // loop renders again, from the newest text: versions between
            // are never rendered.
            let html = match tokio::task::spawn_blocking(move || render::render(&text, extensions))
                .await
            {
                Ok(html) => html,
                // the runtime is ending
                Err(e) if e.is_cancelled() => return,
                Err(_) => {
                    eprintln!("panda: rendering {} failed", self.file.display());
                    continue;
                }
            };
            let mut s = lock(&self.state);
            s.broadcast(|path| Message::Rendered {
                path: path.to_string(),
                version,
                html: html.clone(),
            });
            s.rendered = Some((version, html));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_dates() {
        assert_eq!(utc(0), "1970-01-01 00-00-00");
        assert_eq!(utc(951_782_400), "2000-02-29 00-00-00");
        assert_eq!(utc(1_795_352_707), "2026-11-22 13-05-07");
    }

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
        for _ in 0..31 {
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
