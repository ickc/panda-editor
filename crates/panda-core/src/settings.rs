//! A library's settings file and the data folder its history lives in
//! (DESIGN.md, decision 3, and "The data folder").
//!
//! The settings file, `.panda/library.toml` in the library, holds the library's
//! identifier (made once, at random) and its reading format. It travels
//! with the library (a sync service copies it to every device), so each
//! device finds the library's history in its own data folder by the same
//! identifier. The database itself never goes in the library: a synced
//! folder would corrupt a live database.

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::coordinated::Coordinated;
use crate::paths;
use crate::private;
use crate::render::DEFAULT_FORMAT;
use crate::save;

/// Relative to the library's root. (The list skips names that begin with
/// `.`, so it is never offered for editing.)
pub const SETTINGS_FILE: &str = ".panda/library.toml";

/// The settings file's name until 2026-11-30, when a library was called a
/// vault. A folder that has only this one is read by it, and the file is
/// renamed to [`SETTINGS_FILE`] (unchanged: the same identifier, so the
/// same history) when the folder is next opened for writing; a folder
/// that cannot be written keeps it, read as it is. When both are there,
/// [`SETTINGS_FILE`] is read and this one is left alone.
pub const OLD_SETTINGS_FILE: &str = ".panda/vault.toml";

/// Whether the folder `root` has a settings file, by either name.
pub fn has_file(root: &Path) -> bool {
    root.join(SETTINGS_FILE).is_file() || root.join(OLD_SETTINGS_FILE).is_file()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Names the library's folder in the data folder: letters, digits, `-`
    /// and `_` only.
    pub id: String,
    /// The file the settings were read from, relative to the root
    /// ([`SETTINGS_FILE`], or [`OLD_SETTINGS_FILE`] where it is still
    /// there by that name), for what the person is told.
    pub file: &'static str,
    /// pandadown's name of the reading format (checked by the renderer).
    pub format: String,
    /// `format_on_save` (DESIGN, "Formatting"): whether Save formats a note
    /// of this library, over the person's own setting; `None` when the
    /// file does not say (or says something else than "on" or "off",
    /// which is told in `notes`).
    pub format_on_save: Option<crate::user::OnOff>,
    /// What the person should be told: the file could not be read or
    /// written, and what was done instead.
    pub notes: Vec<String>,
}

#[derive(Deserialize)]
struct SettingsFile {
    id: Option<String>,
    format: Option<String>,
    format_on_save: Option<toml::Value>,
}

/// An identifier from the settings file: it becomes a folder's name, so
/// nothing that could leave the data folder or surprise a file system.
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// 128 random bits, as hexadecimal.
pub fn random_id() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(hex(&bytes))
}

/// The identifier of a library whose settings file cannot be written: from
/// its path, so that it is the same at every start on this device.
pub fn path_id(root: &Path) -> String {
    let digest = Sha256::digest(root.as_os_str().as_encoded_bytes());
    format!("path-{}", &hex(&digest)[..32])
}

/// The settings of a file opened alone (`Library::open_lone`): its folder's
/// `.panda` is neither read nor made (in macOS's sandbox it cannot even be
/// read), so the identifier comes from the file's path and the format is
/// the default. So too for a read-only library (`Library::read_only`: the
/// manual), given its folder: nothing is made in it.
pub fn lone(file: &Path) -> Settings {
    Settings {
        id: path_id(file),
        file: SETTINGS_FILE,
        format: DEFAULT_FORMAT.to_string(),
        format_on_save: None,
        notes: Vec::new(),
    }
}

const NEW_FILE: &str = "\
# Panda’s settings for this library.
#
# id ties the library to its history, which each device keeps in its own
# data folder, never in the library. Keep it when the library is copied or
# synced; a new id starts a new history.
#
# format is how Markdown is read: pandadown’s pfm, with extensions added
# (+name) or removed (-name), for example pfm+wikilinks_title_after_pipe.
#
# format_on_save = \"on\" makes Save (Cmd-S) format a note of this library,
# whatever the person’s own setting; \"off\" keeps it from doing so.
";

