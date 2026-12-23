//! Watching the library for changes made by something else (integrity rule
//! 6): the system's notifications (inotify, FSEvents, ReadDirectoryChangesW,
//! through `notify`), gathered for a moment, then handed to the documents
//! (`Docs::changed`). Where watching does not work (some network and
//! virtual file systems), a page that opens a file still has its size and
//! time checked (`Doc::check_if_touched`).
//!
//! A file opened alone is watched itself, not its folder (which macOS's
//! sandbox does not let Panda read; FSEvents watches a file's path). Where
//! the system watches a file by its inode (Linux's inotify), a file
//! replaced by a rename (every save) is watched again after each change.
//!
//! On iOS the system's watcher is not used ([`SYSTEM`]): `notify` is
//! kqueue there, which loses a note once a save has replaced it and
//! watches nothing at all beyond a few hundred files, in silence (DESIGN,
//! "The iOS application"). The application reports what it hears instead
//! ([`Watcher::report`]: its file presenter), into the same gathering, and
//! checks the library when it comes back on the screen (`Docs::recheck`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use notify::{RecursiveMode, Watcher as _};
use tokio::sync::mpsc;

use crate::docs::Docs;

/// How long changes are gathered before they are handled: a program that
/// writes a file in steps, or a sync service that delivers many, is seen
/// once.
const GATHER: Duration = Duration::from_millis(50);

/// Whether the system's watcher is used here: everywhere but on iOS.
pub const SYSTEM: bool = !cfg!(target_os = "ios");

pub struct Watcher {
    /// The system's watcher; none where it is not used ([`SYSTEM`]).
    inner: Option<Arc<Mutex<notify::RecommendedWatcher>>>,
    /// A file watched alone (`recursive` false), and not a folder.
    file: Option<PathBuf>,
    /// Where the paths the application reports go: the system's way in.
    tx: mpsc::UnboundedSender<PathBuf>,
}

/// What [`run`] needs to watch a file alone again (gone with the watcher).
pub struct Again {
    inner: Weak<Mutex<notify::RecommendedWatcher>>,
    file: PathBuf,
}

impl Again {
    /// Watches the file again, where the system watches a file by its
    /// inode: the one watched may have been replaced. (A file that is not
    /// there is not watched until it is: a file removed by another program
    /// and made again by it is noticed when a page opens it, or when an
    /// edit writes it.)
    fn watch(&self) {
        if cfg!(target_os = "macos") || cfg!(windows) {
            // (FSEvents and Windows watch by path)
            return;
        }
        if let Some(inner) = self.inner.upgrade() {
            let mut w = inner.lock().unwrap_or_else(|e| e.into_inner());
            let _ = w.unwatch(&self.file);
            let _ = w.watch(&self.file, RecursiveMode::NonRecursive);
        }
    }
}

impl Watcher {
    /// Watches `root` and everything under it (`recursive`), or the file
    /// `root` alone; the paths that change come out of the receiver
    /// (`root` itself when the system lost track and everything must be
    /// checked), with those [`Watcher::report`] is given. Where the
    /// system's watcher is not used ([`SYSTEM`]), only those.
    pub fn new(
        root: &Path,
        recursive: bool,
    ) -> notify::Result<(Watcher, mpsc::UnboundedReceiver<PathBuf>)> {
        Watcher::with(root, recursive, SYSTEM)
    }

    /// [`Watcher::new`], the system's watcher used or not.
    fn with(
        root: &Path,
        recursive: bool,
        system: bool,
    ) -> notify::Result<(Watcher, mpsc::UnboundedReceiver<PathBuf>)> {
        let (tx, rx) = mpsc::unbounded_channel();
        let file = (!recursive).then(|| root.to_path_buf());
        if !system {
            let watcher = Watcher {
                inner: None,
                file,
                tx,
            };
            return Ok((watcher, rx));
        }
        let reported = tx.clone();
        let all = root.to_path_buf();
        let handler = move |event: notify::Result<notify::Event>| match event {
            Ok(e) if e.need_rescan() => {
                let _ = tx.send(all.clone());
            }
            Ok(e) => {
                // (only what changes a file or a name; not reads)
                if !matches!(e.kind, notify::EventKind::Access(_)) {
                    for p in e.paths {
                        let _ = tx.send(p);
                    }
                }
            }
            Err(_) => {
                let _ = tx.send(all.clone());
            }
        };
        // symbolic links to folders are not followed, as the list does not
        // follow them
        let config = notify::Config::default().with_follow_symlinks(false);
        let mut inner = notify::RecommendedWatcher::new(handler, config)?;
        let mode = if recursive {
            RecursiveMode::Recursive
        } else {
            RecursiveMode::NonRecursive
        };
        inner.watch(root, mode)?;
        let watcher = Watcher {
            inner: Some(Arc::new(Mutex::new(inner))),
            file,
            tx: reported,
        };
        Ok((watcher, rx))
    }

