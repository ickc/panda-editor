//! Panda's own SSH key (DESIGN, "Git in Panda", decision 4 and "Panda's
//! own SSH"): one a user, Ed25519, made on its first use from the
//! system's random source. Its private half is never shown, never written
//! in a library, never logged; its seed is wiped from memory when dropped
//! (`Zeroizing` here, `ssh-key`'s own wiping in the key made from it).
//!
//! Where it is kept is a [`KeyStore`]: the Apple Keychain, synced by iCloud
//! Keychain (the applications, `panda-keychain`), or a file of Panda's data
//! folder ([`FileStore`]: the tests, and a build with no Keychain such as
//! the Mac's bench build), or the first of the two that the build has
//! ([`FirstOrFile`]: the shipped Mac application, whose Keychain refuses a
//! build not signed for it).

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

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
                    format!("This device’s random source could not make Panda’s key: {e}.")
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
/// in a folder of mode 0700 (on Windows, access lists that say as much).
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
            "Panda’s key file ({}) {what}: Panda does not use it. Remove it, and Panda makes a new \
             key at the next sync (then add the new public key where the old one was).",
            self.file.display()
        )
    }
}

/// A folder made, readable by its owner only (`0700`; on Windows its access
/// list, which what is made in it inherits), and checked: not a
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
                "a folder that is not Panda’s own (a link, another’s, or writable by others)",
            ));
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        if fs::symlink_metadata(d).is_err() {
            fs::create_dir_all(d)?;
            crate::private::only_mine(d)?;
        }
        if !fs::symlink_metadata(d)?.is_dir() || crate::private::others(d)?.write {
            return Err(std::io::Error::other(
                "a folder that is not Panda’s own (a link, another’s, or writable by others)",
            ));
        }
        Ok(())
    }
}

impl KeyStore for FileStore {
    fn place(&self) -> String {
        format!("in a file of Panda’s data folder ({})", self.file.display())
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

    #[cfg(windows)]
    fn load(&self) -> Result<Option<Seed>, String> {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        if let Some(d) = self.file.parent() {
            if fs::symlink_metadata(d).is_err() {
                return Ok(None);
            }
            private_folder(d)
                .map_err(|e| self.words(&format!("is in a folder Panda refuses ({e})")))?;
        }
        let unread = |e: std::io::Error| self.words(&format!("cannot be read ({e})"));
        // (a link itself, never what it leads to)
        let mut f = match fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&self.file)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(unread(e)),
        };
        let m = f.metadata().map_err(unread)?;
        if m.file_type().is_symlink() {
            return Err(self.words("is a link"));
        }
        if !m.is_file() {
            return Err(self.words("is not a file"));
        }
        if panda_windows::others_of_open(&f).map_err(unread)?.any() {
            return Err(self.words("can be read by others than you"));
        }
        if m.len() != 32 {
            return Err(self.words("is not a key Panda made"));
        }
        let mut seed = Seed::new([0; 32]);
        f.read_exact(&mut seed[..]).map_err(unread)?;
        Ok(Some(seed))
    }

    fn add(&self, seed: &Seed) -> Result<Option<Seed>, String> {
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
            let mut o = fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                o.mode(0o600)
                    .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
            }
            let mut f = o.open(&tmp)?;
            // (the folder's own list may let others read, one made by the
            // person)
            #[cfg(windows)]
            crate::private::only_mine(&tmp)?;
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
}

/// What a store that a build may lack answers instead of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// This build has no such store (the Keychain, to a build not signed
    /// for it): a clause saying why, for the key's place ("this build of
    /// Panda is not signed for the Keychain").
    NotInThisBuild(String),
    /// Any other refusal, in words for the person.
    Said(String),
}

/// A store that a build may lack (the Keychain): a [`KeyStore`] whose
/// refusals say whether the build has it at all.
pub trait FirstStore: Send + Sync {
    /// The place, in words for the person ("in iCloud Keychain").
    fn place(&self) -> String;
    /// As [`KeyStore::load`].
    fn load(&self) -> Result<Option<Seed>, Refused>;
    /// As [`KeyStore::add`].
    fn add(&self, seed: &Seed) -> Result<Option<Seed>, Refused>;
}

/// Which of [`FirstOrFile`]'s two holds the key, once a store has said.
enum Chosen {
    First,
    /// The file, and the first's clause saying why.
    File(String),
}

