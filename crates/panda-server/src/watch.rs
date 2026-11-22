//! Watching the vault for changes made by something else (integrity rule
//! 6): the system's notifications (inotify, FSEvents, ReadDirectoryChangesW,
//! through `notify`), gathered for a moment, then handed to the documents
//! (`Docs::changed`). Where watching does not work (some network and
//! virtual file systems), a page that opens a file still has its size and
//! time checked (`Doc::check_if_touched`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notify::{RecursiveMode, Watcher as _};
use tokio::sync::mpsc;

use crate::docs::Docs;

/// How long changes are gathered before they are handled: a program that
/// writes a file in steps, or a sync service that delivers many, is seen
/// once.
const GATHER: Duration = Duration::from_millis(50);

pub struct Watcher {
    _inner: notify::RecommendedWatcher,
}

impl Watcher {
    /// Watches `root` and everything under it; the paths that change come
    /// out of the receiver (`root` itself when the system lost track and
    /// everything must be checked).
    pub fn new(root: &Path) -> notify::Result<(Watcher, mpsc::UnboundedReceiver<PathBuf>)> {
        let (tx, rx) = mpsc::unbounded_channel();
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
        inner.watch(root, RecursiveMode::Recursive)?;
        Ok((Watcher { _inner: inner }, rx))
    }
}

/// Hands the changes to the documents, a gathering at a time.
pub async fn run(mut rx: mpsc::UnboundedReceiver<PathBuf>, docs: Arc<Docs>) {
    while let Some(first) = rx.recv().await {
        let mut paths = BTreeSet::from([first]);
        let until = tokio::time::Instant::now() + GATHER;
        while let Ok(Some(p)) = tokio::time::timeout_at(until, rx.recv()).await {
            paths.insert(p);
        }
        let docs = docs.clone();
        let paths: Vec<PathBuf> = paths.into_iter().collect();
        let _ = tokio::task::spawn_blocking(move || docs.changed(&paths)).await;
    }
}