    /// For a file watched alone by the system, what [`run`] needs to watch
    /// it again.
    pub fn again(&self) -> Option<Again> {
        let inner = self.inner.as_ref()?;
        self.file.as_ref().map(|file| Again {
            inner: Arc::downgrade(inner),
            file: file.clone(),
        })
    }

    /// Paths another program changed, as the application heard of them
    /// (iOS's file presenter): handled as the system's are, gathered with
    /// them. From any thread; it does not wait.
    pub fn report(&self, paths: impl IntoIterator<Item = PathBuf>) {
        for p in paths {
            let _ = self.tx.send(p);
        }
    }
}

/// Hands the changes to the documents, a gathering at a time; a file
/// watched alone is watched again first, so that a change after this one
/// is seen whatever this one did to the file.
pub async fn run(mut rx: mpsc::UnboundedReceiver<PathBuf>, docs: Arc<Docs>, again: Option<Again>) {
    let again = again.map(Arc::new);
    while let Some(first) = rx.recv().await {
        let mut paths = BTreeSet::from([first]);
        let until = tokio::time::Instant::now() + GATHER;
        while let Ok(Some(p)) = tokio::time::timeout_at(until, rx.recv()).await {
            paths.insert(p);
        }
        let docs = docs.clone();
        let paths: Vec<PathBuf> = paths.into_iter().collect();
        #[cfg(windows)]
        let paths = as_told(paths, docs.library().root());
        let again = again.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if let Some(a) = again {
                a.watch();
            }
            docs.changed(&paths)
        })
        .await;
    }
}

/// More changes than this at once on Windows are taken for all of them.
#[cfg(windows)]
const MANY: usize = 32;

/// What to look at on Windows for the changes told of. ReadDirectoryChangesW
/// says when more came than it had room for (16 KB of names), but `notify`
/// (8.2) does not pass that on: so when many come at once, everything under
/// `root` is looked at. And it may tell of a file by its short name
/// (`NOTES~1.MD`), which is no name of the library's: the whole name is
/// asked for, and where the file is gone, everything is looked at again.
#[cfg(windows)]
fn as_told(paths: Vec<PathBuf>, root: &Path) -> Vec<PathBuf> {
    let short = |p: &Path| {
        p.strip_prefix(root)
            .is_ok_and(|r| r.to_string_lossy().contains('~'))
    };
    if paths.len() >= MANY {
        return vec![root.to_path_buf()];
    }
    paths
        .into_iter()
        .map(|p| match short(&p) {
            false => p,
            // (its folder's whole name when it is a link itself)
            true => panda_core::paths::real_in(root, &p).unwrap_or_else(|_| root.to_path_buf()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn many_changes_and_short_names() {
        let dir = tempfile::tempdir().unwrap();
        let root = panda_core::paths::real(dir.path()).unwrap();
        let at = |n: &str| root.join(n);
        std::fs::write(at("a~b.md"), "a").unwrap();
        assert_eq!(
            as_told(vec![at("a.md"), at("a~b.md")], &root),
            [at("a.md"), at("a~b.md")]
        );
        assert_eq!(as_told(vec![at("GONE~1.MD")], &root), vec![root.clone()]);
        let many = (0..MANY).map(|n| at(&format!("{n}.md"))).collect();
        assert_eq!(as_told(many, &root), vec![root.clone()]);
    }

    /// Where the system's watcher is not used (iOS), only what the
    /// application reports comes out; where it is, both do.
    #[test]
    fn reported_paths_come_out_with_the_system_or_without_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = panda_core::paths::real(dir.path()).unwrap();
        let (w, mut rx) = Watcher::with(&root, true, false).unwrap();
        assert!(w.again().is_none());
        std::fs::write(root.join("a.md"), "a").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(rx.try_recv().is_err(), "the system's watcher is not used");
        w.report([root.join("b.md"), root.join("c.md")]);
        assert_eq!(rx.try_recv().unwrap(), root.join("b.md"));
        assert_eq!(rx.try_recv().unwrap(), root.join("c.md"));
        drop(w);
        assert!(rx.try_recv().is_err());

        let (w, mut rx) = Watcher::with(&root, true, true).unwrap();
        w.report([root.join("d.md")]);
        std::fs::write(root.join("a.md"), "changed").unwrap();
        let mut seen = BTreeSet::new();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !(seen.contains(&root.join("a.md")) && seen.contains(&root.join("d.md")))
            && std::time::Instant::now() < until
        {
            match rx.try_recv() {
                Ok(p) => {
                    seen.insert(p);
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        assert!(seen.contains(&root.join("d.md")), "{seen:?}");
        assert!(seen.contains(&root.join("a.md")), "{seen:?}");
    }
}
