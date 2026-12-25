//! Panda, the desktop application (DESIGN, "The macOS application", "The
//! Windows and Linux applications"): windows around the existing program.
//! `panda-server` runs inside this process, a server per folder, each on a
//! free loopback port under a secret path made when it starts, and a window per library shows its page, the library's notes
//! as the page's tabs, each window on a Mac one of macOS's own tabs (DESIGN,
//! "Tabs inside one page"); a Markdown file the system gives without its
//! folder is served alone. The page never calls Tauri and is given no
//! command (DESIGN, decision 1); the application tells it what its menus ask by
//! one fixed line (`shell::to_page`). What is plain Rust is
//! `panda_server::shell`, tested on Linux; this is the thin part: windows,
//! menus, the dialogs, the sandbox's bookmarks, the Drafts folder, Save As.
//! What is a system's own is in `macos.rs`, and in `elsewhere.rs` for
//! Windows and Linux.

#![deny(unsafe_code)]
// (no console beside the window on Windows; a build for debugging has one)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(target_os = "macos"))]
mod elsewhere;
#[cfg(target_os = "macos")]
mod keychain;
#[cfg(target_os = "macos")]
mod macos;
mod remote;
mod switcher;

#[cfg(not(target_os = "macos"))]
use elsewhere as system;
#[cfg(target_os = "macos")]
use macos as system;

#[cfg(all(feature = "bench", not(target_os = "macos")))]
compile_error!("the launch check's build (`bench`) is the Mac's");
#[cfg(all(
    any(feature = "github", feature = "site-store"),
    not(target_os = "macos")
))]
compile_error!("elsewhere than on a Mac the build is one: `--features site`");

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::time::Duration;

use panda_core::protocol::LibraryKind;
use panda_core::save;
use panda_server::Lone;
use panda_server::menubar;
#[cfg(target_os = "macos")]
use panda_server::menubar::Item;
use panda_server::open::{fragment, library_and_note};
use panda_server::shell::{self, Last, Recent, Running, StartError, Target};
#[cfg(target_os = "macos")]
use tauri::menu::{IsMenuItem, Menu};
use tauri::menu::{MenuItemBuilder, PredefinedMenuItem, Submenu, SubmenuBuilder};
use tauri::webview::{DownloadEvent, NewWindowResponse};
use tauri::{
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent, Wry,
};
use tauri_plugin_dialog::DialogExt;

/// Every library's window is a tab of macOS's own among the others (they
/// share this tabbing identifier, and each is made "preferred":
/// `macos::library_tab`).
#[cfg(target_os = "macos")]
const TABS: &str = "panda";

/// What a server serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A folder the person chose.
    Folder,
    /// The Drafts folder, in the application's container.
    Drafts,
    /// A Markdown file opened alone (no folder granted around it: DESIGN,
    /// "A file opened alone").
    Lone,
    /// Panda's manual, laid out from the program in Panda's own folder and
    /// served read only (DESIGN, "The manual").
    Manual,
    /// A library of another computer, by its near end's number (`remote`);
    /// its server's key is its address, `ssh://HOST/PATH`.
    Remote(u32),
}

struct Server {
    running: Running,
    kind: Kind,
}

/// A library's window: its page shows the library's notes as tabs.
struct Win {
    /// Its server, by the folder served (a window's library never
    /// changes).
    server: PathBuf,
    /// The note its page shows (the current tab's), as its address says
    /// (read at each load and each change of the page's title, which a
    /// switch of tabs changes: the title is the note's path).
    note: Arc<Mutex<Option<String>>>,
}

/// The application's state.
struct Shell {
    data: PathBuf,
    ui: PathBuf,
    settings: Option<PathBuf>,
    /// New notes go here: an ordinary library in the container, outside the
    /// data folder (which refuses a library inside it).
    drafts: PathBuf,
    /// Where Panda's manual is laid out (Help > Panda Help): a folder of the
    /// container beside the data folder (which refuses a library inside
    /// it), never a library of the person's.
    manual: PathBuf,
    /// The copy of the manual that is the person's, to try Panda on
    /// (Help > Try Panda on a Copy): an ordinary library, beside Drafts.
    to_try: PathBuf,
    /// Where a file opened alone has its save's temporary file made: a
    /// folder of the container, on the same disk as the person's files.
    temporary: PathBuf,
    /// A server per folder, by its root (a file opened alone: by the
    /// file).
    servers: Mutex<HashMap<PathBuf, Server>>,
    /// The libraries' windows, by label: one per server.
    windows: Mutex<HashMap<String, Win>>,
    /// The library's window that came to the front, or was opened, last:
    /// the one the menus act on when no window is the key window (the
    /// application not in front).
    front: Mutex<Option<String>>,
    /// The windows of a library's files on their own (`/library/PATH`), by
    /// label: their server's folder.
    file_windows: Mutex<HashMap<String, PathBuf>>,
    /// Every base address of this run, for the second gate
    /// (`shell::keeps`).
    bases: Arc<Mutex<Vec<String>>>,
    recent: Mutex<Vec<Recent>>,
    last: Mutex<Option<Last>>,
    recent_menu: Mutex<Option<Submenu<Wry>>>,
    /// Whether something was asked for at launch (an argument, the Dock).
    asked: AtomicBool,
    /// Whether `setup` has run.
    ready: AtomicBool,
    /// What the system gave before that.
    pending: Mutex<Vec<PathBuf>>,
    count: AtomicU32,
    /// "Open Remote…" (`remote`): the near ends that have no library yet,
    /// and those that ask the person something, by their number.
    connecting: Mutex<HashMap<u32, Running>>,
    asking: Mutex<HashSet<u32>>,
    /// Downloads under way: the address, and where it is kept until the
    /// person says where it goes.
    downloads: Arc<Mutex<HashMap<String, PathBuf>>>,
    /// What each item of the menus does, by its id (the menu bar's table:
    /// `menubar::menus`).
    menu_actions: Mutex<HashMap<String, Action>>,
    /// What each library's page said of its menus last (DESIGN, "Menus
    /// that say their state"), by its server's folder: the menu bar says
    /// the state of the one in front.
    menu_states: Mutex<HashMap<PathBuf, menubar::MenuState>>,
    /// The windows' zoom (View > Zoom In, Zoom Out, Actual Size): every
    /// window's, kept in the data folder (`menubar::zoom`).
    zoom: Mutex<f64>,
    /// The libraries by when their window came to the front, the latest
    /// first: the library switcher's order (`switcher`).
    order: Mutex<Vec<PathBuf>>,
    /// The person's home folder, above the container (`shell::person_home`):
    /// where the switcher's list says a library is.
    home: PathBuf,
}

/// What an item of the menus does.
#[derive(Clone, Copy, Debug)]
enum Action {
    /// The application's own (`menubar::APP`).
    App(&'static str),
    /// The page's command, told to the page in front (`shell::ToPage::Command`).
    Page(&'static str),
    /// The web view's own editing command (Linux: GTK's menus have no Cut
    /// or Copy of their own).
    #[cfg(target_os = "linux")]
    Edit(&'static str),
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

/// Whether this build runs in the App Sandbox (the store build), or not
/// (the GitHub build, the `github` feature): DESIGN, "The macOS
/// application", "Two builds". Windows and Linux have the one build, in no
/// sandbox.
const SANDBOXED: bool = cfg!(all(target_os = "macos", not(feature = "github")));

/// The GitHub build's own folder in `~/Library/Application Support`, named
/// by its bundle identifier (tauri.github.conf.json's), as Tauri's and
/// macOS's convention names an application's.
#[cfg(feature = "github")]
const OWN_FOLDER: &str = "dev.kolen.panda.github";

/// The sandboxed build's container (its bundle identifier,
/// tauri.conf.json's), whose state the GitHub build carries over once.
#[cfg(feature = "github")]
const SANDBOXED_ID: &str = "dev.kolen.panda";

/// Where the application keeps its things: the data folder, the person's
/// settings file, Drafts, the manual, the saves' temporary files.
struct Places {
    data: PathBuf,
    settings: Option<PathBuf>,
    drafts: PathBuf,
    manual: PathBuf,
    to_try: PathBuf,
    temporary: PathBuf,
}

/// The store build: in the sandbox `HOME` is the container, and the core's
/// own places are in it (`~/Library/Containers/dev.kolen.panda/Data/…`).
#[cfg(all(target_os = "macos", not(feature = "github")))]
fn places(home: &Path) -> Option<Places> {
    Some(Places {
        data: panda_core::settings::default_data_dir()?,
        settings: panda_core::user::default_path(),
        // (its own Documents folder, not the person's)
        drafts: home.join("Documents/Drafts"),
        manual: home.join("Library/Application Support/Panda Manual"),
        to_try: home.join("Documents/Try Panda"),
        temporary: home.join("tmp/panda-saves"),
    })
}

/// The GitHub build: `HOME` is the person's, so everything is in a folder
/// of its own, `~/Library/Application Support/dev.kolen.panda.github`
/// (never the command line's `panda`, nor the person's Documents): `data`
/// (the settings file in it, as in the container), `Drafts`, `Panda
/// Manual`, `tmp`.
#[cfg(feature = "github")]
fn places(home: &Path) -> Option<Places> {
    if !home.is_absolute() {
        return None;
    }
    let own = home.join("Library/Application Support").join(OWN_FOLDER);
    let data = own.join("data");
    Some(Places {
        settings: Some(data.join(panda_core::user::FILE_NAME)),
        data,
        drafts: own.join("Drafts"),
        manual: own.join("Panda Manual"),
        to_try: own.join("Try Panda"),
        temporary: own.join("tmp/panda-saves"),
    })
}

/// The GitHub build's first start: what the sandboxed build kept, copied
/// once (`shell::carry_over`); said on standard error, and kept in the
/// data folder's `carried-over.txt`. What the person is told when it
/// failed.
#[cfg(feature = "github")]
fn carry_over(home: &Path, places: &Places) -> Option<String> {
    let container = home
        .join("Library/Containers")
        .join(SANDBOXED_ID)
        .join("Data");
    match shell::carry_over(&container, &places.data, &places.drafts)? {
        Ok(said) => {
            eprintln!("panda: {said}");
            None
        }
        Err(e) => {
            eprintln!("panda: the sandboxed Panda's state was not carried over: {e}");
            Some(format!(
                "Panda could not copy what the sandboxed Panda kept ({}): {e}. It starts \
                 without it; nothing there was changed.",
                container.display()
            ))
        }
    }
}

/// The login shell's `PATH` (the GitHub build and Linux's: a trusted site's
/// programs, Homebrew's and Nix's included, found as in the person's
/// terminal), as VS Code and Zed find it: the person's shell (`SHELL`, else
/// zsh, on Linux sh), as a login and interactive one, asked to say it between two marks (what the
/// shell's files print around it is left), 10 s at most. `None`: Panda's
/// own `PATH`.
#[cfg(any(feature = "github", target_os = "linux"))]
fn login_path() -> Option<std::ffi::OsString> {
    use std::io::Read;
    use std::os::unix::ffi::OsStringExt;
    const MARK: &str = "_PANDA_PATH_";
    let shell = std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|s| s.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(if cfg!(target_os = "linux") {
                "/bin/sh"
            } else {
                "/bin/zsh"
            })
        });
    let mut child = std::process::Command::new(&shell)
        .args(["-l", "-i", "-c"])
        .arg(format!("printf '{MARK}%s{MARK}' \"$PATH\""))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| eprintln!("panda: {}: {e}", shell.display()))
        .ok()?;
    let mut out = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = out.read_to_end(&mut bytes);
        let _ = tx.send(bytes);
    });
    let bytes = rx.recv_timeout(Duration::from_secs(10));
    let _ = child.kill();
    let _ = child.wait();
    let Ok(bytes) = bytes else {
        eprintln!("panda: {} said no PATH within 10 s", shell.display());
        return None;
    };
    let mark = MARK.as_bytes();
    let at = bytes.windows(mark.len()).position(|w| w == mark)? + mark.len();
    let len = bytes[at..].windows(mark.len()).position(|w| w == mark)?;
    let path = bytes[at..at + len].to_vec();
    (!path.is_empty()).then(|| std::ffi::OsString::from_vec(path))
}

