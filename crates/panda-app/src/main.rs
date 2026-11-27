//! Panda for macOS (DESIGN, "The macOS application"): a window around the
//! existing program. `panda-server` runs inside this process, on a free
//! loopback port under a secret path made at each launch, and the window
//! shows its page. The page never calls Tauri and is given no command
//! (decision 1). What is plain Rust is `panda_server::shell`, tested on
//! Linux; this is the thin part: windows, menus, the folder dialog, the
//! sandbox's bookmarks.

#![deny(unsafe_code)]

#[cfg(target_os = "macos")]
mod macos;

/// Elsewhere (not built today): no bookmarks, no browser.
#[cfg(not(target_os = "macos"))]
mod macos {
    use std::path::{Path, PathBuf};
    pub struct Resolved {
        pub path: PathBuf,
        pub renewed: Option<Vec<u8>>,
    }
    pub fn bookmark(_: &Path) -> Result<Vec<u8>, String> {
        Err("no bookmarks on this system".into())
    }
    pub fn open_bookmark(_: &[u8]) -> Result<Resolved, String> {
        Err("no bookmarks on this system".into())
    }
    pub fn let_go() {}
    pub fn open_in_browser(_: &str) -> bool {
        false
    }
}

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use panda_server::shell::{self, Recent, Running, StartError, Target};
use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem, Submenu, SubmenuBuilder};
use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent, Wry,
};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

const MAIN: &str = "main";

/// The application's state.
struct Shell {
    data: PathBuf,
    ui: PathBuf,
    settings: Option<PathBuf>,
    /// The server, while a folder is open.
    running: Mutex<Option<Running>>,
    /// Its base address (empty when none), for the windows' handlers.
    base: Arc<Mutex<String>>,
    /// Every base address of this run, for the second gate
    /// (`shell::keeps`).
    bases: Arc<Mutex<Vec<String>>>,
    recent: Mutex<Vec<Recent>>,
    recent_menu: Mutex<Option<Submenu<Wry>>>,
    /// Whether a folder was asked for at launch (an argument, or the Dock).
    asked: AtomicBool,
    /// Whether the main window is there (`setup` has run).
    ready: AtomicBool,
    /// A folder the system gave before that.
    pending: Mutex<Option<PathBuf>>,
    windows: AtomicU32,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// How a folder comes to be opened.
enum How {
    /// The person chose it (the dialog, the Dock, an argument): the
    /// process may use it now, and a bookmark is made for later.
    Chosen(PathBuf),
    /// From the recent list: through its bookmark.
    Recent(Recent),
}

fn main() {
    let Some(data) = panda_core::settings::default_data_dir() else {
        eprintln!("panda: no data folder is known here (HOME is not set)");
        std::process::exit(1);
    };
    let recent = shell::recent(&data);
    // the built page, in the bundle: Contents/Resources/ui
    let ui = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.parent()?.join("Resources/ui")))
        .unwrap_or_default();
    let base = Arc::new(Mutex::new(String::new()));
    let state = Shell {
        data,
        ui,
        settings: panda_core::user::default_path(),
        running: Mutex::new(None),
        base: base.clone(),
        bases: Arc::new(Mutex::new(Vec::new())),
        recent: Mutex::new(recent),
        recent_menu: Mutex::new(None),
        asked: AtomicBool::new(false),
        ready: AtomicBool::new(false),
        pending: Mutex::new(None),
        windows: AtomicU32::new(0),
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .setup(move |app| {
            build_menu(app.handle())?;
            main_window(app.handle(), base.clone())?;
            // SIGTERM, SIGHUP, Ctrl-C: quit as Cmd-Q does, saving first
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                panda_server::stopped().await;
                handle.exit(0);
            });
            launch(app.handle());
            Ok(())
        })
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            match id {
                "open" => choose_folder(app),
                "recent-clear" => {
                    let shell = app.state::<Shell>();
                    let kept: Vec<Recent> = lock(&shell.running)
                        .as_ref()
                        .and_then(|r| {
                            lock(&shell.recent)
                                .iter()
                                .find(|e| e.path == r.vault())
                                .cloned()
                        })
                        .into_iter()
                        .collect();
                    set_recent(app, kept);
                }
                _ => {
                    if let Some(i) = id.strip_prefix("recent-").and_then(|i| i.parse().ok()) {
                        let entry = lock(&app.state::<Shell>().recent).get::<usize>(i).cloned();
                        if let Some(entry) = entry {
                            open_folder(app, How::Recent(entry));
                        }
                    }
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("the application could not be built")
        .run(|app, event| match event {
            #[cfg(target_os = "macos")]
            RunEvent::Opened { urls } => {
                // a folder dropped on the Dock's icon, or opened with Panda
                let shell = app.state::<Shell>();
                shell.asked.store(true, Ordering::SeqCst);
                if let Some(path) = urls.iter().find_map(|u| u.to_file_path().ok()) {
                    if !shell.ready.load(Ordering::SeqCst) {
                        // (before the window is there: opened at launch)
                        *lock(&shell.pending) = Some(path);
                        return;
                    }
                    let app = app.clone();
                    let _ = app
                        .clone()
                        .run_on_main_thread(move || open_folder(&app, How::Chosen(path)));
                }
            }
            RunEvent::WindowEvent {
                label,
                event: WindowEvent::Destroyed,
                ..
            } if label == MAIN => app.exit(0),
            RunEvent::Exit => {
                // what is not on disk yet goes there before the process
                // ends (as `panda serve` at SIGHUP)
                let shell = app.state::<Shell>();
                if let Some(running) = lock(&shell.running).take() {
                    running.stop();
                }
                macos::let_go();
            }
            _ => {}
        });
}

/// What is opened at launch: the folder the system gave (the Dock, `open`)
/// or the command line's; else, a moment
/// later, unless the Dock gave one meanwhile, the last folder; else the
/// dialog.
fn launch(app: &AppHandle) {
    let shell = app.state::<Shell>();
    shell.ready.store(true, Ordering::SeqCst);
    let pending = lock(&shell.pending).take();
    let arg = pending.or_else(|| {
        std::env::args_os()
            .skip(1)
            .map(PathBuf::from)
            .find(|a| !a.to_string_lossy().starts_with('-'))
    });
    if let Some(path) = arg {
        app.state::<Shell>().asked.store(true, Ordering::SeqCst);
        open_folder(app, How::Chosen(path));
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        // (the system says what was dropped on the Dock's icon just after
        // the launch)
        std::thread::sleep(Duration::from_millis(400));
        let main = app.clone();
        let _ = main.run_on_main_thread(move || {
            let shell = app.state::<Shell>();
            if shell.asked.load(Ordering::SeqCst) {
                return;
            }
            let last = lock(&shell.recent).first().cloned();
            match last {
                Some(entry) => open_folder(&app, How::Recent(entry)),
                None => choose_folder(&app),
            }
        });
    });
}

