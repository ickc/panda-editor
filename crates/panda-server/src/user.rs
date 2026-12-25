//! The person's settings file (`panda_core::user`) and, beside it, their
//! keymap (`panda_core::keymap`): read at start, and watched, so that every
//! page connected gets the new values when the person saves either, without
//! a reload. Their folder is watched, not the files: editors save by
//! writing another file and renaming it over the one saved.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notify::{RecursiveMode, Watcher as _};
use panda_core::Message;
use panda_core::keymap;
use panda_core::protocol::Settings;
use panda_core::user::{self, Loaded, UserSettings};
use tokio::sync::mpsc;

/// How long changes are gathered before the file is read: an editor's save
/// is several events.
const GATHER: Duration = Duration::from_millis(50);

/// How long what the file holds that is not used (bad JSON, a value
/// refused) must stay so before the pages are told: the settings file
/// typed in Panda itself is saved 300 ms after each pause (`DEBOUNCE`), and
/// a half-typed key would otherwise raise a notice at each pause (DESIGN,
/// "The person's settings file", measured). Values put right go at once.
pub const HOLD: Duration = Duration::from_millis(1500);

pub struct UserFile {
    /// `None` when no configuration folder is known and none was given:
    /// the defaults, always.
    path: Option<PathBuf>,
    loaded: Mutex<(Loaded, keymap::Loaded)>,
    /// The keys of a window around the server (`Config::shell_keys`), put
    /// before the person's.
    shell_keys: Vec<keymap::KeyBlock>,
    /// Who commits by the settings of the computer the person sits at, when
    /// it is another one (`remote`).
    #[cfg(feature = "remote")]
    pub(crate) guest: std::sync::OnceLock<user::GitPerson>,
}