fn main() {
    // (started by `ssh` to ask the person something: DESIGN, "A library over
    // SSH", "In the applications")
    if let Some(status) = panda_server::remote::askpass() {
        std::process::exit(status);
    }
    if SANDBOXED {
        // (its sandbox lets it start no `ssh`)
        menubar::leave_out("open-remote");
    }
    #[cfg(target_os = "macos")]
    let (home, places) = {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let places = places(&home);
        (home, places)
    };
    #[cfg(not(target_os = "macos"))]
    let (home, places) = {
        let home = system::home().unwrap_or_default();
        let places = system::places(&home);
        (home, places)
    };
    let Some(places) = places else {
        eprintln!("panda: no data folder is known here (HOME is not set)");
        std::process::exit(1);
    };
    #[cfg(feature = "github")]
    let carry_failed = carry_over(&home, &places);
    #[cfg(any(feature = "github", all(feature = "site", target_os = "linux")))]
    panda_server::site::set_trusted_path(login_path);
    // (the launch check's: the engine page's idle time shortened, to see
    // it closed; never in the shipped build)
    #[cfg(all(feature = "bench", feature = "site-store"))]
    if let Some(s) = std::env::var("PANDA_BENCH_ENGINE_IDLE")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        panda_server::site::store::set_engine_idle(std::time::Duration::from_secs(s));
    }
    let data = places.data.clone();
    // Sync now with Panda's own SSH (DESIGN, "Git in Panda", "Panda's
    // own SSH"), its key in the Keychain where this build has one, else
    // (the Keychain refusing a build signed ad hoc, -34018, and only that)
    // in a file of the data folder (`ssh/ed25519`, 0600). The bench's
    // build keeps it in the file and never calls the Keychain, unless the
    // launch check asks for the shipped build's choice
    // (`PANDA_BENCH_SHIPPED_KEY=1`, read by the bench build only)
    // (Windows and Linux: in the file)
    #[cfg(not(target_os = "macos"))]
    shell::sync_by(panda_server::git::SyncBy::own_in_file(&data));
    #[cfg(all(target_os = "macos", not(feature = "bench")))]
    shell::sync_by(panda_server::git::SyncBy::own_first_or_file(
        &data,
        Arc::new(keychain::Keychain),
    ));
    #[cfg(feature = "bench")]
    shell::sync_by(
        if std::env::var_os("PANDA_BENCH_SHIPPED_KEY").is_some_and(|v| v == "1") {
            eprintln!("bench: the shipped build's key store");
            panda_server::git::SyncBy::own_first_or_file(&data, Arc::new(keychain::Keychain))
        } else {
            panda_server::git::SyncBy::own_in_file(&data)
        },
    );
    let recent = shell::recent(&data);
    let last = shell::last(&data);
    let zoom = menubar::zoom(&data);
    // the built page, in the bundle: Contents/Resources/ui
    #[cfg(not(target_os = "macos"))]
    let ui = system::resources().unwrap_or_default().join("ui");
    #[cfg(target_os = "macos")]
    let ui = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.parent()?.join("Resources/ui")))
        .unwrap_or_default();
    let state = Shell {
        data,
        ui,
        settings: places.settings,
        drafts: places.drafts,
        manual: places.manual,
        to_try: places.to_try,
        temporary: places.temporary,
        servers: Mutex::new(HashMap::new()),
        windows: Mutex::new(HashMap::new()),
        front: Mutex::new(None),
        file_windows: Mutex::new(HashMap::new()),
        bases: Arc::new(Mutex::new(Vec::new())),
        recent: Mutex::new(recent),
        last: Mutex::new(last),
        recent_menu: Mutex::new(None),
        asked: AtomicBool::new(false),
        ready: AtomicBool::new(false),
        pending: Mutex::new(Vec::new()),
        count: AtomicU32::new(0),
        connecting: Mutex::new(HashMap::new()),
        asking: Mutex::new(HashSet::new()),
        downloads: Arc::new(Mutex::new(HashMap::new())),
        menu_actions: Mutex::new(HashMap::new()),
        menu_states: Mutex::new(HashMap::new()),
        zoom: Mutex::new(zoom),
        order: Mutex::new(Vec::new()),
        home: shell::person_home(&home),
    };
    // (before any web view: what is typed stays as typed)
    // (the bench build can leave spelling's default out, to see what it
    // does: PANDA_BENCH_SPELL_DEFAULT=0)
    #[cfg(feature = "bench")]
    let spell_default = std::env::var_os("PANDA_BENCH_SPELL_DEFAULT").is_none_or(|v| v != "0");
    #[cfg(all(target_os = "macos", not(feature = "bench")))]
    let spell_default = true;
    #[cfg(target_os = "macos")]
    macos::text_checking(spell_default);
    let builder = tauri::Builder::default();
    // (before every other plugin: a second start ends in it)
    #[cfg(not(target_os = "macos"))]
    let builder = builder.plugin(system::single());
    builder
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .setup(move |app| {
            build_menu(app.handle())?;
            // (no window yet: what needs one greyed)
            set_menus(app.handle());
            // SIGTERM, SIGHUP, Ctrl-C: quit as Cmd-Q does, saving first
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                panda_server::stopped().await;
                handle.exit(0);
            });
            #[cfg(feature = "bench")]
            bench::listen(app.handle());
            #[cfg(target_os = "macos")]
            {
                let handle = app.handle().clone();
                macos::watch_tab_keys(move |number, forward| tab_key(&handle, number, forward));
            }
            launch(app.handle());
            #[cfg(feature = "github")]
            if let Some(text) = carry_failed.clone() {
                tell(app.handle(), text);
            }
            Ok(())
        })
        .on_menu_event(|app, event| {
            #[cfg(target_os = "macos")]
            menu_event(app, event.id().as_ref());
            #[cfg(not(target_os = "macos"))]
            {
                let id = event.id().as_ref().to_string();
                system::later(app, move |app| {
                    menu_event(app, &id);
                    // (an item with a tick turned it itself: the page says)
                    set_menus(app);
                });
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
                let paths: Vec<PathBuf> =
                    urls.iter().filter_map(|u| u.to_file_path().ok()).collect();
                if !shell.ready.load(Ordering::SeqCst) {
                    // (before `setup`: opened at launch)
                    lock(&shell.pending).extend(paths);
                    return;
                }
                let app = app.clone();
                let _ = app.clone().run_on_main_thread(move || {
                    for path in paths {
                        open_path(&app, How::Chosen(path));
                    }
                });
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen {
                has_visible_windows,
                ..
            } => {
                // the Dock's icon clicked with no window: as at launch
                if !has_visible_windows && lock(&app.state::<Shell>().windows).is_empty() {
                    open_last(app);
                }
            }
            // (elsewhere the last window closed ends the application, by
            // each system's convention)
            #[cfg(target_os = "macos")]
            RunEvent::ExitRequested {
                code: None, api, ..
            } => {
                // the last window closed: the application stays (Cmd-Q
                // quits, Cmd-N or the Dock's icon brings a window back)
                api.prevent_exit();
            }
            RunEvent::WindowEvent {
                label,
                event: WindowEvent::Focused(true),
                ..
            } => focused(app, &label),
            RunEvent::WindowEvent {
                label,
                event: WindowEvent::Destroyed,
                ..
            } => closed(app, &label),
            RunEvent::Exit => {
                // what is not on disk yet goes there before the process
                // ends (as `panda serve` at SIGHUP); Drafts' server lets
                // its empty drafts go then (`shell::start_drafts`)
                let shell = app.state::<Shell>();
                let servers: Vec<Server> = lock(&shell.servers).drain().map(|(_, s)| s).collect();
                for s in servers {
                    s.running.stop();
                }
                lock(&shell.connecting).clear();
                system::let_go_all();
            }
            _ => {}
        });
}

/// What is opened at launch: what the system gave (the Dock, `open`) or
/// the command line's; else, a moment later, unless the Dock gave
/// something meanwhile, what was shown last. Never a dialog, never an
/// empty window: a new draft when there is nothing to show.
fn launch(app: &AppHandle) {
    let shell = app.state::<Shell>();
    shell.ready.store(true, Ordering::SeqCst);
    let mut asked: Vec<PathBuf> = lock(&shell.pending).drain(..).collect();
    if asked.is_empty() {
        asked.extend(
            std::env::args_os()
                .skip(1)
                .map(PathBuf::from)
                .filter(|a| !a.to_string_lossy().starts_with('-')),
        );
    }
    if !asked.is_empty() {
        shell.asked.store(true, Ordering::SeqCst);
        for path in asked {
            open_path(app, How::Chosen(path));
        }
        if lock(&shell.windows).is_empty() {
            new_note(app);
        }
        return;
    }
    // (no Dock elsewhere: nothing more comes)
    #[cfg(not(target_os = "macos"))]
    open_last(app);
    #[cfg(target_os = "macos")]
    let app = app.clone();
    #[cfg(target_os = "macos")]
    std::thread::spawn(move || {
        // (the system says what was dropped on the Dock's icon just after
        // the launch)
        std::thread::sleep(Duration::from_millis(400));
        let main = app.clone();
        let _ = main.run_on_main_thread(move || {
            if !app.state::<Shell>().asked.load(Ordering::SeqCst) {
                open_last(&app);
            }
        });
    });
}

/// What was shown last (the window in front last), else the most recent
/// folder, else a new draft. On the main thread.
fn open_last(app: &AppHandle) {
    let shell = app.state::<Shell>();
    let last = lock(&shell.last).clone();
    let entry = match &last {
        Some(Last::Drafts) => None,
        Some(l @ Last::Entry(_)) => shell::last_entry(&lock(&shell.recent), l),
        None => lock(&shell.recent).first().cloned(),
    };
    let shown = match (last, entry) {
        (_, Some(entry)) => open_path(app, How::Recent(entry)),
        (Some(Last::Drafts), None) => open_last_draft(app),
        _ => false,
    };
    if !shown && lock(&shell.windows).is_empty() {
        new_note(app);
    }
}

/// Says `text` to the person, in an alert of Panda's own (`macos::alert`:
/// a sheet on its window in front, or the application's own alert when it
/// has no window), and on standard error. From any thread, and nothing
/// waits for it here: the alert is asked of the main thread from another
/// one, so that it comes after what the main thread is doing now. At a
/// launch that could not open what it was given, that is after the new
/// draft's window is made (`launch`), and the alert is a sheet on it, not
/// an alert that holds the whole application.
fn tell(app: &AppHandle, text: String) {
    eprintln!("panda: {text}");
    #[cfg(target_os = "macos")]
    {
        let app = app.clone();
        std::thread::spawn(move || {
            let _ = app.run_on_main_thread(move || {
                macos::alert(&text);
            });
        });
    }
    #[cfg(not(target_os = "macos"))]
    say(app, text, tauri_plugin_dialog::MessageDialogKind::Warning);
}

/// A message on the window the person is in.
#[cfg(not(target_os = "macos"))]
fn say(app: &AppHandle, text: String, kind: tauri_plugin_dialog::MessageDialogKind) {
    system::later(app, move |app| {
        let mut message = app.dialog().message(text).title("Panda").kind(kind);
        if let Some(w) = system::current(app) {
            message = message.parent(&w);
        }
        message.show(|_| {});
    });
}

