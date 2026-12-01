//! The system's file coordination, for a library that asks for it (DESIGN,
//! "Coordinated reads and saves"): on iOS, a folder the person picked in
//! the system's picker (another application's folder, iCloud Drive), where
//! Apple asks that reads and writes go through `NSFileCoordinator`, which
//! makes a read wait for a download and keeps a sync from replacing a file
//! in the middle of Panda's write, and the other way round.
//!
//! The application gives a [`Coordinator`]; the core calls it around each
//! operation on a file's content or name, and does the operation itself,
//! inside, with plain `std::fs`, exactly as it would without one, with one
//! difference: a temporary file is never made in the library. A save's (or a
//! new file's) temporary is made in [`Coordinated::temporary`], a folder of
//! the application's own on the same disk, and renamed over the file inside
//! the coordinated write (Apple's "for replacing").
//!
//! Without a coordinator (Linux, the Mac, Panda's own folder on iOS, the
//! tests) nothing here is called: every caller takes its old path, as it
//! was, when `Library::coordinated` is `None`.
//!
//! What is coordinated, and why:
//!
//! | Operation | How | Why |
//! |---|---|---|
//! | Opening a note, reading an open note's file again (a change heard, the check on return, the read before a save) | a coordinated read | it must see a whole file, downloaded, never one another program is half way through writing |
//! | A save, a removed note made again, a conflict's second file, a new note or file, an image, a new folder, the library's settings file | a coordinated write "for replacing" of the file or folder, the temporary in Panda's own folder renamed in | Apple: "use it regardless of whether an item is actually in the way" when an item is made or replaced |
//! | A rename or a move, a removal (a move into `.panda/trash`) | a coordinated move ("for moving" the item, "for replacing" where it goes), and the system told it moved | other programs' references follow it |
//! | The list, search, the history's copy of a file moved, the links scanned at a rename, `/library/` | not coordinated | they read names, sizes or many files: 2,000 notes in iCloud read in 4.9 s coordinated, 0.16 s plainly |
//!
//! Two rules a [`Coordinator`] relies on:
//!
//! - **Never nested.** Apple: "do not nest calls to file coordinator
//!   methods inside the block". The core never calls the coordinator from
//!   inside a coordinated operation; [`Coordinated`] refuses such a call
//!   rather than risk a deadlock (an error, never a wait).
//! - **The path handed back is used, or nothing is done.** Apple: the URL
//!   passed to the block "may be different" when another program is moving
//!   the item. The core then does nothing there (it never writes to a
//!   guessed place): the operation fails with a sentence, and is tried
//!   again once the move is heard.

use std::cell::Cell;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What the application does around the core's operations on a library's
/// files. Each method runs its accessor at most once, synchronously, on the
/// calling thread (a blocking thread of the server, never an async one, and
/// never the application's main thread), with the path to use; `Err` is the
/// system's refusal, the accessor not run. The application should not wait
/// on its own main thread inside a call.
pub trait Coordinator: Send + Sync + 'static {
    /// A coordinated read of the file `file`.
    fn read(&self, file: &Path, read: &mut dyn FnMut(&Path)) -> io::Result<()>;
    /// A coordinated write of `item` (a file or a folder, there or not),
    /// "for replacing": the accessor makes it, or replaces it with another
    /// file renamed over it.
    fn write(&self, item: &Path, write: &mut dyn FnMut(&Path)) -> io::Result<()>;
    /// A coordinated move of `from` to `to` ("for moving", and "for
    /// replacing" at `to`); when the accessor says it moved, the system's
    /// other presenters are told.
    fn moving(
        &self,
        from: &Path,
        to: &Path,
        f: &mut dyn FnMut(&Path, &Path) -> bool,
    ) -> io::Result<()>;
    /// Whether the file `file`'s content is not on this device yet (iCloud
    /// Drive has not downloaded it): a read would wait for it to be
    /// fetched. Asked for each file of the list; it should answer from the
    /// file's metadata, without reading it. By default, no.
    fn remote(&self, _file: &Path) -> bool {
        false
    }
    /// Asks the system to fetch `files` (see [`Coordinator::remote`]), all
    /// at once, without waiting: a search of them reads them next. By
    /// default, nothing.
    fn fetch(&self, _files: &[PathBuf]) {}
}

