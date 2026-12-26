//! The history database (DESIGN.md, decision 3, and integrity rule 3): all
//! of Panda's SQL is in this module.
//!
//! - `texts`: every text kept, by the SHA-256 of its bytes (the file's
//!   bytes exactly: line endings and byte order mark included). A text of
//!   up to [`WHOLE_MAX`] bytes is kept whole; a larger one (since schema
//!   3) in pieces cut by its content (`pieces.rs`): its row in `texts`
//!   holds its length, an integer, in place of the bytes, `text_pieces`
//!   lists its pieces in order, and `pieces` keeps each piece once, by its
//!   SHA-256. [`text`] gives a text's bytes either way, and every reader
//!   goes through it; [`keep`] keeps one, and every writer does.
//! - `versions`: a file's states, each with its parent (the file's previous
//!   version), its time and its origin. A version is added when it differs
//!   from the file's newest one. Kept so that it exports as Git commits
//!   exactly (`git_export.rs`): a version is a file's whole bytes; ordered
//!   by `n`. A removal by Panda is a version too (`removed`: the bytes the
//!   file had), and so is a rename (`renamed`: a version at the new path
//!   whose parent is the old path's newest), so a file's history is the
//!   chain of parents from its newest version, across its names.
//! - `documents` and `updates`: the journal. For each document edited, the
//!   version its replay starts from (`base`, whose text is `hash`), what
//!   the file held before that (`previous`: a save is recorded before the
//!   file is written, so after a crash the file holds one or the other),
//!   and the updates (CodeMirror's change sets, as JSON) by version. For
//!   a notebook (DESIGN, "Notebooks in the editor"), whose text is not its
//!   file, `hash` is the text's and `file` the file's at `base` (both in
//!   `texts`); for every other kind `file` is empty and the text is the
//!   file.
//!
//! Each change is one transaction; the database is in WAL mode (not on a
//! network's file system: `setup`) with
//! `synchronous = FULL`, so a commit that returned is on the disk (rule 3:
//! a push is acknowledged after its commit).

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::protocol::{Removal, RenameInfo, Update, VersionInfo};

pub mod pieces;

pub use rusqlite::Error;
pub type Result<T> = rusqlite::Result<T>;

/// Why a version was recorded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// What the file held when Panda first opened it.
    Opened,
    /// A save of Panda's.
    Saved,
    /// Something else changed the file (rule 6).
    Disk,
    /// Panda's text merged with a change from outside (rule 6).
    Merged,
    /// A version restored.
    Restored,
    /// Panda moved the file to the trash: the version holds the bytes it
    /// had (the file is not there after it).
    Removed,
    /// Panda gave the file this path: the version's parent is the old
    /// path's newest.
    Renamed,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Opened => "opened",
            Origin::Saved => "saved",
            Origin::Disk => "disk",
            Origin::Merged => "merged",
            Origin::Restored => "restored",
            Origin::Removed => "removed",
            Origin::Renamed => "renamed",
        }
    }
}

/// The schema's version (`PRAGMA user_version`): 0 before removals and
/// renames were recorded, 1 since (the `versions` table's origins, the
/// index by parent), 2 since renames that change links are recorded (the
/// tables `renames` and `renamed_links`, added), 3 since notebooks (the
/// journal's `file`, added to `documents`), 4 since large texts are kept
/// in pieces (the tables `pieces` and `text_pieces`, added; texts kept
/// whole before stay whole).
///
/// A database of a later version is opened as this one: each version adds
/// only what an older Panda can ignore, or fails to read in words (a text
/// in pieces: its `bytes` is an integer, which `rusqlite` refuses as
/// bytes), never what it would misread. DESIGN.md, "The history
/// database", says what a Panda of version 2 or 3 does with a database of
/// 4. A version that cannot keep to that writes [`OLDEST_READER`].
const SCHEMA_VERSION: i64 = 4;

/// The key of `meta` that a later Panda writes when an older one would
/// misread its database or damage it: the lowest schema version a Panda
/// must know to open it. Nothing writes it yet. A Panda that knows less
/// refuses the database and leaves it exactly as it is ([`too_new`]).
const OLDEST_READER: &str = "oldest_reader";

/// Refuses a database whose [`OLDEST_READER`] is above this Panda's
/// schema, before anything is written in it. The error is of neither kind
/// that [`History::open_or_recover`] moves aside. A value that is not a
/// number is a later Panda's too.
fn too_new(db: &Connection) -> Result<()> {
    let has_meta: bool = db.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'meta'",
        [],
        |r| r.get(0),
    )?;
    if !has_meta {
        return Ok(());
    }
    let needs: Option<String> = db
        .query_row(
            "SELECT CAST(value AS TEXT) FROM meta WHERE key = ?1",
            [OLDEST_READER],
            |r| r.get(0),
        )
        .optional()?;
    match needs {
        Some(v) if !v.parse::<i64>().is_ok_and(|v| v <= SCHEMA_VERSION) => {
            Err(Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
                Some(
                    "a newer Panda has written it in a way this one cannot read; it is left as \
                     it is: update Panda to use it"
                        .into(),
                ),
            ))
        }
        _ => Ok(()),
    }
}

/// The longest text kept whole: a larger one is kept in pieces.
pub const WHOLE_MAX: usize = 256 << 10;