/// The file dialog, on Windows and Linux on the window the person is in (a
/// Mac's is a panel of the application's).
fn file_dialog(app: &AppHandle) -> tauri_plugin_dialog::FileDialogBuilder<Wry> {
    let dialog = app.dialog().file();
    #[cfg(not(target_os = "macos"))]
    if let Some(w) = system::current(app) {
        return dialog.set_parent(&w);
    }
    dialog
}

/// Where the save of the file `path`, outside every library, has its
/// temporary file made: Panda's own folder on a Mac (the sandbox grants the
/// file, not its folder), and elsewhere the file's folder, which is on its
/// disk whatever the disk.
fn temporary_for(shell: &Shell, path: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        return shell.temporary.clone();
    }
    path.parent()
        .map_or_else(|| shell.temporary.clone(), Path::to_path_buf)
}

/// File > Open… (Cmd-O): the file dialog; the Markdown file chosen is
/// opened (in its folder's window when that folder is open, else alone).
fn choose_file(app: &AppHandle) {
    let app = app.clone();
    let extensions = shell::open_extensions();
    let extensions: Vec<&str> = extensions.iter().map(String::as_str).collect();
    file_dialog(&app)
        .set_title("Open a note or a file of text")
        .add_filter("Markdown, code and text", &extensions)
        .pick_file(move |picked| {
            let Some(path) = picked.and_then(|p| p.into_path().ok()) else {
                return;
            };
            let main = app.clone();
            let _ = main.run_on_main_thread(move || {
                open_path(&app, How::Chosen(path));
            });
        });
}

/// File > Open Folder… (Shift-Cmd-O), and the library switcher's "Open a
/// folder…": the folder dialog; the folder chosen is opened.
fn choose_folder(app: &AppHandle) {
    choose_folder_at(app, None);
}

/// The folder dialog, opened at `at` when it is given (the switcher's
/// "Pick it again…" of a library that cannot be reached: the folder it was
/// in); the folder chosen is opened.
fn choose_folder_at(app: &AppHandle, at: Option<PathBuf>) {
    #[cfg(feature = "bench")]
    {
        // (the panel is a person's to click: the launch check reads that it
        // was asked for, and where)
        eprintln!(
            "bench: picker {}",
            at.as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        );
        if bench::NO_PANEL.load(Ordering::SeqCst) {
            return;
        }
    }
    let app = app.clone();
    let mut dialog = file_dialog(&app).set_title("Open a folder of notes");
    if let Some(at) = at {
        dialog = dialog.set_directory(at);
    }
    dialog.pick_folder(move |picked| {
        let Some(path) = picked.and_then(|p| p.into_path().ok()) else {
            return;
        };
        let main = app.clone();
        let _ = main.run_on_main_thread(move || {
            open_path(&app, How::Chosen(path));
        });
    });
}

/// The server for `path`, started unless one runs for it already: for a
/// folder, its own (`shell::start`); for a Markdown file, the server of an
/// open folder it is in, else one for it alone (`shell::start_lone`, the
/// server's key the file). The key and the note asked for. On the main
/// thread.
fn server_for(
    app: &AppHandle,
    path: &Path,
    kind: Kind,
) -> Result<(PathBuf, Option<String>), StartError> {
    let shell = app.state::<Shell>();
    let alone = kind != Kind::Drafts && !path.is_dir();
    let (root, note, kind) = if alone {
        let file = panda_core::paths::real(path).map_err(StartError::Folder)?;
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| shell::opens_alone(n))
            .ok_or_else(|| StartError::Folder(std::io::Error::other(shell::NOT_OPENED_ALONE)))?
            .to_string();
        let within = lock(&shell.servers).iter().find_map(|(root, s)| {
            (s.kind != Kind::Lone)
                .then(|| shell::note_in(root, &file).map(|rel| (root.clone(), rel)))
                .flatten()
        });
        if let Some((root, rel)) = within {
            return Ok((root, Some(rel)));
        }
        (file, Some(name), Kind::Lone)
    } else {
        let (root, note) = library_and_note(path).map_err(StartError::Folder)?;
        (root, note, kind)
    };
    if lock(&shell.servers).contains_key(&root) {
        return Ok((root, note));
    }
    let (data, ui, settings) = (shell.data.clone(), shell.ui.clone(), shell.settings.clone());
    // what the application does for the page's library switcher (DESIGN,
    // "The library switcher"): told which library it serves once it runs
    let host = Arc::new(switcher::MacHost::new(app));
    let hosted = Some(host.clone() as Arc<dyn panda_server::host::Host>);
    let running = match kind {
        Kind::Lone => {
            let lone = Lone {
                temporary: temporary_for(&shell, &root),
                copies: shell.drafts.clone(),
                copies_name: None,
            };
            shell::start_lone(&root, data, ui, settings, lone, hosted)?
        }
        // (a library as any other, restricted until the person trusts it,
        // one decision for all the drafts: DESIGN, "Trusting a library";
        // with one rule more: an empty draft no page
        // follows is let go)
        Kind::Drafts => shell::start_drafts(
            &root,
            data,
            ui,
            settings,
            shell::DRAFT_IDLE,
            shell.temporary.clone(),
            hosted,
        )?,
        Kind::Folder => shell::start(&root, data, ui, settings, hosted)?,
        Kind::Manual => shell::start_manual(&root, data, ui, settings, hosted)?,
        // (another computer's folder is no path here: `remote`)
        Kind::Remote(_) => return Err(StartError::Folder(std::io::ErrorKind::NotFound.into())),
    };
    host.serves(running.library(), running.base());
    // (the address holds the secret: said only by a build with the `bench`
    // feature, for the launch check, when asked; never by the shipped one)
    #[cfg(feature = "bench")]
    if std::env::var_os("PANDA_SHOW_ADDRESS").is_some() {
        eprintln!(
            "panda: {} at {}",
            running.library().display(),
            running.address()
        );
    }
    lock(&shell.bases).push(running.base().to_string());
    let root = running.library().to_path_buf();
    lock(&shell.servers).insert(root.clone(), Server { running, kind });
    Ok((root, note))
}

/// The base address of the server of `root`, if it runs.
fn base_of(app: &AppHandle, root: &Path) -> Option<String> {
    lock(&app.state::<Shell>().servers)
        .get(root)
        .map(|s| s.running.base().to_string())
}

/// Opens a folder, or a Markdown file, in its library's window; a folder
/// open already keeps its server and its window comes to the front (a
/// note of it opens as a tab of that window's page); a file outside every
/// open folder is served alone. Whether a window shows it. On the main
/// thread.
fn open_path(app: &AppHandle, how: How) -> bool {
    match serve(app, how) {
        Some((root, note)) => show(app, &root, note.as_deref()),
        None => false,
    }
}

/// [`open_path`]'s server: the grant through a bookmark, the server
/// (`server_for`), the recent list; its key and the note asked for, or
/// `None` with the person told why (an entry of the recent list whose
/// bookmark no longer opens taken off it).
fn serve(app: &AppHandle, how: How) -> Option<(PathBuf, Option<String>)> {
    match serve_quietly(app, how) {
        Ok(found) => Some(found),
        Err(Failed::Bookmark { path, why }) => {
            let list = shell::forget(&lock(&app.state::<Shell>().recent), &path);
            set_recent(app, list);
            tell(
                app,
                format!(
                    "{} can no longer be opened ({why}), so it was taken off the recent list. \
                     Choose it again with File > Open… or Open Folder….",
                    path.display()
                ),
            );
            None
        }
        Err(Failed::Start { path, error }) => {
            tell(app, start_failure(&path, &error));
            None
        }
    }
}

/// Why a folder or a file was not opened.
enum Failed {
    /// Its bookmark (the recent list's) no longer opens it: moved away,
    /// removed, its disk gone, the system's answer `why`.
    Bookmark { path: PathBuf, why: String },
    /// Its server did not start.
    Start { path: PathBuf, error: StartError },
}

/// A server that did not start for `path`, in a sentence.
fn start_failure(path: &Path, e: &StartError) -> String {
    let why = match e {
        StartError::Folder(e) if SANDBOXED && e.kind() == std::io::ErrorKind::PermissionDenied => {
            " Panda may open only a folder or a file you chose: in File > Open… or Open Folder…, \
             dropped on its icon, or opened with it in the Finder (macOS’s sandbox)."
        }
        _ => "",
    };
    let what = if matches!(e, StartError::Folder(_)) {
        "cannot be opened"
    } else {
        "was not opened"
    };
    format!("{} {what}: {e}.{why}", path.display())
}

/// [`serve`], saying nothing: the library switcher says why in its own
/// list (`switch_to`), and leaves the recent list as it is (its row offers
/// Forget).
fn serve_quietly(app: &AppHandle, how: How) -> Result<(PathBuf, Option<String>), Failed> {
    let shell = app.state::<Shell>();
    let (path, bookmark) = match how {
        How::Chosen(path) => (path, None),
        // (through its bookmark only: an entry has one, `shell::recent`)
        How::Recent(entry) => match system::open_bookmark(&entry.bookmark) {
            Ok(r) => (r.path, Some(r.renewed.unwrap_or(entry.bookmark))),
            // (the GitHub build needs no grant: a bookmark it cannot
            // resolve, one of the sandboxed build's say, leaves the path)
            Err(_) if !SANDBOXED && entry.path.exists() => (entry.path, None),
            Err(why) => {
                return Err(Failed::Bookmark {
                    path: entry.path,
                    why,
                });
            }
        },
    };
    let held = bookmark.is_some();
    let (root, note) = match server_for(app, &path, Kind::Folder) {
        Ok(r) => r,
        Err(error) => {
            if held {
                system::let_go(&path);
            }
            return Err(Failed::Start { path, error });
        }
    };
    // (a folder or a file opened through its bookmark is held until its
    // server stops: `stop`; held under the path the bookmark gave, which
    // is the server's key unless it named a note of an open folder)
    if held && path != root {
        system::let_go(&path);
    }
    // a bookmark of the folder or the file alone, for the recent list
    // (none: it opens at this launch only)
    let bookmark = bookmark
        .filter(|_| path == root)
        .or_else(|| match system::bookmark(&root) {
            Ok(b) => Some(b),
            Err(e) => {
                eprintln!(
                    "panda: no bookmark of {} ({e}): it opens at this launch only",
                    root.display()
                );
                None
            }
        });
    if let Some(bookmark) = bookmark {
        let list = shell::remember(
            &lock(&shell.recent),
            Recent {
                path: root.clone(),
                bookmark,
            },
        );
        set_recent(app, list);
    }
    Ok((root, note))
}

/// The window of the library of `root`, brought to the front (its native
/// tab selected), its page showing `note` (or its last note): a note it
/// does not show is opened in a new tab of the page (`shell::ToPage::Open`;
/// a note open in another tab shows that tab: the page's rule); a library
/// with no window gets a new one, on that note. Whether a window shows
/// it.
fn show(app: &AppHandle, root: &Path, note: Option<&str>) -> bool {
    let shell = app.state::<Shell>();
    let found: Option<(String, Option<String>)> = lock(&shell.windows)
        .iter()
        .find(|(_, w)| w.server == root)
        .map(|(label, w)| (label.clone(), lock(&w.note).clone()));
    let Some((window, shown)) =
        found.and_then(|(l, shown)| Some((app.get_webview_window(&l)?, shown)))
    else {
        return open_window(app, root, note).is_some();
    };
    if let Some(note) = note
        && shown.as_deref() != Some(note)
    {
        tell_page(&window, shell::ToPage::Open(note), |_| {});
    }
    let _ = window.unminimize();
    let _ = window.set_focus();
    true
}