/// A library's coordinator, and the folder of the application's own where
/// its temporary files are made (on the same disk as the library: a rename
/// across disks is refused, and so is the save).
#[derive(Clone)]
pub struct Coordinated {
    coordinator: Arc<dyn Coordinator>,
    temporary: PathBuf,
}

impl fmt::Debug for Coordinated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Coordinated")
            .field("temporary", &self.temporary)
            .finish_non_exhaustive()
    }
}

thread_local! {
    /// Whether this thread is inside a coordinated operation.
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// Marks the thread inside a coordinated operation while it lives.
struct Inside;

impl Inside {
    fn enter() -> io::Result<Inside> {
        if INSIDE.with(|i| i.replace(true)) {
            return Err(io::Error::other(
                "a coordinated operation was asked for inside another one (a fault of Panda's): \
                 nothing was done",
            ));
        }
        Ok(Inside)
    }
}

impl Drop for Inside {
    fn drop(&mut self) {
        INSIDE.with(|i| i.set(false));
    }
}

/// Whether this thread is inside a coordinated operation now.
pub fn inside() -> bool {
    INSIDE.with(Cell::get)
}

/// Whether the path the coordinator handed back, `at`, is the item asked
/// for, `asked` (one spelling or another of the same place: iOS's `/var`
/// is `/private/var`). An item that is not there is compared by its folder
/// and its name.
pub fn same_place(at: &Path, asked: &Path) -> bool {
    if at == asked {
        return true;
    }
    let real = |p: &Path| {
        p.canonicalize().ok().or_else(|| {
            let dir = p.parent()?.canonicalize().ok()?;
            Some(dir.join(p.file_name()?))
        })
    };
    matches!((real(at), real(asked)), (Some(a), Some(b)) if a == b)
}

/// The error when the coordinator handed back another path than the one
/// asked for: another program is moving the item.
fn moved(asked: &Path) -> io::Error {
    io::Error::other(format!(
        "{} was being moved or renamed by another program as Panda went to it: nothing was \
         done there; it is tried again",
        asked.file_name().map_or_else(
            || asked.display().to_string(),
            |n| n.to_string_lossy().into_owned()
        )
    ))
}

/// The error when the coordinator said yes and did not run the accessor.
fn not_run() -> io::Error {
    io::Error::other("the system's file coordination did not let Panda at the file")
}

impl Coordinated {
    /// `temporary` should be canonical (the server makes it and makes it
    /// so: `panda_server::Coordination`).
    pub fn new(coordinator: Arc<dyn Coordinator>, temporary: PathBuf) -> Coordinated {
        Coordinated {
            coordinator,
            temporary,
        }
    }

    /// The folder of the application's own where temporary files are made.
    pub fn temporary(&self) -> &Path {
        &self.temporary
    }

    /// `f` inside a coordinated read of `file`, given `file` (the path the
    /// coordinator handed back, checked to be the same place).
    pub fn read<T>(&self, file: &Path, f: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
        let _inside = Inside::enter()?;
        let mut f = Some(f);
        let mut out = None;
        self.coordinator.read(file, &mut |at| {
            if let Some(f) = f.take() {
                out = Some(if same_place(at, file) {
                    f(file)
                } else {
                    Err(moved(file))
                });
            }
        })?;
        out.unwrap_or_else(|| Err(not_run()))
    }

    /// `f` inside a coordinated write of `item`, "for replacing", given
    /// `item` (checked as for [`Coordinated::read`]).
    pub fn write<T>(&self, item: &Path, f: impl FnOnce(&Path) -> io::Result<T>) -> io::Result<T> {
        let _inside = Inside::enter()?;
        let mut f = Some(f);
        let mut out = None;
        self.coordinator.write(item, &mut |at| {
            if let Some(f) = f.take() {
                out = Some(if same_place(at, item) {
                    f(item)
                } else {
                    Err(moved(item))
                });
            }
        })?;
        out.unwrap_or_else(|| Err(not_run()))
    }

    /// `f` inside a coordinated move of `from` to `to`, given both (checked
    /// as for [`Coordinated::read`]); the system is told of the move when
    /// `f` succeeds.
    pub fn moving<T>(
        &self,
        from: &Path,
        to: &Path,
        f: impl FnOnce(&Path, &Path) -> io::Result<T>,
    ) -> io::Result<T> {
        let _inside = Inside::enter()?;
        let mut f = Some(f);
        let mut out = None;
        self.coordinator.moving(from, to, &mut |a, b| {
            let Some(f) = f.take() else {
                return false;
            };
            let r = if !same_place(a, from) {
                Err(moved(from))
            } else if !same_place(b, to) {
                Err(moved(to))
            } else {
                f(from, to)
            };
            let done = r.is_ok();
            out = Some(r);
            done
        })?;
        out.unwrap_or_else(|| Err(not_run()))
    }

    /// Writes `bytes` over the file `file` (or, `new`, where nothing is),
    /// as a save does inside a coordinated write: the temporary made in
    /// [`Coordinated::temporary`] and renamed over it
    /// (`save::write_atomic_via`, `save::write_new_via`). Not coordinated
    /// itself: call it inside [`Coordinated::write`].
    pub fn put(&self, file: &Path, bytes: &[u8], new: bool) -> io::Result<()> {
        std::fs::create_dir_all(&self.temporary)?;
        if new {
            crate::save::write_new_via(file, bytes, &self.temporary)
        } else {
            crate::save::write_atomic_via(file, bytes, &self.temporary)
        }
    }

    /// [`Coordinator::remote`] of `file`.
    pub fn remote(&self, file: &Path) -> bool {
        self.coordinator.remote(file)
    }

    /// [`Coordinator::fetch`] of `files`.
    pub fn fetch(&self, files: &[PathBuf]) {
        if !files.is_empty() {
            self.coordinator.fetch(files);
        }
    }
}

/// A coordinator for the tests (here, the server's, the end-to-end
/// tests' made-up application): it records each call, in order, and can be
/// told to refuse, to hand back another path, or to run something (another
/// program's change) before the accessor of the next write. It coordinates
/// nothing.
pub mod recording {
    use super::*;
    use std::collections::HashSet;
    use std::sync::Mutex;

    /// A call, as recorded: `read PATH`, `write PATH`, `move FROM -> TO`,
    /// each with what came of it (`ok`, `refused`), and `nested` for a call
    /// made inside another (which must never be).
    pub type Calls = Arc<Mutex<Vec<String>>>;

    type Before = Box<dyn FnOnce(&Path) + Send>;

    #[derive(Default)]
    pub struct Recording {
        pub calls: Calls,
        /// Refuse every call (the system's error), until set back.
        pub refuse: Mutex<bool>,
        /// Hand back this path instead of the one asked for, to the next
        /// write or move (another program is moving the item).
        pub elsewhere: Mutex<Option<PathBuf>>,
        /// Run before the accessor of the next write: another program's
        /// coordinated write served just before Panda's.
        pub before_write: Mutex<Option<Before>>,
        /// The files whose content is not on the device.
        pub remote: Mutex<HashSet<PathBuf>>,
        /// What was asked to be fetched.
        pub fetched: Mutex<Vec<PathBuf>>,
        depth: Mutex<usize>,
    }

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    impl Recording {
        pub fn new() -> Arc<Recording> {
            Arc::new(Recording::default())
        }

        /// The calls so far, and none kept.
        pub fn take(&self) -> Vec<String> {
            std::mem::take(&mut *lock(&self.calls))
        }

        fn call(&self, what: String, elsewhere: bool) -> io::Result<PathBuf> {
            let mut depth = lock(&self.depth);
            if *depth > 0 {
                lock(&self.calls).push(format!("nested {what}"));
            }
            if *lock(&self.refuse) {
                lock(&self.calls).push(format!("{what} refused"));
                return Err(io::Error::other("the coordinator refused (a test)"));
            }
            *depth += 1;
            lock(&self.calls).push(what);
            Ok(if elsewhere {
                lock(&self.elsewhere).take().unwrap_or_default()
            } else {
                PathBuf::new()
            })
        }

        fn done(&self) {
            *lock(&self.depth) -= 1;
        }

        fn at<'a>(given: &'a Path, elsewhere: &'a Path) -> &'a Path {
            if elsewhere.as_os_str().is_empty() {
                given
            } else {
                elsewhere
            }
        }
    }

    impl Coordinator for Recording {
        fn read(&self, file: &Path, read: &mut dyn FnMut(&Path)) -> io::Result<()> {
            let elsewhere = self.call(format!("read {}", file.display()), false)?;
            read(Self::at(file, &elsewhere));
            self.done();
            Ok(())
        }

        fn write(&self, item: &Path, write: &mut dyn FnMut(&Path)) -> io::Result<()> {
            let elsewhere = self.call(format!("write {}", item.display()), true)?;
            if let Some(before) = lock(&self.before_write).take() {
                before(item);
            }
            write(Self::at(item, &elsewhere));
            self.done();
            Ok(())
        }

        fn moving(
            &self,
            from: &Path,
            to: &Path,
            f: &mut dyn FnMut(&Path, &Path) -> bool,
        ) -> io::Result<()> {
            let elsewhere =
                self.call(format!("move {} -> {}", from.display(), to.display()), true)?;
            let moved = f(Self::at(from, &elsewhere), to);
            self.done();
            lock(&self.calls).push(format!("moved {moved}"));
            Ok(())
        }

        fn remote(&self, file: &Path) -> bool {
            lock(&self.remote).contains(file)
        }

        fn fetch(&self, files: &[PathBuf]) {
            lock(&self.fetched).extend(files.iter().cloned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::recording::Recording;
    use super::*;
    use std::fs;

    #[test]
    fn a_call_inside_another_is_refused_never_made() {
        let d = tempfile::tempdir().unwrap();
        let rec = Recording::new();
        let c = Coordinated::new(rec.clone(), d.path().join("tmp"));
        let file = d.path().join("a.md");
        fs::write(&file, "a").unwrap();
        let inner = c
            .read(&file, |_| Ok(c.write(&file, |_| Ok(())).unwrap_err()))
            .unwrap();
        assert!(inner.to_string().contains("inside another"), "{inner}");
        // (only the outer call reached the coordinator)
        assert_eq!(rec.take(), vec![format!("read {}", file.display())]);
        assert!(!inside());
        // and the thread is free again after
        c.write(&file, |_| Ok(())).unwrap();
    }

    #[test]
    fn another_path_handed_back_is_never_used() {
        let d = tempfile::tempdir().unwrap();
        let rec = Recording::new();
        let c = Coordinated::new(rec.clone(), d.path().join("tmp"));
        let (file, other) = (d.path().join("a.md"), d.path().join("b.md"));
        fs::write(&file, "a").unwrap();
        fs::write(&other, "b").unwrap();
        *rec.elsewhere.lock().unwrap() = Some(other.clone());
        let e = c.write(&file, |at| c.put(at, b"new", false)).unwrap_err();
        assert!(e.to_string().contains("being moved"), "{e}");
        assert_eq!(fs::read(&file).unwrap(), b"a");
        assert_eq!(fs::read(&other).unwrap(), b"b");
        // the same place by another spelling is the same place
        let spelled = d.path().join(".").join("a.md");
        *rec.elsewhere.lock().unwrap() = Some(spelled);
        c.write(&file, |at| c.put(at, b"new", false)).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(fs::read_dir(c.temporary()).unwrap().count(), 0);
    }

    #[test]
    fn a_refusal_runs_nothing() {
        let d = tempfile::tempdir().unwrap();
        let rec = Recording::new();
        let c = Coordinated::new(rec.clone(), d.path().join("tmp"));
        let file = d.path().join("a.md");
        fs::write(&file, "a").unwrap();
        *rec.refuse.lock().unwrap() = true;
        let mut ran = false;
        assert!(
            c.write(&file, |at| {
                ran = true;
                c.put(at, b"new", false)
            })
            .is_err()
        );
        assert!(!ran);
        assert_eq!(fs::read(&file).unwrap(), b"a");
    }
}