/// The `versions` table, under any name (made again by [`migrate`]).
fn versions_table(name: &str) -> String {
    format!(
        "CREATE TABLE IF NOT EXISTS {name} (
    n INTEGER PRIMARY KEY,
    path TEXT NOT NULL,
    parent INTEGER REFERENCES versions (n),
    hash BLOB NOT NULL REFERENCES texts (hash),
    time INTEGER NOT NULL,
    origin TEXT NOT NULL CHECK (origin IN
        ('opened', 'saved', 'disk', 'merged', 'restored', 'removed', 'renamed'))
);"
    )
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS texts (
    hash BLOB PRIMARY KEY,
    bytes BLOB NOT NULL
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS versions_by_path ON versions (path, n);
CREATE INDEX IF NOT EXISTS versions_by_parent ON versions (parent);
CREATE TABLE IF NOT EXISTS documents (
    path TEXT PRIMARY KEY,
    base INTEGER NOT NULL,
    hash BLOB NOT NULL REFERENCES texts (hash),
    previous BLOB NOT NULL REFERENCES texts (hash),
    file BLOB REFERENCES texts (hash)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS updates (
    path TEXT NOT NULL,
    version INTEGER NOT NULL,
    client TEXT NOT NULL,
    changes TEXT NOT NULL,
    PRIMARY KEY (path, version)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS renames (
    n INTEGER PRIMARY KEY,
    time INTEGER NOT NULL,
    from_path TEXT NOT NULL,
    to_path TEXT NOT NULL,
    undone INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS renamed_links (
    rename INTEGER NOT NULL REFERENCES renames (n),
    path TEXT NOT NULL,
    links INTEGER NOT NULL,
    before BLOB NOT NULL REFERENCES texts (hash),
    after BLOB NOT NULL REFERENCES texts (hash),
    PRIMARY KEY (rename, path)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS pieces (
    hash BLOB PRIMARY KEY,
    bytes BLOB NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS text_pieces (
    text BLOB NOT NULL REFERENCES texts (hash),
    i INTEGER NOT NULL,
    piece BLOB NOT NULL REFERENCES pieces (hash),
    PRIMARY KEY (text, i)
) WITHOUT ROWID;
";

/// A text's length in bytes, from its row in `texts` (as `t`): a text in
/// pieces holds it, a whole one is it.
const SIZE: &str = "iif(typeof(t.bytes) = 'integer', t.bytes, length(t.bytes))";

/// Keeps `bytes` in `texts`, unless a text with its hash is there (whole
/// or in pieces, as it was kept), within a transaction: whole up to
/// `whole_max` bytes ([`WHOLE_MAX`]), in pieces beyond. Returns its hash.
/// The text's row, its pieces and their list are written in the
/// transaction of the version that needs them, so a kill leaves all or
/// none.
/// A note of the rename `n`, in its transaction.
fn renamed_note(
    tx: &rusqlite::Transaction,
    whole_max: usize,
    n: i64,
    note: &LinkedNote,
) -> Result<()> {
    let before = keep(tx, &note.before, whole_max)?;
    let after = keep(tx, &note.after, whole_max)?;
    tx.execute(
        "INSERT OR REPLACE INTO renamed_links (rename, path, links, before, after)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![n, note.path, note.links, before, after],
    )?;
    Ok(())
}

fn keep(tx: &rusqlite::Transaction, bytes: &[u8], whole_max: usize) -> Result<[u8; 32]> {
    let h = hash(bytes);
    let there: bool = tx
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM texts WHERE hash = ?1)")?
        .query_row([h], |r| r.get(0))?;
    if there {
        return Ok(h);
    }
    if bytes.len() <= whole_max {
        tx.prepare_cached("INSERT INTO texts (hash, bytes) VALUES (?1, ?2)")?
            .execute(params![h, bytes])?;
        return Ok(h);
    }
    // the row first: the list refers to it
    tx.prepare_cached("INSERT INTO texts (hash, bytes) VALUES (?1, ?2)")?
        .execute(params![h, to_i64(bytes.len() as u64)])?;
    let mut piece =
        tx.prepare_cached("INSERT OR IGNORE INTO pieces (hash, bytes) VALUES (?1, ?2)")?;
    let mut list =
        tx.prepare_cached("INSERT INTO text_pieces (text, i, piece) VALUES (?1, ?2, ?3)")?;
    for (i, range) in pieces::CUTTER.cut(bytes).enumerate() {
        let p = &bytes[range];
        let ph = hash(p);
        piece.execute(params![ph, p])?;
        list.execute(params![h, to_i64(i as u64), ph])?;
    }
    Ok(h)
}

/// The bytes of the text whose hash is `h`: whole, or its pieces put
/// together and checked against `h`. A text missing, or a piece missing or
/// damaged, is an error that says so, never another text.
pub(crate) fn text(db: &Connection, h: &[u8; 32]) -> Result<Vec<u8>> {
    let row: Option<rusqlite::types::Value> = db
        .prepare_cached("SELECT bytes FROM texts WHERE hash = ?1")?
        .query_row([h], |r| r.get(0))
        .optional()?;
    match row {
        Some(rusqlite::types::Value::Blob(bytes)) => Ok(bytes),
        Some(rusqlite::types::Value::Integer(len)) => in_pieces(db, h, len),
        Some(_) => Err(damaged(h, "its row holds neither bytes nor a length")),
        None => Err(damaged(h, "it is missing")),
    }
}

/// A text kept in pieces, `len` bytes long, put together and checked.
fn in_pieces(db: &Connection, h: &[u8; 32], len: i64) -> Result<Vec<u8>> {
    let len = usize::try_from(len).map_err(|_| damaged(h, "its length is negative"))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| damaged(h, &format!("its length ({len} bytes) cannot be held")))?;
    let mut stmt = db.prepare_cached(
        "SELECT l.i, p.bytes FROM text_pieces l LEFT JOIN pieces p ON p.hash = l.piece
         WHERE l.text = ?1 ORDER BY l.i",
    )?;
    let mut rows = stmt.query([h])?;
    let mut next = 0i64;
    while let Some(r) = rows.next()? {
        let i: i64 = r.get(0)?;
        if i != next {
            return Err(damaged(h, &format!("its piece {next} is not in its list")));
        }
        match r.get_ref(1)? {
            rusqlite::types::ValueRef::Blob(piece) if bytes.len() + piece.len() <= len => {
                bytes.extend_from_slice(piece);
            }
            rusqlite::types::ValueRef::Blob(_) => {
                return Err(damaged(
                    h,
                    &format!("its pieces are longer than its {len} bytes"),
                ));
            }
            _ => return Err(damaged(h, &format!("its piece {i} is missing"))),
        }
        next += 1;
    }
    if bytes.len() != len {
        return Err(damaged(
            h,
            &format!(
                "its {next} pieces make {} bytes, not its {len}",
                bytes.len()
            ),
        ));
    }
    if hash(&bytes) != *h {
        return Err(damaged(
            h,
            "its pieces put together are not its bytes (another SHA-256)",
        ));
    }
    Ok(bytes)
}

/// The error for a text that cannot be read: the database is damaged.
fn damaged(h: &[u8; 32], why: &str) -> Error {
    let short: String = h[..6].iter().map(|b| format!("{b:02x}")).collect();
    Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
        Some(format!(
            "the history’s text {short}… cannot be read: {why} (the database is damaged; \
             nothing was read from it)"
        )),
    )
}

/// Adds a version, within a transaction (see [`History::record`]), at
/// `time` (milliseconds since 1970). Returns the version's number and the
/// text's hash.
fn record(
    tx: &rusqlite::Transaction,
    path: &str,
    bytes: &[u8],
    origin: Origin,
    time: i64,
    whole_max: usize,
) -> Result<(i64, [u8; 32])> {
    let h = keep(tx, bytes, whole_max)?;
    let head = head(tx, path)?;
    if let Some(head) = &head
        && head.hash == h
        && head.present
    {
        return Ok((head.n, h));
    }
    let n = insert(tx, path, head.and_then(Head::parent), &h, time, origin)?;
    Ok((n, h))
}

/// A path's newest version.
struct Head {
    n: i64,
    hash: [u8; 32],
    /// Whether the file is at the path after this version: not removed,
    /// and not renamed to another path since.
    present: bool,
    renamed_away: bool,
}

impl Head {
    /// The parent of the path's next version: this one, unless the file
    /// was renamed away (a file at the path now is another file, whose
    /// history starts afresh). After a removal the history goes on: a note
    /// restored, or made again, continues it.
    fn parent(self) -> Option<i64> {
        (!self.renamed_away).then_some(self.n)
    }
}

fn head(tx: &rusqlite::Transaction, path: &str) -> Result<Option<Head>> {
    tx.query_row(
        "SELECT n, hash, origin = 'removed',
             EXISTS (SELECT 1 FROM versions c WHERE c.parent = v.n AND c.path <> v.path)
         FROM versions v WHERE path = ?1 ORDER BY n DESC LIMIT 1",
        [path],
        |r| {
            let (removed, renamed_away): (bool, bool) = (r.get(2)?, r.get(3)?);
            Ok(Head {
                n: r.get(0)?,
                hash: r.get(1)?,
                present: !removed && !renamed_away,
                renamed_away,
            })
        },
    )
    .optional()
}

fn insert(
    tx: &rusqlite::Transaction,
    path: &str,
    parent: Option<i64>,
    hash: &[u8; 32],
    time: i64,
    origin: Origin,
) -> Result<i64> {
    tx.execute(
        "INSERT INTO versions (path, parent, hash, time, origin) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![path, parent, hash, time, origin.as_str()],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Brings a database of an older schema to this one, in one transaction.
/// Schema 0's `versions` refused the origins `removed` and `renamed`, and
/// SQLite cannot change a table's constraint: the table is made again
/// under another name, its rows copied (numbers, parents and all), the old
/// one dropped and the new one renamed, as SQLite's documentation
/// describes. A database that fails half way is as it was.
fn migrate(db: &mut Connection) -> Result<()> {
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    let old: bool = db.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'versions'",
        [],
        |r| r.get(0),
    )?;
    // (foreign keys are checked by hand below: SQLite turns them off only
    // outside a transaction)
    db.pragma_update(None, "foreign_keys", "OFF")?;
    let tx = db.transaction()?;
    if version >= 1 {
        // (from 1: tables added, nothing else changed)
    } else if old {
        tx.execute_batch(&versions_table("versions_new"))?;
        tx.execute_batch(
            "INSERT INTO versions_new (n, path, parent, hash, time, origin)
                 SELECT n, path, parent, hash, time, origin FROM versions;
             DROP TABLE versions;
             ALTER TABLE versions_new RENAME TO versions;",
        )?;
        let broken: i64 =
            tx.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })?;
        if broken > 0 {
            return Err(Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CONSTRAINT),
                Some(format!(
                    "{broken} rows break a reference after the migration"
                )),
            ));
        }
    } else {
        tx.execute_batch(&versions_table("versions"))?;
    }
    tx.execute_batch(SCHEMA)?;
    // (from 2: the journal's `file`, a column added to a table that was
    // there; a table made just now has it)
    let has_file: bool = tx.query_row(
        "SELECT count(*) > 0 FROM pragma_table_info('documents') WHERE name = 'file'",
        [],
        |r| r.get(0),
    )?;
    if !has_file {
        tx.execute_batch("ALTER TABLE documents ADD COLUMN file BLOB REFERENCES texts (hash);")?;
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    db.pragma_update(None, "foreign_keys", "ON")
}

/// The chain of versions that is `path`'s history, from its newest back
/// through its parents (across the names it had): a common table
/// expression whose rows are the versions' numbers.
const CHAIN: &str = "WITH RECURSIVE chain (n) AS (
        SELECT max(n) FROM versions WHERE path = ?1
        UNION ALL
        SELECT v.parent FROM versions v JOIN chain ON v.n = chain.n WHERE v.parent IS NOT NULL
    )";

fn forget(tx: &rusqlite::Transaction, path: &str) -> Result<()> {
    tx.execute("DELETE FROM documents WHERE path = ?1", [path])?;
    tx.execute("DELETE FROM updates WHERE path = ?1", [path])?;
    Ok(())
}

pub fn hash(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn to_i64(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// A document's journal, as the last run left it.
#[derive(Clone, Debug)]
pub struct Journal {
    /// The version whose text is `bytes`; the replay starts there.
    pub base: u64,
    pub bytes: Vec<u8>,
    /// A notebook's file at `base` (`bytes` is then its text): what a save
    /// of `base` wrote, or the file read; `None` for every other kind.
    pub file: Option<Vec<u8>>,
    /// The SHA-256 of what the file held before `base` was saved.
    pub previous: [u8; 32],
    /// The first version of `updates`.
    pub first: u64,
    /// Every update kept, from `first`, without gaps.
    pub updates: Vec<Update>,
}

/// What the database holds, in sizes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sizes {
    /// Texts, whole or in pieces.
    pub texts: u64,
    /// The bytes of the texts kept whole.
    pub text_bytes: u64,
    /// The pieces of the texts kept in pieces, each once, and their bytes.
    pub pieces: u64,
    pub piece_bytes: u64,
    pub versions: u64,
    pub updates: u64,
    pub file_bytes: u64,
}

/// One version as [`History::each_version`] reads it, borrowed from the
/// database's row.
#[derive(Clone, Copy, Debug)]
pub struct VersionRecord<'a> {
    pub n: i64,
    /// Relative to the library's root, with `/`.
    pub path: &'a str,
    /// The file's previous version; none for its first.
    pub parent: Option<i64>,
    /// The previous version's path: another than `path` for a rename.
    pub parent_path: Option<&'a str>,
    /// Milliseconds since 1970 (UTC).
    pub time: i64,
    /// `opened`, `saved`, `disk`, `merged`, `restored`, `removed` or
    /// `renamed` ([`Origin`]).
    pub origin: &'a str,
    /// The file's bytes exactly.
    pub bytes: &'a [u8],
}

/// How many renames that changed links `renames` lists.
pub const RENAMES_LISTED: i64 = 50;

/// A note whose links a rename changed, as the history keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedNote {
    /// Its path after the rename.
    pub path: String,
    pub links: u32,
    /// Its text before the links were changed, and after (`\n` only).
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// A rename that changed links, to undo it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameEntry {
    pub from: String,
    pub to: String,
    pub notes: Vec<LinkedNote>,
}

pub struct History {
    db: Connection,
    /// The longest text kept whole ([`WHOLE_MAX`]; another only in tests
    /// and measurements: [`History::keep_whole_up_to`]).
    whole_max: usize,
}