/// The first store where the build has it, else the file (DESIGN, "Git in
/// Panda", "Panda's own SSH": the shipped Mac application, signed ad
/// hoc, has no Keychain). Only
/// [`Refused::NotInThisBuild`] chooses the file; every other refusal of the
/// first is the answer, and no file is made. A first store that says it
/// has no key yet decides nothing (the Keychain answers a read from a
/// build not signed for it "not found", and refuses only the addition:
/// seen on the Mac, 2026-12-07), so the key's first use asks it to add,
/// and its refusal chooses the file. Once the first has held a key (found,
/// or added), the file is neither read nor made by this process: a build
/// with the first store does not use the file, so a key kept there before
/// is not carried over.
pub struct FirstOrFile {
    first: Arc<dyn FirstStore>,
    file: FileStore,
    chosen: OnceLock<Chosen>,
}

impl FirstOrFile {
    pub fn new(first: Arc<dyn FirstStore>, file: FileStore) -> FirstOrFile {
        FirstOrFile {
            first,
            file,
            chosen: OnceLock::new(),
        }
    }

    /// The file, chosen for `why`; unless the first has held a key, which
    /// a build's signing cannot change within one process: then a refusal,
    /// and the file is not touched.
    fn to_file(&self, why: String) -> Result<&FileStore, String> {
        let _ = self.chosen.set(Chosen::File(why.clone()));
        match self.chosen.get() {
            Some(Chosen::File(_)) => Ok(&self.file),
            _ => Err(format!("Panda’s key cannot be used now: {why}.")),
        }
    }

    fn file_chosen(&self) -> Option<&FileStore> {
        match self.chosen.get() {
            Some(Chosen::File(_)) => Some(&self.file),
            _ => None,
        }
    }
}

impl KeyStore for FirstOrFile {
    /// Where the key is: the first store's place, or the file's and why,
    /// as the key's first use found (the key's place is shown after the
    /// key is made: `key_view`). Before that, both, and nothing is asked.
    fn place(&self) -> String {
        match self.chosen.get() {
            Some(Chosen::File(why)) => format!("{}, since {why}", self.file.place()),
            Some(Chosen::First) => self.first.place(),
            None => format!("{}, or else {}", self.first.place(), self.file.place()),
        }
    }

    fn load(&self) -> Result<Option<Seed>, String> {
        if let Some(file) = self.file_chosen() {
            return file.load();
        }
        match self.first.load() {
            Ok(Some(seed)) => {
                let _ = self.chosen.set(Chosen::First);
                Ok(Some(seed))
            }
            // (none there yet: the addition decides)
            Ok(None) => Ok(None),
            Err(Refused::NotInThisBuild(why)) => self.to_file(why)?.load(),
            Err(Refused::Said(words)) => Err(words),
        }
    }