/// The folder dialog; the folder chosen is opened.
fn choose_folder(app: &AppHandle) {
    let app = app.clone();
    app.clone()
        .dialog()
        .file()
        .set_title("Open a folder of notes")
        .pick_folder(move |picked| {
            let Some(path) = picked.and_then(|p| p.into_path().ok()) else {
                return;
            };
            let main = app.clone();
            let _ = main.run_on_main_thread(move || open_folder(&app, How::Chosen(path)));
        });
}

fn tell(app: &AppHandle, text: String) {
    eprintln!("panda: {text}");
    app.dialog()
        .message(text)
        .title("Panda")
        .kind(MessageDialogKind::Warning)
        .show(|_| {});
}

/// Opens a folder in the window, in place of the one open (saved first).
/// On the main thread.
fn open_folder(app: &AppHandle, how: How) {
    let shell = app.state::<Shell>();
    // what is open is saved and let go first
    for (label, window) in app.webview_windows() {
        if label != MAIN {
            let _ = window.close();
        }
    }
    if let Some(old) = lock(&shell.running).take() {
        old.stop();
    }
    lock(&shell.base).clear();
    let (path, bookmark) = match how {
        How::Chosen(path) => {
            macos::let_go();
            (path, None)
        }
        // (through its bookmark only: an entry has one, `shell::recent`)
        How::Recent(entry) => match macos::open_bookmark(&entry.bookmark) {
            Ok(r) => (r.path, Some(r.renewed.unwrap_or(entry.bookmark))),
            Err(e) => {
                let list = shell::forget(&lock(&shell.recent), &entry.path);
                set_recent(app, list);
                tell(
                    app,
                    format!(
                        "{} can no longer be opened ({e}), so it was taken off the recent \
                             folders. Choose it again with File > Open Folder.",
                        entry.path.display()
                    ),
                );
                show(app, None);
                if lock(&shell.recent).is_empty() {
                    choose_folder(app);
                }
                return;
            }
        },
    };
    match shell::start(
        &path,
        shell.data.clone(),
        shell.ui.clone(),
        shell.settings.clone(),
    ) {
        Ok(running) => {
            let bookmark = bookmark.or_else(|| match macos::bookmark(running.vault()) {
                Ok(b) => Some(b),
                Err(e) => {
                    eprintln!(
                        "panda: no bookmark of {} ({e}): it opens at this launch only",
                        running.vault().display()
                    );
                    None
                }
            });
            // (the address holds the secret: said only by a build with
            // the `bench` feature, for the launch check, when asked; never
            // by the shipped one)
            #[cfg(feature = "bench")]
            if std::env::var_os("PANDA_SHOW_ADDRESS").is_some() {
                eprintln!(
                    "panda: {} at {}",
                    running.vault().display(),
                    running.address()
                );
            }
            *lock(&shell.base) = running.base().to_string();
            lock(&shell.bases).push(running.base().to_string());
            show(app, Some(&running));
            let vault = running.vault().to_path_buf();
            *lock(&shell.running) = Some(running);
            // (no bookmark, no entry: the folder opens at this launch only)
            if let Some(bookmark) = bookmark {
                let entry = Recent {
                    path: vault,
                    bookmark,
                };
                let list = shell::remember(&lock(&shell.recent), entry);
                set_recent(app, list);
            }
        }
        Err(StartError::Folder(e)) => {
            show(app, None);
            let why = if e.kind() == std::io::ErrorKind::PermissionDenied {
                " Panda may open only a folder you chose: in File > Open Folder, dropped on its \
                 icon, or opened with it in the Finder (macOS's sandbox)."
            } else {
                ""
            };
            tell(
                app,
                format!("{} cannot be opened: {e}.{why}", path.display()),
            );
        }
        // (not the folder's fault)
        Err(e @ StartError::Server(_)) => {
            show(app, None);
            tell(app, format!("{} was not opened: {e}.", path.display()));
        }
    }
}

