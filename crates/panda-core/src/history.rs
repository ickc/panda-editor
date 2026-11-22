//! The history database (DESIGN.md, decision 3, and integrity rule 3): all
//! of Panda's SQL is in this module.
//!
//! - `texts`: every text kept, by the SHA-256 of its bytes (the file's
//!   bytes exactly: line endings and byte order mark included).
//! - `versions`: a file's states, each with its parent (the file's previous
//!   version), its time and its origin. A version is added when it differs
//!   from the file's newest one. Kept so that it exports as Git commits
//!   exactly (`git_export.rs`): a version is a file's whole bytes; ordered
//!   by `n`.
//! - `documents` and `updates`: the journal. For each document edited, the
//!   version its replay starts from (`base`, whose text is `hash`), what
//!   the file held before that (`previous`: a save is recorded before the
//!   file is written, so after a crash the file holds one or the other),
//!   and the updates (CodeMirror's change sets, as JSON) by version.
//!
//! Each change is one transaction; the database is in WAL mode with
//! `synchronous = FULL`, so a commit that returned is on the disk (rule 3:
//! a push is acknowledged after its commit).

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::protocol::{Update, VersionInfo};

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
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Opened => "opened",
            Origin::Saved => "saved",
            Origin::Disk => "disk",
            Origin::Merged => "merged",
            Origin::Restored => "restored",
        }
    }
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
CREATE TABLE IF NOT EXISTS versions (
    n INTEGER PRIMARY KEY,
    path TEXT NOT NULL,
    parent INTEGER REFERENCES versions (n),
    hash BLOB NOT NULL REFERENCES texts (hash),
    time INTEGER NOT NULL,
    origin TEXT NOT NULL
        CHECK (origin IN ('opened', 'saved', 'disk', 'merged', 'restored'))
);
CREATE INDEX IF NOT EXISTS versions_by_path ON versions (path, n);
CREATE TABLE IF NOT EXISTS documents (
    path TEXT PRIMARY KEY,
    base INTEGER NOT NULL,
    hash BLOB NOT NULL REFERENCES texts (hash),
    previous BLOB NOT NULL REFERENCES texts (hash)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS updates (
    path TEXT NOT NULL,
    version INTEGER NOT NULL,
    client TEXT NOT NULL,
    changes TEXT NOT NULL,
    PRIMARY KEY (path, version)
) WITHOUT ROWID;
";

/// Adds a version, within a transaction (see [`History::record`]), at
/// `time` (milliseconds since 1970).
fn record(
    tx: &rusqlite::Transaction,
    path: &str,
    bytes: &[u8],
    origin: Origin,
    time: i64,
) -> Result<i64> {
    let h = hash(bytes);
    tx.execute(
        "INSERT OR IGNORE INTO texts (hash, bytes) VALUES (?1, ?2)",
        params![h, bytes],
    )?;
    let head: Option<(i64, [u8; 32])> = tx
        .query_row(
            "SELECT n, hash FROM versions WHERE path = ?1 ORDER BY n DESC LIMIT 1",
            [path],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((n, head_hash)) = head
        && head_hash == h
    {
        return Ok(n);
    }
    tx.execute(
        "INSERT INTO versions (path, parent, hash, time, origin) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![path, head.map(|x| x.0), h, time, origin.as_str()],
    )?;
    Ok(tx.last_insert_rowid())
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
    pub texts: u64,
    pub text_bytes: u64,
    pub versions: u64,
    pub updates: u64,
    pub file_bytes: u64,
}

/// One version as [`History::each_version`] reads it, borrowed from the
/// database's row.
#[derive(Clone, Copy, Debug)]
pub struct VersionRecord<'a> {
    pub n: i64,
    /// Relative to the vault's root, with `/`.
    pub path: &'a str,
    /// The file's previous version; none for its first.
    pub parent: Option<i64>,
    /// Milliseconds since 1970 (UTC).
    pub time: i64,
    /// `opened`, `saved`, `disk`, `merged` or `restored` ([`Origin`]).
    pub origin: &'a str,
    /// The file's bytes exactly.
    pub bytes: &'a [u8],
}

pub struct History {
    db: Connection,
}

impl History {
    /// Opens (or makes) the database at `path`, and checks it.
    pub fn open(path: &Path) -> Result<History> {
        History::setup(Connection::open(path)?)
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
                    "no history database could be made at {} ({e}): this run keeps history and \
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
        History::setup(Connection::open_in_memory()?)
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
        Ok(History { db })
    }

    fn setup(db: Connection) -> Result<History> {
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get::<_, String>(0))?;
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
        db.execute_batch(SCHEMA)?;
        let h = History { db };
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
        let n = record(&tx, path, bytes, origin, time)?;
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
        let tx = self.db.transaction()?;
        let n = record(&tx, path, bytes, origin, now_ms())?;
        let before = hash(on_disk);
        tx.execute(
            "INSERT OR IGNORE INTO texts (hash, bytes) VALUES (?1, ?2)",
            params![before, on_disk],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO documents (path, base, hash, previous) VALUES (?1, ?2, ?3, ?4)",
            params![path, to_i64(version), hash(bytes), before],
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
        let row: Option<(i64, Vec<u8>, [u8; 32])> = self
            .db
            .query_row(
                "SELECT d.base, t.bytes, d.previous FROM documents d
                 JOIN texts t ON t.hash = d.hash WHERE d.path = ?1",
                [path],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((base, bytes, previous)) = row else {
            return Ok(None);
        };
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
            previous,
            first,
            updates: kept.into_iter().map(|(_, u)| u).collect(),
        }))
    }

    /// The versions of `path`, newest first.
    pub fn versions(&self, path: &str) -> Result<Vec<VersionInfo>> {
        let mut stmt = self.db.prepare_cached(
            "SELECT v.n, v.time, v.origin, length(t.bytes) FROM versions v
             JOIN texts t ON t.hash = v.hash WHERE v.path = ?1 ORDER BY v.n DESC",
        )?;
        let rows = stmt.query_map([path], |r| {
            Ok(VersionInfo {
                n: r.get(0)?,
                time: r.get(1)?,
                origin: r.get(2)?,
                size: r.get(3)?,
            })
        })?;
        rows.collect()
    }

    /// The bytes of version `n` of `path`.
    pub fn fetch(&self, path: &str, n: i64) -> Result<Option<Vec<u8>>> {
        self.db
            .query_row(
                "SELECT t.bytes FROM versions v JOIN texts t ON t.hash = v.hash
                 WHERE v.path = ?1 AND v.n = ?2",
                params![path, n],
                |r| r.get(0),
            )
            .optional()
    }

    /// Calls `f` with every version of every file, in the order they were
    /// recorded (`n`, which also puts each after its parent), with its
    /// bytes. One statement reads them all, so `f` sees one consistent
    /// state of the database even while a server writes to it, and only
    /// one version's bytes are in memory at a time.
    pub fn each_version<E: From<Error>>(
        &self,
        mut f: impl FnMut(&VersionRecord<'_>) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), E> {
        let mut stmt = self.db.prepare(
            "SELECT v.n, v.path, v.parent, v.time, v.origin, t.bytes FROM versions v
             JOIN texts t ON t.hash = v.hash ORDER BY v.n",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            // (borrowed from the row: the bytes are not copied)
            let text = |i| -> Result<&str> {
                r.get_ref(i)?.as_str().map_err(|e| {
                    Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, e.into())
                })
            };
            let version = VersionRecord {
                n: r.get(0)?,
                path: text(1)?,
                parent: r.get(2)?,
                time: r.get(3)?,
                origin: text(4)?,
                bytes: r.get_ref(5)?.as_blob().map_err(|e| {
                    Error::FromSqlConversionFailure(5, rusqlite::types::Type::Blob, e.into())
                })?,
            };
            f(&version)?;
        }
        Ok(())
    }

    pub fn sizes(&self) -> Result<Sizes> {
        let count = |sql: &str| -> Result<u64> {
            let n: i64 = self.db.query_row(sql, [], |r| r.get(0))?;
            Ok(u64::try_from(n).unwrap_or(0))
        };
        Ok(Sizes {
            texts: count("SELECT count(*) FROM texts")?,
            text_bytes: count("SELECT coalesce(sum(length(bytes)), 0) FROM texts")?,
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
    }
}