    fn add(&self, seed: &Seed) -> Result<Option<Seed>, String> {
        if let Some(file) = self.file_chosen() {
            return file.add(seed);
        }
        match self.first.add(seed) {
            Ok(theirs) => {
                let _ = self.chosen.set(Chosen::First);
                Ok(theirs)
            }
            Err(Refused::NotInThisBuild(why)) => self.to_file(why)?.add(seed),
            Err(Refused::Said(words)) => Err(words),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::private::{Others, others};
    use crate::test_system::{Access, access};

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
        assert_eq!(fs::metadata(folder.join(FILE_NAME)).unwrap().len(), 32);
        for p in [&folder, &folder.join(FILE_NAME)] {
            assert_eq!(others(p).unwrap(), Others::default());
        }
        // nothing else left in the folder (no temporary)
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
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

    #[test]
    fn a_key_file_that_is_a_link_or_readable_by_others_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("ssh");
        let store = FileStore::new(&folder);
        Key::new(Arc::new(FileStore::new(&folder)))
            .public()
            .unwrap();
        let file = folder.join(FILE_NAME);
        // readable by the group or others
        #[cfg(unix)]
        for mode in [0o640, 0o604, 0o644] {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
            let e = store.load().unwrap_err();
            assert!(e.contains("read by others"), "{mode:o}: {e}");
        }
        access(&file, Access::OthersRead);
        let e = store.load().unwrap_err();
        assert!(e.contains("read by others"), "{e}");
        access(&file, Access::Mine);
        assert!(store.load().unwrap().is_some());
        // a link, even to a good key file
        let real = d.path().join("real");
        fs::rename(&file, &real).unwrap();
        crate::test_system::symlink(&real, &file);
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
        access(&other, Access::Mine);
        let linked = d.path().join("linked");
        crate::test_system::symlink(&other, &linked);
        let joined = d.path().join("joined");
        crate::test_system::junction(&other, &joined);
        for linked in [linked, joined] {
            assert!(FileStore::new(&linked).load().is_err());
            assert!(
                Key::new(Arc::new(FileStore::new(&linked)))
                    .public()
                    .is_err()
            );
        }
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
        fs::create_dir_all(&folder).unwrap();
        let _ = fs::remove_file(&file);
        // a named pipe does not hold the reading (none in a folder of
        // Windows')
        #[cfg(unix)]
        {
            // (the program: rustix has no `mknodat` on Apple's systems)
            let made = std::process::Command::new("mkfifo")
                .args(["-m", "600"])
                .arg(&file)
                .status()
                .unwrap();
            assert!(made.success());
            assert!(store.load().unwrap_err().contains("not a file"));
            fs::remove_file(&file).unwrap();
        }
        // a file of another size
        fs::write(&file, [1u8; 64]).unwrap();
        access(&file, Access::Mine);
        assert!(store.load().unwrap_err().contains("not a key Panda made"));
    }

    /// A first store for the tests, as the Keychain answers: none in this
    /// build (an ad-hoc signature's -34018), another refusal, or a key
    /// kept in memory, added only if none is there.
    struct Fake {
        load: Option<Refused>,
        add: Option<Refused>,
        held: Mutex<Option<[u8; 32]>>,
        loads: std::sync::atomic::AtomicUsize,
        adds: std::sync::atomic::AtomicUsize,
    }

    const WHY: &str = "this build of Panda is not signed for the Keychain";

    impl Fake {
        fn new(load: Option<Refused>, add: Option<Refused>) -> Arc<Fake> {
            Arc::new(Fake {
                load,
                add,
                held: Mutex::new(None),
                loads: Default::default(),
                adds: Default::default(),
            })
        }
        /// As the Keychain answers a build signed ad hoc (seen on the Mac,
        /// 2026-12-07): a read finds nothing, an addition is refused,
        /// -34018.
        fn not_in_this_build() -> Arc<Fake> {
            Fake::new(None, Some(Refused::NotInThisBuild(WHY.into())))
        }
        /// A first store that says so on reading too.
        fn not_in_this_build_at_all() -> Arc<Fake> {
            let r = Some(Refused::NotInThisBuild(WHY.into()));
            Fake::new(r.clone(), r)
        }
        fn calls(&self) -> (usize, usize) {
            use std::sync::atomic::Ordering::SeqCst;
            (self.loads.load(SeqCst), self.adds.load(SeqCst))
        }
    }

    impl FirstStore for Fake {
        fn place(&self) -> String {
            "in the fake Keychain".into()
        }
        fn load(&self) -> Result<Option<Seed>, Refused> {
            self.loads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if let Some(r) = &self.load {
                return Err(r.clone());
            }
            Ok(self.held.lock().unwrap().map(Seed::new))
        }
        fn add(&self, seed: &Seed) -> Result<Option<Seed>, Refused> {
            self.adds.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if let Some(r) = &self.add {
                return Err(r.clone());
            }
            let mut held = self.held.lock().unwrap();
            match *held {
                Some(theirs) => Ok(Some(Seed::new(theirs))),
                None => {
                    *held = Some(**seed);
                    Ok(None)
                }
            }
        }
    }

    fn first_or_file(first: &Arc<Fake>, folder: &Path) -> Arc<Key> {
        Arc::new(Key::new(Arc::new(FirstOrFile::new(
            first.clone(),
            FileStore::new(folder),
        ))))
    }

    /// Eight threads' first uses over two `Key`s (two processes) at once:
    /// the public keys they got.
    fn eight_at_once(keys: [Arc<Key>; 2]) -> Vec<PublicKey> {
        let barrier = Arc::new(std::sync::Barrier::new(8));
        (0..8)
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
            .collect()
    }

    /// The Keychain answering that this build has none (-34018), to the
    /// addition only (as the real one does) or to the reading too: the key
    /// is the file's, made once however many first uses race (20 rounds
    /// of 8 threads over two processes' stores), found again by the next
    /// process, and its place names the file and why.
    #[test]
    fn with_no_first_store_in_the_build_the_key_is_one_file() {
        for round in 0..40 {
            let d = tempfile::tempdir().unwrap();
            let folder = d.path().join("ssh");
            let first = if round % 2 == 0 {
                Fake::not_in_this_build()
            } else {
                Fake::not_in_this_build_at_all()
            };
            let got = eight_at_once([
                first_or_file(&first, &folder),
                first_or_file(&first, &folder),
            ]);
            assert!(
                got.iter().all(|k| k.key_data() == got[0].key_data()),
                "round {round}: two keys made"
            );
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "round {round}");
            let again = first_or_file(&first, &folder);
            assert_eq!(again.public().unwrap().key_data(), got[0].key_data());
            let file = folder.join(FILE_NAME);
            assert_eq!(
                again.place(),
                format!(
                    "in a file of Panda’s data folder ({}), since {WHY}",
                    file.display()
                )
            );
            assert_eq!(fs::metadata(&file).unwrap().len(), 32);
            for p in [&folder, &file] {
                assert_eq!(others(p).unwrap(), Others::default());
            }
        }
    }