impl History {
    /// Opens (or makes) the database at `path`, and checks it.
    pub fn open(path: &Path) -> Result<History> {
        let network = path.parent().is_some_and(crate::paths::on_network);
        History::setup(Connection::open(path)?, network)
    }

    /// Opens the database at `path`; if it cannot be opened (it is not a
    /// database, or it fails its check), it is moved aside (renamed, with
    /// its WAL files, never deleted) and a new one is made; if that fails
    /// too, the history is kept in memory for this run. The documents never
    /// wait on it: the files are the truth. Returns what the person should
    /// be told.
    pub fn open_or_recover(path: &Path) -> (History, Vec<String>) {
        let mut notes = Vec::new();
        match History::open(path) {
            Ok(h) => return (h, notes),
            // only a file that is not a database, or a damaged one, is moved
            // aside (not one that is busy or cannot be read)
            Err(e)
                if matches!(
                    e.sqlite_error_code(),
                    Some(rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt)
                ) =>
            {
                let aside = path.with_extension(format!("sqlite.unreadable-{}", now_ms()));
                let moved = std::fs::rename(path, &aside);
                for ext in ["-wal", "-shm"] {
                    let mut from = path.as_os_str().to_os_string();
                    from.push(ext);
                    let mut to = aside.as_os_str().to_os_string();
                    to.push(ext);
                    let _ = std::fs::rename(from, to);
                }
                notes.push(match moved {
                    Ok(()) => format!(
                        "the history database could not be opened ({e}); it was moved to {} and a \
                         new one begun: earlier versions are in the old file",
                        aside.display()
                    ),
                    Err(m) => {
                        format!("the history database could not be opened ({e}) or moved ({m})")
                    }
                });
            }
            Err(_) => {}
        }
        match History::open(path) {
            Ok(h) => (h, notes),
            Err(e) => {
                notes.push(format!(
                    "no history database could be opened or made at {} ({e}): this run keeps history and \
                     journal in memory only, so an edit not yet saved to its file is lost if the \
                     server stops",
                    path.display()
                ));
                // (an in-memory database fails only without memory)
                let h = History::in_memory().expect("an in-memory SQLite database");
                (h, notes)
            }
        }
    }

    /// A database in memory: the history and journal of this run only (the
    /// data folder could not be used).
    pub fn in_memory() -> Result<History> {
        History::setup(Connection::open_in_memory()?, false)
    }

    /// Opens an existing database for reading only (`panda export-git`):
    /// nothing is made, checked or changed, and the schema is not applied.
    /// A server may have it open meanwhile: in WAL mode a reader sees the
    /// database as it was when its read began, and neither waits for the
    /// writer nor makes it wait (only a checkpoint cannot pass the
    /// reader's snapshot until the read ends, so the WAL file may grow
    /// meanwhile).
    pub fn open_read_only(path: &Path) -> Result<History> {
        use rusqlite::OpenFlags;
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        // (the WAL's recovery after a crash can hold the database briefly)
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        // the connection refuses any write, whatever a caller tries
        db.pragma_update(None, "query_only", "ON")?;
        too_new(&db)?;
        Ok(History {
            db,
            whole_max: WHOLE_MAX,
        })
    }

    /// Keeps texts of up to `n` bytes whole from now on, larger ones in
    /// pieces: for the tests and the measurements only (`usize::MAX` keeps
    /// every text whole, as schema 2 did). A database may hold both kinds
    /// whatever the setting: each text is read as it was kept.
    #[doc(hidden)]
    pub fn keep_whole_up_to(&mut self, n: usize) {
        self.whole_max = n;
    }

