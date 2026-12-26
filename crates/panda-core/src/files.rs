//! Making, renaming, moving and removing the library's notes and folders
//! (DESIGN.md, "Notes and folders: making, renaming, moving, removing"): the file
//! system's part, with the rules for names (`names.rs`) and integrity rule
//! 7. What it does to open documents and to the history is the carrier's
//! (`panda-server`'s `docs.rs`), which calls these.
//!
//! Nothing is ever unlinked: a removal is a rename into the library's trash,
//! `.panda/trash/TIME/` and the item's path, whatever it is, with
//! everything under it. Every move is one `rename` of the file system, so
//! after a crash at any moment the item is where it was or where it was
//! going (a rename that changes only the case of a name takes two, through
//! a hidden name that the next start finishes: `save.rs`).

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::kind::{Kind, kind_of};
use crate::library::{Library, confine, lists, read_capped, under_dependencies};
use crate::names;
use crate::paths;
use crate::protocol::ErrorCode;
use crate::save;

/// The trash, relative to the library's root. (Hidden: the list skips it.)
pub const TRASH: &str = ".panda/trash";

/// Why an operation was refused: the protocol's code and a sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpError {
    pub code: ErrorCode,
    pub message: String,
}

impl OpError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> OpError {
        OpError {
            code,
            message: message.into(),
        }
    }

    fn io(what: &str, e: &io::Error) -> OpError {
        let message = if e.kind() == io::ErrorKind::CrossesDevices {
            format!("{what}: it is on another file system, and Panda only moves, never copies")
        } else {
            format!("{what}: {e}")
        };
        OpError::new(ErrorCode::Io, message)
    }
}

impl fmt::Display for OpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for OpError {}

/// An existing note or folder that an operation acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Its path in the library, with `/`.
    pub rel: String,
    /// On disk: its folder's real path (symbolic links followed) and its
    /// own name. A symbolic link is the link, never what it points to.
    pub path: PathBuf,
    pub folder: bool,
}

/// Where a note or a folder is to be made, or moved to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// Its path in the library, with `/`.
    pub rel: String,
    /// On disk, as [`Item::path`].
    pub path: PathBuf,
    /// The folders to make first, outermost first.
    make: Vec<PathBuf>,
}

/// The folder part and the name of a path of the library.
pub fn split(rel: &str) -> (&str, &str) {
    rel.rsplit_once('/').unwrap_or(("", rel))
}

/// A new file's path: `rel` with `.md` added to its name when it has no
/// extension that says a kind (`names::note`).
pub fn note_path(rel: &str) -> String {
    match rel.rsplit_once('/') {
        Some((dir, name)) => format!("{dir}/{}", names::note(name)),
        None => names::note(rel),
    }
}

/// Where the document `from` renamed to `to` goes, so that it stays a
/// document: a note as a new note is named ([`note_path`]: `.md` added
/// to a name with no extension that says a kind); a file of text keeps
/// `to` when its name says a kind, and otherwise gets `from`'s extension
/// (`.txt` when `from` has none, as `Makefile`). A name that says another
/// kind changes the document's kind.
pub fn document_path(from: &str, to: &str) -> String {
    match kind_of(from) {
        Some(Kind::Markdown) => note_path(to),
        Some(Kind::Text | Kind::TaskPaper | Kind::Notebook | Kind::Csv)
            if kind_of(to).is_none() =>
        {
            let (_, name) = split(from);
            match name.rsplit_once('.') {
                Some((stem, ext)) if !stem.is_empty() => format!("{to}.{ext}"),
                _ => format!("{to}.txt"),
            }
        }
        _ => to.to_string(),
    }
}

/// Why a file at `from` may not take the path `to` (after
/// [`document_path`]): a notebook's file is JSON and a note's or a text's
/// is its text, so a rename into or out of `.ipynb` would leave a file
/// whose name says what it is not (DESIGN, "Notebooks in the editor").
/// The copies make one from the other ("Save a copy as Markdown", "Save a
/// copy as a notebook"). `None` when the rename may be made.
pub fn kind_change_refused(from: &str, to: &str) -> Option<OpError> {
    let (a, b) = (kind_of(from), kind_of(to));
    let notebook = Some(Kind::Notebook);
    if a == b || (a != notebook && b != notebook) {
        return None;
    }
    let why = if a == notebook {
        "A notebook keeps its .ipynb: its file is JSON. “Save a copy as Markdown” makes a note of its text."
    } else {
        "Only a notebook is named .ipynb: this file is not one. “Save a copy as a notebook” makes one of a note."
    };
    Some(OpError::new(ErrorCode::BadName, why.to_string()))
}

