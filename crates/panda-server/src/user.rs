//! The person's settings file (`panda_core::user`): read at start, and
//! watched, so that every page connected gets the new values when the
//! person saves it, without a reload. Its folder is watched, not the file:
//! editors save by writing another file and renaming it over this one.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notify::{RecursiveMode, Watcher as _};
use panda_core::Message;
use panda_core::protocol::Settings;
use panda_core::user::{self, Loaded, UserSettings};
use tokio::sync::mpsc;

use crate::docs::Docs;

/// How long changes are gathered before the file is read: an editor's save
/// is several events.
const GATHER: Duration = Duration::from_millis(50);

pub struct UserFile {
    /// `None` when no configuration folder is known and none was given:
    /// the defaults, always.
    path: Option<PathBuf>,
    loaded: Mutex<Loaded>,
}

impl UserFile {
    /// Reads the file at `path` (made absolute), if any.
    pub fn new(path: Option<PathBuf>) -> UserFile {
        let path = path.map(|p| std::path::absolute(&p).unwrap_or(p));
        let loaded = match &path {
            Some(p) => user::read(p, &UserSettings::default()),
            None => Loaded {
                settings: UserSettings::default(),
                notes: Vec::new(),
            },
        };
        UserFile {
            path,
            loaded: Mutex::new(loaded),
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The settings in force, as the page gets them, and what the file
    /// held that was not used.
    pub fn current(&self) -> (Settings, Vec<String>) {
        let loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        (self.message(&loaded.settings), loaded.notes.clone())
    }

    fn message(&self, values: &UserSettings) -> Settings {
        Settings {
            file: self
                .path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            values: values.clone(),
        }
    }

    /// Reads the file again; the event to send when anything changed (the
    /// values, or what is said about them).
    fn reload(&self) -> Option<Message> {
        let path = self.path.as_ref()?;
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        let next = user::read(path, &loaded.settings);
        if next == *loaded {
            return None;
        }
        for n in &next.notes {
            eprintln!("panda: {n}");
        }
        *loaded = next;
        Some(Message::Settings {
            settings: self.message(&loaded.settings),
            notes: loaded.notes.clone(),
        })
    }
}

pub struct Watcher {
    _inner: notify::RecommendedWatcher,
}

/// Watches the file's folder and tells every page when the file changed.
/// A folder that is not there is not watched (the file is read at the
/// next start); why is returned.
pub fn watch(file: Arc<UserFile>, docs: Arc<Docs>) -> Result<Watcher, String> {
    let path = file.path().ok_or("no settings file")?;
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(format!("{} is not a file's path", path.display()));
    };
    let name = name.to_owned();
    let (tx, rx) = mpsc::unbounded_channel();
    let handler = move |event: notify::Result<notify::Event>| {
        let ours = match &event {
            Ok(e) => e.need_rescan() || e.paths.iter().any(|p| p.file_name() == Some(&name)),
            Err(_) => true,
        };
        if ours {
            let _ = tx.send(());
        }
    };
    let mut inner = notify::RecommendedWatcher::new(handler, notify::Config::default())
        .map_err(|e| e.to_string())?;
    inner
        .watch(folder, RecursiveMode::NonRecursive)
        .map_err(|e| format!("{}: {e}", folder.display()))?;
    tokio::spawn(run(rx, file, docs));
    Ok(Watcher { _inner: inner })
}

async fn run(mut rx: mpsc::UnboundedReceiver<()>, file: Arc<UserFile>, docs: Arc<Docs>) {
    while rx.recv().await.is_some() {
        let until = tokio::time::Instant::now() + GATHER;
        while let Ok(Some(())) = tokio::time::timeout_at(until, rx.recv()).await {}
        let f = file.clone();
        if let Ok(Some(m)) = tokio::task::spawn_blocking(move || f.reload()).await {
            docs.shared().tell_all(&m);
        }
    }
}
