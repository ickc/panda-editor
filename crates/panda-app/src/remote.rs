//! File > Open Remote… (DESIGN, "A library over SSH", "In the
//! applications"): a library of another computer in a window as any other.
//! The near end (`panda_server::remote`) runs here as a library's server
//! does; its own small page, in a window of its own, asks where to connect
//! and what `ssh` asks, at first and when a lost connection cannot be made
//! again without the person. The App Store build, whose sandbox lets it start
//! no `ssh`, connects with Panda's own.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};

use panda_server::remote::{Events, Setup};
use panda_server::shell::{self, Target};
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::switcher::MacHost;
use crate::{Kind, Server, Shell, front, guard, kind_of, lock, show, tell};

/// What one near end tells the application, by its number.
struct Told {
    app: AppHandle,
    id: u32,
    /// What its library's page asks of the application.
    host: Arc<MacHost>,
    /// Its address, once it runs.
    base: Arc<OnceLock<String>>,
}

/// The other computers' libraries the person connected to, by their keys,
/// the latest first.
pub fn kept(shell: &Shell) -> Vec<String> {
    panda_server::remote::kept(&shell.data)
}

/// That list has changed: Open Recent shows it. On the main thread.
pub fn listed(app: &AppHandle) {
    if let Err(e) = crate::fill_recent_menu(app) {
        eprintln!("panda: the menu of recent folders: {e}");
    }
}

impl Told {
    fn main(&self, then: impl FnOnce(&AppHandle, u32) + Send + 'static) {
        let (app, id) = (self.app.clone(), self.id);
        let _ = self.app.run_on_main_thread(move || then(&app, id));
    }
}

impl Events for Told {
    fn is_open(&self, key: &str) -> bool {
        let key = PathBuf::from(key);
        let open = lock(&self.app.state::<Shell>().servers).contains_key(&key);
        if open {
            self.main(move |app, id| {
                show(app, &key, None);
                close(app, id);
            });
        }
        open
    }

    fn opened(&self, key: &str, note: Option<String>) {
        let key = PathBuf::from(key);
        if let Some(base) = self.base.get() {
            self.host.serves(&key, base);
        }
        self.main(move |app, id| opened(app, id, key, note));
    }

    fn asks(&self) {
        self.main(|app, id| {
            // (once: a window the person closed meanwhile comes back by
            // File > Open Remote…)
            if lock(&app.state::<Shell>().asking).insert(id) {
                window(app, id);
            }
        });
    }

    fn settled(&self) {
        self.main(|app, id| {
            lock(&app.state::<Shell>().asking).remove(&id);
            close(app, id);
        });
    }
}

/// File > Open Remote…: the question that waits, if there is one (the
/// library in front has lost its connection; a connection being made), or
/// where to connect. On the main thread.
pub fn open(app: &AppHandle) {
    let shell = app.state::<Shell>();
    if let Some(Kind::Remote(id)) = front(app).and_then(|l| kind_of(app, &l))
        && lock(&shell.asking).contains(&id)
    {
        window(app, id);
        return;
    }
    let begun = lock(&shell.connecting).keys().next().copied();
    if let Some(id) = begun {
        window(app, id);
        return;
    }
    start(app, None);
}

/// The library of `key` ([`kept`]), which no window shows, opened again: its
/// small window says that it connects, and asks what `ssh` asks. On the main
/// thread.
pub fn again(app: &AppHandle, key: &str) {
    start(app, Some(key.to_string()));
}

fn start(app: &AppHandle, connect: Option<String>) {
    let shell = app.state::<Shell>();
    let id = shell.count.fetch_add(1, Ordering::SeqCst);
    let host = Arc::new(MacHost::new(app));
    let base = Arc::new(OnceLock::new());
    let started = std::env::current_exe()
        .map_err(|e| e.to_string())
        .and_then(|askpass| {
            shell::start_remote(Setup {
                ui: shell.ui.clone(),
                data: shell.data.clone(),
                settings: shell.settings.clone(),
                path: Box::new(path),
                askpass,
                own_ssh: crate::SANDBOXED.then(shell::own_ssh).flatten(),
                one_window: false,
                host: Some(host.clone()),
                connect,
                events: Arc::new(Told {
                    app: app.clone(),
                    id,
                    host,
                    base: base.clone(),
                }),
            })
            .map_err(|e| e.to_string())
        });
    match started {
        Ok(running) => {
            let _ = base.set(running.base().to_string());
            lock(&shell.bases).push(running.base().to_string());
            lock(&shell.connecting).insert(id, running);
            window(app, id);
        }
        Err(e) => tell(app, format!("No connection can be made: {e}.")),
    }
}