/// Tells the page of `window` `what` by the one fixed line
/// (`shell::to_page`), and gives `then` the page's answer: whether it left
/// what was asked (`shell::left_by_page`; never called when the line could
/// not run: the page not loaded yet).
fn tell_page(
    window: &WebviewWindow,
    what: shell::ToPage<'_>,
    then: impl Fn(bool) + Send + 'static,
) {
    let told = window.eval_with_callback(shell::to_page(what), move |answer| {
        then(shell::left_by_page(&answer));
    });
    if let Err(e) = told {
        eprintln!("panda: the page could not be told {what:?}: {e}");
    }
}

/// The Drafts folder's server, started when it is not running.
fn drafts_server(app: &AppHandle) -> Option<PathBuf> {
    let shell = app.state::<Shell>();
    if let Err(e) = std::fs::create_dir_all(&shell.drafts) {
        tell(
            app,
            format!(
                "The Drafts folder ({}) cannot be made: {e}.",
                shell.drafts.display()
            ),
        );
        return None;
    }
    match server_for(app, &shell.drafts, Kind::Drafts) {
        Ok((root, _)) => Some(root),
        Err(e) => {
            tell(
                app,
                format!(
                    "The Drafts folder ({}) cannot be opened: {e}.",
                    shell.drafts.display()
                ),
            );
            None
        }
    }
}

/// Help > Panda Help, and the page's command `library.manual`: Panda's
/// manual (DESIGN, "The manual"), laid out again from the program in its
/// folder of the container (`Shell::manual`: each note written again when
/// it differs, anything else there removed), its server started read only
/// unless it runs, its window brought to the front on the first page. Why
/// not, in a sentence. On the main thread.
fn open_manual(app: &AppHandle) -> Result<(), String> {
    let folder = app.state::<Shell>().manual.clone();
    panda_server::manual::lay_out(&folder).map_err(|e| {
        format!(
            "Panda’s manual could not be laid out in {}: {e}.",
            folder.display()
        )
    })?;
    let (root, _) =
        server_for(app, &folder, Kind::Manual).map_err(|e| start_failure(&folder, &e))?;
    show(app, &root, Some(panda_server::manual::FIRST));
    Ok(())
}

/// Help > Try Panda on a Copy: the manual as a library the person may
/// change (DESIGN, "The manual"), made the first time and theirs since, its
/// window on the tour. Why not, in a sentence. On the main thread.
fn open_to_try(app: &AppHandle) -> Result<(), String> {
    let folder = app.state::<Shell>().to_try.clone();
    panda_server::manual::copy_to_try(&folder).map_err(|e| {
        format!(
            "A copy of Panda’s manual could not be made in {}: {e}.",
            folder.display()
        )
    })?;
    let (root, _) =
        server_for(app, &folder, Kind::Folder).map_err(|e| start_failure(&folder, &e))?;
    show(app, &root, Some(panda_server::manual::TOUR));
    Ok(())
}

/// File > New Note (Cmd-N): `Untitled.md` (numbered when taken) in the
/// Drafts folder, a tab of the Drafts window (a new window when there is
/// none) with the cursor in it. A file from its first character: saved,
/// journalled and in the history as any note.
fn new_note(app: &AppHandle) {
    let Some(root) = drafts_server(app) else {
        return;
    };
    let made = lock(&app.state::<Shell>().servers)
        .get(&root)
        .map(|s| s.running.new_note());
    match made {
        Some(Ok(rel)) => {
            show(app, &root, Some(&rel));
        }
        Some(Err(e)) => tell(app, format!("A new note could not be made in Drafts: {e}.")),
        None => {}
    }
}

/// The draft changed last, at launch when a draft was shown last; whether
/// there was one.
fn open_last_draft(app: &AppHandle) -> bool {
    let drafts = app.state::<Shell>().drafts.clone();
    let newest = std::fs::read_dir(&drafts).ok().and_then(|entries| {
        entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let meta = e.metadata().ok()?;
                (meta.is_file()
                    && !name.starts_with('.')
                    && panda_core::library::is_markdown(&name))
                .then(|| (meta.modified().ok(), name))
            })
            .max()
    });
    let Some((_, name)) = newest else {
        return false;
    };
    match drafts_server(app) {
        Some(root) => show(app, &root, Some(&name)),
        None => false,
    }
}

/// The libraries a window shows, each with its kind as the switcher names
/// it, the one in front last first (`Shell::order`).
fn open_libraries(app: &AppHandle) -> Vec<(PathBuf, LibraryKind)> {
    let shell = app.state::<Shell>();
    let shown: Vec<PathBuf> = lock(&shell.windows)
        .values()
        .map(|w| w.server.clone())
        .collect();
    let order = lock(&shell.order).clone();
    let mut open: Vec<(PathBuf, LibraryKind)> = lock(&shell.servers)
        .iter()
        .filter(|(root, _)| shown.contains(root))
        .map(|(root, s)| {
            let kind = match s.kind {
                Kind::Folder => LibraryKind::Folder,
                Kind::Drafts => LibraryKind::Panda,
                Kind::Lone => LibraryKind::File,
                Kind::Manual => LibraryKind::Folder,
                Kind::Remote(_) => LibraryKind::Remote,
            };
            (root.clone(), kind)
        })
        .collect();
    open.sort_by_key(|(root, _)| order.iter().position(|o| o == root).unwrap_or(usize::MAX));
    open
}

/// The library switcher's switch to the library of `key`
/// (`shell::switcher_list`'s): an open one's window brought to the front
/// (its native tab selected); one of the recent list opened through its
/// bookmark in a new window (a native tab), as Open Recent does; Drafts as
/// New Note's window, with no new note. A library that cannot be reached:
/// the sentence, and nothing moves (no dialog, and it stays in the recent
/// list: the page's row offers Pick it again… and Forget). On the main
/// thread.
fn switch_to(app: &AppHandle, key: &str) -> Result<(), String> {
    let shell = app.state::<Shell>();
    if key == shell::DRAFTS_KEY {
        let root = drafts_server(app).ok_or("Drafts cannot be opened.")?;
        show(app, &root, None);
        return Ok(());
    }
    let path = PathBuf::from(key);
    let name = path
        .file_name()
        .map_or_else(|| key.to_string(), |n| n.to_string_lossy().into_owned());
    if lock(&shell.servers).contains_key(&path) {
        show(app, &path, None);
        return Ok(());
    }
    if panda_server::remote::is_remote(key) {
        remote::again(app, key);
        return Ok(());
    }
    let entry = lock(&shell.recent).iter().find(|r| r.path == path).cloned();
    let Some(entry) = entry else {
        return Err(format!("{name} is no longer in the recent list."));
    };
    match serve_quietly(app, How::Recent(entry)) {
        Ok((root, note)) => {
            show(app, &root, note.as_deref());
            Ok(())
        }
        Err(Failed::Bookmark { why, .. }) => {
            // (macOS's own words for it are not the person's: a folder
            // removed is "not in the correct format")
            eprintln!("panda: {name}'s bookmark: {why}");
            Err(format!(
                "{name} cannot be reached: it was moved away or removed, or its disk is not \
                 connected."
            ))
        }
        Err(Failed::Start { path, error }) => Err(start_failure(&path, &error)),
    }
}

/// The library switcher's Forget: the library of `key` taken off the recent
/// list (and Open Recent), its bookmark dropped with it; its history stays
/// in the data folder. Never one a window shows (the switcher does not
/// offer it). On the main thread.
fn forget_library(app: &AppHandle, key: &str) -> Result<(), String> {
    let shell = app.state::<Shell>();
    let path = PathBuf::from(key);
    if lock(&shell.servers).contains_key(&path) {
        return Err("A library a window shows is not forgotten: close its window first.".into());
    }
    if panda_server::remote::is_remote(key) {
        let done = panda_server::remote::forget(&shell.data, key);
        remote::listed(app);
        return done.map_err(|e| format!("It could not be forgotten: {e}."));
    }
    if !lock(&shell.recent).iter().any(|r| r.path == path) {
        return Err("It is no longer in the recent list.".into());
    }
    let list = shell::forget(&lock(&shell.recent), &path);
    set_recent(app, list);
    Ok(())
}

/// File > New Tab (Cmd-T, when the page leaves the key): the page in
/// front's `tab.new`, quick open whose choice opens in a new tab (never an
/// empty tab); with no window, a new note.
fn new_tab(app: &AppHandle) {
    match front(app).and_then(|l| app.get_webview_window(&l)) {
        Some(window) => tell_page(&window, shell::ToPage::NewTab, |_| {}),
        None => new_note(app),
    }
}

/// File > Close Tab (Cmd-W, when the page leaves the key): a library
/// file's window in front closes; a file opened alone's window closes (one
/// note, nothing else to open there: its page leaves Cmd-W, `shell::keys`);
/// a library's window, its page's `tab.close`, which closes a tab, the
/// last one too (the window stays, empty), and when
/// the page leaves it (no tab open) the window closes, as Close Window
/// (VS Code's and Zed's way).
fn close_tab(app: &AppHandle) {
    if let Some(window) = key_file_window(app) {
        let _ = window.close();
        return;
    }
    let Some(label) = front(app) else {
        return;
    };
    let Some(window) = app.get_webview_window(&label) else {
        return;
    };
    if kind_of(app, &label) == Some(Kind::Lone) {
        let _ = window.close();
        return;
    }
    let closing = window.clone();
    tell_page(&window, shell::ToPage::CloseTab, move |left| {
        if left {
            let _ = closing.close();
        }
    });
}

/// Ctrl-Tab (`forward`) or Ctrl-Shift-Tab in the window AppKit numbers
/// `number`: in a library's window, the page's next file tab (or the one
/// before), and when the page leaves it (one file tab, or none) macOS's
/// next tab, the next library (Window > Show Next Tab); in a file opened
/// alone, the next library at once. Whether the application took the key
/// (a window of a library's file on its own is left alone). On the main
/// thread. (The web view moved the focus
/// through the page's controls with a Ctrl-Tab the page left.)
#[cfg(target_os = "macos")]
fn tab_key(app: &AppHandle, number: isize, forward: bool) -> bool {
    let labels: Vec<String> = lock(&app.state::<Shell>().windows)
        .keys()
        .cloned()
        .collect();
    let Some((label, window)) = labels.into_iter().find_map(|l| {
        let w = app.get_webview_window(&l)?;
        (macos::window_number(w.ns_window().ok()?) == Some(number)).then_some((l, w))
    }) else {
        return false;
    };
    let next = move |w: &WebviewWindow| {
        if let Ok(p) = w.ns_window() {
            macos::select_tab(p, forward);
        }
    };
    if kind_of(app, &label) == Some(Kind::Lone) {
        next(&window);
        return true;
    }
    let what = if forward {
        shell::ToPage::NextTab
    } else {
        shell::ToPage::PreviousTab
    };
    let (main, w) = (app.clone(), window.clone());
    tell_page(&window, what, move |left| {
        if left {
            let w = w.clone();
            let _ = main.run_on_main_thread(move || next(&w));
        }
    });
    true
}

/// File > Close Window (Shift-Cmd-W): the window in front, whatever its
/// page's tabs.
fn close_window(app: &AppHandle) {
    let window =
        key_file_window(app).or_else(|| front(app).and_then(|l| app.get_webview_window(&l)));
    if let Some(window) = window {
        let _ = window.close();
    }
}

/// A window of a library's file on its own, when it is the key window.
fn key_file_window(app: &AppHandle) -> Option<WebviewWindow> {
    let labels: Vec<String> = lock(&app.state::<Shell>().file_windows)
        .keys()
        .cloned()
        .collect();
    labels
        .iter()
        .filter_map(|l| app.get_webview_window(l))
        .find(|w| w.is_focused().unwrap_or(false))
}

