//! Panda's own SSH key (DESIGN, "Git in Panda", decision 4 and "Panda's
//! own SSH"): one a user, Ed25519, made on its first use from the
//! system's random source. Its private half is never shown, never written
//! in a library, never logged; its seed is wiped from memory when dropped
//! (`Zeroizing` here, `ssh-key`'s own wiping in the key made from it).
//!
//! Where it is kept is a [`KeyStore`]: the Apple Keychain, synced by iCloud
//! Keychain (the applications, `panda-keychain`), or a file of Panda's data
//! folder ([`FileStore`]: the tests, and a build with no Keychain such as
//! the Mac's bench build).

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::{PrivateKey, PublicKey};
use zeroize::Zeroizing;

/// An Ed25519 key's seed, wiped when dropped.
pub type Seed = Zeroizing<[u8; 32]>;

/// The comment on Panda's public key (one key for all the person's
/// devices: no device's name).
pub const COMMENT: &str = "Panda";

/// Where Panda's key is kept.
pub trait KeyStore: Send + Sync {
    /// The place, in words for the person: "in iCloud Keychain", "in a
    /// file of Panda's data folder (PATH)".
    fn place(&self) -> String;
    /// The seed, if there is one.
    fn load(&self) -> Result<Option<Seed>, String>;
    /// `seed` kept unless one is there already: `Ok(None)` when kept,
    /// `Ok(Some(theirs))` when one was there (another first use's), which
    /// is then the key. Never replaces a key.
    fn add(&self, seed: &Seed) -> Result<Option<Seed>, String>;
}

/// Panda's key: made on its first use, then the same for the process.
pub struct Key {
    store: Arc<dyn KeyStore>,
    made: Mutex<Option<Arc<PrivateKey>>>,
}

impl Key {
    pub fn new(store: Arc<dyn KeyStore>) -> Key {
        Key {
            store,
            made: Mutex::new(None),
        }
    }

    pub fn place(&self) -> String {
        self.store.place()
    }

    /// The key: found in its store, or made there (two first uses at once,
    /// in this process or another, end with one key: the store keeps the
    /// first and answers it to the second).
    pub fn private(&self) -> Result<Arc<PrivateKey>, String> {
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(k) = made.as_ref() {
            return Ok(k.clone());
        }
        let seed = match self.store.load()? {
            Some(s) => s,
            None => {
                let mut s = Seed::new([0; 32]);
                getrandom::fill(&mut s[..]).map_err(|e| {
                    format!("This device's random source could not make Panda's key: {e}.")
                })?;
                match self.store.add(&s)? {
                    None => s,
                    Some(theirs) => theirs,
                }
            }
        };
        let mut k = PrivateKey::from(Ed25519Keypair::from_seed(&seed));
        k.set_comment(COMMENT);
        let k = Arc::new(k);
        *made = Some(k.clone());
        Ok(k)
    }

    /// The public half (made first if need be).
    pub fn public(&self) -> Result<PublicKey, String> {
        Ok(self.private()?.public_key().clone())
    }
}

/// The public half as OpenSSH writes it: `ssh-ed25519 AAAA… Panda`.
pub fn openssh(public: &PublicKey) -> String {
    public.to_openssh().unwrap_or_default()
}

/// The line for `authorized_keys` on a computer of the person's own: the
/// key allowed git and nothing else (`restrict`: no forwarding, no pty, no
/// `~/.ssh/rc`; the command forced to `git-shell`, which runs only
/// `git-upload-pack`, `git-receive-pack` and `git-upload-archive` as the
/// client asked them).
pub fn authorized_line(public: &PublicKey) -> String {
    format!(
        "restrict,command=\"git-shell -c \\\"$SSH_ORIGINAL_COMMAND\\\"\" {}",
        openssh(public)
    )
}

/// The key's file in Panda's data folder: 32 bytes, the seed, mode 0600,
/// in a folder of mode 0700.
pub struct FileStore {
    file: PathBuf,
}

/// The key file's name, in its folder.
pub const FILE_NAME: &str = "ed25519";

