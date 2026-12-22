//! Which libraries (a library: a folder opened in Panda) this device trusts
//! (DESIGN.md, "Trusting a library"): a list in the data folder,
//! `DATA/trusted.json`, never in a library. A library is trusted when the
//! list holds its place now: its canonical path (links followed) and the
//! folder's identity on this device (its inode and its birth time, where
//! the system gives them). Nothing in the folder is read: a folder cannot
//! say it is trusted, whatever its `.panda/library.toml` holds.
//!
//! What that gives (each tested below and in the server's `trust.rs`):
//! a copy, a moved library and a folder put where a trusted one was are
//! restricted (another path, or another folder at the path); a link to a
//! trusted library is that library (judged by what it resolves to); a
//! folder carrying a trusted library's identifier is nothing to it. A list
//! that cannot be read (not JSON, not of its shape, too large, writable by
//! others than its owner) trusts nothing, and the reason is said.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::save;

/// The list's name in the data folder.
pub const TRUST_FILE: &str = "trusted.json";

/// The lock taken while the list is read and written again (the macOS
/// application runs a server per folder on one data folder).
const LOCK_FILE: &str = "trusted.lock";

/// A list larger than this is not read: 1,000 places of 4 KB at most fit.
const FILE_MAX: u64 = 8 << 20;

/// The most libraries kept: past it the oldest are dropped (restricted
/// again, the safe way).
pub const LIBRARIES_MAX: usize = 1000;

/// The longest path kept.
const PATH_MAX: usize = 4096;

/// A library's place on this device: its canonical path and its folder's
/// identity there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub path: String,
    pub folder: String,
}

/// The file's shape. An older Panda ignores a field it does not know, so a
/// narrower kind of trust must never be a field of a [`Place`] here (it
/// would be read as trust in full): it would be a list of its own.
#[derive(Debug, Default, Serialize, Deserialize)]
struct List {
    libraries: Vec<Place>,
}

/// The folder's identity on this device: its inode (Unix) and its birth
/// time to the nanosecond (where the system and the file system give one).
/// A folder made again at the same path, or a copy, has another; the same
/// folder renamed away and back keeps it. Never read from the folder's
/// content.
fn identity(meta: &fs::Metadata) -> String {
    #[cfg(unix)]
    let inode = {
        use std::os::unix::fs::MetadataExt;
        meta.ino().to_string()
    };
    #[cfg(not(unix))]
    let inode = String::from("-");
    let born = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or_else(|| "-".to_string(), |d| d.as_nanos().to_string());
    format!("{inode}:{born}")
}

/// Where the library at `root` is now: links followed. An error when it is
/// not a folder that can be looked at, or its path is not UTF-8 or too
/// long (it cannot be kept, so it is never trusted).
pub fn place(root: &Path) -> io::Result<Place> {
    let real = root.canonicalize()?;
    let meta = fs::metadata(&real)?;
    if !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a library is a folder",
        ));
    }
    let path = real
        .to_str()
        .filter(|p| p.len() <= PATH_MAX)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "its path is not UTF-8, or longer than 4096 bytes",
            )
        })?
        .to_string();
    Ok(Place {
        path,
        folder: identity(&meta),
    })
}

fn file(data: &Path) -> PathBuf {
    data.join(TRUST_FILE)
}