/// The name a library's native tab shows (elsewhere, its windows' titles):
/// the folder's, "Drafts", a file opened alone's.
fn library_name(app: &AppHandle, root: &Path) -> String {
    let kind = lock(&app.state::<Shell>().servers)
        .get(root)
        .map(|s| s.kind);
    match kind {
        Some(Kind::Drafts) => return "Drafts".into(),
        Some(Kind::Remote(_)) => return remote::name(root),
        _ => {}
    }
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.display().to_string())
}

/// A new window of the library of `root` (one of macOS's own tabs among the
/// others, labelled by the library), on `note` (else the page's last
/// note). Its handlers: where an address goes (`route`), the second gate
/// (`guard`), its title (the page's), a download.
fn open_window(app: &AppHandle, root: &Path, note: Option<&str>) -> Option<WebviewWindow> {
    let shell = app.state::<Shell>();
    let base = base_of(app, root)?;
    let address = format!("{base}{}", note.map(fragment).unwrap_or_default());
    let url = Url::parse(&address).ok()?;
    let label = format!("note-{}", shell.count.fetch_add(1, Ordering::SeqCst));
    let base = Arc::new(Mutex::new(base));
    let shown = Arc::new(Mutex::new(note.map(str::to_string)));
    lock(&shell.windows).insert(
        label.clone(),
        Win {
            server: root.to_path_buf(),
            note: shown.clone(),
        },
    );
    let (nav, new) = (app.clone(), app.clone());
    let (base_nav, base_new, base_down) = (base.clone(), base.clone(), base.clone());
    let bases = shell.bases.clone();
    let bases2 = bases.clone();
    let shown2 = shown.clone();
    let downloads = shell.downloads.clone();
    let down_app = app.clone();
    let builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title("Panda")
        .inner_size(1280.0, 840.0)
        .min_inner_size(480.0, 360.0)
        // (shown once it is made a native tab)
        .visible(false)
        .incognito(true)
        .disable_drag_drop_handler()
        .on_page_load(move |w, _| guard(w, bases.clone(), shown.clone(), None))
        .on_document_title_changed(move |w, title| {
            #[cfg(feature = "bench")]
            eprintln!("bench: title {} {title}", w.label());
            guard(w, bases2.clone(), shown2.clone(), Some(title))
        })
        .on_navigation(move |url| route(&nav, &base_nav, url, false))
        .on_new_window(move |url, _| {
            route(&new, &base_new, &url, true);
            NewWindowResponse::Deny
        })
        .on_download(move |_, event| download(&down_app, &base_down, &downloads, event));
    #[cfg(target_os = "macos")]
    let builder = builder.tabbing_identifier(TABS);
    // (the page reads the clipboard for Paste and Match Style, when the
    // person asks for it; a Mac's key for that, and Linux's in `linux.rs`,
    // is the web view's own paste)
    #[cfg(windows)]
    let builder = builder.enable_clipboard_access();
    match builder.build() {
        Ok(window) => {
            #[cfg(target_os = "macos")]
            if let Ok(w) = window.ns_window() {
                macos::library_tab(w, &library_name(app, root));
            }
            #[cfg(not(target_os = "macos"))]
            {
                system::dress(&window);
                let _ = window.set_title(&system::title(app, &label, "Panda"));
            }
            let _ = window.set_zoom(*lock(&shell.zoom));
            let _ = window.show();
            let _ = window.set_focus();
            focused(app, &label);
            Some(window)
        }
        Err(e) => {
            lock(&shell.windows).remove(&label);
            eprintln!("panda: a window could not be opened: {e}");
            None
        }
    }
}

/// A window came to the front, or was opened: what it shows is what the
/// next launch opens, and what the menus act on and say.
fn focused(app: &AppHandle, label: &str) {
    came_to_front(app, label);
    set_menus(app);
}

fn came_to_front(app: &AppHandle, label: &str) {
    let shell = app.state::<Shell>();
    if lock(&shell.windows).contains_key(label) {
        *lock(&shell.front) = Some(label.to_string());
    }
    let Some(root) = lock(&shell.windows).get(label).map(|w| w.server.clone()) else {
        return;
    };
    {
        // (the library switcher's order: the one in front last, first)
        let mut order = lock(&shell.order);
        order.retain(|r| r != &root);
        order.insert(0, root.clone());
    }
    let kind = lock(&shell.servers).get(&root).map(|s| s.kind);
    let last = match kind {
        Some(Kind::Drafts) => Last::Drafts,
        Some(Kind::Folder | Kind::Lone) if lock(&shell.recent).iter().any(|r| r.path == root) => {
            Last::Entry(root)
        }
        _ => return,
    };
    if lock(&shell.last).as_ref() != Some(&last) {
        *lock(&shell.last) = Some(last);
        let list = lock(&shell.recent).clone();
        set_recent(app, list);
    }
}

/// A window is gone: a server no window shows stops, saving first (the
/// Drafts server lets its empty drafts go then). On the main thread.
fn closed(app: &AppHandle, label: &str) {
    #[cfg(feature = "bench")]
    eprintln!("bench: closed {label}");
    let shell = app.state::<Shell>();
    remote::closed(app, label);
    lock(&shell.file_windows).remove(label);
    let Some(win) = lock(&shell.windows).remove(label) else {
        return;
    };
    let still = lock(&shell.windows)
        .values()
        .any(|w| w.server == win.server);
    if !still {
        lock(&shell.menu_states).remove(&win.server);
        stop(app, &win.server);
    }
    // (the window in front now, or none: what cannot act without one is
    // greyed)
    set_menus(app);
}

/// What the page of the library of `root` said of its menus: kept, and
/// the menu bar set when its window is the one in front. On the main
/// thread.
pub fn menus_said(app: &AppHandle, root: PathBuf, state: menubar::MenuState) {
    lock(&app.state::<Shell>().menu_states).insert(root, state);
    set_menus(app);
}

/// The menu bar says the state of the window in front (DESIGN, "Menus
/// that say their state"): each page's command greyed when its page said
/// it cannot act, ticked or in its `on` words when it is on; with no
/// window, what needs one greyed (`menubar::items_now`). On the main
/// thread.
fn set_menus(app: &AppHandle) {
    let shell = app.state::<Shell>();
    let label = front(app);
    let (root, note) = label
        .as_ref()
        .and_then(|l| {
            lock(&shell.windows)
                .get(l)
                .map(|w| (w.server.clone(), lock(&w.note).is_some()))
        })
        .unzip();
    let state = root.and_then(|r| lock(&shell.menu_states).get(&r).cloned());
    // (a library's file on its own in front: Close Tab and Close Window
    // close it)
    let window = label.is_some() || key_file_window(app).is_some();
    let items = menubar::items_now(window, note.unwrap_or(false), state.as_ref());
    #[cfg(feature = "bench")]
    eprintln!(
        "bench: menus-set {} off={} on={}",
        label.as_deref().unwrap_or("-"),
        items.iter().filter(|i| !i.enabled).count(),
        items.iter().filter(|i| i.ticked).count()
    );
    #[cfg(target_os = "macos")]
    macos::set_menu_items(&items);
    #[cfg(not(target_os = "macos"))]
    system::set_menu_items(app, &items);
}

/// Stops the server of `root`, saving first; its files' windows close and
/// its grant is let go.
fn stop(app: &AppHandle, root: &Path) {
    let shell = app.state::<Shell>();
    let server = lock(&shell.servers).remove(root);
    let files: Vec<String> = lock(&shell.file_windows)
        .iter()
        .filter(|(_, r)| r.as_path() == root)
        .map(|(l, _)| l.clone())
        .collect();
    for label in files {
        if let Some(w) = app.get_webview_window(&label) {
            let _ = w.close();
        }
    }
    // (the Site view's pandoc page, `site-store`)
    if let Some(w) = app.get_webview_window(&switcher::engine_label(root)) {
        let _ = w.destroy();
        #[cfg(feature = "bench")]
        eprintln!("bench: engine closed with the library");
    }
    if let Some(server) = server {
        server.running.stop();
    }
    system::let_go(root);
}

fn menu_event(app: &AppHandle, id: &str) {
    #[cfg(feature = "bench")]
    eprintln!("bench: menu {id}");
    let action = lock(&app.state::<Shell>().menu_actions).get(id).copied();
    match action {
        Some(Action::Page(name @ ("edit.undo" | "edit.redo"))) => {
            undo_or_redo(app, name);
        }
        Some(Action::Page(name)) => {
            // (a command of the page: told to the page in front, which
            // runs it as from the command list, saying why when it cannot
            // act)
            if let Some(window) = front(app).and_then(|l| app.get_webview_window(&l)) {
                tell_page(&window, shell::ToPage::Command(name), |_| {});
            }
        }
        Some(Action::App(name)) => app_action(app, name),
        #[cfg(target_os = "linux")]
        Some(Action::Edit(command)) => system::edit(app, command),
        None => {
            if id == "recent-clear" {
                let shell = app.state::<Shell>();
                let open: Vec<PathBuf> = lock(&shell.servers).keys().cloned().collect();
                let kept: Vec<Recent> = lock(&shell.recent)
                    .iter()
                    .filter(|e| open.contains(&e.path))
                    .cloned()
                    .collect();
                for key in remote::kept(&shell) {
                    if !open.contains(&PathBuf::from(&key)) {
                        let _ = panda_server::remote::forget(&shell.data, &key);
                    }
                }
                set_recent(app, kept);
                remote::listed(app);
            } else if let Some(key) = id.strip_prefix("recent-ssh:") {
                let _ = switch_to(app, &format!("ssh:{key}"));
            } else if let Some(i) = id.strip_prefix("recent-").and_then(|i| i.parse().ok()) {
                let entry = lock(&app.state::<Shell>().recent).get::<usize>(i).cloned();
                if let Some(entry) = entry {
                    open_path(app, How::Recent(entry));
                }
            }
        }
    }
}

/// Edit > Undo or Redo (`edit.undo`, `edit.redo`),
/// as Cmd-Z and Shift-Cmd-Z do where the focus is: VS Code's rule
/// (`EditorOrNativeTextInputCommand`). A library's window the key window:
/// its page's command, the editor's own undo (the text's, the table
/// editor's), unless the page leaves it (the focus in a field, a cell
/// being written, the preview's frame), when the web view's own list
/// undoes, as the key does there. Any other key window (a file opened on
/// its own, a panel): macOS's own action, as its items sent before. The
/// application's menu items cannot ask WebKit's list alone: it holds only
/// what was typed natively, not what the editor writes itself (a converted
/// paste, a command, an undo made by the key).
fn undo_or_redo(app: &AppHandle, name: &'static str) {
    let redo = name == "edit.redo";
    let key = lock(&app.state::<Shell>().windows)
        .keys()
        .cloned()
        .collect::<Vec<String>>()
        .into_iter()
        .filter_map(|l| app.get_webview_window(&l))
        .find(|w| w.is_focused().unwrap_or(false));
    let Some(window) = key else {
        #[cfg(feature = "bench")]
        eprintln!("bench: {name} to the key window");
        native_undo(app, redo);
        return;
    };
    let main = app.clone();
    tell_page(&window, shell::ToPage::Command(name), move |left| {
        if left {
            #[cfg(feature = "bench")]
            eprintln!("bench: {name} left by the page");
            let app = main.clone();
            let _ = main.run_on_main_thread(move || native_undo(&app, redo));
        }
    });
}