/// Reads the library's settings, making the file if there is none. Never
/// fails: what goes wrong is said in `notes`, and the identifier then comes
/// from the library's path.
pub fn load(root: &Path) -> Settings {
    read(root, true, None)
}

/// As [`load`], each read and write in the library through the system's
/// file coordination when `coordinated` (DESIGN, "Coordinated reads and
/// saves"): the settings file read in a coordinated read, made (and the
/// `.panda` folder, and its `.gitignore`) in coordinated writes through
/// Panda's own folder, an old one renamed in a coordinated move.
pub fn load_coordinated(root: &Path, coordinated: Option<&Coordinated>) -> Settings {
    read(root, true, coordinated)
}

/// As [`load`], but never writes to the library: with no settings file, the
/// identifier is the one from the library's path, which is what a server
/// that could not make the file used (`panda export-git`, which only
/// reads).
pub fn peek(root: &Path) -> Settings {
    read(root, false, None)
}

fn read(root: &Path, make: bool, c: Option<&Coordinated>) -> Settings {
    let (read, name) = read_file(root, make, c);
    let mut notes = Vec::new();
    let fallback = |notes: &mut Vec<String>, why: String| {
        notes.push(format!(
            "{why}; the library’s history is tied to its path on this device"
        ));
        path_id(root)
    };
    let mut format_on_save = None;
    let (id, format) = match read {
        Ok(text) => match toml::from_str::<SettingsFile>(&text) {
            Ok(s) => {
                format_on_save = match s.format_on_save {
                    None => None,
                    Some(toml::Value::String(w)) if w == "on" => Some(crate::user::OnOff::On),
                    Some(toml::Value::String(w)) if w == "off" => Some(crate::user::OnOff::Off),
                    Some(v) => {
                        notes.push(format!(
                            "{name}: format_on_save is {v}; it takes \"on\" or \"off\", so the \
                             person’s own setting is followed"
                        ));
                        None
                    }
                };
                let id = match s.id {
                    Some(id) if valid_id(&id) => id,
                    Some(_) => fallback(
                        &mut notes,
                        format!("{name}: id must be 1 to 64 letters, digits, - or _"),
                    ),
                    None => fallback(&mut notes, format!("{name} has no id")),
                };
                (id, s.format)
            }
            Err(e) => (
                fallback(
                    &mut notes,
                    format!("{name} could not be read: {}", e.message()),
                ),
                None,
            ),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound && !make => (
            fallback(&mut notes, format!("the library has no {SETTINGS_FILE}")),
            None,
        ),
        Err(e) if e.kind() == io::ErrorKind::NotFound => match create(root, c) {
            Ok(id) => (id, None),
            Err(e) => (
                fallback(
                    &mut notes,
                    format!("the folder cannot be written ({e}), so {SETTINGS_FILE} was not made"),
                ),
                None,
            ),
        },
        Err(e) => (
            fallback(&mut notes, format!("{name} could not be read: {e}")),
            None,
        ),
    };
    Settings {
        id,
        file: name,
        format: format.unwrap_or_else(|| DEFAULT_FORMAT.to_string()),
        format_on_save,
        notes,
    }
}

/// The settings file's text, and its name: [`SETTINGS_FILE`], or, when
/// only the old one is there, [`OLD_SETTINGS_FILE`], renamed to the new
/// name first when `make` (it is the new one's then). Not found (by either
/// name): the new name's error.
fn read_file(
    root: &Path,
    make: bool,
    c: Option<&Coordinated>,
) -> (io::Result<String>, &'static str) {
    let read = |file: &Path| match c {
        // (`.panda` a link to a server: not followed)
        None if !paths::stays_on_disk(root, file) => {
            Err(io::Error::other("it leads to another disk or a server"))
        }
        None => fs::read_to_string(file),
        Some(c) => c.read(file, |at| fs::read_to_string(at)),
    };
    match read(&root.join(SETTINGS_FILE)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            match read(&root.join(OLD_SETTINGS_FILE)) {
                Err(old) if old.kind() == io::ErrorKind::NotFound => (Err(e), SETTINGS_FILE),
                Ok(text) if make && rename_old(root, c) => (Ok(text), SETTINGS_FILE),
                old => (old, OLD_SETTINGS_FILE),
            }
        }
        read => (read, SETTINGS_FILE),
    }
}