/// `dir/name`, or `name` when `dir` is empty (the library's root), or `dir`
/// when `name` is (the item itself, in [`document_files`]).
pub fn join(dir: &str, name: &str) -> String {
    if name.is_empty() {
        return dir.to_string();
    }
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A part that may not appear in any path an operation is given: empty,
/// `.`, `..`, hidden (the list never shows such a file, and `.panda` and
/// `.git` are not Panda's to change from a page).
fn forbidden_part(part: &str) -> Option<OpError> {
    let hidden = part.is_empty() || part.starts_with('.');
    hidden.then(|| {
        let why = names::check(part).err().unwrap_or_default();
        OpError::new(ErrorCode::BadName, why)
    })
}

impl Library {
    /// The existing note or folder at `rel` (rule 7: its folder must be
    /// inside the library, symbolic links followed), every part of it the
    /// name on disk exactly (`library::lists`).
    ///
    /// Refused for a file opened alone: nothing of its folder is changed;
    /// and in a read-only library (`Library::read_only`): every renaming,
    /// moving, removal and image goes through here.
    pub fn item(&self, rel: &str) -> Result<Item, OpError> {
        if self.is_read_only() {
            return Err(OpError::new(ErrorCode::ReadOnly, crate::library::READ_ONLY));
        }
        if let Some(why) = self.alone("change it there") {
            return Err(OpError::new(ErrorCode::Alone, why));
        }
        if rel.contains(['\\', '\0']) {
            return Err(OpError::new(
                ErrorCode::OutsideLibrary,
                "the path is not inside the library",
            ));
        }
        if let Some(e) = rel.split('/').find_map(forbidden_part) {
            return Err(e);
        }
        let (dir, name) = split(rel);
        let folder = if dir.is_empty() {
            self.root().to_path_buf()
        } else {
            confine(self.root(), dir).map_err(|e| OpError::new(e.code(), format!("{rel}: {e}")))?
        };
        let path = folder.join(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if folder.is_dir() && lists(&folder, name) => Ok(Item {
                rel: rel.to_string(),
                path,
                folder: meta.is_dir(),
            }),
            _ => Err(OpError::new(
                ErrorCode::NotFound,
                format!("{rel} is not there"),
            )),
        }
    }

    /// Where `rel` would be made: every new part of it a name the rules
    /// allow, no sibling with the same name in another case or Unicode
    /// normalization, nothing there, and its folder inside the library
    /// (symbolic links followed). `moving` is the item a rename moves:
    /// it is not counted as a sibling, so that a rename that changes only
    /// the case of a name is allowed.
    ///
    /// Refused for a file opened alone: nothing is made in its folder; and
    /// in a read-only library (`Library::read_only`): every file or folder
    /// made goes through here.
    pub fn target(&self, rel: &str, moving: Option<&Item>) -> Result<Target, OpError> {
        if self.is_read_only() {
            return Err(OpError::new(ErrorCode::ReadOnly, crate::library::READ_ONLY));
        }
        if let Some(why) = self.alone("make files there") {
            return Err(OpError::new(ErrorCode::Alone, why));
        }
        let parts: Vec<&str> = rel.split('/').collect();
        let mut at = self.root().to_path_buf();
        let mut make = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            if let Some(e) = forbidden_part(part) {
                return Err(e);
            }
            let next = at.join(part);
            let last = i + 1 == parts.len();
            if !last && make.is_empty() && lists(&at, part) {
                // an existing folder (a link to one inside the library is
                // one), by its exact name: `SUB` beside `sub` is a new name,
                // which `clash` refuses, even where the file system would
                // answer for `sub`
                let real = paths::real_in(self.root(), &next).map_err(|e| OpError::io(rel, &e))?;
                if !real.starts_with(self.root()) {
                    return Err(OpError::new(
                        ErrorCode::OutsideLibrary,
                        format!("{} leads outside the library", parts[..=i].join("/")),
                    ));
                }
                if !real.is_dir() {
                    return Err(OpError::new(
                        ErrorCode::Exists,
                        format!("{} is a file, not a folder", parts[..=i].join("/")),
                    ));
                }
                at = real;
                continue;
            }
            names::check(part).map_err(|why| OpError::new(ErrorCode::BadName, why))?;
            if make.is_empty() {
                clash(&at, part, moving, &parts[..=i].join("/"))?;
            }
            if last {
                return Ok(Target {
                    rel: rel.to_string(),
                    path: next,
                    make,
                });
            }
            make.push(next.clone());
            at = next;
        }
        Err(OpError::new(ErrorCode::BadName, "a name cannot be empty"))
    }

    /// Makes a file at `rel` holding `text` (`.md` added to its name when
    /// it has no extension that says a kind: [`note_path`]; its folders
    /// made). Returns its path.
    pub fn create_note(&self, rel: &str, text: &str) -> Result<String, OpError> {
        self.create_file(&note_path(rel), text.as_bytes())
    }

    /// Makes a file at `rel` holding `bytes` (its folders made), where
    /// nothing is. Returns its path.
    pub fn create_file(&self, rel: &str, bytes: &[u8]) -> Result<String, OpError> {
        let t = self.target(rel, None)?;
        self.make_folders(&t)?;
        let written = match self.coordinated() {
            None => save::write_new(&t.path, bytes),
            // (its temporary in Panda's own folder, never in the library)
            Some(c) => c.write(&t.path, |at| c.put(at, bytes, true)),
        };
        written.map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => {
                OpError::new(ErrorCode::Exists, format!("{} is already there", t.rel))
            }
            _ => OpError::io(&t.rel, &e),
        })?;
        Ok(t.rel)
    }

    /// Makes a folder at `rel` (and the folders above it). Returns its
    /// path.
    pub fn create_folder(&self, rel: &str) -> Result<String, OpError> {
        let t = self.target(rel, None)?;
        self.make_folders(&t)?;
        self.make_dir(&t.path, false).map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => {
                OpError::new(ErrorCode::Exists, format!("{} is already there", t.rel))
            }
            _ => OpError::io(&t.rel, &e),
        })?;
        sync_parent(&t.path);
        Ok(t.rel)
    }

    /// Copies the file `rel`, as it is on disk, beside itself under the
    /// first free of its copies' names ([`names::copies`]; `taken`: paths
    /// on disk that are not to be used though nothing is there). Returns the
    /// copy's path. A symbolic link to a file of the library is copied as
    /// the file it leads to; one that leads out is refused. A folder is not
    /// copied.
    pub fn duplicate(&self, rel: &str, taken: impl Fn(&Path) -> bool) -> Result<String, OpError> {
        let (source, kind) = self
            .resolve_document(rel)
            .map_err(|e| OpError::new(e.code(), format!("{rel}: {e}")))?;
        let (dir, name) = split(rel);
        // (beside the name listed, not beside what a link leads to)
        let folder = if dir.is_empty() {
            self.root().to_path_buf()
        } else {
            confine(self.root(), dir).map_err(|e| OpError::new(e.code(), format!("{rel}: {e}")))?
        };
        // the folder's names, as a file system that ignores case has them
        let mut there: HashSet<String> = fs::read_dir(&folder)
            .map_err(|e| OpError::io(rel, &e))?
            .flatten()
            .map(|e| names::key(&e.file_name().to_string_lossy()))
            .collect();
        // a file of text that its whole name says is one (`Makefile`) is
        // `Makefile copy.txt`, so that it stays listed
        let listed = names::copies(name, "")
            .next()
            .is_some_and(|copy| kind_of(&copy) == Some(kind));
        let end = if listed { "" } else { ".txt" };
        for copy in names::copies(name, end) {
            if there.contains(&names::key(&copy)) {
                continue;
            }
            let t = self.target(&join(dir, &copy), None)?;
            if taken(&t.path) {
                continue;
            }
            let written = match self.coordinated() {
                None => save::copy_new(&source, &t.path),
                // (the system's coordination takes whole files: read within
                // the cap, written through Panda's own folder)
                Some(c) => {
                    let bytes = c
                        .read(&source, read_capped)
                        .map_err(|e| OpError::io(rel, &e))?;
                    c.write(&t.path, |at| c.put(at, &bytes, true))
                }
            };
            match written {
                Ok(()) => return Ok(t.rel),
                // (made by another program since the folder was read)
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    there.insert(names::key(&copy));
                }
                Err(e) => return Err(OpError::io(rel, &e)),
            }
        }
        Err(OpError::new(
            ErrorCode::Exists,
            format!("no free name for a copy of {rel}"),
        ))
    }

    /// Moves `item` to `to` (from [`Library::target`] with `moving` this
    /// item): one rename of the file system, its folders made first. A
    /// new name that differs only by case or normalization goes through a
    /// hidden name (`save::rename_via_temporary`).
    pub fn move_item(&self, item: &Item, to: &Target) -> Result<(), OpError> {
        if to.path == item.path {
            return Err(OpError::new(
                ErrorCode::BadRequest,
                "the new path is the old one",
            ));
        }
        if item.folder && to.path.starts_with(&item.path) {
            return Err(OpError::new(
                ErrorCode::BadRequest,
                format!("{} cannot be moved into itself", item.rel),
            ));
        }
        self.make_folders(to)?;
        let same_name = item.path.parent() == to.path.parent()
            && names::key(&name_of(&item.path)) == names::key(&name_of(&to.path));
        let rename = |from: &Path, to: &Path| {
            if same_name {
                save::rename_via_temporary(from, to)
            } else {
                // never over something made since the target was checked
                save::rename_new(from, to)
            }
        };
        let moved = match self.coordinated() {
            None => rename(&item.path, &to.path),
            Some(c) => c.moving(&item.path, &to.path, rename),
        };
        moved.map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => {
                OpError::new(ErrorCode::Exists, format!("{} is already there", to.rel))
            }
            _ => OpError::io(&item.rel, &e),
        })?;
        sync_parent(&item.path);
        sync_parent(&to.path);
        Ok(())
    }

    /// Moves `item` to the trash, with everything under it: to
    /// `.panda/trash/TIME/` and its path in the library, `TIME` the moment
    /// (UTC, to the millisecond, made unique), so that nothing in the
    /// trash is ever replaced. Returns where it went, as a path of the
    /// library and on disk.
    pub fn trash(&self, item: &Item) -> Result<(String, PathBuf), OpError> {
        // A `.panda` or a trash that is a link out of the library is refused,
        // before anything is made through it, and checked again after.
        let trash = self.root().join(TRASH);
        let outside = || {
            OpError::new(
                ErrorCode::OutsideLibrary,
                format!("{TRASH} leads outside the library"),
            )
        };
        if !paths::stays_on_disk(self.root(), &trash) {
            return Err(outside());
        }
        let to_be =
            crate::settings::canonical_to_be(&trash).map_err(|e| OpError::new(ErrorCode::Io, e))?;
        if !to_be.starts_with(self.root()) {
            return Err(outside());
        }
        self.make_dir(&trash, true)
            .map_err(|e| OpError::io(TRASH, &e))?;
        let real = paths::real_in(self.root(), &trash).map_err(|e| OpError::io(TRASH, &e))?;
        if !real.starts_with(self.root()) {
            return Err(outside());
        }
        // (a library made before the ignore file was: it gets one now)
        if let Some(panda) = real.parent() {
            crate::settings::ignore_trash(panda, self.coordinated());
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let base = format!("{}.{:03}", utc(now.as_secs()), now.subsec_millis());
        let mut stamp = base.clone();
        for i in 2.. {
            match self.make_dir(&real.join(&stamp), false) {
                Ok(()) => break,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => stamp = format!("{base} {i}"),
                Err(e) => return Err(OpError::io(TRASH, &e)),
            }
        }
        let mut dest = real.join(&stamp);
        dest.extend(item.rel.split('/'));
        if let Some(dir) = dest.parent() {
            self.make_dir(dir, true)
                .map_err(|e| OpError::io(TRASH, &e))?;
        }
        let moved = match self.coordinated() {
            None => save::rename(&item.path, &dest),
            // (a move: the item goes on, in the trash; other programs'
            // references follow it there)
            Some(c) => c.moving(&item.path, &dest, save::rename),
        };
        moved.map_err(|e| OpError::io(&item.rel, &e))?;
        sync_parent(&item.path);
        sync_parent(&dest);
        Ok((format!("{TRASH}/{stamp}/{}", item.rel), dest))
    }

    /// Makes the folder `dir` (`all`: and the folders above it, none an
    /// error when it is there), inside a coordinated write when the
    /// library is coordinated.
    fn make_dir(&self, dir: &Path, all: bool) -> io::Result<()> {
        let make = |dir: &Path| {
            if all {
                fs::create_dir_all(dir)
            } else {
                fs::create_dir(dir)
            }
        };
        match self.coordinated() {
            None => make(dir),
            Some(_) if all && dir.is_dir() => Ok(()),
            Some(c) => c.write(dir, make),
        }
    }

    /// Makes a target's new folders, outermost first, and checks again
    /// that its folder is inside the library.
    fn make_folders(&self, t: &Target) -> Result<(), OpError> {
        for dir in &t.make {
            match self.make_dir(dir, false) {
                Ok(()) => sync_parent(dir),
                // (made by something else meanwhile; not a folder found
                // there by another of its names, Windows' short one)
                Err(e)
                    if e.kind() == io::ErrorKind::AlreadyExists
                        && dir.is_dir()
                        && dir.parent().is_some_and(|d| lists(d, &name_of(dir))) => {}
                Err(e) => return Err(OpError::io(&t.rel, &e)),
            }
        }
        let inside = t
            .path
            .parent()
            .and_then(|d| paths::real_in(self.root(), d).ok())
            .is_some_and(|d| d.starts_with(self.root()));
        if inside {
            Ok(())
        } else {
            Err(OpError::new(
                ErrorCode::OutsideLibrary,
                format!("{} is not inside the library", t.rel),
            ))
        }
    }
}