impl FileStore {
    /// The store at `folder/ed25519` (`folder`: `ssh` in Panda's data
    /// folder).
    pub fn new(folder: &Path) -> FileStore {
        FileStore {
            file: folder.join(FILE_NAME),
        }
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    fn words(&self, what: &str) -> String {
        format!(
            "Panda's key file ({}) {what}: Panda does not use it. Remove it, and Panda makes a new \
             key at the next sync (then add the new public key where the old one was).",
            self.file.display()
        )
    }
}

/// A folder made, readable by its owner only (`0700`), and checked: not a
/// link, its owner's, not writable by others.
pub(crate) fn private_folder(d: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt};
        match fs::DirBuilder::new().mode(0o700).recursive(true).create(d) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        let m = fs::symlink_metadata(d)?;
        if !m.is_dir() || m.uid() != rustix::process::geteuid().as_raw() || m.mode() & 0o022 != 0 {
            return Err(std::io::Error::other(
                "a folder that is not Panda's own (a link, another's, or writable by others)",
            ));
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(d)
    }
}

impl KeyStore for FileStore {
    fn place(&self) -> String {
        format!("in a file of Panda's data folder ({})", self.file.display())
    }

    #[cfg(unix)]
    fn load(&self) -> Result<Option<Seed>, String> {
        use rustix::fs::{Mode, OFlags};
        use rustix::io::Errno;
        if let Some(d) = self.file.parent() {
            match fs::symlink_metadata(d) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                _ => {}
            }
            private_folder(d)
                .map_err(|e| self.words(&format!("is in a folder Panda refuses ({e})")))?;
        }
        // (never through a link; not blocked by a named pipe)
        let fd = match rustix::fs::open(
            &self.file,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
            Mode::empty(),
        ) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(None),
            Err(Errno::LOOP) => return Err(self.words("is a link")),
            Err(e) => return Err(self.words(&format!("cannot be read ({e})"))),
        };
        let st =
            rustix::fs::fstat(&fd).map_err(|e| self.words(&format!("cannot be read ({e})")))?;
        let mode = st.st_mode as u32;
        if mode & 0o170000 != 0o100000 {
            return Err(self.words("is not a file"));
        }
        if st.st_uid != rustix::process::geteuid().as_raw() {
            return Err(self.words("belongs to another user"));
        }
        if mode & 0o077 != 0 {
            return Err(self.words("can be read by others than you"));
        }
        if st.st_size != 32 {
            return Err(self.words("is not a key Panda made"));
        }
        let mut seed = Seed::new([0; 32]);
        let mut f = fs::File::from(fd);
        f.read_exact(&mut seed[..])
            .map_err(|e| self.words(&format!("cannot be read ({e})")))?;
        Ok(Some(seed))
    }

    #[cfg(not(unix))]
    fn load(&self) -> Result<Option<Seed>, String> {
        Err("Panda's key is kept in a file only on macOS, iOS and Linux.".to_string())
    }

    #[cfg(unix)]
    fn add(&self, seed: &Seed) -> Result<Option<Seed>, String> {
        use std::os::unix::fs::OpenOptionsExt;
        let d = self
            .file
            .parent()
            .ok_or_else(|| self.words("has no folder"))?;
        private_folder(d)
            .map_err(|e| self.words(&format!("is in a folder Panda refuses ({e})")))?;
        // written whole beside it, then linked to its name, which fails if
        // another first use's key is there already (never replaced)
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let tmp = d.join(format!(
            ".{FILE_NAME}.{}.{}.tmp",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let written = (|| {
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
                .open(&tmp)?;
            f.write_all(&seed[..])?;
            f.sync_all()?;
            fs::hard_link(&tmp, &self.file)
        })();
        let _ = fs::remove_file(&tmp);
        match written {
            Ok(()) => {
                if let Ok(f) = fs::File::open(d) {
                    let _ = f.sync_all();
                }
                Ok(None)
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => match self.load()? {
                Some(theirs) => Ok(Some(theirs)),
                None => Err(self.words("could not be made")),
            },
            Err(e) => Err(self.words(&format!("could not be written ({e})"))),
        }
    }

    #[cfg(not(unix))]
    fn add(&self, _seed: &Seed) -> Result<Option<Seed>, String> {
        Err("Panda's key is kept in a file only on macOS, iOS and Linux.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_made_once_and_found_again() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("data").join("ssh");
        let k = Key::new(Arc::new(FileStore::new(&folder)));
        let a = k.public().unwrap();
        assert_eq!(a.algorithm().as_str(), "ssh-ed25519");
        // another process (a new Key on the same store) finds the same
        let b = Key::new(Arc::new(FileStore::new(&folder)))
            .public()
            .unwrap();
        assert_eq!(a.key_data(), b.key_data());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let m = fs::metadata(folder.join(FILE_NAME)).unwrap();
            assert_eq!(m.mode() & 0o777, 0o600);
            assert_eq!(m.len(), 32);
            assert_eq!(fs::metadata(&folder).unwrap().mode() & 0o777, 0o700);
            // nothing else left in the folder (no temporary)
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        }
        assert!(openssh(&a).starts_with("ssh-ed25519 AAAA"));
        assert!(openssh(&a).ends_with(" Panda"));
        assert_eq!(
            authorized_line(&a),
            format!(
                "restrict,command=\"git-shell -c \\\"$SSH_ORIGINAL_COMMAND\\\"\" {}",
                openssh(&a)
            )
        );
    }

    /// Two first syncs at once, in two "processes" (two `Key`s on one
    /// folder, as two Pandas on one data folder) and many threads: one key,
    /// the same for all, one file, nothing else left.
    #[test]
    fn two_first_uses_at_once_make_one_key() {
        for round in 0..20 {
            let d = tempfile::tempdir().unwrap();
            let folder = d.path().join("ssh");
            let keys = [
                Arc::new(Key::new(Arc::new(FileStore::new(&folder)))),
                Arc::new(Key::new(Arc::new(FileStore::new(&folder)))),
            ];
            let barrier = Arc::new(std::sync::Barrier::new(8));
            let got: Vec<PublicKey> = (0..8)
                .map(|i| {
                    let k = keys[i % 2].clone();
                    let b = barrier.clone();
                    std::thread::spawn(move || {
                        b.wait();
                        k.public().unwrap()
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|t| t.join().unwrap())
                .collect();
            assert!(
                got.iter().all(|k| k.key_data() == got[0].key_data()),
                "round {round}: two keys made"
            );
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "round {round}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_key_file_that_is_a_link_or_readable_by_others_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("ssh");
        let store = FileStore::new(&folder);
        Key::new(Arc::new(FileStore::new(&folder)))
            .public()
            .unwrap();
        let file = folder.join(FILE_NAME);
        // readable by the group or others
        for mode in [0o640, 0o604, 0o644] {
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            let e = store.load().unwrap_err();
            assert!(e.contains("read by others"), "{mode:o}: {e}");
        }
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(store.load().unwrap().is_some());
        // a link, even to a good key file
        let real = d.path().join("real");
        fs::rename(&file, &real).unwrap();
        std::os::unix::fs::symlink(&real, &file).unwrap();
        let e = store.load().unwrap_err();
        assert!(e.contains("is a link"), "{e}");
        // and no key is made over it
        assert!(
            Key::new(Arc::new(FileStore::new(&folder)))
                .public()
                .is_err()
        );
        assert!(
            fs::symlink_metadata(&file)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        // a folder that is a link
        fs::remove_file(&file).unwrap();
        let other = d.path().join("other");
        fs::create_dir(&other).unwrap();
        fs::set_permissions(&other, fs::Permissions::from_mode(0o700)).unwrap();
        let linked = d.path().join("linked");
        std::os::unix::fs::symlink(&other, &linked).unwrap();
        assert!(FileStore::new(&linked).load().is_err());
        assert!(
            Key::new(Arc::new(FileStore::new(&linked)))
                .public()
                .is_err()
        );
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
        // a named pipe does not hold the reading
        fs::create_dir_all(&folder).unwrap();
        let _ = fs::remove_file(&file);
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &file,
            rustix::fs::FileType::Fifo,
            rustix::fs::Mode::from_raw_mode(0o600),
            0,
        )
        .unwrap();
        assert!(store.load().unwrap_err().contains("not a file"));
        // a file of another size
        fs::remove_file(&file).unwrap();
        fs::write(&file, [1u8; 64]).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        assert!(store.load().unwrap_err().contains("not a key Panda made"));
    }
}