/// Renames [`OLD_SETTINGS_FILE`] to [`SETTINGS_FILE`] (one rename: the
/// file is never seen half written, nor by neither name), when `.panda` is
/// the library's own folder and the new name is not taken. Whether it was:
/// a folder that cannot be written keeps the old name, and nothing is said
/// (it is read by that name as well).
fn rename_old(root: &Path, c: Option<&Coordinated>) -> bool {
    let own = paths::real_in(root, &root.join(".panda")).is_ok_and(|d| d.starts_with(root));
    let new = root.join(SETTINGS_FILE);
    if !own || new.exists() {
        return false;
    }
    let old = root.join(OLD_SETTINGS_FILE);
    match c {
        None => crate::save::rename(&old, &new).is_ok(),
        Some(c) => c.moving(&old, &new, crate::save::rename).is_ok(),
    }
}

/// Makes the settings file with a new identifier.
fn create(root: &Path, c: Option<&Coordinated>) -> io::Result<String> {
    let id = random_id()?;
    let dir = own_folder(root, c)?;
    let text = format!("{NEW_FILE}\nid = \"{id}\"\nformat = \"{DEFAULT_FORMAT}\"\n");
    let file = root.join(SETTINGS_FILE);
    match c {
        None => save::write_atomic(&file, text.as_bytes())?,
        Some(c) => c.write(&file, |at| c.put(at, text.as_bytes(), false))?,
    }
    ignore_trash(&dir, c);
    Ok(id)
}

/// The largest file of Panda's own in a library that is read.
const OWN_MAX: u64 = 1 << 20;

/// A file of the library's `.panda` folder beside the settings (the
/// plugins'), as they are read: never through a link that leaves the
/// library's disk. `None`: there is none.
pub fn read_own(root: &Path, name: &str, c: Option<&Coordinated>) -> io::Result<Option<String>> {
    let file = root.join(".panda").join(name);
    let get = |at: &Path| {
        let mut text = String::new();
        io::Read::read_to_string(
            &mut io::Read::take(fs::File::open(at)?, OWN_MAX + 1),
            &mut text,
        )?;
        match text.len() as u64 > OWN_MAX {
            true => Err(io::Error::other("it is too large")),
            false => Ok(text),
        }
    };
    let read = match c {
        None if !paths::stays_on_disk(root, &file) => {
            Err(io::Error::other("it leads to another disk or a server"))
        }
        None => get(&file),
        Some(c) => c.read(&file, get),
    };
    match read {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Writes one, whole or not at all, making the folder when there is none.
pub fn write_own(root: &Path, name: &str, text: &str, c: Option<&Coordinated>) -> io::Result<()> {
    let dir = own_folder(root, c)?;
    let file = dir.join(name);
    match c {
        None => save::write_atomic(&file, text.as_bytes()),
        Some(c) => c.write(&file, |at| c.put(at, text.as_bytes(), false)),
    }?;
    ignore_trash(&dir, c);
    Ok(())
}

/// The library's `.panda` folder, made when there is none.
fn own_folder(root: &Path, c: Option<&Coordinated>) -> io::Result<PathBuf> {
    let dir = root.join(".panda");
    match c {
        None => fs::create_dir_all(&dir)?,
        Some(_) if dir.is_dir() => {}
        Some(c) => c.write(&dir, |at| fs::create_dir_all(at))?,
    }
    // (the folder must still be the library's: not a symbolic link out)
    if !paths::real_in(root, &dir)?.starts_with(root) {
        return Err(io::Error::other(".panda leads out of the library"));
    }
    Ok(dir)
}

/// Git's ignore file of the library's `.panda` folder (which the caller has
/// checked to be the library's own): the trash holds the notes removed, which
/// are not for a repository, while the settings file beside it is. Made
/// when there is none; whatever is there is left as it is (so a person's
/// own, and a link, are never written through). Not being able to make it
/// stops nothing.
pub(crate) fn ignore_trash(panda: &Path, coordinated: Option<&Coordinated>) {
    use io::Write as _;
    const TEXT: &[u8] =
        b"# Panda's trash holds the notes removed in Panda: not for a repository.\n\
              # (library.toml beside it is: it names the library, so that its history is found.)\n\
              trash/\n";
    let file = panda.join(".gitignore");
    if let Some(c) = coordinated {
        // (made where nothing is, through Panda's own folder)
        let _ = c.write(&file, |at| c.put(at, TEXT, true));
        return;
    }
    let made = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file);
    if let Ok(mut file) = made {
        let _ = file.write_all(TEXT);
    }
}

/// The platform's place for an application's data, with `panda` in it:
/// `$XDG_DATA_HOME/panda` or `~/.local/share/panda` on Linux and other
/// Unix systems, `~/Library/Application Support/panda` on macOS and iOS,
/// `%LOCALAPPDATA%\panda` on Windows (the local one: a database is not
/// roamed).
pub fn default_data_dir() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")?
    } else if cfg!(any(target_os = "macos", target_os = "ios")) {
        // (iOS: HOME is the application's container, as in macOS's sandbox)
        var("HOME")?.join("Library/Application Support")
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share")))?
    };
    Some(base.join("panda"))
}