/// The main window shows `running`'s page, or nothing.
fn show(app: &AppHandle, running: Option<&Running>) {
    let Some(window) = app.get_webview_window(MAIN) else {
        return;
    };
    let (address, title) = match running {
        Some(r) => (
            r.address(),
            r.vault()
                .file_name()
                .map(|n| format!("{} — Panda", n.to_string_lossy()))
                .unwrap_or_else(|| "Panda".into()),
        ),
        None => ("about:blank".into(), "Panda".into()),
    };
    if let Ok(url) = Url::parse(&address) {
        let _ = window.navigate(url);
    }
    let _ = window.set_title(&title);
}

/// The recent list becomes `list`: kept in the data folder, and in the
/// menu.
fn set_recent(app: &AppHandle, list: Vec<Recent>) {
    let shell = app.state::<Shell>();
    if let Err(e) = shell::write_recent(&shell.data, &list) {
        eprintln!("panda: the recent folders could not be kept: {e}");
    }
    *lock(&shell.recent) = list;
    if let Err(e) = fill_recent_menu(app) {
        eprintln!("panda: the menu of recent folders: {e}");
    }
}

fn fill_recent_menu(app: &AppHandle) -> tauri::Result<()> {
    let shell = app.state::<Shell>();
    let Some(menu) = lock(&shell.recent_menu).clone() else {
        return Ok(());
    };
    for item in menu.items()? {
        menu.remove(&item)?;
    }
    let list = lock(&shell.recent).clone();
    for (i, entry) in list.iter().enumerate() {
        let item = MenuItemBuilder::with_id(format!("recent-{i}"), entry.path.to_string_lossy())
            .build(app)?;
        menu.append(&item)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    let clear = MenuItemBuilder::with_id("recent-clear", "Clear Menu")
        .enabled(!list.is_empty())
        .build(app)?;
    menu.append(&clear)?;
    Ok(())
}

/// macOS's standard menus, and File's Open Folder and Open Recent. No
/// shortcut takes a key the page uses (DESIGN, "The macOS application").
fn build_menu(app: &AppHandle) -> tauri::Result<()> {
    let recent = SubmenuBuilder::new(app, "Open Recent").build()?;
    let app_menu = SubmenuBuilder::new(app, "Panda")
        .about(None)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;
    let open = MenuItemBuilder::with_id("open", "Open Folder…")
        .accelerator("CmdOrCtrl+O")
        .build(app)?;
    let file = SubmenuBuilder::new(app, "File")
        .item(&open)
        .item(&recent)
        .separator()
        .close_window()
        .build()?;
    let edit = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let view = SubmenuBuilder::new(app, "View").fullscreen().build()?;
    let window = SubmenuBuilder::new(app, "Window")
        .minimize()
        .maximize()
        .separator()
        .bring_all_to_front()
        .build()?;
    let menu = MenuBuilder::new(app)
        .items(&[&app_menu, &file, &edit, &view, &window])
        .build()?;
    app.set_menu(menu)?;
    #[cfg(target_os = "macos")]
    window.set_as_windows_menu_for_nsapp()?;
    *lock(&app.state::<Shell>().recent_menu) = Some(recent);
    fill_recent_menu(app)
}

/// What a window does with an address the page asks for (`new_window`:
/// in a window of its own): whether it is shown there.
fn route(app: &AppHandle, base: &Mutex<String>, url: &Url, new_window: bool) -> bool {
    let base = lock(base).clone();
    match shell::target(&base, url.as_str(), new_window) {
        Target::Here => true,
        Target::VaultWindow => {
            let (app, url) = (app.clone(), url.clone());
            let main = app.clone();
            let _ = main.run_on_main_thread(move || vault_window(&app, url));
            false
        }
        Target::Browser => {
            if !macos::open_in_browser(url.as_str()) {
                eprintln!("panda: the browser did not take {url}");
            }
            false
        }
        Target::Refused => false,
    }
}

/// The main window: empty until a folder is opened.
fn main_window(app: &AppHandle, base: Arc<Mutex<String>>) -> tauri::Result<()> {
    let (nav, new) = (app.clone(), app.clone());
    let base2 = base.clone();
    let bases = app.state::<Shell>().bases.clone();
    let bases2 = bases.clone();
    WebviewWindowBuilder::new(app, MAIN, blank())
        .title("Panda")
        .inner_size(1280.0, 840.0)
        .min_inner_size(480.0, 360.0)
        .incognito(true)
        .disable_drag_drop_handler()
        .on_page_load(move |w, _| guard(w, bases.clone(), false))
        .on_document_title_changed(move |w, _| guard(w, bases2.clone(), false))
        .on_navigation(move |url| route(&nav, &base, url, false))
        .on_new_window(move |url, _| {
            route(&new, &base2, &url, true);
            NewWindowResponse::Deny
        })
        .build()?;
    Ok(())
}

/// A file of the vault opened on its own (`/vault/PATH`, served with its
/// own sandbox policy): a plain window of the application, which shows
/// such files only.
fn vault_window(app: &AppHandle, url: Url) {
    let shell = app.state::<Shell>();
    let n = shell.windows.fetch_add(1, Ordering::SeqCst);
    let base = shell.base.clone();
    let (nav, new, base2) = (app.clone(), app.clone(), base.clone());
    let title = url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .map(|n| n.to_string())
        .unwrap_or_default();
    let bases = shell.bases.clone();
    let bases2 = bases.clone();
    let built = WebviewWindowBuilder::new(app, format!("file-{n}"), WebviewUrl::External(url))
        .title(title)
        .inner_size(900.0, 700.0)
        .incognito(true)
        .disable_drag_drop_handler()
        .on_page_load(move |w, _| guard(w, bases.clone(), true))
        .on_document_title_changed(move |w, _| guard(w, bases2.clone(), true))
        .on_navigation(move |url| {
            match shell::target(&lock(&base).clone(), url.as_str(), false) {
                Target::VaultWindow => true,
                // (opened by the browser, not here)
                Target::Browser => route(&nav, &base, url, false),
                Target::Here | Target::Refused => false,
            }
        })
        .on_new_window(move |url, _| {
            if shell::target(&lock(&base2).clone(), url.as_str(), true) == Target::Browser {
                route(&new, &base2, &url, true);
            }
            NewWindowResponse::Deny
        })
        .build();
    if let Err(e) = built {
        eprintln!("panda: a window could not be opened: {e}");
    }
}

/// The second gate (DESIGN, "The macOS application"): Tauri lets through,
/// without asking the navigation handler, an address its `url` crate
/// cannot parse, which WebKit may load. So at each load and each change
/// of a page's title, the address the window has committed to is read
/// again, and a window that `shell::keeps` would not keep is blanked (the
/// main one) or closed (a file's). (From a thread of its own: reading a
/// window's address on the main thread, inside the web view's callback,
/// is not safe.)
fn guard(window: WebviewWindow, bases: Arc<Mutex<Vec<String>>>, file_window: bool) {
    std::thread::spawn(move || {
        let committed = window.url().ok();
        let bases = lock(&bases).clone();
        if shell::keeps(&bases, committed.as_ref().map(Url::as_str), file_window) {
            return;
        }
        eprintln!(
            "panda: a window was at an address it may not show: it is {}",
            if file_window { "closed" } else { "emptied" }
        );
        if file_window {
            let _ = window.close();
        } else if let Ok(blank) = Url::parse("about:blank") {
            let _ = window.navigate(blank);
        }
    });
}

fn blank() -> WebviewUrl {
    WebviewUrl::External(Url::parse("about:blank").expect("about:blank is an address"))
}