    /// `network`: the database is on a network's file system, where WAL
    /// is not for use (SQLite's documentation): it holds writes back in
    /// memory that other computers do not share, and a computer that stood
    /// still and went on wrote them over another's (DESIGN, "A data folder
    /// on a network"). There each commit is written whole, at once.
    fn setup(db: Connection, network: bool) -> Result<History> {
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        too_new(&db)?;
        let journal = if network { "TRUNCATE" } else { "WAL" };
        db.pragma_update_and_check(None, "journal_mode", journal, |r| r.get::<_, String>(0))?;
        // every commit flushed to the disk: rule 3 against a power cut too
        db.pragma_update(None, "synchronous", "FULL")?;
        // macOS's fsync does not reach the disk's own cache; F_FULLFSYNC
        // does (ignored elsewhere)
        db.pragma_update(None, "fullfsync", "ON")?;
        db.pragma_update(None, "foreign_keys", "ON")?;
        let ok: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if ok != "ok" {
            return Err(Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
                Some(ok),
            ));
        }
        let mut db = db;
        migrate(&mut db)?;
        let h = History {
            db,
            whole_max: WHOLE_MAX,
        };
        if h.meta("instance")?.is_none() {
            let id = crate::settings::random_id().map_err(|e| {
                Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_ERROR),
                    Some(e.to_string()),
                )
            })?;
            h.db.execute(
                "INSERT INTO meta (key, value) VALUES ('instance', ?1)",
                [id],
            )?;
        }
        Ok(h)
    }

    fn meta(&self, key: &str) -> Result<Option<String>> {
        self.db
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()
    }

    /// The library's root this history belongs to (its canonical path, as
    /// the server that last opened it was given it): `None` in a database
    /// made before it was recorded.
    pub fn root(&self) -> Result<Option<PathBuf>> {
        Ok(self.meta("root")?.map(PathBuf::from))
    }

    /// Records `root` as the library's root, when it is not already: a
    /// database that has none adopts the first root that opens it, and a
    /// library that was moved takes its new place
    /// ([`crate::settings::history_folder`] decides which).
    pub fn adopt_root(&self, root: &Path) -> Result<()> {
        let text = root.to_string_lossy();
        if self.meta("root")?.as_deref() != Some(&*text) {
            self.db.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('root', ?1)",
                [&*text],
            )?;
        }
        Ok(())
    }

    /// This database's identifier: protocol 0's `instance`. Versions mean
    /// something only within one; a new database is a new instance.
    pub fn instance(&self) -> Result<String> {
        Ok(self.meta("instance")?.unwrap_or_default())
    }

    /// Records `bytes` as the newest version of `path`, unless it already
    /// is. Returns the version's number.
    pub fn record(&mut self, path: &str, bytes: &[u8], origin: Origin) -> Result<i64> {
        self.record_at(path, bytes, origin, now_ms())
    }

    /// As [`History::record`], with the time given: for the tests, whose
    /// histories must be the same at every run.
    pub(crate) fn record_at(
        &mut self,
        path: &str,
        bytes: &[u8],
        origin: Origin,
        time: i64,
    ) -> Result<i64> {
        let tx = self.db.transaction()?;
        let (n, _) = record(&tx, path, bytes, origin, time, self.whole_max)?;
        tx.commit()?;
        Ok(n)
    }

    /// Records `bytes` as the newest version of `path` (unless it already
    /// is), and makes it the base of the document's journal at `version`:
    /// at the next start, the document is `bytes` with the updates after
    /// `version`. `on_disk` is what the file holds now (before a save, the
    /// old content). Returns the version's number.
    pub fn checkpoint(
        &mut self,
        path: &str,
        version: u64,
        bytes: &[u8],
        origin: Origin,
        on_disk: &[u8],
    ) -> Result<i64> {
        self.checkpoint_carried(path, version, bytes, None, origin, on_disk)
    }

    /// [`History::checkpoint`] for a document whose text is not its file (a
    /// notebook): `file` is the version recorded (the file's bytes
    /// exactly), and, when `text` is given, the journal's base is that
    /// text, with `file` beside it ([`Journal::file`]).
    pub fn checkpoint_carried(
        &mut self,
        path: &str,
        version: u64,
        file: &[u8],
        text: Option<&[u8]>,
        origin: Origin,
        on_disk: &[u8],
    ) -> Result<i64> {
        let tx = self.db.transaction()?;
        let (n, file_hash) = record(&tx, path, file, origin, now_ms(), self.whole_max)?;
        let before = keep(&tx, on_disk, self.whole_max)?;
        let (base, carried) = match text {
            Some(text) => (keep(&tx, text, self.whole_max)?, Some(file_hash)),
            None => (file_hash, None),
        };
        tx.execute(
            "INSERT OR REPLACE INTO documents (path, base, hash, previous, file)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![path, to_i64(version), base, before, carried],
        )?;
        tx.commit()?;
        Ok(n)
    }

    /// Adds `updates` to the journal: the first takes the document from
    /// `version` to the next. Returns once they are on the disk.
    pub fn append(&mut self, path: &str, version: u64, updates: &[Update]) -> Result<()> {
        let tx = self.db.transaction()?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT OR REPLACE INTO updates (path, version, client, changes)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (i, u) in updates.iter().enumerate() {
                let changes = serde_json::to_string(&u.changes).unwrap_or_default();
                insert.execute(params![path, to_i64(version + i as u64), u.client, changes])?;
            }
        }
        tx.commit()
    }

    /// Drops the journal's updates before `first`.
    pub fn trim(&mut self, path: &str, first: u64) -> Result<()> {
        self.db.execute(
            "DELETE FROM updates WHERE path = ?1 AND version < ?2",
            params![path, to_i64(first)],
        )?;
        Ok(())
    }

    /// The document's journal, if it has one that can be replayed.
    pub fn journal(&self, path: &str) -> Result<Option<Journal>> {
        type Row = (i64, [u8; 32], [u8; 32], Option<[u8; 32]>);
        let row: Option<Row> = self
            .db
            .query_row(
                "SELECT base, hash, previous, file FROM documents WHERE path = ?1",
                [path],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((base, h, previous, file)) = row else {
            return Ok(None);
        };
        let bytes = text(&self.db, &h)?;
        let file = file.map(|f| text(&self.db, &f)).transpose()?;
        let base = u64::try_from(base).unwrap_or(0);
        let mut stmt = self.db.prepare_cached(
            "SELECT version, client, changes FROM updates WHERE path = ?1 ORDER BY version",
        )?;
        let rows = stmt.query_map([path], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        // The updates kept, without gaps, ending at the newest; those of a
        // run whose journal was lost to a gap are dropped.
        let mut kept: Vec<(u64, Update)> = Vec::new();
        for row in rows {
            let (version, client, changes) = row?;
            let version = u64::try_from(version).unwrap_or(0);
            let Ok(changes) = serde_json::from_str(&changes) else {
                kept.clear();
                continue;
            };
            if kept.last().is_some_and(|(v, _)| v + 1 != version) {
                kept.clear();
            }
            kept.push((version, Update { client, changes }));
        }
        // the replay needs every update from the base on
        let first = kept.first().map_or(base, |(v, _)| *v);
        let last = kept.last().map_or(base, |(v, _)| v + 1);
        if first > base || last < base {
            // no updates reach the base: start from it with none
            kept.clear();
        }
        let first = kept.first().map_or(base, |(v, _)| *v);
        Ok(Some(Journal {
            base,
            bytes,
            file,
            previous,
            first,
            updates: kept.into_iter().map(|(_, u)| u).collect(),
        }))
    }

    /// The versions of `path`'s history, newest first: the chain of
    /// parents from its newest version, under the names it had before a
    /// rename too.
    pub fn versions(&self, path: &str) -> Result<Vec<VersionInfo>> {
        let mut stmt = self.db.prepare_cached(&format!(
            "{CHAIN} SELECT v.n, v.path, v.time, v.origin, {SIZE} FROM chain
             JOIN versions v ON v.n = chain.n JOIN texts t ON t.hash = v.hash ORDER BY v.n DESC"
        ))?;
        let rows = stmt.query_map([path], |r| {
            Ok(VersionInfo {
                n: r.get(0)?,
                path: r.get(1)?,
                time: r.get(2)?,
                origin: r.get(3)?,
                size: r.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// The bytes of version `n` of `path`'s history (see
    /// [`History::versions`]).
    pub fn fetch(&self, path: &str, n: i64) -> Result<Option<Vec<u8>>> {
        let h: Option<[u8; 32]> = self
            .db
            .query_row(
                &format!(
                    "{CHAIN} SELECT v.hash FROM chain JOIN versions v ON v.n = chain.n
                     WHERE v.n = ?2"
                ),
                params![path, n],
                |r| r.get(0),
            )
            .optional()?;
        h.map(|h| text(&self.db, &h)).transpose()
    }

    /// Records that Panda renamed files: for each `(from, to, bytes)`,
    /// a version of `to` (`renamed`, its parent `from`'s newest, `bytes`
    /// what the file holds) when `from` has a history and the bytes could
    /// be read, and the journal of `from` becomes `to`'s (a stale one of
    /// `to`, whose file was not there, is dropped). One transaction for
    /// all.
    pub fn renamed(
        &mut self,
        files: impl IntoIterator<Item = (String, String, Option<Vec<u8>>)>,
    ) -> Result<()> {
        self.renamed_at(files, now_ms())
    }

    /// As [`History::renamed`], at `time`: for the tests.
    pub(crate) fn renamed_at(
        &mut self,
        files: impl IntoIterator<Item = (String, String, Option<Vec<u8>>)>,
        time: i64,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        for (from, to, bytes) in files {
            if let Some(head) = head(&tx, &from)?
                && let Some(bytes) = bytes
            {
                let h = keep(&tx, &bytes, self.whole_max)?;
                insert(&tx, &to, Some(head.n), &h, time, Origin::Renamed)?;
            }
            for sql in [
                "DELETE FROM documents WHERE path = ?2",
                "DELETE FROM updates WHERE path = ?2",
                "UPDATE documents SET path = ?2 WHERE path = ?1",
                "UPDATE updates SET path = ?2 WHERE path = ?1",
            ] {
                tx.execute(sql, params![from, to])?;
            }
        }
        tx.commit()
    }

    /// Records that Panda removed files: for each `(path, bytes)`, a
    /// version `removed` holding the bytes the file had (also for a file
    /// Panda never opened), and the file's journal is dropped. One
    /// transaction for all.
    pub fn removed(&mut self, files: impl IntoIterator<Item = (String, Vec<u8>)>) -> Result<()> {
        self.removed_at(files, now_ms())
    }

    /// As [`History::removed`], at `time`: for the tests.
    pub(crate) fn removed_at(
        &mut self,
        files: impl IntoIterator<Item = (String, Vec<u8>)>,
        time: i64,
    ) -> Result<()> {
        let tx = self.db.transaction()?;
        for (path, bytes) in files {
            let h = keep(&tx, &bytes, self.whole_max)?;
            let parent = head(&tx, &path)?.and_then(Head::parent);
            insert(&tx, &path, parent, &h, time, Origin::Removed)?;
            forget(&tx, &path)?;
        }
        tx.commit()
    }

    /// Drops the journal of `path`, whose file is not there: a note made
    /// there must not be taken for the old one's typing.
    pub fn forget(&mut self, path: &str) -> Result<()> {
        let tx = self.db.transaction()?;
        forget(&tx, path)?;
        tx.commit()
    }

    /// The notes whose newest version is a removal, newest first.
    pub fn removals(&self) -> Result<Vec<Removal>> {
        let mut stmt = self.db.prepare_cached(&format!(
            "SELECT v.path, v.n, v.time, {SIZE} FROM versions v
             JOIN texts t ON t.hash = v.hash
             WHERE v.origin = 'removed'
                 AND v.n = (SELECT max(n) FROM versions w WHERE w.path = v.path)
             ORDER BY v.n DESC"
        ))?;
        let rows = stmt.query_map([], |r| {
            Ok(Removal {
                path: r.get(0)?,
                n: r.get(1)?,
                time: r.get(2)?,
                size: r.get(3)?,
            })
        })?;
        rows.collect()
    }

    /// Records a rename that changed links (`links.rs`): for each note
    /// changed, its path after the rename, how many links, and its text
    /// before and after (as the editor has it: `\n` only). Returns the
    /// entry's number, which [`History::rename_entry`] reads back to undo
    /// it.
    pub fn record_rename(&mut self, from: &str, to: &str, notes: &[LinkedNote]) -> Result<i64> {
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT INTO renames (time, from_path, to_path) VALUES (?1, ?2, ?3)",
            params![now_ms(), from, to],
        )?;
        let n = tx.last_insert_rowid();
        for note in notes {
            renamed_note(&tx, self.whole_max, n, note)?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// Adds a note whose links the rename `n` changed (its texts before
    /// and after) to it: a rename's notes are added one at a time, so that
    /// none waits in memory for the others.
    pub fn rename_note(&mut self, n: i64, note: &LinkedNote) -> Result<()> {
        let tx = self.db.transaction()?;
        renamed_note(&tx, self.whole_max, n, note)?;
        tx.commit()?;
        Ok(())
    }

    /// The renames that changed links and are not undone, newest first
    /// (at most [`RENAMES_LISTED`]).
    pub fn renames(&self) -> Result<Vec<RenameInfo>> {
        let mut stmt = self.db.prepare_cached(
            "SELECT r.n, r.from_path, r.to_path, r.time, count(l.path), coalesce(sum(l.links), 0)
             FROM renames r LEFT JOIN renamed_links l ON l.rename = r.n
             WHERE r.undone = 0 GROUP BY r.n ORDER BY r.n DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([RENAMES_LISTED], |r| {
            Ok(RenameInfo {
                n: r.get(0)?,
                from: r.get(1)?,
                to: r.get(2)?,
                time: r.get(3)?,
                notes: r.get(4)?,
                links: r.get(5)?,
            })
        })?;
        rows.collect()
    }

    /// The rename numbered `n` that changed links, if it is not undone:
    /// its paths and its notes.
    pub fn rename_entry(&self, n: i64) -> Result<Option<RenameEntry>> {
        let row: Option<(String, String)> = self
            .db
            .query_row(
                "SELECT from_path, to_path FROM renames WHERE n = ?1 AND undone = 0",
                [n],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((from, to)) = row else {
            return Ok(None);
        };
        let mut stmt = self.db.prepare_cached(
            "SELECT path, links, before, after FROM renamed_links
             WHERE rename = ?1 ORDER BY path",
        )?;
        let rows = stmt
            .query_map([n], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, u32>(1)?,
                    r.get::<_, [u8; 32]>(2)?,
                    r.get::<_, [u8; 32]>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>>>()?;
        let notes = rows
            .into_iter()
            .map(|(path, links, before, after)| {
                Ok(LinkedNote {
                    path,
                    links,
                    before: text(&self.db, &before)?,
                    after: text(&self.db, &after)?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(RenameEntry { from, to, notes }))
    }

    /// Marks the rename `n` undone: it is not listed, nor undone again.
    pub fn rename_undone(&mut self, n: i64) -> Result<()> {
        self.db
            .execute("UPDATE renames SET undone = 1 WHERE n = ?1", [n])?;
        Ok(())
    }

    /// Calls `f` with every version of every file, in the order they were
    /// recorded (`n`, which also puts each after its parent), with its
    /// bytes. One read transaction reads them all, so `f` sees one
    /// consistent state of the database even while a server writes to it,
    /// and only one version's bytes are in memory at a time.
    pub fn each_version<E: From<Error>>(
        &self,
        mut f: impl FnMut(&VersionRecord<'_>) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), E> {
        // (a read transaction: the texts read for each row see the state
        // the rows do; it only reads, and ends with this function)
        let tx = self.db.unchecked_transaction()?;
        let mut stmt = tx.prepare(
            "SELECT v.n, v.path, v.parent, p.path, v.time, v.origin, v.hash FROM versions v
             LEFT JOIN versions p ON p.n = v.parent
             ORDER BY v.n",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let bytes = text(&tx, &r.get(6)?)?;
            // (the path and origin borrowed from the row)
            let string = |i| -> Result<&str> {
                r.get_ref(i)?.as_str().map_err(|e| {
                    Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, e.into())
                })
            };
            let version = VersionRecord {
                n: r.get(0)?,
                path: string(1)?,
                parent: r.get(2)?,
                parent_path: match r.get_ref(3)? {
                    rusqlite::types::ValueRef::Null => None,
                    _ => Some(string(3)?),
                },
                time: r.get(4)?,
                origin: string(5)?,
                bytes: &bytes,
            };
            f(&version)?;
        }
        Ok(())
    }

    /// What the database holds. (Also of a database of an older schema
    /// opened read only, which has no pieces.)
    pub fn sizes(&self) -> Result<Sizes> {
        let count = |sql: &str| -> Result<u64> {
            let n: i64 = self.db.query_row(sql, [], |r| r.get(0))?;
            Ok(u64::try_from(n).unwrap_or(0))
        };
        let has_pieces =
            count("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'pieces'")?
                > 0;
        let in_pieces = |sql: &str| if has_pieces { count(sql) } else { Ok(0) };
        Ok(Sizes {
            texts: count("SELECT count(*) FROM texts")?,
            text_bytes: count(
                "SELECT coalesce(sum(length(bytes)), 0) FROM texts WHERE typeof(bytes) = 'blob'",
            )?,
            pieces: in_pieces("SELECT count(*) FROM pieces")?,
            piece_bytes: in_pieces("SELECT coalesce(sum(length(bytes)), 0) FROM pieces")?,
            versions: count("SELECT count(*) FROM versions")?,
            updates: count("SELECT count(*) FROM updates")?,
            file_bytes: count(
                "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
            )?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ChangeSet;

    fn update(json: &str) -> Update {
        Update {
            client: "c".into(),
            changes: serde_json::from_str::<ChangeSet>(json).unwrap(),
        }
    }

    #[test]
    fn versions_are_kept_byte_for_byte() {
        let d = tempfile::tempdir().unwrap();
        let mut h = History::open(&d.path().join("h.sqlite")).unwrap();
        let texts: [&[u8]; 4] = [b"a\r\n", "\u{feff}b\n".as_bytes(), b"a\r\n", b"a\r\n"];
        for (i, t) in texts.iter().enumerate() {
            h.checkpoint("x.md", i as u64, t, Origin::Saved, b"")
                .unwrap();
        }
        let v = h.versions("x.md").unwrap();
        // the last is the same as the one before: not a new version
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].origin, "saved");
        assert_eq!(v[0].size, 3);
        for (info, want) in v.iter().zip([texts[2], texts[1], texts[0]]) {
            assert_eq!(h.fetch("x.md", info.n).unwrap().unwrap(), want);
        }
        assert!(h.fetch("y.md", v[0].n).unwrap().is_none());
        assert!(h.versions("y.md").unwrap().is_empty());
        let instance = h.instance().unwrap();
        drop(h);
        let h = History::open(&d.path().join("h.sqlite")).unwrap();
        assert_eq!(h.instance().unwrap(), instance);
    }

    #[test]
    fn the_journal_replays_from_its_base() {
        let mut h = History::in_memory().unwrap();
        assert!(h.journal("a.md").unwrap().is_none());
        h.checkpoint("a.md", 0, b"", Origin::Opened, b"").unwrap();
        h.append(
            "a.md",
            0,
            &[update(r#"[[0,"x"]]"#), update(r#"[1,[0,"y"]]"#)],
        )
        .unwrap();
        h.append("a.md", 2, &[update(r#"[2,[0,"z"]]"#)]).unwrap();
        let j = h.journal("a.md").unwrap().unwrap();
        assert_eq!((j.base, j.first, j.updates.len()), (0, 0, 3));
        // saved at 2: the replay starts at 2, the updates before stay for
        // pulls until trimmed
        h.checkpoint("a.md", 2, b"xy", Origin::Saved, b"").unwrap();
        h.trim("a.md", 1).unwrap();
        let j = h.journal("a.md").unwrap().unwrap();
        assert_eq!((j.base, j.first, j.updates.len()), (2, 1, 2));
        assert_eq!(j.bytes, b"xy");
        assert_eq!(j.previous, hash(b""));
        assert_eq!(j.file, None);
    }

    #[test]
    fn a_notebooks_journal_has_its_text_and_its_file() {
        let mut h = History::in_memory().unwrap();
        let (file, text) = (br#"{"cells":[]}"#.as_slice(), b"# a\n".as_slice());
        h.checkpoint_carried("n.ipynb", 4, file, Some(text), Origin::Saved, b"{}")
            .unwrap();
        let j = h.journal("n.ipynb").unwrap().unwrap();
        assert_eq!(j.base, 4);
        assert_eq!(j.bytes, text);
        assert_eq!(j.file.as_deref(), Some(file));
        assert_eq!(j.previous, hash(b"{}"));
        // the version recorded is the file's bytes exactly
        let v = h.versions("n.ipynb").unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(h.fetch("n.ipynb", v[0].n).unwrap().unwrap(), file);
        // a plain checkpoint after it has no file
        h.checkpoint("n.ipynb", 5, b"x", Origin::Saved, file)
            .unwrap();
        assert_eq!(h.journal("n.ipynb").unwrap().unwrap().file, None);
    }

    fn origins(h: &History, path: &str) -> Vec<(String, String)> {
        h.versions(path)
            .unwrap()
            .into_iter()
            .map(|v| (v.path, v.origin))
            .collect()
    }

    fn pair(path: &str, origin: &str) -> (String, String) {
        (path.to_string(), origin.to_string())
    }

    #[test]
    fn a_rename_carries_the_history_and_the_journal() {
        let mut h = History::in_memory().unwrap();
        h.checkpoint("a.md", 0, b"one", Origin::Opened, b"one")
            .unwrap();
        h.append("a.md", 0, &[update(r#"[3,[0,"!"]]"#)]).unwrap();
        h.checkpoint("a.md", 1, b"one!", Origin::Saved, b"one")
            .unwrap();
        // a stale journal where the file goes: dropped
        h.checkpoint("b/a.md", 5, b"old", Origin::Opened, b"old")
            .unwrap();
        h.renamed([("a.md".into(), "b/a.md".into(), Some(b"one!".to_vec()))])
            .unwrap();
        assert_eq!(
            origins(&h, "b/a.md"),
            [
                pair("b/a.md", "renamed"),
                pair("a.md", "saved"),
                pair("a.md", "opened")
            ]
        );
        // its versions fetched under the new name, from before the rename
        let first = h.versions("b/a.md").unwrap().last().unwrap().n;
        assert_eq!(h.fetch("b/a.md", first).unwrap().unwrap(), b"one");
        // (the stale file's version at b/a.md is not in the chain)
        assert_eq!(h.versions("b/a.md").unwrap().len(), 3);
        let j = h.journal("b/a.md").unwrap().unwrap();
        assert_eq!(
            (j.base, j.bytes.as_slice(), j.updates.len()),
            (1, &b"one!"[..], 1)
        );
        assert!(h.journal("a.md").unwrap().is_none());
        // a new file at the old name starts its own history
        h.record("a.md", b"one", Origin::Opened).unwrap();
        assert_eq!(origins(&h, "a.md"), [pair("a.md", "opened")]);
        // and a file without history is renamed with none
        h.renamed([("c.md".into(), "d.md".into(), Some(b"c".to_vec()))])
            .unwrap();
        assert!(h.versions("d.md").unwrap().is_empty());
    }

    #[test]
    fn a_removal_keeps_the_bytes_and_a_restore_continues_the_history() {
        let mut h = History::in_memory().unwrap();
        h.checkpoint("a.md", 0, b"a", Origin::Opened, b"a").unwrap();
        h.removed([
            ("a.md".into(), b"a2".to_vec()),
            ("never.md".into(), b"n".to_vec()),
        ])
        .unwrap();
        assert!(h.journal("a.md").unwrap().is_none());
        let removals = h.removals().unwrap();
        let paths: Vec<&str> = removals.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["never.md", "a.md"]);
        assert_eq!(h.fetch("a.md", removals[1].n).unwrap().unwrap(), b"a2");
        assert_eq!(removals[1].size, 2);
        // restored with the removal's bytes: a version all the same
        h.record("a.md", b"a2", Origin::Restored).unwrap();
        assert_eq!(
            origins(&h, "a.md"),
            [
                pair("a.md", "restored"),
                pair("a.md", "removed"),
                pair("a.md", "opened")
            ]
        );
        let paths: Vec<String> = h.removals().unwrap().into_iter().map(|r| r.path).collect();
        assert_eq!(paths, ["never.md"]);
    }

    #[test]
    fn a_rename_that_changed_links_is_kept_until_undone() {
        let mut h = History::in_memory().unwrap();
        assert!(h.renames().unwrap().is_empty());
        let note = |p: &str, links| LinkedNote {
            path: p.into(),
            links,
            before: b"[a](a.md)\n".to_vec(),
            after: b"[a](b.md)\n".to_vec(),
        };
        let n = h
            .record_rename("a.md", "b.md", &[note("x.md", 1), note("y.md", 2)])
            .unwrap();
        let listed = h.renames().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(
            (listed[0].n, listed[0].from.as_str(), listed[0].to.as_str()),
            (n, "a.md", "b.md")
        );
        assert_eq!((listed[0].notes, listed[0].links), (2, 3));
        let e = h.rename_entry(n).unwrap().unwrap();
        assert_eq!(e.notes, [note("x.md", 1), note("y.md", 2)]);
        h.rename_undone(n).unwrap();
        assert!(h.renames().unwrap().is_empty());
        assert!(h.rename_entry(n).unwrap().is_none());
    }

    /// The schema before removals and renames (version 0), exactly.
    const SCHEMA_0: &str = "
        CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE texts (hash BLOB PRIMARY KEY, bytes BLOB NOT NULL) WITHOUT ROWID;
        CREATE TABLE versions (
            n INTEGER PRIMARY KEY,
            path TEXT NOT NULL,
            parent INTEGER REFERENCES versions (n),
            hash BLOB NOT NULL REFERENCES texts (hash),
            time INTEGER NOT NULL,
            origin TEXT NOT NULL
                CHECK (origin IN ('opened', 'saved', 'disk', 'merged', 'restored'))
        );
        CREATE INDEX versions_by_path ON versions (path, n);
        CREATE TABLE documents (
            path TEXT PRIMARY KEY,
            base INTEGER NOT NULL,
            hash BLOB NOT NULL REFERENCES texts (hash),
            previous BLOB NOT NULL REFERENCES texts (hash)
        ) WITHOUT ROWID;
        CREATE TABLE updates (
            path TEXT NOT NULL,
            version INTEGER NOT NULL,
            client TEXT NOT NULL,
            changes TEXT NOT NULL,
            PRIMARY KEY (path, version)
        ) WITHOUT ROWID;
        INSERT INTO meta VALUES ('instance', 'old-instance');
    ";

    #[test]
    fn a_database_of_the_old_schema_is_migrated_and_keeps_everything() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("h.sqlite");
        {
            let db = Connection::open(&file).unwrap();
            db.execute_batch(SCHEMA_0).unwrap();
            for (n, parent, bytes, origin) in [
                (1, None, &b"x"[..], "opened"),
                (2, Some(1), b"xy", "saved"),
                (3, Some(2), b"x", "restored"),
            ] {
                db.execute(
                    "INSERT OR IGNORE INTO texts VALUES (?1, ?2)",
                    params![hash(bytes), bytes],
                )
                .unwrap();
                db.execute(
                    "INSERT INTO versions VALUES (?1, 'a.md', ?2, ?3, ?4, ?5)",
                    params![n, parent, hash(bytes), 1000 + n, origin],
                )
                .unwrap();
            }
            db.execute(
                "INSERT INTO documents VALUES ('a.md', 7, ?1, ?1)",
                [hash(b"x")],
            )
            .unwrap();
            // the old schema refuses the new origins
            assert!(
                db.execute(
                    "INSERT INTO versions VALUES (4, 'a.md', 3, ?1, 5, 'removed')",
                    [hash(b"x")],
                )
                .is_err()
            );
        }
        let mut h = History::open(&file).unwrap();
        assert_eq!(h.instance().unwrap(), "old-instance");
        let v = h.versions("a.md").unwrap();
        let got: Vec<(i64, &str, i64)> =
            v.iter().map(|v| (v.n, v.origin.as_str(), v.time)).collect();
        assert_eq!(
            got,
            [
                (3, "restored", 1003),
                (2, "saved", 1002),
                (1, "opened", 1001)
            ]
        );
        assert_eq!(h.fetch("a.md", 2).unwrap().unwrap(), b"xy");
        assert_eq!(h.journal("a.md").unwrap().unwrap().base, 7);
        h.removed([("a.md".into(), b"x".to_vec())]).unwrap();
        assert_eq!(h.versions("a.md").unwrap()[0].origin, "removed");
        // opened again: nothing to do
        drop(h);
        let h = History::open(&file).unwrap();
        assert_eq!(h.versions("a.md").unwrap().len(), 4);
        let version: i64 =
            h.db.query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
        assert_eq!(version, SCHEMA_VERSION);
    }

    /// Bytes that look random (as compressed data or an image's base64
    /// do), the same at every run.
    fn noise(len: usize, seed: u64) -> Vec<u8> {
        let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect()
    }

    /// How the row in `texts` of `bytes` keeps them: `blob` (whole) or
    /// `integer` (in pieces).
    fn kept_as(h: &History, bytes: &[u8]) -> String {
        h.db.query_row(
            "SELECT typeof(bytes) FROM texts WHERE hash = ?1",
            [hash(bytes)],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn pieces_of(h: &History, bytes: &[u8]) -> i64 {
        h.db.query_row(
            "SELECT count(*) FROM text_pieces WHERE text = ?1",
            [hash(bytes)],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// The threshold's edges: [`WHOLE_MAX`] bytes are kept whole, one more
    /// in pieces; both read back exactly, and their sizes are their
    /// lengths.
    #[test]
    fn a_text_above_the_threshold_is_kept_in_pieces() {
        let mut h = History::in_memory().unwrap();
        let at = noise(WHOLE_MAX, 1);
        let above = noise(WHOLE_MAX + 1, 2);
        let empty: &[u8] = b"";
        for (path, bytes) in [
            ("at.md", &at[..]),
            ("above.md", &above[..]),
            ("e.md", empty),
        ] {
            h.record(path, bytes, Origin::Opened).unwrap();
            let v = h.versions(path).unwrap();
            assert_eq!(v[0].size, bytes.len() as i64);
            assert_eq!(h.fetch(path, v[0].n).unwrap().unwrap(), bytes);
        }
        assert_eq!(kept_as(&h, &at), "blob");
        assert_eq!(kept_as(&h, empty), "blob");
        assert_eq!(kept_as(&h, &above), "integer");
        assert!(pieces_of(&h, &above) >= 2);
        let s = h.sizes().unwrap();
        assert_eq!(s.texts, 3);
        assert_eq!(s.text_bytes, WHOLE_MAX as u64);
        assert_eq!(s.piece_bytes, above.len() as u64);
        // a text already kept is not kept again, whatever the threshold
        h.keep_whole_up_to(usize::MAX);
        h.record("again.md", &above, Origin::Opened).unwrap();
        assert_eq!(kept_as(&h, &above), "integer");
        // and a database may hold both: a large text kept whole reads too
        let whole = noise(WHOLE_MAX + 10, 3);
        h.record("whole.md", &whole, Origin::Opened).unwrap();
        assert_eq!(kept_as(&h, &whole), "blob");
        h.keep_whole_up_to(WHOLE_MAX);
        let n = h.versions("whole.md").unwrap()[0].n;
        assert_eq!(h.fetch("whole.md", n).unwrap().unwrap(), whole);
    }

    /// A large file saved again with a small change adds a piece or two,
    /// not its whole bytes; every version reads back exactly.
    #[test]
    fn saves_of_a_large_file_share_their_pieces() {
        let mut h = History::in_memory().unwrap();
        let mut bytes = noise(3 << 20, 4);
        let mut texts = Vec::new();
        for i in 0..5 {
            let at = 400_000 * (i + 1);
            bytes.splice(at..at, *b"a cell's new line\n");
            h.record("n.ipynb", &bytes, Origin::Saved).unwrap();
            texts.push(bytes.clone());
        }
        let first = pieces_of(&h, &texts[0]);
        let s = h.sizes().unwrap();
        // each save after the first: its changed piece, and perhaps the next
        assert!(
            s.pieces <= first as u64 + 4 * 2,
            "{} pieces, {first} in one text",
            s.pieces
        );
        assert!(s.piece_bytes < (texts[0].len() + 4 * 2 * pieces::MAX) as u64);
        let v = h.versions("n.ipynb").unwrap();
        assert_eq!(v.len(), 5);
        for (info, want) in v.iter().rev().zip(&texts) {
            assert_eq!(&h.fetch("n.ipynb", info.n).unwrap().unwrap(), want);
            assert_eq!(info.size, want.len() as i64);
        }
    }

    /// Every reader of texts on a large text: `fetch` (and a restore,
    /// which is a fetch), the journal's base (its previous is a hash) and a
    /// notebook's file beside it, a
    /// removal's size and bytes, a rename's version, the links a rename
    /// changed before and after, and the export's `each_version`.
    #[test]
    fn every_reader_reads_a_large_text() {
        let mut h = History::in_memory().unwrap();
        let (a, b, c) = (noise(600_000, 5), noise(700_000, 6), noise(800_000, 7));
        h.checkpoint("a.ipynb", 3, &a, Origin::Opened, &b).unwrap();
        let j = h.journal("a.ipynb").unwrap().unwrap();
        assert_eq!((j.base, j.bytes == a, j.previous), (3, true, hash(&b)));
        // a notebook's journal: its text, and its file in pieces beside it
        h.checkpoint_carried("t.ipynb", 1, &c, Some(&a), Origin::Saved, &b)
            .unwrap();
        let j = h.journal("t.ipynb").unwrap().unwrap();
        assert_eq!((j.bytes == a, j.file == Some(c.clone())), (true, true));
        h.forget("t.ipynb").unwrap();
        h.renamed([("a.ipynb".into(), "b.ipynb".into(), Some(b.clone()))])
            .unwrap();
        let v = h.versions("b.ipynb").unwrap();
        assert_eq!(v[0].origin, "renamed");
        assert_eq!(h.fetch("b.ipynb", v[0].n).unwrap().unwrap(), b);
        assert_eq!(h.fetch("b.ipynb", v[1].n).unwrap().unwrap(), a);
        assert_eq!(h.journal("b.ipynb").unwrap().unwrap().bytes, a);
        h.removed([("b.ipynb".into(), c.clone())]).unwrap();
        let r = h.removals().unwrap();
        assert_eq!((r[0].size, r[0].path.as_str()), (c.len() as i64, "b.ipynb"));
        assert_eq!(h.fetch("b.ipynb", r[0].n).unwrap().unwrap(), c);
        // restored: the removal's bytes, fetched, recorded again
        let back = h.fetch("b.ipynb", r[0].n).unwrap().unwrap();
        h.record("b.ipynb", &back, Origin::Restored).unwrap();
        let note = LinkedNote {
            path: "x.md".into(),
            links: 1,
            before: a.clone(),
            after: c.clone(),
        };
        let n = h
            .record_rename("a.md", "b.md", std::slice::from_ref(&note))
            .unwrap();
        assert_eq!(h.rename_entry(n).unwrap().unwrap().notes, [note]);
        let mut seen = Vec::new();
        h.each_version(|v| -> Result<()> {
            seen.push((v.origin.to_string(), v.bytes.to_vec()));
            Ok(())
        })
        .unwrap();
        let want = [
            ("opened", &a),
            ("saved", &c),
            ("renamed", &b),
            ("removed", &c),
            ("restored", &c),
        ];
        assert_eq!(seen.len(), want.len());
        for ((origin, bytes), (o, w)) in seen.iter().zip(want) {
            assert_eq!((origin.as_str(), bytes == w), (o, true));
        }
        assert_eq!(h.sizes().unwrap().text_bytes, 0);
    }

    /// A piece missing, damaged, out of order or out of its list, and a
    /// text's row missing: each read is an error that says so, never a
    /// text, and the other texts still read.
    #[test]
    fn a_damaged_or_missing_piece_is_an_error_not_a_text() {
        let big = noise(1 << 20, 8);
        let other = noise(400_000, 9);
        let fresh = || {
            let mut h = History::in_memory().unwrap();
            h.checkpoint("a.ipynb", 0, &big, Origin::Opened, &big)
                .unwrap();
            h.record("o.ipynb", &other, Origin::Opened).unwrap();
            h.db.pragma_update(None, "foreign_keys", "OFF").unwrap();
            h
        };
        let nth_piece = |h: &History, i: i64| -> Vec<u8> {
            h.db.query_row(
                "SELECT piece FROM text_pieces WHERE text = ?1 AND i = ?2",
                params![hash(&big), i],
                |r| r.get(0),
            )
            .unwrap()
        };
        type Damage<'a> = (&'a str, &'a dyn Fn(&History));
        let damages: [Damage; 7] = [
            ("its piece 1 is missing", &|h| {
                let p = nth_piece(h, 1);
                h.db.execute("DELETE FROM pieces WHERE hash = ?1", [p])
                    .unwrap();
            }),
            ("another SHA-256", &|h| {
                let p = nth_piece(h, 2);
                h.db.execute(
                    "UPDATE pieces SET bytes = zeroblob(length(bytes)) WHERE hash = ?1",
                    [p],
                )
                .unwrap();
            }),
            ("another SHA-256", &|h| {
                // two pieces swapped in the list: the same length
                let (p0, p1) = (nth_piece(h, 0), nth_piece(h, 1));
                h.db.execute(
                    "UPDATE text_pieces SET piece = iif(i = 0, ?2, ?1) WHERE text = ?3 AND i < 2",
                    params![p0, p1, hash(&big)],
                )
                .unwrap();
            }),
            ("its piece 3 is not in its list", &|h| {
                h.db.execute(
                    "DELETE FROM text_pieces WHERE text = ?1 AND i = 3",
                    [hash(&big)],
                )
                .unwrap();
            }),
            ("not its 1048576", &|h| {
                h.db.execute(
                    "DELETE FROM text_pieces WHERE text = ?1 AND i = (SELECT max(i) FROM \
                     text_pieces WHERE text = ?1)",
                    [hash(&big)],
                )
                .unwrap();
            }),
            ("longer than its", &|h| {
                h.db.execute(
                    "UPDATE texts SET bytes = 1000 WHERE hash = ?1",
                    [hash(&big)],
                )
                .unwrap();
            }),
            ("it is missing", &|h| {
                h.db.execute("DELETE FROM texts WHERE hash = ?1", [hash(&big)])
                    .unwrap();
            }),
        ];
        for (why, damage) in damages {
            let h = fresh();
            damage(&h);
            let n = h.versions("o.ipynb").unwrap()[0].n;
            assert_eq!(h.fetch("o.ipynb", n).unwrap().unwrap(), other);
            let fetched = h.fetch("a.ipynb", 1);
            let journal = h.journal("a.ipynb");
            let exported = h.each_version(|_| -> Result<()> { Ok(()) });
            for e in [fetched.err(), journal.err(), exported.err()] {
                let e = e.unwrap_or_else(|| panic!("{why}: read without an error"));
                let text = e.to_string();
                assert!(text.contains(why), "{why}: {text}");
                assert!(text.contains("cannot be read"), "{text}");
                assert_eq!(
                    e.sqlite_error_code(),
                    Some(rusqlite::ErrorCode::DatabaseCorrupt)
                );
            }
        }
    }

    /// What a Panda of schema 2 or 3 does with a database of schema 4: it
    /// opens it (it knows no later version, and takes it for its own), reads and
    /// writes texts kept whole as before, and fails in words on a text in
    /// pieces, whose `bytes` is an integer that `rusqlite` refuses as
    /// bytes; never another text. Its queries, exactly, on this schema.
    #[test]
    fn a_panda_of_schema_2_or_3_cannot_misread_a_text_in_pieces() {
        let mut h = History::in_memory().unwrap();
        let big = noise(1 << 20, 10);
        h.checkpoint("a.ipynb", 0, &big, Origin::Opened, &big)
            .unwrap();
        h.record("b.md", b"small", Origin::Opened).unwrap();
        // versions 2's and 3's fetch, journal and export read `t.bytes` as
        // bytes
        let old_fetch = |n: i64| -> Result<Vec<u8>> {
            h.db.query_row(
                "SELECT t.bytes FROM versions v JOIN texts t ON t.hash = v.hash WHERE v.n = ?1",
                [n],
                |r| r.get(0),
            )
        };
        assert_eq!(old_fetch(2).unwrap(), b"small");
        let e = old_fetch(1).unwrap_err();
        assert!(
            matches!(
                e,
                Error::InvalidColumnType(0, _, rusqlite::types::Type::Integer)
            ),
            "{e}"
        );
        let journal: Result<(i64, Vec<u8>)> = h.db.query_row(
            "SELECT d.base, t.bytes FROM documents d JOIN texts t ON t.hash = d.hash \
             WHERE d.path = 'a.ipynb'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        );
        assert!(journal.is_err());
        // version 3's journal (a notebook's text and its file): the file
        // in pieces is refused too, never taken for no file
        h.checkpoint_carried("n.ipynb", 0, &big, Some(b"text"), Origin::Saved, b"")
            .unwrap();
        let journal: Result<(Vec<u8>, Option<Vec<u8>>)> = h.db.query_row(
            "SELECT t.bytes, f.bytes FROM documents d
             JOIN texts t ON t.hash = d.hash LEFT JOIN texts f ON f.hash = d.file
             WHERE d.path = 'n.ipynb'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        );
        let e = journal.unwrap_err();
        assert!(
            matches!(
                e,
                Error::InvalidColumnType(1, _, rusqlite::types::Type::Integer)
            ),
            "{e}"
        );
        let mut stmt = h
            .db
            .prepare("SELECT t.bytes FROM versions v JOIN texts t ON t.hash = v.hash ORDER BY v.n")
            .unwrap();
        let mut rows = stmt.query([]).unwrap();
        let r = rows.next().unwrap().unwrap();
        assert!(r.get_ref(0).unwrap().as_blob().is_err());
        drop(rows);
        drop(stmt);
        // its writes: `INSERT OR IGNORE` of a text kept in pieces leaves
        // the pieces; a large text it keeps whole reads here
        h.db.execute(
            "INSERT OR IGNORE INTO texts (hash, bytes) VALUES (?1, ?2)",
            params![hash(&big), big],
        )
        .unwrap();
        assert_eq!(kept_as(&h, &big), "integer");
        assert_eq!(h.fetch("a.ipynb", 1).unwrap().unwrap(), big);
    }

    /// A database a later Panda says an older one must not open: refused
    /// for writing and for reading, not one byte of it changed, not moved
    /// aside, the run's history in memory and the person told. One that
    /// asks for this version or an older one opens.
    #[test]
    fn a_database_for_a_newer_panda_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("h.sqlite");
        let needs = |v: &str| {
            let db = Connection::open(&file).unwrap();
            db.execute(
                "INSERT OR REPLACE INTO meta VALUES (?1, ?2)",
                [OLDEST_READER, v],
            )
            .unwrap();
        };
        let files = || {
            let mut names: Vec<_> = std::fs::read_dir(d.path())
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        History::open(&file)
            .unwrap()
            .checkpoint("a.md", 0, b"a", Origin::Saved, b"a")
            .unwrap();
        for v in ["1", &SCHEMA_VERSION.to_string()] {
            needs(v);
            assert!(History::open(&file).is_ok(), "{v}");
            assert!(History::open_read_only(&file).is_ok(), "{v}");
        }
        for v in [&(SCHEMA_VERSION + 1).to_string(), "five", ""] {
            needs(v);
            let before = (files(), std::fs::read(&file).unwrap());
            assert!(History::open_read_only(&file).is_err(), "{v}");
            let (h, notes) = History::open_or_recover(&file);
            assert_eq!(notes.len(), 1, "{notes:?}");
            assert!(notes[0].contains("update Panda"), "{notes:?}");
            assert!(notes[0].contains("in memory only"), "{notes:?}");
            assert!(h.fetch("a.md", 1).unwrap().is_none());
            drop(h);
            assert_eq!((files(), std::fs::read(&file).unwrap()), before, "{v}");
        }
        needs("4");
        let h = History::open(&file).unwrap();
        assert_eq!(h.fetch("a.md", 1).unwrap().unwrap(), b"a");
    }

    /// Schema 2, exactly as it was (the versions' table and the rest).
    const SCHEMA_2: &str = "
        CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE texts (hash BLOB PRIMARY KEY, bytes BLOB NOT NULL) WITHOUT ROWID;
        CREATE TABLE versions (
            n INTEGER PRIMARY KEY,
            path TEXT NOT NULL,
            parent INTEGER REFERENCES versions (n),
            hash BLOB NOT NULL REFERENCES texts (hash),
            time INTEGER NOT NULL,
            origin TEXT NOT NULL CHECK (origin IN
                ('opened', 'saved', 'disk', 'merged', 'restored', 'removed', 'renamed'))
        );
        CREATE INDEX versions_by_path ON versions (path, n);
        CREATE INDEX versions_by_parent ON versions (parent);
        CREATE TABLE documents (
            path TEXT PRIMARY KEY,
            base INTEGER NOT NULL,
            hash BLOB NOT NULL REFERENCES texts (hash),
            previous BLOB NOT NULL REFERENCES texts (hash)
        ) WITHOUT ROWID;
        CREATE TABLE updates (
            path TEXT NOT NULL,
            version INTEGER NOT NULL,
            client TEXT NOT NULL,
            changes TEXT NOT NULL,
            PRIMARY KEY (path, version)
        ) WITHOUT ROWID;
        CREATE TABLE renames (
            n INTEGER PRIMARY KEY,
            time INTEGER NOT NULL,
            from_path TEXT NOT NULL,
            to_path TEXT NOT NULL,
            undone INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE renamed_links (
            rename INTEGER NOT NULL REFERENCES renames (n),
            path TEXT NOT NULL,
            links INTEGER NOT NULL,
            before BLOB NOT NULL REFERENCES texts (hash),
            after BLOB NOT NULL REFERENCES texts (hash),
            PRIMARY KEY (rename, path)
        ) WITHOUT ROWID;
        INSERT INTO meta VALUES ('instance', 'two');
        PRAGMA user_version = 2;
    ";

    /// Schema 3 (notebooks), exactly: schema 2 with the journal's `file`.
    fn schema_3() -> String {
        SCHEMA_2
            .replace(
                "previous BLOB NOT NULL REFERENCES texts (hash)\n",
                "previous BLOB NOT NULL REFERENCES texts (hash),\n            \
                 file BLOB REFERENCES texts (hash)\n",
            )
            .replace("user_version = 2", "user_version = 3")
            .replace("'two'", "'three'")
    }

    /// A database of schema 2, and one of 3, each made with its own
    /// schema and holding a large text kept whole as they kept them (a
    /// notebook's file, in 3 the journal's `file` too), is brought to 4:
    /// the tables added, nothing of the old schema changed (but 2's
    /// `documents`, which takes 3's column), the whole text still whole
    /// and read through every reader, a new large text kept in pieces.
    #[test]
    fn a_database_of_schema_2_or_3_is_brought_to_4() {
        for (old, schema, instance) in [(2, SCHEMA_2.to_string(), "two"), (3, schema_3(), "three")]
        {
            let d = tempfile::tempdir().unwrap();
            let file = d.path().join("h.sqlite");
            let big = noise(WHOLE_MAX * 2, 11);
            let text = b"# a notebook's text\n".to_vec();
            {
                let db = Connection::open(&file).unwrap();
                db.execute_batch(&schema).unwrap();
                for t in [&big, &text] {
                    db.execute("INSERT INTO texts VALUES (?1, ?2)", params![hash(t), t])
                        .unwrap();
                }
                db.execute(
                    "INSERT INTO versions VALUES (1, 'a.ipynb', NULL, ?1, 1000, 'opened')",
                    [hash(&big)],
                )
                .unwrap();
                if old == 2 {
                    db.execute(
                        "INSERT INTO documents VALUES ('a.ipynb', 4, ?1, ?1)",
                        [hash(&big)],
                    )
                    .unwrap();
                } else {
                    db.execute(
                        "INSERT INTO documents VALUES ('a.ipynb', 4, ?1, ?2, ?2)",
                        [hash(&text), hash(&big)],
                    )
                    .unwrap();
                }
            }
            let before: Vec<(String, Option<String>)> = {
                let db = Connection::open(&file).unwrap();
                let mut stmt = db
                    .prepare("SELECT name, sql FROM sqlite_master ORDER BY name")
                    .unwrap();
                stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                    .unwrap()
                    .collect::<Result<_>>()
                    .unwrap()
            };
            let mut h = History::open(&file).unwrap();
            let version: i64 =
                h.db.query_row("PRAGMA user_version", [], |r| r.get(0))
                    .unwrap();
            assert_eq!(version, 4);
            assert_eq!(h.instance().unwrap(), instance);
            for (name, sql) in &before {
                let now: Option<String> =
                    h.db.query_row(
                        "SELECT sql FROM sqlite_master WHERE name = ?1",
                        [name],
                        |r| r.get(0),
                    )
                    .unwrap();
                if old == 2 && name == "documents" {
                    assert!(now.unwrap().contains("file BLOB REFERENCES texts (hash)"));
                } else {
                    assert_eq!(&now, sql, "{name} from {old}");
                }
            }
            for table in ["pieces", "text_pieces"] {
                assert!(!before.iter().any(|(n, _)| n == table));
                let there: bool =
                    h.db.query_row(
                        "SELECT count(*) = 1 FROM sqlite_master WHERE name = ?1",
                        [table],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert!(there, "{table} from {old}");
            }
            assert_eq!(kept_as(&h, &big), "blob");
            assert_eq!(h.fetch("a.ipynb", 1).unwrap().unwrap(), big);
            let j = h.journal("a.ipynb").unwrap().unwrap();
            if old == 2 {
                assert_eq!((j.bytes == big, j.file), (true, None));
            } else {
                assert_eq!((j.bytes, j.file == Some(big.clone())), (text.clone(), true));
            }
            // a notebook saved since: its file in pieces, in the version
            // and beside the journal's text
            let mut next = big.clone();
            next.extend(b"\n");
            h.checkpoint_carried("a.ipynb", 5, &next, Some(&text), Origin::Saved, &big)
                .unwrap();
            assert_eq!(kept_as(&h, &next), "integer");
            assert_eq!(h.fetch("a.ipynb", 2).unwrap().unwrap(), next);
            let j = h.journal("a.ipynb").unwrap().unwrap();
            assert_eq!(
                (j.bytes == text, j.file == Some(next.clone())),
                (true, true)
            );
            let broken: i64 =
                h.db.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
                    r.get(0)
                })
                .unwrap();
            assert_eq!(broken, 0);
            // opened again: nothing to do
            drop(h);
            let h = History::open(&file).unwrap();
            assert_eq!(h.versions("a.ipynb").unwrap().len(), 2);
        }
    }

    /// Rule 3 against a kill while large texts are kept: a child process
    /// saves a large file again and again (each save its text's row, its
    /// pieces, their list and the version: many writes, with SQLite's cache
    /// so small that they reach the WAL file before the commit), and is
    /// killed (SIGKILL) at varied moments. After each kill the database
    /// opens and checks, every save the child saw committed is there and
    /// reads exactly, at most the one it was making besides, and nothing
    /// is left of a save cut short: no piece outside a list, no text in
    /// pieces without all of them.
    #[test]
    fn a_kill_while_large_texts_are_kept_leaves_a_database_that_reads() {
        const ROUNDS: u64 = 20;
        let text = |round: u64, i: u64| {
            let mut t = noise(1 << 20, round);
            let at = usize::try_from(i * 97_531 % (1 << 20)).unwrap();
            t.splice(at..at, format!("save {i}\n").into_bytes());
            t
        };
        if let Some(target) = std::env::var_os("PANDA_PIECES_LOOP") {
            use std::io::Write as _;
            let target = Path::new(&target);
            let round: u64 = std::env::var("PANDA_PIECES_ROUND")
                .unwrap()
                .parse()
                .unwrap();
            let mut log = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(target.with_extension("log"))
                .unwrap();
            let mut h = History::open(target).unwrap();
            h.db.pragma_update(None, "cache_size", 8).unwrap();
            for i in 0..=u64::MAX {
                let t = text(round, i);
                writeln!(log, "begin {i}").unwrap();
                h.record(&format!("r{round}.ipynb"), &t, Origin::Saved)
                    .unwrap();
                writeln!(log, "done {i}").unwrap();
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("h.sqlite");
        let exe = std::env::current_exe().unwrap();
        let mut inside = 0;
        for round in 0..ROUNDS {
            let mut child = std::process::Command::new(&exe)
                .args([
                    "history::tests::a_kill_while_large_texts_are_kept_leaves_a_database_that_reads",
                    "--exact",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("PANDA_PIECES_LOOP", &target)
                .env("PANDA_PIECES_ROUND", round.to_string())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap();
            std::thread::sleep(std::time::Duration::from_millis(150 + (round * 89) % 400));
            child.kill().unwrap();
            child.wait().unwrap();
            let log = std::fs::read_to_string(target.with_extension("log")).unwrap_or_default();
            std::fs::remove_file(target.with_extension("log")).ok();
            let done = log.lines().filter(|l| l.starts_with("done")).count();
            if log.lines().last().is_some_and(|l| l.starts_with("begin")) {
                inside += 1;
            }
            let h = History::open(&target).unwrap();
            let path = format!("r{round}.ipynb");
            let v = h.versions(&path).unwrap();
            assert!(
                v.len() == done || v.len() == done + 1,
                "round {round}: {} versions, {done} saves done",
                v.len()
            );
            for (k, info) in v.iter().rev().enumerate() {
                let want = text(round, k as u64);
                assert!(
                    h.fetch(&path, info.n).unwrap().unwrap() == want,
                    "round {round}, save {k}"
                );
            }
            let count = |sql: &str| -> i64 { h.db.query_row(sql, [], |r| r.get(0)).unwrap() };
            assert_eq!(count("SELECT count(*) FROM pragma_foreign_key_check"), 0);
            assert_eq!(
                count(
                    "SELECT count(*) FROM pieces WHERE hash NOT IN (SELECT piece FROM text_pieces)"
                ),
                0
            );
            assert_eq!(
                count(
                    "SELECT count(*) FROM texts WHERE typeof(bytes) = 'integer' AND hash NOT IN \
                     (SELECT text FROM text_pieces)"
                ),
                0
            );
        }
        // every text of every round, read and checked
        let h = History::open(&target).unwrap();
        let mut versions = 0;
        h.each_version(|_| -> Result<()> {
            versions += 1;
            Ok(())
        })
        .unwrap();
        eprintln!("{ROUNDS} kills, {inside} inside a save; {versions} versions kept");
        assert!(inside > 0, "no kill came inside a save");
    }
}