/// The canonical form of `path`, which may not exist yet: its nearest
/// existing ancestor made canonical (symbolic links followed), and the
/// rest, which may not hold `..`.
pub(crate) fn canonical_to_be(path: &Path) -> Result<PathBuf, String> {
    let path = std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut rest = Vec::new();
    let mut at = path.as_path();
    loop {
        match paths::real(at) {
            Ok(c) => {
                let mut out = c;
                for part in rest.iter().rev() {
                    out.push(part);
                }
                return Ok(out);
            }
            Err(_) => {
                let name = match at.components().next_back() {
                    Some(Component::Normal(n)) => n,
                    _ => {
                        return Err(format!(
                            "{}: give the data folder without `..` in its new part",
                            path.display()
                        ));
                    }
                };
                rest.push(name.to_os_string());
                at = at
                    .parent()
                    .ok_or_else(|| format!("{}: no folder of it exists", path.display()))?;
            }
        }
    }
}

/// Why a data folder and a library cannot go together: one is inside the
/// other (or they are one folder), after symbolic links are followed.
fn refuse_nesting(data: &Path, library: &Path) -> Result<(), String> {
    if data == library {
        return Err(format!(
            "the data folder {} is the library itself: the history database must not be in the \
             library (a synced library would copy a live database and corrupt it). Give another \
             folder with --data.",
            data.display()
        ));
    }
    if data.starts_with(library) {
        return Err(format!(
            "the data folder {} is inside the library {}: the history database must not be in \
             the library (a synced library would copy a live database and corrupt it). Give a \
             folder outside it with --data.",
            data.display(),
            library.display()
        ));
    }
    if library.starts_with(data) {
        return Err(format!(
            "the library {} is inside the data folder {}: the data folder is the application’s \
             own, and a library inside it would mix documents with databases. Give a data folder \
             outside the library with --data.",
            library.display(),
            data.display()
        ));
    }
    Ok(())
}

/// Why there is no folder for the library's history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataDirError {
    /// The data folder and the library are nested, or one folder: the
    /// server must not start (decision 3).
    Refused(String),
    /// The folder could not be made or read: the server runs with its
    /// history in memory.
    Io(String),
}

impl std::fmt::Display for DataDirError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DataDirError::Refused(m) | DataDirError::Io(m) => f.write_str(m),
        }
    }
}

/// The database's file in a library's folder of the data folder.
pub const HISTORY_FILE: &str = "history.sqlite";