/// Refuses `name` in the folder `dir` when a sibling has it already, or
/// has the same name in another case or Unicode normalization (one name
/// on macOS and Windows). `moving` is not a sibling.
fn clash(dir: &Path, name: &str, moving: Option<&Item>, rel: &str) -> Result<(), OpError> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    let key = names::key(name);
    for entry in entries.flatten() {
        let other = entry.file_name().to_string_lossy().into_owned();
        if names::key(&other) != key || moving.is_some_and(|m| m.path == entry.path()) {
            continue;
        }
        return Err(if other == name {
            OpError::new(ErrorCode::Exists, format!("{rel} is already there"))
        } else {
            OpError::new(
                ErrorCode::BadName,
                format!(
                    "{name:?} differs from {other:?}, already in that folder, only by case or \
                     by the way its letters are encoded: on macOS and Windows they are one name"
                ),
            )
        });
    }
    Ok(())
}

/// Flushes the folder of `path`, so that a rename survives a crash. (A
/// failure is not the operation's: the rename is done.)
fn sync_parent(path: &Path) {
    if let Some(dir) = path.parent() {
        let _ = save::sync_dir(dir);
    }
}

/// The documents at `path` (a file) or under it (a folder), as the list
/// has them (`kind::kind_of`; no file of text under a folder of
/// dependencies), each as its path relative to `path` (`""` for `path`
/// itself) and on disk. `rel` is `path`'s path in the library (or in the
/// trash: what follows `.panda/trash/TIME/`). Regular files only: a
/// symbolic link is moved as a link and not read. Hidden names are
/// skipped, as the list skips them.
pub fn document_files(path: &Path, rel: &str) -> Vec<(String, PathBuf)> {
    let listed = |inner: &str| {
        let whole = join(rel, inner);
        match kind_of(&whole) {
            Some(Kind::Markdown) => true,
            Some(_) => !under_dependencies(split(&whole).0),
            None => false,
        }
    };
    let mut out = Vec::new();
    let Ok(meta) = fs::symlink_metadata(path) else {
        return out;
    };
    if meta.is_symlink() {
        return out;
    }
    if meta.is_file() {
        if listed("") {
            out.push((String::new(), path.to_path_buf()));
        }
        return out;
    }
    let mut folders = vec![(String::new(), path.to_path_buf())];
    while let Some((prefix, dir)) = folders.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let rel = join(&prefix, &name);
            if kind.is_dir() {
                folders.push((rel, entry.path()));
            } else if kind.is_file() && listed(&rel) {
                out.push((rel, entry.path()));
            }
        }
    }
    out.sort();
    out
}

/// `YYYY-MM-DD HH-MM-SS` in UTC: names of a conflict's copy and of the
/// trash's folders (no `:`, which Windows refuses).
pub fn utc(secs: u64) -> String {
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
    fn a_notebook_stays_a_notebook() {
        // renamed with no extension, it keeps its own
        assert_eq!(document_path("d/run.ipynb", "d/go"), "d/go.ipynb");
        assert_eq!(document_path("d/run.ipynb", "d/go.ipynb"), "d/go.ipynb");
        for (from, to) in [
            ("a.ipynb", "a.md"),
            ("a.md", "a.ipynb"),
            ("a.py", "a.ipynb"),
            ("a.ipynb", "a.py"),
        ] {
            let e = kind_change_refused(from, to).expect(to);
            assert_eq!(e.code, ErrorCode::BadName, "{from} {to}");
        }
        assert!(kind_change_refused("a.ipynb", "b.ipynb").is_none());
        assert!(kind_change_refused("a.md", "a.py").is_none());
        assert!(kind_change_refused("a.md", "b.md").is_none());
    }
}