/// Undo or redo by the web view's own list.
fn native_undo(app: &AppHandle, redo: bool) {
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        macos::undo_or_redo(redo);
    }
    #[cfg(not(target_os = "macos"))]
    system::edit(app, if redo { "Redo" } else { "Undo" });
}

/// The application's own action `name` (`menubar::APP`), chosen in a menu.
fn app_action(app: &AppHandle, name: &str) {
    match name {
        "settings" => open_settings(app),
        "new-note" => new_note(app),
        "new-tab" => new_tab(app),
        "close-tab" => close_tab(app),
        "close-window" => close_window(app),
        "open" => choose_file(app),
        "open-folder" => choose_folder(app),
        "open-remote" => remote::open(app),
        "save" => {
            // a draft asks where it goes; a placed note is saved as it is
            // typed: nothing to do. The person's own files the Drafts
            // window shows (the settings file, the keymap: DESIGN,
            // "Opened in Panda") have their place too: they are
            // not asked where to go.
            // With `format_on_save` on, the page's `note.save` formats
            // the note (DESIGN, "Formatting"): it is told, and decides.
            if let Some(label) = front(app) {
                if kind_of(app, &label) == Some(Kind::Drafts) && !shows_own(app, &label) {
                    save_as(app, &label);
                } else if let Some(window) = app.get_webview_window(&label) {
                    tell_page(&window, shell::ToPage::Save, |_| {});
                }
            }
        }
        "save-as" => {
            if let Some(label) = front(app) {
                save_as(app, &label);
            }
        }
        "help" => {
            if let Err(why) = open_manual(app) {
                tell(app, why);
            }
        }
        "try" => {
            if let Err(why) = open_to_try(app) {
                tell(app, why);
            }
        }
        "show-drafts" => {
            let drafts = app.state::<Shell>().drafts.clone();
            let _ = std::fs::create_dir_all(&drafts);
            #[cfg(target_os = "macos")]
            let shown = macos::reveal(&drafts);
            #[cfg(not(target_os = "macos"))]
            let shown = drafts.to_str().is_some_and(system::open);
            if !shown {
                tell(app, format!("The Drafts folder is {}.", drafts.display()));
            }
        }
        "zoom-in" | "zoom-out" => {
            let now = *lock(&app.state::<Shell>().zoom);
            set_zoom(app, menubar::zoom_step(now, name == "zoom-in"));
        }
        "actual-size" => set_zoom(app, 1.0),
        #[cfg(target_os = "macos")]
        "install-command" => install_command(app),
        #[cfg(not(target_os = "macos"))]
        "full-screen" => system::full_screen(app),
        #[cfg(not(target_os = "macos"))]
        "about" => system::about(app),
        #[cfg(not(target_os = "macos"))]
        "quit" => app.exit(0),
        _ => eprintln!("panda: no action {name} of the application"),
    }
}

/// Panda > Install Command Line Tool… (DESIGN, "The panda command"):
/// a sheet with the line that links the bundle's
/// `panda` command into `~/.local/bin`, and Copy. The application makes no
/// link itself: its sandbox does not let it write there, and a line the
/// person runs is plain about what happens to their system.
#[cfg(target_os = "macos")]
fn install_command(app: &AppHandle) {
    // the bundle: Panda.app/Contents/MacOS/panda-app, three folders up,
    // at its real place (the link must outlive a path through a link)
    let bundle = std::env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .ok()
        .and_then(|exe| exe.ancestors().nth(3).map(Path::to_path_buf))
        .filter(|b| b.extension().is_some_and(|e| e == "app"));
    let Some(bundle) = bundle else {
        tell(
            app,
            "This Panda is not an application bundle, so it has no panda command to install."
                .into(),
        );
        return;
    };
    if bundle.to_string_lossy().contains("/AppTranslocation/") {
        // (macOS runs a downloaded application not yet moved from a
        // read-only copy at a random place, gone at its next launch)
        tell(
            app,
            "Panda is running from a temporary copy macOS made of it. Move Panda to your \
             Applications folder, open it from there, and choose Install Command Line Tool… again."
                .into(),
        );
        return;
    }
    if !bundle.join(shell::COMMAND_IN_BUNDLE).is_file() {
        tell(
            app,
            format!(
                "{} has no panda command inside it ({}).",
                bundle.display(),
                shell::COMMAND_IN_BUNDLE
            ),
        );
        return;
    }
    let Some(line) = shell::install_line(&bundle) else {
        tell(
            app,
            format!(
                "{}’s name cannot be written in a terminal’s line.",
                bundle.display()
            ),
        );
        return;
    };
    #[cfg(feature = "bench")]
    eprintln!("bench: install line {line}");
    macos::install_sheet(&shell::install_text(&line), &line);
}

/// Every window's zoom becomes `zoom` (the web view's own: WebKit's page
/// zoom, which scales the page and its preview's frame together), kept for
/// the next launch and the next window.
fn set_zoom(app: &AppHandle, zoom: f64) {
    let shell = app.state::<Shell>();
    *lock(&shell.zoom) = zoom;
    if let Err(e) = menubar::write_zoom(&shell.data, zoom) {
        eprintln!("panda: the zoom could not be kept: {e}");
    }
    for window in app.webview_windows().values() {
        let _ = window.set_zoom(zoom);
    }
    #[cfg(feature = "bench")]
    eprintln!("bench: zoom {zoom}");
}

/// Panda > Settings… (Cmd-,): the person's settings file, made first with
/// Panda's defaults when it is not there, opened in a tab of the Drafts
/// window, where the Drafts
/// server shows it by its name, the one file of the data folder it shows
/// (`shell::start_drafts`; DESIGN, "The person's settings file"). Saved as
/// any file, followed as it is saved.
fn open_settings(app: &AppHandle) {
    let Some(path) = app.state::<Shell>().settings.clone() else {
        tell(
            app,
            "No settings file is known here (HOME is not set).".into(),
        );
        return;
    };
    if let Err(e) = menubar::settings_file(&path) {
        tell(
            app,
            format!("The settings file {} cannot be made: {e}.", path.display()),
        );
        return;
    }
    #[cfg(feature = "bench")]
    eprintln!("bench: settings {}", path.display());
    let Some(root) = drafts_server(app) else {
        return;
    };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    show(app, &root, Some(&name));
}

/// The library's window in front: the key window, else the one that came
/// to the front or was opened last, if it is still there.
fn front(app: &AppHandle) -> Option<String> {
    let shell = app.state::<Shell>();
    let labels: Vec<String> = lock(&shell.windows).keys().cloned().collect();
    let key = labels.iter().find(|l| {
        app.get_webview_window(l)
            .is_some_and(|w| w.is_focused().unwrap_or(false))
    });
    key.cloned()
        .or_else(|| lock(&shell.front).clone().filter(|l| labels.contains(l)))
}

/// What the server of the window `label` serves.
fn kind_of(app: &AppHandle, label: &str) -> Option<Kind> {
    let shell = app.state::<Shell>();
    let root = lock(&shell.windows).get(label)?.server.clone();
    lock(&shell.servers).get(&root).map(|s| s.kind)
}

/// Whether the window's note is one of the person's own files, which the
/// Drafts window shows by their names (`shell::own_files`: a draft of the
/// same name is hidden behind them, so the name says it).
fn shows_own(app: &AppHandle, label: &str) -> bool {
    let note = lock(&app.state::<Shell>().windows)
        .get(label)
        .and_then(|w| lock(&w.note).clone());
    note.is_some_and(|n| n == panda_core::user::FILE_NAME || n == panda_core::keymap::FILE_NAME)
}

/// File > Save As… (Shift-Cmd-S), and Save on a draft: the save panel,
/// then [`saved_as`].
fn save_as(app: &AppHandle, label: &str) {
    let shell = app.state::<Shell>();
    let Some((root, note)) = lock(&shell.windows)
        .get(label)
        .map(|w| (w.server.clone(), lock(&w.note).clone()))
    else {
        return;
    };
    let Some(note) = note else {
        tell(
            app,
            "Open a note first: there is none in this window to save.".into(),
        );
        return;
    };
    if matches!(kind_of(app, label), Some(Kind::Remote(_))) {
        tell(
            app,
            "This note is on another computer, where it is saved as you type. Save As… does not \
             reach there yet: copy its text into a new note instead."
                .into(),
        );
        return;
    }
    let name = note.rsplit('/').next().unwrap_or(&note).to_string();
    // (said before the panel shows: the launch check reads that Save in
    // the settings file's tab raises none)
    #[cfg(feature = "bench")]
    eprintln!("bench: save-panel {label} {note}");
    let app2 = app.clone();
    let mut dialog = file_dialog(app)
        .set_title("Save the note")
        .set_file_name(&name);
    // (a Mac's panel remembers its folder)
    #[cfg(not(target_os = "macos"))]
    if let Some(there) = match kind_of(app, label) {
        Some(Kind::Folder) => root.join(&note).parent().map(Path::to_path_buf),
        Some(Kind::Lone) => root.parent().map(Path::to_path_buf),
        _ => None,
    } {
        dialog = dialog.set_directory(there);
    }
    // its own extension kept (a note's, a file of code's)
    if let Some((what, ext)) = shell::save_filter(&name) {
        dialog = dialog.add_filter(what, &[ext.as_str()]);
    }
    dialog.save_file(move |chosen| {
        let Some(to) = chosen.and_then(|p| p.into_path().ok()) else {
            return;
        };
        let main = app2.clone();
        let _ = main.run_on_main_thread(move || saved_as(&app2, &root, &note, &to));
    });
}

/// The note `note` of the server of `root` saved at `to` (which the save panel granted): its bytes, once what was
/// typed is on disk, written there as a save writes (a temporary of the
/// container's renamed over it, or made there: never in place); a draft
/// is removed from Drafts (its trash; its versions stay in Drafts'
/// history: its tab closes as for any removal), and the file saved shows
/// in its library's window (its folder's when that folder is open, else
/// alone), as when it is opened. Nothing moves when the write fails.
fn saved_as(app: &AppHandle, root: &Path, note: &str, to: &Path) {
    let shell = app.state::<Shell>();
    let (bytes, kind) = match lock(&shell.servers).get(root) {
        Some(s) => (s.running.saved_bytes(note), s.kind),
        None => return,
    };
    let bytes = match bytes {
        Ok(b) => b,
        Err(e) => {
            tell(
                app,
                format!("{note} could not be read to be saved elsewhere: {e}."),
            );
            return;
        }
    };
    let temporary = temporary_for(&shell, to);
    let _ = std::fs::create_dir_all(&temporary);
    let written = if std::fs::symlink_metadata(to).is_ok() {
        // (the panel asked whether to replace it, and the person said yes)
        save::write_atomic_via(to, &bytes, &temporary)
    } else {
        save::write_new_via(to, &bytes, &temporary)
    };
    if let Err(e) = written {
        tell(
            app,
            format!(
                "{} could not be written: {e}. The note stays where it was.",
                to.display()
            ),
        );
        return;
    }
    if kind == Kind::Drafts
        && let Some(s) = lock(&shell.servers).get(root)
        && let Err(e) = s.running.remove_note(note)
    {
        eprintln!("panda: the draft {note} was saved elsewhere and stays in Drafts: {e}");
    }
    // the file saved, where it now is
    open_path(app, How::Chosen(to.to_path_buf()));
}