/// Which folder of the data folder `data` holds the history of the library
/// at `library` (canonical) whose identifier is `id`, and what the person
/// should be told. Nothing is made.
///
/// It is `data/ID`, whose database records the root it belongs to, unless
/// that database records another root that is still a library with this
/// identifier: then this folder is a copy of that library (or a folder
/// shipped with its identifier), and it has a history of its own,
/// `data/ID.HASH` (`HASH` from its root's path; `.` is in no identifier,
/// so no library's own folder can be named so). A recorded root that is
/// gone, or is no longer a library with this identifier, is a library that
/// was moved: `data/ID`, which then adopts the new root
/// ([`crate::history::History::adopt_root`]); so does a database made
/// before roots were recorded.
pub fn history_folder(data: &Path, library: &Path, id: &str) -> (PathBuf, Option<String>) {
    let main = data.join(id);
    let recorded = main
        .join(HISTORY_FILE)
        .is_file()
        .then(|| crate::history::History::open_read_only(&main.join(HISTORY_FILE)).ok())
        .flatten()
        .and_then(|h| h.root().ok().flatten());
    let Some(recorded) = recorded else {
        return (main, None);
    };
    let other_library = recorded != library && has_file(&recorded) && peek(&recorded).id == id;
    if !other_library {
        return (main, None);
    }
    let digest = Sha256::digest(library.as_os_str().as_encoded_bytes());
    let copy = data.join(format!("{id}.{}", &hex(&digest)[..16]));
    let note = (!copy.join(HISTORY_FILE).exists()).then(|| {
        format!(
            "this folder has the identifier of the library at {} ({SETTINGS_FILE}): it is taken \
             for a copy of it, and keeps a history of its own. To make it a library of its own \
             for good, give it a new id there",
            recorded.display()
        )
    });
    (copy, note)
}

