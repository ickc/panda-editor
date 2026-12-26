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

use panda_core::protocol::FileManager;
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
    /// The server's base address (`http://127.0.0.1:PORT/SECRET/`), once
    /// it runs: the engine page's (`site-store`).
    base: OnceLock<String>,
}

impl MacHost {
    pub fn new(app: &AppHandle) -> MacHost {
        MacHost {
            app: app.clone(),
            root: OnceLock::new(),
            base: OnceLock::new(),
        }
    }

    /// The server runs, serving `root` at `base`.
    pub fn serves(&self, root: &Path, base: &str) {
        let _ = self.root.set(root.to_path_buf());
        let _ = self.base.set(base.to_string());
    }

    /// `f` on the main thread; its answer, when it comes within [`WAIT`]
    /// (else `Ok`: it is done all the same, a failure said in a dialog).
    fn on_main(
        &self,
        f: impl FnOnce(&AppHandle) -> Result<(), String> + Send + 'static,
    ) -> Result<(), String> {
        ask_main(&self.app, f)
    }
}

/// [`MacHost::on_main`], of `app`.
pub fn ask_main(
    app: &AppHandle,
    f: impl FnOnce(&AppHandle) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let main = app.clone();
    app.run_on_main_thread(move || {
        let done = f(&main);
        if let Err(mpsc::SendError(Err(why))) = tx.send(done) {
            tell(&main, why);
        }
    })
    .map_err(|e| format!("Panda could not do it: {e}"))?;
    rx.recv_timeout(WAIT).unwrap_or(Ok(()))
}

/// The label of the engine page's web view of the library of `root`
/// (`site-store`: DESIGN, "The Site view in the App Store build").
pub fn engine_label(root: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    root.hash(&mut h);
    format!("engine-{:016x}", h.finish())
}

impl Host for MacHost {
    /// The engine page (`site-store`): a window never shown, its web view
    /// at the server's `engine/`, kept to that address; closed when no
    /// site of the library is open (and with the server).
    fn engine(&self, shown: bool) {
        let (Some(root), Some(base)) = (self.root.get().cloned(), self.base.get().cloned()) else {
            return;
        };
        let label = engine_label(&root);
        let _ = self.app.run_on_main_thread({
            let app = self.app.clone();
            move || {
                let open = app.get_webview_window(&label);
                match (shown, open) {
                    (true, None) => {
                        let Ok(url) = tauri::Url::parse(&format!("{base}engine/")) else {
                            return;
                        };
                        let keep = base.clone();
                        let built = tauri::WebviewWindowBuilder::new(
                            &app,
                            &label,
                            tauri::WebviewUrl::External(url),
                        )
                        .title("Panda: pandoc")
                        .visible(false)
                        .focused(false)
                        .incognito(true)
                        // (WebKit suspends a web view that is in no
                        // visible window: the engine stopped taking
                        // calls after a minute or so hidden, seen on
                        // the Mac's launch check; macOS 14 and later)
                        .background_throttling(
                            tauri::utils::config::BackgroundThrottlingPolicy::Disabled,
                        )
                        .disable_drag_drop_handler()
                        .on_navigation(move |u| u.as_str().starts_with(&format!("{keep}engine/")))
                        .build();
                        if let Err(e) = built {
                            eprintln!("panda: the Site view's pandoc page could not start: {e}");
                        }
                        #[cfg(feature = "bench")]
                        eprintln!("bench: engine shown");
                    }
                    (false, Some(w)) => {
                        let _ = w.destroy();
                        #[cfg(feature = "bench")]
                        eprintln!("bench: engine closed");
                    }
                    _ => {}
                }
            }
        });
    }

    fn libraries(&self) -> Vec<HostLibrary> {
        let shell = self.app.state::<Shell>();
        let open = open_libraries(&self.app);
        let recent = lock(&shell.recent).clone();
        shell::switcher_list(
            self.root.get().map(PathBuf::as_path),
            &open,
            &recent,
            &crate::remote::kept(&shell),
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

    fn has_remote(&self) -> bool {
        true
    }

    fn open_remote(&self) -> Result<(), String> {
        self.on_main(|app| {
            crate::remote::open(app);
            Ok(())
        })
    }

    fn forget(&self, key: &str) -> Result<(), String> {
        let key = key.to_string();
        self.on_main(move |app| forget_library(app, &key))
    }

    fn has_settings(&self) -> bool {
        true
    }

    fn settings(&self) -> Result<(), String> {
        self.on_main(|app| {
            crate::open_settings(app);
            Ok(())
        })
    }

    fn has_manual(&self) -> bool {
        true
    }

    fn manual(&self) -> Result<(), String> {
        self.on_main(open_manual)
    }

    fn file_manager(&self) -> Option<FileManager> {
        Some(FileManager::HERE)
    }

    #[cfg(target_os = "macos")]
    fn reveal(&self, path: &Path) -> Result<(), String> {
        let path = path.to_path_buf();
        self.on_main(move |_| {
            crate::macos::reveal(&path)
                .then_some(())
                .ok_or_else(|| "The Finder could not show it.".to_string())
        })
    }

    #[cfg(target_os = "macos")]
    fn copy(&self, text: &str) -> Result<(), String> {
        let text = text.to_string();
        self.on_main(move |_| {
            crate::macos::copy(&text)
                .then_some(())
                .ok_or_else(|| "The clipboard did not take it.".to_string())
        })
    }

    #[cfg(not(target_os = "macos"))]
    fn reveal(&self, path: &Path) -> Result<(), String> {
        crate::system::reveal(&self.app, path)
    }

    #[cfg(not(target_os = "macos"))]
    fn copy(&self, text: &str) -> Result<(), String> {
        crate::system::copy(&self.app, text)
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