/// The recent list becomes `list`: kept in the data folder (with what was
/// shown last), and in the menu.
fn set_recent(app: &AppHandle, list: Vec<Recent>) {
    let shell = app.state::<Shell>();
    let last = lock(&shell.last).clone();
    if let Err(e) = shell::write_recent(&shell.data, &list, last.as_ref()) {
        eprintln!("panda: the recent folders could not be kept: {e}");
    }
    let changed = *lock(&shell.recent) != list;
    *lock(&shell.recent) = list;
    if changed && let Err(e) = fill_recent_menu(app) {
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
        let item = MenuItemBuilder::with_id(
            format!("recent-{i}"),
            // (`&` alone would mark a letter, and not be shown)
            entry.path.to_string_lossy().replace('&', "&&"),
        )
        .build(app)?;
        menu.append(&item)?;
    }
    let remote = remote::kept(&shell);
    for key in &remote {
        let item = MenuItemBuilder::with_id(format!("recent-{key}"), key.replace('&', "&&"));
        menu.append(&item.build(app)?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    let clear = MenuItemBuilder::with_id("recent-clear", "Clear Menu")
        .enabled(!list.is_empty() || !remote.is_empty())
        .build(app)?;
    menu.append(&clear)?;
    Ok(())
}

/// The menu bar, from its table (`menubar::menus`, `ui/src/menus.json`:
/// DESIGN, "The menu bar"). The page gets a key before the menus (DESIGN,
/// "The macOS application"): a key beside an item is the page's own
/// default for that command, which the page runs itself; the item acts
/// when it is chosen with the pointer, from Help's search, or when the
/// page leaves its key (Cmd-S, Cmd-W with no tab, Ctrl-Tab with one tab:
/// `shell::keys`). Keys, hidden items and the Window menu's tab items are
/// given by AppKit's own calls (`macos::finish_menus`): Tauri's menus take
/// neither `+` nor Shift-Tab, nor an action of a window.
fn build_menu(app: &AppHandle) -> tauri::Result<()> {
    let recent = SubmenuBuilder::new(app, "Open Recent").build()?;
    #[cfg(not(target_os = "macos"))]
    let actions = system::build_menu(app, &recent)?;
    #[cfg(target_os = "macos")]
    let actions = mac_menu(app, &recent)?;
    *lock(&app.state::<Shell>().menu_actions) = actions;
    *lock(&app.state::<Shell>().recent_menu) = Some(recent);
    fill_recent_menu(app)
}

/// The Mac's menu bar; what each item does, by its id.
#[cfg(target_os = "macos")]
fn mac_menu(app: &AppHandle, recent: &Submenu<Wry>) -> tauri::Result<HashMap<String, Action>> {
    let mut made = Made::default();
    let mut tops = Vec::new();
    for menu in menubar::menus() {
        tops.push(submenu(
            app,
            &menu.title,
            &menu.items,
            &[],
            recent,
            &mut made,
        )?);
    }
    let items: Vec<&dyn IsMenuItem<Wry>> = tops.iter().map(|s| s as &dyn IsMenuItem<Wry>).collect();
    app.set_menu(Menu::with_items(app, &items)?)?;
    for (menu, sub) in menubar::menus().iter().zip(&tops) {
        match menu.title.as_str() {
            // (macOS adds its own to these: the list of windows, and
            // the search field that finds any item by its words)
            "Window" => sub.set_as_windows_menu_for_nsapp()?,
            "Help" => sub.set_as_help_menu_for_nsapp()?,
            _ => {}
        }
    }
    macos::finish_menus(&made.finish);
    Ok(made.actions)
}

/// What building the menus made: each item's action by its id, and what
/// AppKit must give items afterwards.
#[cfg(target_os = "macos")]
#[derive(Default)]
struct Made {
    actions: HashMap<String, Action>,
    finish: Vec<Finish>,
    count: usize,
}

/// What AppKit gives an item once the menus are made
/// (`macos::finish_menus`): its key, whether it is hidden, and for the
/// Window menu's tab items their action (`menubar::TITLED_SYSTEM`).
#[cfg(target_os = "macos")]
pub struct Finish {
    /// The titles of the menus it is in, from the menu bar down.
    pub path: Vec<&'static str>,
    pub title: &'static str,
    /// Which of the items of that title in its menu (Zoom In: twice).
    pub nth: usize,
    pub key: Option<menubar::Key>,
    pub hidden: bool,
    pub action: Option<&'static str>,
    /// Its key among the items that say their state
    /// (`menubar::ItemNow::key`), and its other words (a switch's `on`).
    pub state: Option<(String, Option<&'static str>)>,
}

/// A menu of the table, `above` the titles of the menus it is in.
#[cfg(target_os = "macos")]
fn submenu(
    app: &AppHandle,
    title: &'static str,
    items: &'static [Item],
    above: &[&'static str],
    recent: &Submenu<Wry>,
    made: &mut Made,
) -> tauri::Result<Submenu<Wry>> {
    let sub = Submenu::new(app, title, true)?;
    let mut path = above.to_vec();
    path.push(title);
    let mut seen: HashMap<&'static str, usize> = HashMap::new();
    for item in items {
        // an item of Tauri's, given its key (and the rest) afterwards
        let mut plain = |made: &mut Made,
                         title: &'static str,
                         key: &Option<menubar::Key>,
                         hidden: bool,
                         action: Option<&'static str>,
                         state: Option<(String, Option<&'static str>)>|
         -> tauri::Result<String> {
            made.count += 1;
            let id = format!("menu-{}", made.count);
            sub.append(&MenuItemBuilder::with_id(id.clone(), title).build(app)?)?;
            let nth = seen.entry(title).or_insert(0);
            made.finish.push(Finish {
                path: path.clone(),
                title,
                nth: *nth,
                key: key.clone(),
                hidden,
                action,
                state,
            });
            *nth += 1;
            Ok(id)
        };
        match item {
            Item::Separator => sub.append(&PredefinedMenuItem::separator(app)?)?,
            Item::Submenu { title, items } => {
                sub.append(&submenu(app, title, items, &path, recent, made)?)?
            }
            Item::App {
                name,
                title,
                key,
                hidden,
            } => {
                let state = (!*hidden).then(|| (format!("app:{name}"), None));
                let id = plain(made, title, key, *hidden, None, state)?;
                made.actions.insert(id, Action::App(name));
            }
            Item::Command {
                name,
                title,
                key,
                switch,
            } => {
                let words = match switch {
                    Some(menubar::Switch::Words(w)) => Some(w.as_str()),
                    _ => None,
                };
                let id = plain(made, title, key, false, None, Some((name.clone(), words)))?;
                made.actions.insert(id, Action::Page(name));
            }
            Item::System { name, title, key } => {
                let ready = match name.as_str() {
                    "open_recent" => {
                        sub.append(recent)?;
                        continue;
                    }
                    "about" => PredefinedMenuItem::about(app, None, None)?,
                    "services" => PredefinedMenuItem::services(app, None)?,
                    "hide" => PredefinedMenuItem::hide(app, None)?,
                    "hide_others" => PredefinedMenuItem::hide_others(app, None)?,
                    "show_all" => PredefinedMenuItem::show_all(app, None)?,
                    "quit" => PredefinedMenuItem::quit(app, None)?,
                    "cut" => PredefinedMenuItem::cut(app, None)?,
                    "copy" => PredefinedMenuItem::copy(app, None)?,
                    "paste" => PredefinedMenuItem::paste(app, None)?,
                    "select_all" => PredefinedMenuItem::select_all(app, None)?,
                    "fullscreen" => PredefinedMenuItem::fullscreen(app, None)?,
                    "minimize" => PredefinedMenuItem::minimize(app, None)?,
                    "zoom" => PredefinedMenuItem::maximize(app, None)?,
                    "bring_all_to_front" => PredefinedMenuItem::bring_all_to_front(app, None)?,
                    // the Window menu's tab items and Edit's Paste and
                    // Match Style: AppKit's own actions of a window or its
                    // web view, given afterwards (no id of the menus')
                    tab => {
                        if let Some(title) = title.as_deref() {
                            plain(made, title, key, false, Some(tab), None)?;
                        }
                        continue;
                    }
                };
                sub.append(&ready)?;
            }
        }
    }
    Ok(sub)
}

/// What a window does with an address the page asks for (`new_window`:
/// in a window of its own): whether it is shown there.
fn route(app: &AppHandle, base: &Arc<Mutex<String>>, url: &Url, new_window: bool) -> bool {
    let here = lock(base).clone();
    match shell::target(&here, url.as_str(), new_window) {
        Target::Here => true,
        Target::LibraryWindow => {
            let (url, base) = (url.clone(), base.clone());
            #[cfg(target_os = "macos")]
            {
                let (app, main) = (app.clone(), app.clone());
                let _ = main.run_on_main_thread(move || library_window(&app, url, base));
            }
            // (WebView2 makes no window inside its own call)
            #[cfg(not(target_os = "macos"))]
            system::later(app, move |app| library_window(app, url, base));
            false
        }
        Target::Browser => {
            #[cfg(target_os = "macos")]
            if !macos::open_in_browser(url.as_str()) {
                eprintln!("panda: the browser did not take {url}");
            }
            #[cfg(not(target_os = "macos"))]
            {
                let url = url.to_string();
                system::later(app, move |_| {
                    system::open(&url);
                });
            }
            false
        }
        Target::Refused => false,
    }
}

/// A download the page starts ("Save as a file" of the event record's
/// report): only a `blob:` of the window's own server (`shell::download_allowed`),
/// kept in the container's temporary folder, then saved where the person
/// says in the save panel (whose choice the sandbox grants:
/// `files.user-selected.read-write`, no new entitlement). Navigation to a
/// `blob:` address is still refused (`shell::target`): a download is a
/// path of its own in the web view.
fn download(
    app: &AppHandle,
    base: &Arc<Mutex<String>>,
    downloads: &Arc<Mutex<HashMap<String, PathBuf>>>,
    event: DownloadEvent<'_>,
) -> bool {
    match event {
        DownloadEvent::Requested { url, destination } => {
            if !shell::download_allowed(&lock(base), url.as_str()) {
                eprintln!("panda: a download refused (not the page's own)");
                return false;
            }
            let name = destination
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.starts_with('.') && !n.contains('/'))
                .unwrap_or_else(|| "panda-download.txt".into());
            let n = app.state::<Shell>().count.fetch_add(1, Ordering::SeqCst);
            #[cfg(target_os = "macos")]
            let own = std::env::temp_dir();
            // (Linux's is every account's)
            #[cfg(not(target_os = "macos"))]
            let own = app.state::<Shell>().temporary.clone();
            let dir = own.join(format!("panda-download-{}-{n}", std::process::id()));
            if std::fs::create_dir_all(&dir).is_err() {
                return false;
            }
            *destination = dir.join(name);
            lock(downloads).insert(url.to_string(), destination.clone());
            true
        }
        DownloadEvent::Finished { url, success, .. } => {
            let Some(kept) = lock(downloads).remove(url.as_str()) else {
                return true;
            };
            if !success {
                let _ = std::fs::remove_dir_all(kept.parent().unwrap_or(&kept));
                return true;
            }
            let name = kept
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            file_dialog(app)
                .set_file_name(&name)
                .save_file(move |chosen| {
                    if let Some(to) = chosen.and_then(|p| p.into_path().ok())
                        && let Err(e) = std::fs::copy(&kept, &to)
                    {
                        eprintln!(
                            "panda: the file could not be saved at {}: {e}",
                            to.display()
                        );
                    }
                    let _ = std::fs::remove_dir_all(kept.parent().unwrap_or(&kept));
                });
            true
        }
        _ => true,
    }
}

/// A file of the library opened on its own (`/library/PATH`, served with its
/// own sandbox policy): a plain window of the application, which shows
/// such files only.
fn library_window(app: &AppHandle, url: Url, base: Arc<Mutex<String>>) {
    let shell = app.state::<Shell>();
    let n = shell.count.fetch_add(1, Ordering::SeqCst);
    let here = lock(&base).clone();
    let root = lock(&shell.servers)
        .iter()
        .find(|(_, s)| s.running.base() == here)
        .map(|(r, _)| r.clone());
    let Some(root) = root else {
        return;
    };
    let (nav, new, base2) = (app.clone(), app.clone(), base.clone());
    let title = url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .map(|n| n.to_string())
        .unwrap_or_default();
    let bases = shell.bases.clone();
    let bases2 = bases.clone();
    let label = format!("file-{n}");
    lock(&shell.file_windows).insert(label.clone(), root);
    let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title(title)
        .inner_size(900.0, 700.0)
        .incognito(true)
        .disable_drag_drop_handler()
        .on_page_load(move |w, _| guard(w, bases.clone(), Arc::default(), None))
        .on_document_title_changed(move |w, _| guard(w, bases2.clone(), Arc::default(), None))
        .on_navigation(
            move |url| match shell::target(&lock(&base).clone(), url.as_str(), false) {
                Target::LibraryWindow => true,
                // (opened by the browser, not here)
                Target::Browser => route(&nav, &base, url, false),
                Target::Here | Target::Refused => false,
            },
        )
        .on_new_window(move |url, _| {
            if shell::target(&lock(&base2).clone(), url.as_str(), true) == Target::Browser {
                route(&new, &base2, &url, true);
            }
            NewWindowResponse::Deny
        })
        .build();
    match built {
        Ok(window) => {
            let _ = window.set_zoom(*lock(&shell.zoom));
            #[cfg(not(target_os = "macos"))]
            system::dress(&window);
        }
        Err(e) => {
            lock(&shell.file_windows).remove(&label);
            eprintln!("panda: a window could not be opened: {e}");
        }
    }
}

/// The second gate (DESIGN, "The macOS application"): Tauri lets through,
/// without asking the navigation handler, an address its `url` crate
/// cannot parse, which WebKit may load. So at each load and each change
/// of a page's title, the address the window has committed to is read
/// again, and a window that `shell::keeps` would not keep is closed. The
/// same reading says which note a note's window shows (`note`), and its
/// title becomes the page's (what a tab shows). (From a thread of its own:
/// reading a window's address on the main thread, inside the web view's
/// callback, is not safe.)
fn guard(
    window: WebviewWindow,
    bases: Arc<Mutex<Vec<String>>>,
    note: Arc<Mutex<Option<String>>>,
    title: Option<String>,
) {
    let file_window = window.label().starts_with("file-");
    std::thread::spawn(move || {
        let committed = window.url().ok();
        let bases = lock(&bases).clone();
        if !shell::keeps(&bases, committed.as_ref().map(Url::as_str), file_window) {
            eprintln!("panda: a window was at an address it may not show: it is closed");
            let _ = window.close();
            return;
        }
        if !file_window {
            // (none when the address names none: every tab closed, the
            // window left empty; Save and Save As then have no note to act
            // on, and a note asked for is opened, not taken as shown)
            *lock(&note) = committed.as_ref().and_then(|u| shell::note_of(u.as_str()));
            // (Save and Save As… greyed or not with it)
            let app = window.app_handle().clone();
            #[cfg(not(target_os = "macos"))]
            let title = title.map(|t| system::title(&app, window.label(), &t));
            let main = app.clone();
            let _ = main.run_on_main_thread(move || set_menus(&app));
            if let Some(title) = title.filter(|t| !t.is_empty()) {
                let _ = window.set_title(&title);
            }
        }
    });
}

/// The bench build's controls (the launch check): what a person's keys and clicks do, asked through
/// a file of the data folder (`bench-control`, a line each), since the
/// bench's account may not send keys to another application: the menus'
/// actions (`new-note`, `new-tab`, `menu MENU/ITEM` as a click chooses
/// it), keys synthesized inside the process (`key LABEL SPEC`), and what
/// AppKit says of the windows (`state`). Never in the shipped bundle.
#[cfg(feature = "bench")]
mod bench {
    use super::*;

    /// The folder dialog not shown (`no-panel`): the launch check reads
    /// that it was asked for (`bench: picker`), a person clicks it.
    pub static NO_PANEL: AtomicBool = AtomicBool::new(false);

    pub fn listen(app: &AppHandle) {
        let file = app.state::<Shell>().data.join("bench-control");
        let app = app.clone();
        // (what a run before left in it is not done again)
        let mut done = std::fs::read_to_string(&file).map_or(0, |t| t.lines().count());
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(200));
                let Ok(text) = std::fs::read_to_string(&file) else {
                    continue;
                };
                let lines: Vec<String> = text.lines().skip(done).map(str::to_string).collect();
                done += lines.len();
                for line in lines {
                    let app2 = app.clone();
                    let _ = app.run_on_main_thread(move || run(&app2, &line));
                }
            }
        });
    }

    fn run(app: &AppHandle, line: &str) {
        let (what, arg) = line.split_once(' ').unwrap_or((line, ""));
        match what {
            "new-note" => new_note(app),
            "new-tab" => new_tab(app),
            "no-panel" => NO_PANEL.store(arg != "off", Ordering::SeqCst),
            "close" => {
                if let Some(w) = app.get_webview_window(arg) {
                    let _ = w.close();
                }
            }
            "save-as" => {
                // (the save panel's choice given here: a person clicks it)
                if let Some((label, to)) = arg.split_once(' ') {
                    let shell = app.state::<Shell>();
                    let found = lock(&shell.windows)
                        .get(label)
                        .and_then(|w| Some((w.server.clone(), lock(&w.note).clone()?)));
                    if let Some((root, note)) = found {
                        saved_as(app, &root, &note, Path::new(to));
                    }
                }
            }
            "focus" => {
                if let Some(w) = app.get_webview_window(arg) {
                    let _ = w.set_focus();
                }
            }
            "menu" => {
                // (`File/Close Tab`, `Edit/Find/Find…`: the item chosen as
                // a click does)
                let (menu, item) = arg.rsplit_once('/').unwrap_or(("File", arg));
                let path: Vec<&str> = menu.split('/').collect();
                if let Err(why) = macos::bench::choose(&path, item) {
                    eprintln!("bench: {why} {arg}");
                }
            }
            "size" => {
                // the window LABEL made W by H points (the zoom's extremes
                // measured at the smallest window)
                let mut parts = arg.split(' ');
                let label = parts.next().unwrap_or("");
                let n: Vec<f64> = parts.filter_map(|p| p.parse().ok()).collect();
                if let (Some(w), [width, height]) = (app.get_webview_window(label), n.as_slice()) {
                    let _ = w.set_size(tauri::LogicalSize::new(*width, *height));
                }
            }
            "snapshot" => {
                // a picture of the window LABEL's web view, as NAME.png in
                // the data folder's `snapshots` (in the container)
                let (label, name) = arg.split_once(' ').unwrap_or((arg, "snapshot"));
                let dir = app.state::<Shell>().data.join("snapshots");
                let _ = std::fs::create_dir_all(&dir);
                let path = dir.join(format!("{name}.png"));
                if let Some(w) = app.get_webview_window(label) {
                    let _ = w.with_webview(move |wv| macos::bench::snapshot(wv.inner(), path));
                }
            }
            "pictures" => {
                // the window LABEL drawn by AppKit and by the window server
                let (label, name) = arg.split_once(' ').unwrap_or((arg, "window"));
                let dir = app.state::<Shell>().data.join("snapshots");
                let _ = std::fs::create_dir_all(&dir);
                if let Some(p) = app
                    .get_webview_window(label)
                    .and_then(|w| w.ns_window().ok())
                {
                    macos::bench::window_pictures(p, &dir.join(name));
                }
            }
            "responds" => {
                // whether the web view of LABEL answers a selector
                let (label, name) = arg.split_once(' ').unwrap_or((arg, ""));
                let name = name.to_string();
                let l = label.to_string();
                if let Some(w) = app.get_webview_window(label) {
                    let _ = w.with_webview(move |wv| {
                        eprintln!(
                            "bench: responds {l} {name} {}",
                            macos::bench::responds(wv.inner(), &name)
                        );
                    });
                }
            }
            "item-state" => {
                // what the web view of LABEL says of a menu item of an action
                let (label, name) = arg.split_once(' ').unwrap_or((arg, ""));
                let name = name.to_string();
                let l = label.to_string();
                if let Some(w) = app.get_webview_window(label) {
                    let _ = w.with_webview(move |wv| {
                        let (enabled, state) = macos::bench::item_state(wv.inner(), &name);
                        eprintln!("bench: item-state {l} {name} enabled={enabled} state={state}");
                    });
                }
            }
            "action" => {
                // an action sent as a menu item without a target sends it
                // (the key window's responder chain)
                eprintln!("bench: action {arg} {}", macos::bench::action(arg));
            }
            "menus" => {
                // every item of the menu bar, as AppKit has it
                for line in macos::bench::menus() {
                    eprintln!("bench: menus {line}");
                }
            }
            "key" => {
                // a key pressed in the window LABEL, made the key window
                // first (its native tab selected): synthesized, not a
                // person's
                let (label, spec) = arg.split_once(' ').unwrap_or((arg, ""));
                match app
                    .get_webview_window(label)
                    .and_then(|w| w.ns_window().ok())
                {
                    Some(p) => {
                        macos::bench::make_key(p);
                        if let Err(e) = macos::bench::key(p, spec) {
                            eprintln!("bench: key {spec}: {e}");
                        }
                    }
                    None => eprintln!("bench: no window {label}"),
                }
            }
            "eval" => {
                // (what the page says: the bench's own questions only)
                let (label, js) = arg.split_once(' ').unwrap_or((arg, ""));
                if let Some(w) = app.get_webview_window(label) {
                    let label = label.to_string();
                    let _ = w.eval_with_callback(js, move |v| eprintln!("bench: eval {label} {v}"));
                }
            }
            "state" => {
                // AppKit's view of every window, by label
                let seen: Vec<(String, macos::bench::Seen)> = app
                    .webview_windows()
                    .into_iter()
                    .filter_map(|(l, w)| Some((l, macos::bench::seen(w.ns_window().ok()?)?)))
                    .collect();
                let name = |n: isize| {
                    seen.iter()
                        .find(|(_, s)| s.number == n)
                        .map_or("-".to_string(), |(l, _)| l.clone())
                };
                let mut lines: Vec<String> = seen
                    .iter()
                    .map(|(l, s)| {
                        let group: Vec<String> = s.group.iter().map(|&n| name(n)).collect();
                        format!(
                            "bench: state {l} key={} group={} selected={} bar={} sheet={} tab={:?} title={:?}",
                            s.key,
                            group.join(","),
                            name(s.selected),
                            s.bar,
                            s.sheet,
                            s.tab,
                            s.title
                        )
                    })
                    .collect();
                lines.sort();
                for line in lines {
                    eprintln!("{line}");
                }
            }
            "windows" => {
                let shell = app.state::<Shell>();
                let windows = lock(&shell.windows);
                let servers = lock(&shell.servers);
                let mut labels: Vec<&String> = windows.keys().collect();
                labels.sort();
                let all: Vec<&str> = labels.iter().map(|l| l.as_str()).collect();
                eprintln!("bench: labels {}", all.join(" "));
                for label in labels {
                    let w = &windows[label];
                    let base = servers
                        .get(&w.server)
                        .map(|s| s.running.base().to_string())
                        .unwrap_or_default();
                    eprintln!(
                        "bench: window {label} {} {} {}",
                        w.server.display(),
                        base,
                        lock(&w.note).clone().unwrap_or_default()
                    );
                }
                eprintln!(
                    "bench: {} windows, {} servers",
                    windows.len(),
                    servers.len()
                );
            }
            _ => eprintln!("bench: unknown {line}"),
        }
        eprintln!("bench: done {line}");
    }
}