/// The folder of this library's history in the data folder `data` (made if
/// missing), as [`history_folder`] chooses it, and what the person should
/// be told. `library` must be canonical. Refused when the data folder is
/// inside the library, the library inside the data folder, or both are one
/// folder (decision 3: the database never lives in the library).
pub fn library_data_dir(
    data: &Path,
    library: &Path,
    id: &str,
) -> Result<(PathBuf, Option<String>), DataDirError> {
    use DataDirError::{Io, Refused};
    if !valid_id(id) {
        return Err(Io(format!("{id:?} is not a library identifier")));
    }
    // checked before anything is made, so that a refused folder is not
    // created inside the library...
    let to_be = canonical_to_be(data).map_err(Refused)?;
    refuse_nesting(&to_be, library).map_err(Refused)?;
    let open = private::make_folder(&to_be).map_err(|e| Io(format!("{}: {e}", to_be.display())))?;
    // ...and again once it exists (a symbolic link made meanwhile)
    let data = paths::real(&to_be).map_err(|e| Io(format!("{}: {e}", to_be.display())))?;
    refuse_nesting(&data, library).map_err(Refused)?;
    let (dir, note) = history_folder(&data, library, id);
    let own =
        private::make_library_folder(&dir).map_err(|e| Io(format!("{}: {e}", dir.display())))?;
    Ok((dir, note.or(open).or(own)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_of_pandas_own_in_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        assert_eq!(read_own(&root, "pixi.toml", None).unwrap(), None);
        write_own(&root, "pixi.toml", "a = 1\n", None).unwrap();
        write_own(&root, "pixi.toml", "a = 2\n", None).unwrap();
        assert_eq!(
            read_own(&root, "pixi.toml", None).unwrap().unwrap(),
            "a = 2\n"
        );
        assert!(root.join(".panda/.gitignore").is_file());
        fs::write(root.join(".panda/big"), " ".repeat(2 << 20)).unwrap();
        assert!(read_own(&root, "big", None).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn never_written_through_a_link_out() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let (library, out) = (root.join("library"), root.join("out"));
        fs::create_dir_all(&library).unwrap();
        fs::create_dir_all(&out).unwrap();
        std::os::unix::fs::symlink(&out, library.join(".panda")).unwrap();
        assert!(write_own(&library, "pixi.toml", "x", None).is_err());
        assert!(!out.join("pixi.toml").exists());
    }
    use crate::test_system::{Access, access};

    #[test]
    fn made_once_then_read() {
        let v = tempfile::tempdir().unwrap();
        let root = crate::paths::real(v.path()).unwrap();
        let s = load(&root);
        assert!(s.notes.is_empty(), "{:?}", s.notes);
        assert_eq!(s.id.len(), 32);
        assert_eq!(s.format, "pfm");
        assert_eq!(load(&root), s);
        fs::write(
            root.join(SETTINGS_FILE),
            "id = \"abc\"\nformat = \"pfm+wikilinks_title_after_pipe\"\n",
        )
        .unwrap();
        let s = load(&root);
        assert_eq!(
            (s.id.as_str(), s.format.as_str()),
            ("abc", "pfm+wikilinks_title_after_pipe")
        );
    }

    /// The library's `.panda` gets Git's ignore file for the trash, once: a
    /// person's own stays, and a link there is not written through.
    #[test]
    fn the_trash_is_ignored_by_git() {
        let v = tempfile::tempdir().unwrap();
        let root = crate::paths::real(v.path()).unwrap();
        load(&root);
        let ignore = root.join(".panda/.gitignore");
        let text = fs::read_to_string(&ignore).unwrap();
        assert!(text.lines().any(|l| l == "trash/"), "{text}");
        assert!(
            !text
                .lines()
                .any(|l| l.contains("library.toml") && !l.starts_with('#'))
        );
        // a person's own is left as it is
        fs::write(&ignore, "mine\n").unwrap();
        ignore_trash(&root.join(".panda"), None);
        assert_eq!(fs::read_to_string(&ignore).unwrap(), "mine\n");
        // a link in its place, even one to nothing, is not written through
        {
            fs::remove_file(&ignore).unwrap();
            let outside = tempfile::tempdir().unwrap();
            let target = outside.path().join("elsewhere");
            crate::test_system::symlink(&target, &ignore);
            ignore_trash(&root.join(".panda"), None);
            assert!(!target.exists());
        }
    }

    /// A new folder gets the settings file by its new name only.
    #[test]
    fn a_new_folder_gets_the_new_name() {
        let v = tempfile::tempdir().unwrap();
        let root = crate::paths::real(v.path()).unwrap();
        let s = load(&root);
        assert_eq!(s.file, SETTINGS_FILE);
        assert!(root.join(SETTINGS_FILE).is_file());
        assert!(!root.join(OLD_SETTINGS_FILE).exists());
        assert!(has_file(&root));
    }

    /// A folder with the old name only: read by it; renamed, unchanged,
    /// when it is loaded (not when peeked at).
    #[test]
    fn the_old_name_is_read_and_renamed() {
        let v = tempfile::tempdir().unwrap();
        let root = crate::paths::real(v.path()).unwrap();
        fs::create_dir(root.join(".panda")).unwrap();
        let text = "# mine\nid = \"old-id\"\nformat = \"pfm+wikilinks_title_after_pipe\"\n";
        fs::write(root.join(OLD_SETTINGS_FILE), text).unwrap();
        assert!(has_file(&root));
        let peeked = peek(&root);
        assert_eq!(
            (peeked.id.as_str(), peeked.file),
            ("old-id", OLD_SETTINGS_FILE)
        );
        assert!(peeked.notes.is_empty(), "{:?}", peeked.notes);
        assert!(!root.join(SETTINGS_FILE).exists());
        let s = load(&root);
        assert_eq!(
            (s.id.as_str(), s.format.as_str(), s.file),
            ("old-id", "pfm+wikilinks_title_after_pipe", SETTINGS_FILE)
        );
        assert!(s.notes.is_empty(), "{:?}", s.notes);
        assert_eq!(fs::read_to_string(root.join(SETTINGS_FILE)).unwrap(), text);
        assert!(!root.join(OLD_SETTINGS_FILE).exists());
        // (no ignore file made: only a new settings file brings one)
        assert!(!root.join(".panda/.gitignore").exists());
        assert_eq!(load(&root), s);
        // a bad old file is renamed as it is, and said by its new name
        fs::remove_file(root.join(SETTINGS_FILE)).unwrap();
        fs::write(root.join(OLD_SETTINGS_FILE), "id = 7").unwrap();
        let s = load(&root);
        assert_eq!(s.id, path_id(&root));
        assert!(s.notes[0].starts_with(SETTINGS_FILE), "{:?}", s.notes);
        assert_eq!(
            fs::read_to_string(root.join(SETTINGS_FILE)).unwrap(),
            "id = 7"
        );
    }

    /// Both names: the new one is read, the old one left alone.
    #[test]
    fn with_both_names_the_new_one_is_read() {
        let v = tempfile::tempdir().unwrap();
        let root = crate::paths::real(v.path()).unwrap();
        fs::create_dir(root.join(".panda")).unwrap();
        fs::write(root.join(OLD_SETTINGS_FILE), "id = \"old\"\n").unwrap();
        fs::write(root.join(SETTINGS_FILE), "id = \"new\"\n").unwrap();
        assert_eq!(load(&root).id, "new");
        assert_eq!(peek(&root).id, "new");
        assert_eq!(
            fs::read_to_string(root.join(OLD_SETTINGS_FILE)).unwrap(),
            "id = \"old\"\n"
        );
    }

    /// A folder that cannot be written keeps the old name, read by it, and
    /// nothing is said.
    #[test]
    fn an_old_name_that_cannot_be_renamed_is_read() {
        let v = tempfile::tempdir().unwrap();
        let root = crate::paths::real(v.path()).unwrap();
        let panda = root.join(".panda");
        fs::create_dir(&panda).unwrap();
        fs::write(root.join(OLD_SETTINGS_FILE), "id = \"kept\"\n").unwrap();
        access(&panda, Access::ReadOnly);
        let s = load(&root);
        let renamed = root.join(SETTINGS_FILE).exists();
        access(&panda, Access::Mine);
        // (as root, permissions do not stop the rename: nothing to test)
        if renamed {
            return;
        }
        assert_eq!((s.id.as_str(), s.file), ("kept", OLD_SETTINGS_FILE));
        assert!(s.notes.is_empty(), "{:?}", s.notes);
        assert!(root.join(OLD_SETTINGS_FILE).is_file());
    }

    /// A `.panda` that leads out of the folder: the old file there is read
    /// (as before the rename) but not renamed through the link.
    #[test]
    fn an_old_name_through_a_link_out_is_not_renamed() {
        let v = tempfile::tempdir().unwrap();
        let root = crate::paths::real(v.path()).unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("vault.toml"), "id = \"out\"\n").unwrap();
        crate::test_system::symlink(outside.path(), root.join(".panda"));
        assert_eq!(load(&root).id, "out");
        assert!(outside.path().join("vault.toml").is_file());
        assert!(!outside.path().join("library.toml").exists());
    }

    #[test]
    fn peek_never_makes_the_file() {
        let v = tempfile::tempdir().unwrap();
        let root = crate::paths::real(v.path()).unwrap();
        let s = peek(&root);
        assert_eq!(s.id, path_id(&root));
        assert!(s.notes[0].contains("has no"), "{:?}", s.notes);
        assert!(!root.join(".panda").exists());
        let made = load(&root);
        assert_eq!(peek(&root).id, made.id);
    }

    #[test]
    fn a_bad_file_is_reported_not_fatal() {
        let v = tempfile::tempdir().unwrap();
        let root = crate::paths::real(v.path()).unwrap();
        fs::create_dir(root.join(".panda")).unwrap();
        for bad in ["id = ", "id = \"../../etc\"", "format = \"pfm\"", "id = 7"] {
            fs::write(root.join(SETTINGS_FILE), bad).unwrap();
            let s = load(&root);
            assert_eq!(s.id, path_id(&root), "{bad}");
            assert_eq!(s.notes.len(), 1, "{bad}");
        }
        // and the file is left as the person wrote it
        assert_eq!(
            fs::read_to_string(root.join(SETTINGS_FILE)).unwrap(),
            "id = 7"
        );
    }

    #[test]
    fn a_read_only_library_gets_an_identifier_from_its_path() {
        let v = tempfile::tempdir().unwrap();
        let root = crate::paths::real(v.path()).unwrap();
        access(&root, Access::ReadOnly);
        let s = load(&root);
        access(&root, Access::Mine);
        // (as root, permissions do not stop the write: nothing to test)
        if root.join(SETTINGS_FILE).exists() {
            return;
        }
        assert_eq!(s.id, path_id(&root));
        assert!(s.notes[0].contains("cannot be written"), "{:?}", s.notes);
    }

    #[test]
    fn data_folder_never_in_the_library() {
        let t = tempfile::tempdir().unwrap();
        let top = crate::paths::real(t.path()).unwrap();
        let library = top.join("library");
        fs::create_dir(&library).unwrap();
        let ok = library_data_dir(&top.join("data/new"), &library, "x1").unwrap();
        assert_eq!(ok, (top.join("data/new/x1"), None));
        for (data, why) in [
            (library.clone(), "is the library itself"),
            (library.join("sub/data"), "inside the library"),
            (library.join("."), "is the library itself"),
            (top.clone(), "is inside the data folder"),
        ] {
            let e = library_data_dir(&data, &library, "x1").unwrap_err();
            assert!(matches!(e, DataDirError::Refused(_)), "{e}");
            assert!(e.to_string().contains(why), "{}: {e}", data.display());
        }
        assert!(!library.join("sub").exists(), "a refused folder was made");
        {
            // through a symbolic link to the library
            crate::test_system::symlink(&library, top.join("link"));
            let e = library_data_dir(&top.join("link/data"), &library, "x1").unwrap_err();
            assert!(e.to_string().contains("inside the library"), "{e}");
        }
        assert!(library_data_dir(&top.join("data"), &library, "../x").is_err());
    }

    /// A file opened alone stands for its library: its folder may hold the
    /// data folder (nothing of it is synced as a library), the file may not
    /// be in the data folder, and its folder is never written.
    #[test]
    fn a_file_opened_alone_and_the_data_folder() {
        let t = tempfile::tempdir().unwrap();
        let top = crate::paths::real(t.path()).unwrap();
        let file = top.join("a.md");
        fs::write(&file, "x").unwrap();
        let s = lone(&file);
        assert_eq!(s.id, path_id(&file));
        assert_ne!(s.id, path_id(&top));
        let (dir, note) = library_data_dir(&top.join("data"), &file, &s.id).unwrap();
        assert_eq!((dir, note), (top.join("data").join(&s.id), None));
        let e = library_data_dir(&top, &file, &s.id).unwrap_err();
        assert!(matches!(e, DataDirError::Refused(_)), "{e}");
        // a history that records the file as its root is its own
        let (again, _) = history_folder(&top.join("data"), &file, &s.id);
        assert_eq!(again, top.join("data").join(&s.id));
        assert!(!top.join(".panda").exists());
    }

    #[test]
    fn a_library_may_say_format_on_save() {
        use crate::user::OnOff;
        let v = tempfile::tempdir().unwrap();
        let root = crate::paths::real(v.path()).unwrap();
        // made: says nothing (the person's setting is followed)
        let s = load(&root);
        assert_eq!(s.format_on_save, None);
        let with = |line: &str| {
            fs::write(
                root.join(SETTINGS_FILE),
                format!("id = \"{}\"\n{line}\n", s.id),
            )
            .unwrap();
            load(&root)
        };
        assert_eq!(
            with("format_on_save = \"on\"").format_on_save,
            Some(OnOff::On)
        );
        assert_eq!(
            with("format_on_save = \"off\"").format_on_save,
            Some(OnOff::Off)
        );
        let bad = with("format_on_save = true");
        assert_eq!(bad.format_on_save, None);
        assert_eq!(bad.id, s.id);
        assert!(
            bad.notes[0].contains("format_on_save is true"),
            "{:?}",
            bad.notes
        );
    }
}
