//! The library switcher's host (DESIGN, "The library switcher", "The
//! macOS application"): what the page's list asks
//! of the application, through its server (`panda_server::host`). One
//! for each server, which knows its own library (the current one). The
//! list is `shell::switcher_list` (tested on Linux); a switch, the folder
//! dialog and Forget are the main thread's work, as the Dock's, Open
//! Recent's and the dialog's are.
//!
//! The calls come on a blocking thread of the asking server's runtime. A
//! call that waits for the main thread waits at most [`WAIT`], under the
//! two seconds a server stopping waits for its blocking threads
//! (`shell::Running::stop`): the main thread may be the one stopping it.
//! What it did not hear in time is done all the same, and a failure then
//! is said in a dialog, as File's items say theirs.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc;
use std::time::Duration;

use panda_server::host::{Host, HostLibrary};
use panda_server::shell;
use tauri::{AppHandle, Manager};

use crate::{
    Shell, choose_folder_at, forget_library, lock, menus_said, open_libraries, open_manual,
    switch_to, tell,
};

/// How long a call waits for the main thread's answer.
const WAIT: Duration = Duration::from_millis(1500);

/// The switcher's host of one server.
pub struct MacHost {
    app: AppHandle,
    /// The library the server serves (its root; a file opened alone's
    /// file), once it runs.
    root: OnceLock<PathBuf>,
}

impl MacHost {
    pub fn new(app: &AppHandle) -> MacHost {
        MacHost {
            app: app.clone(),
            root: OnceLock::new(),
        }
    }

    /// The server runs, serving `root`.
    pub fn serves(&self, root: &Path) {
        let _ = self.root.set(root.to_path_buf());
    }

    /// `f` on the main thread; its answer, when it comes within [`WAIT`]
    /// (else `Ok`: it is done all the same, a failure said in a dialog).
    fn on_main(
        &self,
        f: impl FnOnce(&AppHandle) -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        let app = self.app.clone();
        self.app
            .run_on_main_thread(move || {
                let done = f(&app);
                if let Err(mpsc::SendError(Err(why))) = tx.send(done) {
                    tell(&app, why);
                }
            })
            .map_err(|e| format!("Panda could not do it: {e}"))?;
        rx.recv_timeout(WAIT).unwrap_or(Ok(()))
    }
}

impl Host for MacHost {
    fn libraries(&self) -> Vec<HostLibrary> {
        let shell = self.app.state::<Shell>();
        let open = open_libraries(&self.app);
        let recent = lock(&shell.recent).clone();
        shell::switcher_list(
            self.root.get().map(PathBuf::as_path),
            &open,
            &recent,
            &shell.home,
        )
    }

    fn switch(&self, key: &str) -> Result<(), String> {
        let key = key.to_string();
        self.on_main(move |app| switch_to(app, &key))
    }

    fn open_folder(&self, key: Option<&str>) -> Result<(), String> {
        // "Pick it again…": the dialog in the folder the library was in
        // (the nearest folder above it that is still there)
        let at = key
            .filter(|k| *k != shell::DRAFTS_KEY)
            .and_then(|k| Path::new(k).ancestors().skip(1).find(|a| a.is_dir()))
            .map(Path::to_path_buf);
        let app = self.app.clone();
        self.app
            .run_on_main_thread(move || choose_folder_at(&app, at))
            .map_err(|e| format!("Panda could not show the folder dialog: {e}"))
    }

    fn forget(&self, key: &str) -> Result<(), String> {
        let key = key.to_string();
        self.on_main(move |app| forget_library(app, &key))
    }

    fn has_manual(&self) -> bool {
        true
    }

    fn manual(&self) -> Result<(), String> {
        self.on_main(open_manual)
    }

    fn wants_menus(&self) -> bool {
        true
    }

    fn menus(&self, state: panda_server::menubar::MenuState) {
        // (kept for the window of this library; the menu bar set when it
        // is the one in front: nothing waits for it)
        let Some(root) = self.root.get().cloned() else {
            return;
        };
        let app = self.app.clone();
        let _ = self
            .app
            .run_on_main_thread(move || menus_said(&app, root, state));
    }
}
