//! The packages of a device, for all its libraries: a folder of the
//! application's own data (not of its caches, which a system may empty),
//! with each package as it was fetched, under its digest.
//!
//! No package is unpacked there, so one digest says all of it: it is
//! hashed whenever it is read, and a file that is not what its name says
//! is as good as absent. A library names digests in its lock file, and
//! cannot change what another library's stand for.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use crate::package;

/// A SHA-256 in lower-case hexadecimal, and nothing else: it is a file's
/// name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sha(String);

impl Sha {
    pub fn parse(s: &str) -> Option<Self> {
        (s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| Self(s.to_ascii_lowercase()))
    }

    pub fn of(bytes: &[u8]) -> Self {
        Self(hex(&Sha256::digest(bytes)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub struct Store {
    folder: PathBuf,
}

impl Store {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    fn path(&self, sha: &Sha) -> PathBuf {
        self.folder.join(format!("{}.conda", sha.as_str()))
    }

    /// Whether the package is there, by its name alone.
    pub fn has(&self, sha: &Sha) -> bool {
        self.path(sha).is_file()
    }

    /// The package, if it is there and is what its name says. That it was
    /// asked for is kept, to the day, as its file's time ([`Store::sweep`]).
    pub fn get(&self, sha: &Sha) -> Option<Vec<u8>> {
        let path = self.path(sha);
        let meta = std::fs::metadata(&path).ok()?;
        if meta.len() > package::MAX as u64 {
            return None;
        }
        let bytes = std::fs::read(&path).ok()?;
        if Sha::of(&bytes) != *sha {
            return None;
        }
        let day = Duration::from_secs(24 * 3600);
        if meta
            .modified()
            .is_ok_and(|t| t.elapsed().is_ok_and(|t| t > day))
            && let Ok(f) = std::fs::File::options().write(true).open(&path)
        {
            let _ = f.set_modified(SystemTime::now());
        }
        Some(bytes)
    }

    /// Keeps a package that was fetched, if it is the one meant.
    pub fn put(&self, sha: &Sha, bytes: &[u8]) -> Result<(), String> {
        let got = Sha::of(bytes);
        if got != *sha {
            return Err(format!(
                "what came is not the package that was meant (its SHA-256 is {})",
                got.as_str()
            ));
        }
        let said = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        std::fs::create_dir_all(&self.folder).map_err(|e| said(&self.folder, e))?;
        // (complete or not there at all; two that put the same one write
        // the same bytes)
        let part = self
            .folder
            .join(format!(".{}-{}.part", sha.as_str(), std::process::id()));
        std::fs::write(&part, bytes)
            .and_then(|()| std::fs::rename(&part, self.path(sha)))
            .map_err(|e| {
                let _ = std::fs::remove_file(&part);
                said(&self.path(sha), e)
            })
    }

    /// Takes away what no library asked for in `age`, and what a fetch left
    /// unfinished.
    pub fn sweep(&self, age: Duration) -> usize {
        let Ok(files) = std::fs::read_dir(&self.folder) else {
            return 0;
        };
        let mut gone = 0;
        for f in files.flatten() {
            let name = f.file_name();
            let Some(name) = name.to_str() else { continue };
            // (only what this wrote is ever removed)
            let ours = name.strip_suffix(".conda").and_then(Sha::parse).is_some()
                || (name.starts_with('.') && name.ends_with(".part"));
            let old = f
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|t| t >= age);
            if ours && old && std::fs::remove_file(f.path()).is_ok() {
                gone += 1;
            }
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digest_is_a_digest() {
        let s = Sha::of(b"a");
        assert_eq!(Sha::parse(&s.as_str().to_uppercase()), Some(s));
        for no in ["", "../../x", &"g".repeat(64), &"a".repeat(63)] {
            assert_eq!(Sha::parse(no), None);
        }
    }

    #[test]
    fn only_what_was_meant_is_kept_and_given() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("plugins"));
        let sha = Sha::of(b"a package");
        assert!(
            store
                .put(&sha, b"another")
                .unwrap_err()
                .contains("not the package")
        );
        assert!(!store.has(&sha));
        store.put(&sha, b"a package").unwrap();
        store.put(&sha, b"a package").unwrap();
        assert_eq!(store.get(&sha).unwrap(), b"a package");
        // changed behind its back: as good as absent, and mended by a fetch
        std::fs::write(store.path(&sha), b"a packagE").unwrap();
        assert_eq!(store.get(&sha), None);
        store.put(&sha, b"a package").unwrap();
        assert!(store.get(&sha).is_some());
    }

    #[test]
    fn what_no_library_names_goes_after_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let (a, b) = (Sha::of(b"a"), Sha::of(b"b"));
        store.put(&a, b"a").unwrap();
        store.put(&b, b"b").unwrap();
        std::fs::write(dir.path().join(".x.part"), "").unwrap();
        std::fs::write(dir.path().join("a person's.txt"), "").unwrap();
        let file = std::fs::File::options()
            .write(true)
            .open(store.path(&a))
            .unwrap();
        let hour = Duration::from_secs(3600);
        file.set_modified(SystemTime::now() - 100 * 24 * hour)
            .unwrap();
        // a library asks for it: it is used, whenever it was fetched
        assert!(store.get(&a).is_some());
        assert_eq!(store.sweep(hour), 0);
        file.set_modified(SystemTime::now() - 100 * 24 * hour)
            .unwrap();
        assert_eq!(store.sweep(hour), 1);
        assert!(!store.has(&a) && store.has(&b));
        assert_eq!(store.sweep(Duration::ZERO), 2);
        assert!(dir.path().join("a person's.txt").is_file());
    }
}