    /// A first store that answers: the key is its, made once in it however
    /// many first uses race, and the file is never read nor made, even
    /// when one is there.
    #[test]
    fn a_first_store_that_answers_never_touches_the_file() {
        for round in 0..20 {
            let d = tempfile::tempdir().unwrap();
            let folder = d.path().join("ssh");
            let first = Fake::new(None, None);
            let got = eight_at_once([
                first_or_file(&first, &folder),
                first_or_file(&first, &folder),
            ]);
            assert!(
                got.iter().all(|k| k.key_data() == got[0].key_data()),
                "round {round}: two keys made"
            );
            assert!(!folder.exists(), "round {round}: a file store made");
            // the first's key is the one the threads got, made once
            let k = first_or_file(&first, &folder);
            assert_eq!(k.public().unwrap().key_data(), got[0].key_data());
            assert_eq!(k.place(), "in the fake Keychain");
            assert!(!folder.exists());
        }
        // a key file there already (an earlier build's): not read, not used
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("ssh");
        let old = Key::new(Arc::new(FileStore::new(&folder)))
            .public()
            .unwrap();
        let before = fs::read(folder.join(FILE_NAME)).unwrap();
        let first = Fake::new(None, None);
        let k = first_or_file(&first, &folder);
        let new = k.public().unwrap();
        assert_ne!(new.key_data(), old.key_data());
        assert!(first.held.lock().unwrap().is_some());
        assert_eq!(k.place(), "in the fake Keychain");
        assert_eq!(fs::read(folder.join(FILE_NAME)).unwrap(), before);
        // a file that Panda would refuse is not even looked at
        access(&folder.join(FILE_NAME), Access::OthersRead);
        assert_eq!(
            first_or_file(&first, &folder).public().unwrap().key_data(),
            new.key_data()
        );
    }

    /// Every other refusal of the first store (locked since the restart,
    /// cancelled, not a seed, an unknown status), on reading or on adding,
    /// is the answer, in its words, and no file is made; the place stays
    /// undecided. So is "none in this build" after the first held a key
    /// (which a signing cannot change within a process).
    #[test]
    fn every_other_refusal_of_the_first_is_said_and_makes_no_file() {
        let locked = || Some(Refused::Said("unlock it, then sync again".into()));
        for (load, add) in [(locked(), None), (None, locked())] {
            let d = tempfile::tempdir().unwrap();
            let folder = d.path().join("ssh");
            let first = Fake::new(load, add);
            let k = first_or_file(&first, &folder);
            assert_eq!(
                k.private().unwrap_err(),
                "unlock it, then sync again",
                "{:?}",
                first.calls()
            );
            assert!(
                k.place()
                    .starts_with("in the fake Keychain, or else in a file")
            );
            assert!(!folder.exists());
            assert!(first.held.lock().unwrap().is_none());
        }
        // a first store that held a key, then says this build has none:
        // refused, the file untouched
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("ssh");
        let first = Fake::not_in_this_build();
        *first.held.lock().unwrap() = Some([7; 32]);
        let store = FirstOrFile::new(first.clone(), FileStore::new(&folder));
        assert!(store.load().unwrap().is_some());
        assert_eq!(
            store.add(&Seed::new([8; 32])).unwrap_err(),
            format!("Panda’s key cannot be used now: {WHY}.")
        );
        assert_eq!(store.place(), "in the fake Keychain");
        assert!(!folder.exists());
    }

    /// Before the key's first use the place names both and asks the first
    /// store nothing; after it, the store the first use found.
    #[test]
    fn the_place_is_the_first_use_s_and_asks_nothing() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("ssh");
        let file = folder.join(FILE_NAME);
        for (first, then) in [
            (Fake::new(None, None), "in the fake Keychain".to_string()),
            (
                Fake::not_in_this_build(),
                format!(
                    "in a file of Panda’s data folder ({}), since {WHY}",
                    file.display()
                ),
            ),
        ] {
            let k = Key::new(Arc::new(FirstOrFile::new(
                first.clone(),
                FileStore::new(&folder),
            )));
            assert_eq!(
                k.place(),
                format!(
                    "in the fake Keychain, or else in a file of Panda’s data folder ({})",
                    file.display()
                )
            );
            assert_eq!(first.calls(), (0, 0));
            k.public().unwrap();
            assert_eq!(k.place(), then);
        }
    }
}