/// The list, or why it cannot be believed. A missing list is empty.
fn read(data: &Path) -> Result<List, String> {
    let path = file(data);
    let meta = match fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(List::default()),
        Err(e) => return Err(format!("it cannot be read ({e})")),
    };
    if !meta.is_file() {
        return Err("it is not a plain file".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o022 != 0 {
            return Err("others than its owner may write it".into());
        }
    }
    let mut bytes = Vec::new();
    File::open(&path)
        .and_then(|f| f.take(FILE_MAX + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("it cannot be read ({e})"))?;
    if bytes.len() as u64 > FILE_MAX {
        return Err(format!("it is larger than {} MB", FILE_MAX >> 20));
    }
    let list: List =
        serde_json::from_slice(&bytes).map_err(|e| format!("it is not a list of places ({e})"))?;
    if list.libraries.len() > LIBRARIES_MAX {
        return Err(format!("it holds more than {LIBRARIES_MAX} libraries"));
    }
    Ok(list)
}

/// Why the list in `data` cannot be believed (and so nothing is trusted),
/// in a sentence for the person; `None` when it can (or there is none).
pub fn damaged(data: &Path) -> Option<String> {
    read(data).err().map(|why| {
        format!(
            "The list of trusted libraries ({}) is not used: {why}. Every library is \
             restricted until it is trusted again.",
            file(data).display()
        )
    })
}

/// Whether the library at `root` is trusted on this device: its place now
/// is in the list in `data`. A list that cannot be believed trusts
/// nothing (`Err`, with why); a library whose place cannot be known is not
/// trusted.
pub fn is_trusted(data: &Path, root: &Path) -> Result<bool, String> {
    let list = read(data)?;
    let Ok(here) = place(root) else {
        return Ok(false);
    };
    Ok(list.libraries.contains(&here))
}

/// Trusts the library at `root` (`trusted`), or takes its trust back: the
/// list read and written again under a lock, atomically, readable and
/// writable by its owner alone. Taking it back removes every entry of its
/// path (whatever folder was there). A list that could not be believed is
/// replaced (what it held is restricted: the safe way). Past
/// [`LIBRARIES_MAX`], the oldest are dropped.
pub fn set(data: &Path, root: &Path, trusted: bool) -> io::Result<()> {
    let here = place(root)?;
    fs::create_dir_all(data)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(data.join(LOCK_FILE))?;
    // (a file system without locks: written all the same)
    let _ = lock.lock();
    let mut list = read(data).unwrap_or_default();
    list.libraries.retain(|p| p.path != here.path);
    if trusted {
        list.libraries.push(here);
        let over = list.libraries.len().saturating_sub(LIBRARIES_MAX);
        list.libraries.drain(..over);
    }
    let path = file(data);
    // the person's alone before it is written: `write_atomic` keeps the
    // permissions of the file it replaces
    match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::symlink_metadata(&path)?.is_file() {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        }
    }
    let bytes = serde_json::to_vec_pretty(&list).map_err(io::Error::other)?;
    save::write_atomic(&path, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let top = tempfile::tempdir().unwrap();
        let data = top.path().join("data");
        let lib = top.path().join("lib");
        fs::create_dir(&lib).unwrap();
        (top, data, lib)
    }

    #[test]
    fn a_new_library_is_restricted_and_trust_is_kept() {
        let (_top, data, lib) = dirs();
        assert_eq!(is_trusted(&data, &lib), Ok(false));
        assert_eq!(damaged(&data), None);
        set(&data, &lib, true).unwrap();
        assert_eq!(is_trusted(&data, &lib), Ok(true));
        // nothing written in the library
        assert_eq!(fs::read_dir(&lib).unwrap().count(), 0);
        set(&data, &lib, false).unwrap();
        assert_eq!(is_trusted(&data, &lib), Ok(false));
        set(&data, &lib, true).unwrap();
        set(&data, &lib, true).unwrap();
        let list = read(&data).unwrap();
        assert_eq!(list.libraries.len(), 1);
    }

    /// A folder picked on iOS is judged as any: a folder inside a
    /// trusted library, or the folder around it, is another library and
    /// restricted; the same folder by another of its names (iOS's `/var`
    /// is `/private/var`) is the same library.
    #[test]
    fn a_folder_inside_or_around_a_trusted_one_is_restricted() {
        let (top, data, lib) = dirs();
        let inner = lib.join("Notes");
        fs::create_dir(&inner).unwrap();
        set(&data, &lib, true).unwrap();
        assert_eq!(is_trusted(&data, &lib), Ok(true));
        assert_eq!(is_trusted(&data, &inner), Ok(false));
        assert_eq!(is_trusted(&data, top.path()), Ok(false));
        #[cfg(unix)]
        {
            let other_name = top.path().join("var");
            std::os::unix::fs::symlink(&lib, &other_name).unwrap();
            assert_eq!(is_trusted(&data, &other_name), Ok(true));
            // trusting the inner folder does not trust the outer, nor back
            set(&data, &inner, true).unwrap();
            set(&data, &lib, false).unwrap();
            assert_eq!(is_trusted(&data, &inner), Ok(true));
            assert_eq!(is_trusted(&data, &lib), Ok(false));
        }
    }

    #[test]
    fn the_list_is_its_owners_alone() {
        let (_top, data, lib) = dirs();
        set(&data, &lib, true).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let f = data.join(TRUST_FILE);
            assert_eq!(
                fs::metadata(&f).unwrap().permissions().mode() & 0o777,
                0o600
            );
            // made writable by the group: not believed, and said
            fs::set_permissions(&f, fs::Permissions::from_mode(0o620)).unwrap();
            assert!(is_trusted(&data, &lib).is_err());
            assert!(damaged(&data).unwrap().contains("others than its owner"));
            // written again by Panda: its owner's again
            set(&data, &lib, true).unwrap();
            assert_eq!(
                fs::metadata(&f).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(is_trusted(&data, &lib), Ok(true));
        }
    }

    #[test]
    fn a_damaged_list_trusts_nothing() {
        let (_top, data, lib) = dirs();
        set(&data, &lib, true).unwrap();
        let f = data.join(TRUST_FILE);
        let good = fs::read(&f).unwrap();
        for bad in [
            b"not json".to_vec(),
            b"{\"libraries\": 7}".to_vec(),
            b"[]".to_vec(),
            good[..good.len() / 2].to_vec(),
        ] {
            fs::write(&f, &bad).unwrap();
            assert!(is_trusted(&data, &lib).is_err());
            assert!(damaged(&data).is_some());
        }
        // a link in its place: not believed
        #[cfg(unix)]
        {
            let elsewhere = data.join("elsewhere.json");
            fs::write(&elsewhere, &good).unwrap();
            fs::remove_file(&f).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &f).unwrap();
            assert!(is_trusted(&data, &lib).is_err());
            fs::remove_file(&f).unwrap();
        }
        // too large: not read
        fs::write(&f, vec![b' '; FILE_MAX as usize + 1]).unwrap();
        assert!(is_trusted(&data, &lib).is_err());
        // missing: nothing trusted, nothing said
        fs::remove_file(&f).unwrap();
        assert_eq!(is_trusted(&data, &lib), Ok(false));
        assert_eq!(damaged(&data), None);
    }

    #[test]
    fn a_copy_a_move_and_a_folder_in_its_place_are_restricted() {
        let (top, data, lib) = dirs();
        fs::write(lib.join("a.md"), "a\n").unwrap();
        set(&data, &lib, true).unwrap();
        // a copy, beside it
        let copy = top.path().join("copy");
        fs::create_dir(&copy).unwrap();
        fs::copy(lib.join("a.md"), copy.join("a.md")).unwrap();
        assert_eq!(is_trusted(&data, &copy), Ok(false));
        // moved: restricted where it is now
        let moved = top.path().join("moved");
        fs::rename(&lib, &moved).unwrap();
        assert_eq!(is_trusted(&data, &moved), Ok(false));
        // a folder put at its old path: another folder
        fs::create_dir(&lib).unwrap();
        assert_eq!(is_trusted(&data, &lib), Ok(false));
        // the library moved back to its place: itself again
        fs::remove_dir(&lib).unwrap();
        fs::rename(&moved, &lib).unwrap();
        assert_eq!(is_trusted(&data, &lib), Ok(true));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_judged_by_what_it_resolves_to() {
        let (top, data, lib) = dirs();
        let link = top.path().join("link");
        std::os::unix::fs::symlink(&lib, &link).unwrap();
        // trusted through the link: the library itself is
        set(&data, &link, true).unwrap();
        assert_eq!(is_trusted(&data, &lib), Ok(true));
        assert_eq!(is_trusted(&data, &link), Ok(true));
        // the link turned to another folder: that one is not
        let other = top.path().join("other");
        fs::create_dir(&other).unwrap();
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&other, &link).unwrap();
        assert_eq!(is_trusted(&data, &link), Ok(false));
        // the trusted path made a link to another folder: not trusted
        let real = top.path().join("real");
        fs::rename(&lib, &real).unwrap();
        std::os::unix::fs::symlink(&other, &lib).unwrap();
        assert_eq!(is_trusted(&data, &lib), Ok(false));
    }

    #[test]
    fn the_libraries_settings_are_never_asked() {
        let (top, data, lib) = dirs();
        fs::create_dir(lib.join(".panda")).unwrap();
        fs::write(lib.join(".panda/library.toml"), "id = \"0123abcd\"\n").unwrap();
        set(&data, &lib, true).unwrap();
        // another folder with the same identifier, and one that says it is
        // trusted in every way a file could
        let other = top.path().join("other");
        fs::create_dir_all(other.join(".panda")).unwrap();
        fs::write(
            other.join(".panda/library.toml"),
            "id = \"0123abcd\"\ntrusted = true\n",
        )
        .unwrap();
        fs::write(
            other.join(TRUST_FILE),
            fs::read(data.join(TRUST_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(is_trusted(&data, &other), Ok(false));
    }

    #[test]
    fn restricting_takes_back_every_entry_of_the_path() {
        let (_top, data, lib) = dirs();
        set(&data, &lib, true).unwrap();
        // an entry of an older folder at that path, as a hand might leave
        let mut list = read(&data).unwrap();
        list.libraries.push(Place {
            path: list.libraries[0].path.clone(),
            folder: "1:2".into(),
        });
        fs::write(data.join(TRUST_FILE), serde_json::to_vec(&list).unwrap()).unwrap();
        set(&data, &lib, false).unwrap();
        assert!(read(&data).unwrap().libraries.is_empty());
    }

    #[test]
    fn bounded() {
        let top = tempfile::tempdir().unwrap();
        let data = top.path().join("data");
        let first = top.path().join("first");
        fs::create_dir(&first).unwrap();
        set(&data, &first, true).unwrap();
        // full, by others
        let mut list = read(&data).unwrap();
        for i in 1..LIBRARIES_MAX {
            list.libraries.push(Place {
                path: format!("/elsewhere/{i}"),
                folder: format!("{i}:-"),
            });
        }
        fs::write(data.join(TRUST_FILE), serde_json::to_vec(&list).unwrap()).unwrap();
        assert_eq!(is_trusted(&data, &first), Ok(true));
        let last = top.path().join("last");
        fs::create_dir(&last).unwrap();
        set(&data, &last, true).unwrap();
        let list = read(&data).unwrap();
        assert_eq!(list.libraries.len(), LIBRARIES_MAX);
        // the oldest went first
        assert_eq!(is_trusted(&data, &first), Ok(false));
        assert_eq!(is_trusted(&data, &last), Ok(true));
        // one more than allowed, written by a hand: not believed
        let mut list = read(&data).unwrap();
        list.libraries.push(Place {
            path: "/x".into(),
            folder: "1:-".into(),
        });
        fs::write(data.join(TRUST_FILE), serde_json::to_vec(&list).unwrap()).unwrap();
        assert!(is_trusted(&data, &last).is_err());
        // and the longest list is far under what is read
        assert!((LIBRARIES_MAX * (PATH_MAX + 200)) as u64 <= FILE_MAX);
    }

    #[test]
    fn the_identity_is_the_folders() {
        let (top, _data, lib) = dirs();
        let a = place(&lib).unwrap();
        assert_eq!(place(&lib).unwrap(), a);
        // a file is not a library
        let f = top.path().join("f.md");
        fs::write(&f, "x").unwrap();
        assert!(place(&f).is_err());
        assert!(place(&top.path().join("missing")).is_err());
    }
}