impl UserFile {
    /// Reads the file at `path` (made absolute), if any. `shell_keys` go
    /// before the person's keymap in what the page gets.
    pub fn new(path: Option<PathBuf>, shell_keys: Vec<keymap::KeyBlock>) -> UserFile {
        let path = path.map(|p| std::path::absolute(&p).unwrap_or(p));
        let loaded = match &path {
            Some(p) => user::read(p, &UserSettings::default()),
            None => Loaded {
                settings: UserSettings::default(),
                notes: Vec::new(),
            },
        };
        let keys = match &path {
            Some(p) => keymap::read(&keymap_beside(p), &[]),
            None => keymap::Loaded::default(),
        };
        UserFile {
            path,
            loaded: Mutex::new((loaded, keys)),
            shell_keys,
            #[cfg(feature = "remote")]
            guest: std::sync::OnceLock::new(),
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Who commits where git names no one (the file's `git`), as read
    /// last: the person's file only, never a page's word.
    pub fn git_person(&self) -> Option<user::GitPerson> {
        #[cfg(feature = "remote")]
        if let Some(guest) = self.guest.get() {
            return Some(guest.clone());
        }
        let loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        loaded.0.settings.git.clone()
    }

    /// The settings and the keys in force, as the page gets them, and what
    /// the two files held that was not used.
    pub fn current(&self) -> (Settings, Vec<String>) {
        let loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        (self.message(&loaded), notes_of(&loaded))
    }

    /// `look` chosen in the page, written in the settings file (its keys
    /// alone; the file made with Panda's defaults when there is none); the
    /// event for every page, when something changed. Why not, in a
    /// sentence, naming the file. A symbolic link is followed, never
    /// replaced: a settings file kept with others in a repository.
    pub fn choose(&self, look: user::Look) -> Result<Option<Message>, String> {
        let Some(path) = &self.path else {
            return Err("No settings file is known here: start Panda with --settings FILE.".into());
        };
        let why = |e: &dyn std::fmt::Display| {
            format!("The settings file {} was not changed: {e}.", path.display())
        };
        crate::menubar::settings_file(path).map_err(|e| why(&e))?;
        let file = panda_core::paths::real(path).map_err(|e| why(&e))?;
        let text = std::fs::read_to_string(&file).map_err(|e| why(&e))?;
        // (as the file is now: a save a moment ago may not be read yet)
        let last = self
            .loaded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .0
            .settings
            .clone();
        let now = user::parse(&text, &last).settings;
        let new = user::with_look(&text, look, &now).map_err(|e| why(&e))?;
        if new != text {
            panda_core::save::write_atomic(&file, new.as_bytes()).map_err(|e| why(&e))?;
        }
        Ok(self.reload())
    }

    fn message(&self, (settings, keys): &(Loaded, keymap::Loaded)) -> Settings {
        Settings {
            file: self
                .path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            values: settings.settings.clone(),
            keymap: self
                .shell_keys
                .iter()
                .chain(&keys.blocks)
                .cloned()
                .collect(),
        }
    }

    /// Reads the two files again; the event to send when anything changed
    /// (the values, the keys, or what is said about them).
    fn reload(&self) -> Option<Message> {
        let path = self.path.as_ref()?;
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        let next = (
            user::read(path, &loaded.0.settings),
            keymap::read(&keymap_beside(path), &loaded.1.blocks),
        );
        if next == *loaded {
            return None;
        }
        for n in notes_of(&next) {
            eprintln!("panda: {n}");
        }
        *loaded = next;
        Some(Message::Settings {
            settings: Box::new(self.message(&loaded)),
            notes: notes_of(&loaded),
        })
    }
}

/// The keymap's file: in the folder of the settings file.
fn keymap_beside(settings: &Path) -> PathBuf {
    settings.with_file_name(keymap::FILE_NAME)
}

fn notes_of((settings, keys): &(Loaded, keymap::Loaded)) -> Vec<String> {
    settings.notes.iter().chain(&keys.notes).cloned().collect()
}

/// What is said when the files' folder cannot be watched.
pub fn unwatched(why: &str) -> String {
    format!("panda: the settings file is not watched ({why}): it is read at the next start")
}

pub struct Watcher {
    _inner: notify::RecommendedWatcher,
}

/// Watches the files' folder; `tell` is given what every page is to know
/// when either changed, and `touched` is called at each change. The folder
/// is made when it is not there (a first start), so that a file put in it
/// later is read; why it cannot be watched is returned.
pub fn watch(
    file: Arc<UserFile>,
    tell: impl Fn(&Message) + Send + Sync + 'static,
    touched: impl Fn() + Send + Sync + 'static,
) -> Result<Watcher, String> {
    let path = file.path().ok_or("no settings file")?;
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(format!("{} is not a file’s path", path.display()));
    };
    let name = name.to_owned();
    let (tx, rx) = mpsc::unbounded_channel();
    let handler = move |event: notify::Result<notify::Event>| {
        let ours = match &event {
            // (not a file being read: reading it here, `reload`, would
            // otherwise be a change, and what is held would never go out)
            Ok(e) if e.kind.is_access() => false,
            Ok(e) => {
                e.need_rescan()
                    || e.paths.iter().any(|p| {
                        p.file_name() == Some(&name)
                            || p.file_name() == Some(keymap::FILE_NAME.as_ref())
                    })
            }
            Err(_) => true,
        };
        if ours {
            let _ = tx.send(());
        }
    };
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut inner = notify::RecommendedWatcher::new(handler, notify::Config::default())
        .map_err(|e| e.to_string())?;
    inner
        .watch(folder, RecursiveMode::NonRecursive)
        .map_err(|e| format!("{}: {e}", folder.display()))?;
    tokio::spawn(run(rx, file, tell, Arc::new(touched)));
    Ok(Watcher { _inner: inner })
}

async fn run(
    mut rx: mpsc::UnboundedReceiver<()>,
    file: Arc<UserFile>,
    tell: impl Fn(&Message),
    touched: Arc<impl Fn() + Send + Sync + 'static>,
) {
    // what is said about the file, held until it has stayed so for `HOLD`
    // (a file being typed in Panda is saved at each pause: DESIGN, "The
    // person's settings file"); values that are good again go at once
    let mut held: Option<Message> = None;
    loop {
        let got = match &held {
            Some(_) => match tokio::time::timeout(HOLD, rx.recv()).await {
                Err(_) => {
                    if let Some(m) = held.take() {
                        tell(&m);
                    }
                    continue;
                }
                Ok(got) => got,
            },
            None => rx.recv().await,
        };
        if got.is_none() {
            break;
        }
        let until = tokio::time::Instant::now() + GATHER;
        while let Ok(Some(())) = tokio::time::timeout_at(until, rx.recv()).await {}
        let f = file.clone();
        if let Ok(Some(m)) = tokio::task::spawn_blocking(move || f.reload()).await {
            match &m {
                Message::Settings { notes, .. } if !notes.is_empty() => held = Some(m),
                _ => {
                    held = None;
                    tell(&m);
                }
            }
        }
        let touched = touched.clone();
        let _ = tokio::task::spawn_blocking(move || touched()).await;
    }
}