/// The person's own `PATH`, where the programs of their `~/.ssh/config` are
/// (a `ProxyCommand`'s).
fn path() -> Option<OsString> {
    #[cfg(any(feature = "github", target_os = "linux"))]
    return crate::login_path();
    #[cfg(not(any(feature = "github", target_os = "linux")))]
    None
}

/// The library is open: its server and its window, as any other's.
fn opened(app: &AppHandle, id: u32, key: PathBuf, note: Option<String>) {
    let shell = app.state::<Shell>();
    // (none: the person closed the window meanwhile)
    let Some(running) = lock(&shell.connecting).remove(&id) else {
        return;
    };
    // (opened twice at once: the first one's window is the library's)
    if lock(&shell.servers).contains_key(&key) {
        running.stop();
        show(app, &key, note.as_deref());
        return;
    }
    listed(app);
    let kind = Kind::Remote(id);
    lock(&shell.servers).insert(key.clone(), Server { running, kind });
    show(app, &key, note.as_deref());
}

fn label(id: u32) -> String {
    format!("connect-{id}")
}

fn close(app: &AppHandle, id: u32) {
    if let Some(w) = app.get_webview_window(&label(id)) {
        let _ = w.close();
    }
}

/// A window is gone: what it was connecting is given up. (An open library
/// stays, connected or not.)
pub fn closed(app: &AppHandle, label: &str) {
    let Some(id) = label.strip_prefix("connect-").and_then(|n| n.parse().ok()) else {
        return;
    };
    let shell = app.state::<Shell>();
    let given_up = lock(&shell.connecting).remove(&id);
    if let Some(running) = given_up {
        lock(&shell.asking).remove(&id);
        running.stop();
    }
}

/// The library's name on its tab and in its window's title, as VS Code has
/// it: `notes [SSH: box]`.
pub fn name(key: &Path) -> String {
    let key = key.to_string_lossy();
    let rest = key.strip_prefix("ssh://").unwrap_or(&key);
    let (at, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = at.rsplit_once('@').map_or(at, |(_, host)| host);
    format!("{} [SSH: {host}]", path.rsplit('/').next().unwrap_or(path))
}

/// The window of the near end `id`, made or brought to the front.
fn window(app: &AppHandle, id: u32) -> Option<WebviewWindow> {
    let shell = app.state::<Shell>();
    let label = label(id);
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.unminimize();
        let _ = w.set_focus();
        return Some(w);
    }
    let connecting = lock(&shell.connecting)
        .get(&id)
        .map(|r| (r.base().to_string(), PathBuf::new()));
    // (an open library's: closed with it)
    let (base, root) = connecting.or_else(|| {
        lock(&shell.servers)
            .iter()
            .find(|(_, s)| s.kind == Kind::Remote(id))
            .map(|(root, s)| (s.running.base().to_string(), root.clone()))
    })?;
    let page = format!("{base}{}", shell::CONNECT_PAGE);
    let url = Url::parse(&page).ok()?;
    let bases = shell.bases.clone();
    lock(&shell.file_windows).insert(label.clone(), root);
    let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title("Open Remote")
        .inner_size(560.0, 620.0)
        .min_inner_size(420.0, 360.0)
        .incognito(true)
        .disable_drag_drop_handler()
        .on_page_load(move |w, _| guard(w, bases.clone(), Arc::default(), None))
        // (its one page)
        .on_navigation(move |url| {
            shell::target(&base, url.as_str(), false) == Target::Here && url.as_str() == page
        })
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build();
    match built {
        Ok(w) => {
            let _ = w.set_zoom(*lock(&shell.zoom));
            #[cfg(not(target_os = "macos"))]
            {
                let _ = w.remove_menu();
                crate::system::dress(&w);
            }
            let _ = w.set_focus();
            Some(w)
        }
        Err(e) => {
            lock(&shell.file_windows).remove(&label);
            eprintln!("panda: a window could not be opened: {e}");
            None
        }
    }
}
