//! Panda for iPhone and iPad (DESIGN, "The iOS application"): the macOS
//! application's shape again. `panda-server` runs inside the application's
//! process (`shell::start`: its own runtime, 127.0.0.1 and a free port, a
//! secret path made for this run), and one web view shows a server's page.
//! The page never calls Tauri and is given no command.
//!
//! **Libraries** (DESIGN, "Several libraries"). Panda's own
//! folder is the container's `Documents` ("On My iPhone › Panda" in the
//! Files app); the person adds folders of other applications and of iCloud
//! Drive with the library switcher's "Open a folder…" (the system's folder
//! picker). Each library opened gets a server of its own, kept for as long
//! as Panda runs; a switch loads the other server's page in the one web
//! view, once that server listens. A picked folder is opened again by its
//! bookmark, kept in the recent list of the data folder (`recent.json`,
//! the Mac's format), never by its path; the library shown last is the
//! one a launch opens. The data folder (the history, the journal, the
//! recent list) is the core's own place, `Library/Application
//! Support/panda`, never in a library.
//!
//! When the application leaves the screen it asks iOS for a background
//! task and writes what is not on disk yet in every library
//! (`Running::flush`), so that the files are current before iOS suspends
//! the process. Nothing watches the libraries while the process is held:
//! when it comes back on the screen each server looks at its library again
//! (`Running::recheck`: the open notes against their files, and the list).
//! While it is on the screen a file presenter on each library hears other
//! programs' writes and hands them to its server (`Running::changed`), and
//! a change of the library's folder itself (all a change iCloud brings
//! from another device may say) has the library looked at again; the
//! presenters are taken away when the application leaves the screen. What
//! is plain Rust is `panda_server::shell`, tested on Linux; this is the
//! thin part.

#![deny(unsafe_code)]

// (a picked folder's reads and saves through the system's file
// coordination: DESIGN, "Coordinated reads and saves")
#[cfg(target_os = "ios")]
mod coordinate;
#[cfg(target_os = "ios")]
mod ios;

/// Elsewhere: nothing is coordinated.
#[cfg(not(target_os = "ios"))]
#[allow(dead_code)]
mod coordinate {
    pub struct FileCoordination;
    impl FileCoordination {
        pub fn present_as(&self, _: &super::ios::Watching) {}
    }
}

/// Elsewhere (only so that the crate builds on a desktop): no background
/// task, no system to give an address to, no file presenter, no picker.
#[cfg(not(target_os = "ios"))]
mod ios {
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};
    pub struct Task;
    pub fn begin_background_task() -> Option<Task> {
        None
    }
    pub fn end(_: Task) {}
    pub fn open_in_browser(_: &str) -> bool {
        false
    }
    pub type Heard = Box<dyn Fn(&'static str, Vec<PathBuf>) + Send + Sync>;
    pub struct Watching;
    pub fn present(_: &Path, _: Heard) -> Watching {
        Watching
    }
    impl Watching {
        pub fn set(&self, _: bool) {}
    }
    pub struct Scope;
    pub struct Granted {
        pub path: PathBuf,
        pub bookmark: Vec<u8>,
        pub scope: Scope,
    }
    pub fn resolve(_: &[u8]) -> Result<Granted, String> {
        Err("no bookmarks here".into())
    }
    pub type Picked = Box<dyn Fn(Option<Result<Granted, String>>)>;
    pub fn pick_folder(_: *mut c_void, _: Option<&Path>, _: Picked) -> Result<(), String> {
        Err("no picker here".into())
    }
    pub fn alert(_: *mut c_void, _: &str) {}
    pub fn on_my() -> &'static str {
        "On My iPhone"
    }
    #[cfg(feature = "bench")]
    pub fn memory() -> String {
        String::new()
    }
    #[cfg(feature = "bench")]
    pub fn granted_path(_: &Path) -> Result<Granted, String> {
        Err("no bookmarks here".into())
    }
}

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use panda_server::host::{Host, HostLibrary};
use panda_server::shell::{self, Last, Recent, Running, Target};
use tauri::webview::PageLoadEvent;
use tauri::{
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

/// The key of Panda's own folder in the switcher's list and in the recent
/// file's `last` (the Mac's Drafts key: the same file's format).
const OWN: &str = shell::DRAFTS_KEY;

/// A library's server, while Panda runs.
struct Served {
    running: Running,
    /// The file presenter on its folder.
    watching: ios::Watching,
    /// A picked folder's access, held while its server runs (Panda's own
    /// folder needs none).
    scope: Option<ios::Scope>,
    /// A look at the library is under way (the presenter's changes of the
    /// folder come in bursts: one look at a time, one more after it).
    looking: Arc<Mutex<LookState>>,
}

#[derive(Default)]
struct LookState {
    running: bool,
    again: bool,
}

/// The application's state.
struct Shell {
    data: PathBuf,
    ui: PathBuf,
    /// Panda's own folder (the container's `Documents`).
    own: PathBuf,
    /// "On My iPhone" or "On My iPad" (read on the main thread at launch).
    on_my: &'static str,
    /// Each library opened, by its key (Panda's own: [`OWN`]; a picked
    /// folder: its path), until Panda quits or it is forgotten.
    servers: Mutex<HashMap<String, Served>>,
    /// The key of the library the window shows.
    current: Mutex<String>,
    /// The folders picked, most recent first (`shell::Recent`: each with
    /// its bookmark).
    recent: Mutex<Vec<Recent>>,
    /// Every server's base address this run, for the window's gates (a
    /// stopped one's too: `shell::keeps`).
    bases: Arc<Mutex<Vec<String>>>,
    /// Off the screen since the last return: the next return checks the
    /// libraries.
    away: AtomicBool,
    /// Held while a library is opened (two switches to one library at
    /// once start one server).
    opening: Mutex<()>,
    log: Log,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the bench's build says it does: a line each, with the
/// milliseconds since the process began, in `bench.log` of the data folder
/// (`simctl launch --console` carries nothing over SSH, and the
/// file outlives a kill). The shipped build says nothing: the
/// address holds the secret, and no line of it is in the shipped binary.
#[derive(Clone)]
struct Log {
    #[cfg(feature = "bench")]
    began: Instant,
    #[cfg(feature = "bench")]
    file: PathBuf,
}

impl Log {
    #[cfg(feature = "bench")]
    fn say(&self, what: &str) {
        use std::io::Write;
        let line = format!(
            "panda-ios: {:>6} {what}\n",
            self.began.elapsed().as_millis()
        );
        eprint!("{line}");
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file)
        {
            let _ = f.write_all(line.as_bytes());
        }
    }

    #[cfg(not(feature = "bench"))]
    fn say(&self, _: &str) {}
}

/// Tauri's mobile entry point (Xcode's `main` calls it).
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(feature = "bench")]
    let began = Instant::now();
    tauri::Builder::default()
        .setup(move |app| {
            // (HOME is the application's container on iOS)
            let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?);
            let own = home.join("Documents");
            let data =
                panda_core::settings::default_data_dir().ok_or("no data folder is known here")?;
            std::fs::create_dir_all(&own)?;
            std::fs::create_dir_all(&data)?;
            let log = Log {
                #[cfg(feature = "bench")]
                began,
                #[cfg(feature = "bench")]
                file: data.join("bench.log"),
            };
            log.say(&format!("start, pid {}", std::process::id()));
            // (the bench's build may be given another folder as Panda's
            // own, to see the window of a server that did not start)
            #[cfg(feature = "bench")]
            let own = std::env::var_os("PANDA_LIBRARY").map_or(own, PathBuf::from);
            let recent = shell::recent(&data);
            let shell = Shell {
                ui: app.path().resource_dir()?.join("ui"),
                own,
                on_my: ios::on_my(),
                servers: Mutex::new(HashMap::new()),
                current: Mutex::new(String::new()),
                recent: Mutex::new(recent),
                bases: Arc::new(Mutex::new(Vec::new())),
                away: AtomicBool::new(false),
                opening: Mutex::new(()),
                log,
                data,
            };
            app.manage(shell);
            launch(app.handle());
            #[cfg(feature = "bench")]
            bench::tour(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // applicationWillResignActive (or the scene's): the application
            // is leaving the screen, and may be suspended soon after
            WindowEvent::Suspended => leave(window.app_handle()),
            // applicationWillEnterForeground (or the scene's), and the
            // scene's sceneDidBecomeActive (also after a moment away, as
            // for Control Centre, when there is no foreground to enter):
            // back on the screen
            WindowEvent::Resumed => back(window.app_handle(), "resumed"),
            WindowEvent::Focused(true) => back(window.app_handle(), "active"),
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("the application could not be built")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                // what is not on disk yet goes there before the process ends
                let shell = app.state::<Shell>();
                let served: Vec<Served> = lock(&shell.servers).drain().map(|(_, s)| s).collect();
                for s in served {
                    s.running.stop();
                }
                shell.log.say("stopped");
            }
        });
}

// ---- opening a library

/// A library's server, started, by its key; its key afterwards (a picked
/// folder that moved is keyed by where it is now) and its page's address.
/// A library that runs already is only looked up. `Err`: one sentence for
/// the person.
fn serve(app: &AppHandle, key: &str) -> Result<(String, String), String> {
    let shell = app.state::<Shell>();
    let _one = lock(&shell.opening);
    if let Some(s) = lock(&shell.servers).get(key) {
        return Ok((key.to_string(), s.running.address()));
    }
    if key == OWN {
        // (the bench's build may be asked for a note to open first)
        #[cfg(feature = "bench")]
        let path =
            std::env::var_os("PANDA_NOTE").map_or_else(|| shell.own.clone(), |n| shell.own.join(n));
        #[cfg(not(feature = "bench"))]
        let path = shell.own.clone();
        return start(app, OWN, &path, None);
    }
    let entry = lock(&shell.recent)
        .iter()
        .find(|r| r.path.to_str() == Some(key))
        .cloned();
    let Some(entry) = entry else {
        return Err("That library is no longer in the list.".into());
    };
    let name = name_of(&entry.path);
    let t = Instant::now();
    let granted = ios::resolve(&entry.bookmark).map_err(|why| {
        // (iOS's own words go to the bench's log, not to the person: the
        // Mac's finding, that they mislead)
        shell.log.say(&format!("{name}'s bookmark: {why}"));
        unreachable(&name)
    })?;
    shell.log.say(&format!(
        "bookmark resolved in {} ms{}",
        t.elapsed().as_millis(),
        if granted.path == entry.path {
            ""
        } else {
            " (the folder moved)"
        }
    ));
    opened(app, &entry.path, granted)
}

/// A folder granted (by the picker, or its bookmark resolved): kept in the
/// recent list, first, with its bookmark (a moved folder's entry taken out:
/// `old`), and served.
fn opened(app: &AppHandle, old: &Path, granted: ios::Granted) -> Result<(String, String), String> {
    let shell = app.state::<Shell>();
    let key = granted
        .path
        .to_str()
        .ok_or("Panda cannot open a folder whose name is not UTF-8.")?
        .to_string();
    {
        let mut recent = lock(&shell.recent);
        let list = shell::forget(&recent, old);
        *recent = shell::remember(
            &list,
            Recent {
                path: granted.path.clone(),
                bookmark: granted.bookmark.clone(),
            },
        );
    }
    write_recent(app);
    if let Some(s) = lock(&shell.servers).get(&key) {
        // (picked again while it runs: its access is held already, the new
        // one let go with `granted`)
        return Ok((key, s.running.address()));
    }
    let path = granted.path.clone();
    start(app, &key, &path, Some(granted.scope))
}

/// Starts the server of the library `key` at `path`, its presenter, and
/// keeps them.
fn start(
    app: &AppHandle,
    key: &str,
    path: &Path,
    scope: Option<ios::Scope>,
) -> Result<(String, String), String> {
    let shell = app.state::<Shell>();
    let t = Instant::now();
    let host: Arc<dyn Host> = Arc::new(IosHost {
        app: app.clone(),
        key: key.to_string(),
    });
    // a picked folder's reads and saves through the system's file
    // coordination (DESIGN, "Coordinated reads and saves"); Panda's own
    // folder plain
    let coordination = scope
        .as_ref()
        .and_then(|_| coordination_of(&shell.log, path));
    // (each library is restricted until the person trusts it, as any:
    // DESIGN, "Trusting a library")
    let running = shell::start_coordinated(
        path,
        shell.data.clone(),
        shell.ui.clone(),
        panda_core::user::default_path(),
        Some(host),
        coordination.as_ref().map(|(_, c)| c.clone()),
    )
    .map_err(|e| {
        shell.log.say(&format!("did not start: {e}"));
        format!("{} could not be opened: {}.", name_of(path), why_not(&e))
    })?;
    shell.log.say(&format!(
        "server listening in {} ms ({} libraries)",
        t.elapsed().as_millis(),
        lock(&shell.servers).len() + 1
    ));
    #[cfg(feature = "bench")]
    shell.log.say(&format!("address {}", running.address()));
    lock(&shell.bases).push(running.base().to_string());
    let address = running.address();
    let watching = ios::present(running.library(), heard(app, key));
    if let Some((c, _)) = &coordination {
        // its coordinators made with its presenter, which then hears
        // nothing of Panda's own operations
        c.present_as(&watching);
        shell.log.say("coordinated: a picked folder");
        #[cfg(all(target_os = "ios", feature = "bench"))]
        if std::env::var_os("PANDA_COORD_PROBE").is_some() {
            let (log, root, c) = (
                shell.log.clone(),
                running.library().to_path_buf(),
                c.clone(),
            );
            let temporary = coordination_temporary();
            std::thread::spawn(move || {
                coordinate::probe(&root, c, temporary, &|line| log.say(&line));
            });
        }
    }
    lock(&shell.servers).insert(
        key.to_string(),
        Served {
            running,
            watching,
            scope,
            looking: Arc::new(Mutex::new(LookState::default())),
        },
    );
    Ok((key.to_string(), address))
}

/// Where a coordinated library's temporary files are made: Panda's own
/// folder for saving in its container (`tmp/panda-saves`, as the Mac's for
/// a file opened alone), on the same disk as the folders picked.
fn coordination_temporary() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("tmp/panda-saves")
}

/// The file coordination of the picked folder `path`, and what the server
/// is given of it; the bench's build says each call's kind and time.
#[cfg(target_os = "ios")]
fn coordination_of(
    log: &Log,
    path: &Path,
) -> Option<(
    Arc<coordinate::FileCoordination>,
    panda_server::Coordination,
)> {
    #[cfg(feature = "bench")]
    let say: Option<coordinate::Say> = {
        let log = log.clone();
        Some(Box::new(move |line| log.say(&line)))
    };
    #[cfg(not(feature = "bench"))]
    let say = {
        let _ = log;
        None
    };
    let root = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let c = Arc::new(coordinate::FileCoordination::new(&root, say));
    let given = panda_server::Coordination {
        coordinator: c.clone(),
        temporary: coordination_temporary(),
    };
    Some((c, given))
}

/// Elsewhere: none.
#[cfg(not(target_os = "ios"))]
fn coordination_of(
    _: &Log,
    _: &Path,
) -> Option<(
    Arc<coordinate::FileCoordination>,
    panda_server::Coordination,
)> {
    None
}

/// The window shows the library of `key` (its server listening at
/// `address`); it is what the next launch opens.
fn show(app: &AppHandle, key: &str, address: &str) -> Result<(), String> {
    let shell = app.state::<Shell>();
    let url = Url::parse(address).map_err(|e| format!("Panda made a wrong address: {e}"))?;
    *lock(&shell.current) = key.to_string();
    write_recent(app);
    match app.get_webview_window("main") {
        Some(w) => w
            .navigate(url)
            .map_err(|e| format!("The window could not go there: {e}")),
        None => {
            window(app, url);
            Ok(())
        }
    }
}

/// The recent list and the library shown, written to the data folder.
fn write_recent(app: &AppHandle) {
    let shell = app.state::<Shell>();
    let current = lock(&shell.current).clone();
    let last = if current == OWN {
        Some(Last::Drafts)
    } else if current.is_empty() {
        None
    } else {
        Some(Last::Entry(PathBuf::from(current)))
    };
    let recent = lock(&shell.recent).clone();
    if let Err(e) = shell::write_recent(&shell.data, &recent, last.as_ref()) {
        eprintln!("panda: the recent list could not be written: {e}");
    }
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Why a server did not start, in a few words (the folder's whole path,
/// long on a phone, is left to the log).
fn why_not(e: &shell::StartError) -> String {
    match e {
        shell::StartError::Folder(e) => match e.kind() {
            std::io::ErrorKind::PermissionDenied => "Panda may not read it".into(),
            std::io::ErrorKind::NotFound => "it is not there any more".into(),
            _ => format!("{}", e.kind()),
        },
        shell::StartError::Server(_) => e.to_string(),
    }
}

fn unreachable(name: &str) -> String {
    format!(
        "{name} cannot be reached: it was moved away or removed, or Panda may no longer open it. \
         Pick it again to open it."
    )
}

/// At launch: the library shown last (by its bookmark), or Panda's own
/// folder, saying why when the last one cannot be reached; a window that
/// says why when not even Panda's own folder opens.
fn launch(app: &AppHandle) {
    let shell = app.state::<Shell>();
    let last = shell::last(&shell.data);
    let entry = last
        .as_ref()
        .and_then(|l| shell::last_entry(&lock(&shell.recent), l));
    let mut why = None;
    if let Some(entry) = entry
        && let Some(key) = entry.path.to_str()
    {
        match serve(app, key).and_then(|(k, a)| show(app, &k, &a)) {
            Ok(()) => return,
            Err(e) => why = Some(e),
        }
    }
    let shown = serve(app, OWN).and_then(|(k, a)| show(app, &k, &a));
    match shown {
        Ok(()) => {
            if let Some(why) = why {
                tell(app, format!("{why} Panda’s own folder is open instead."));
            }
        }
        Err(e) => {
            let why = format!(
                "Panda could not open its folder ({}): {e}",
                shell.own.display()
            );
            eprintln!("panda: {why}");
            failed(app, &why);
        }
    }
}

/// One sentence in an alert over the window (what has no row of the page's
/// list to be said in: the launch, a folder picked that cannot be opened).
fn tell(app: &AppHandle, what: String) {
    app.state::<Shell>().log.say(&format!("told: {what}"));
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.with_webview(move |wv| ios::alert(wv.view_controller(), &what));
    }
}

// ---- the window

/// The window on the page at `url`.
fn window(app: &AppHandle, url: Url) {
    let shell = app.state::<Shell>();
    let (nav, new) = (app.clone(), app.clone());
    let (bases_load, bases_title) = (shell.bases.clone(), shell.bases.clone());
    let (log_load, log_down) = (shell.log.clone(), shell.log.clone());
    let built = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
        // WebKit's data not kept: no cache of the page's addresses (the
        // secret) or of the library's files in the container
        .incognito(true)
        .disable_drag_drop_handler()
        .on_navigation(move |url| route(&nav, url, false))
        .on_new_window(move |url, _| {
            route(&new, &url, true);
            tauri::webview::NewWindowResponse::Deny
        })
        .on_page_load(move |w, p| {
            if matches!(p.event(), PageLoadEvent::Finished) {
                log_load.say("page loaded");
            }
            guard(w, bases_load.clone());
        })
        .on_document_title_changed(move |w, _| guard(w, bases_title.clone()))
        // (the event record's "Save as a file": no save panel on the phone
        // yet, so no download)
        .on_download(move |_, _| {
            log_down.say("a download refused");
            false
        })
        .build();
    if let Err(e) = built {
        eprintln!("panda: the window could not be opened: {e}");
    }
}

/// A window with only a sentence in it: why the server did not start (a
/// `data:` page of plain text, every character but letters, digits and a
/// few signs percent-encoded).
fn failed(app: &AppHandle, why: &str) {
    let mut page = String::from("data:text/plain;charset=utf-8,");
    for b in why.bytes() {
        if b.is_ascii_alphanumeric() || b".,:()-".contains(&b) {
            page.push(b as char);
        } else {
            page.push_str(&format!("%{b:02X}"));
        }
    }
    let Ok(url) = Url::parse(&page) else {
        return;
    };
    let log = app.state::<Shell>().log.clone();
    let built = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
        .incognito(true)
        .on_page_load(move |_, p| log.say(&format!("failure page: {:?}", p.event())))
        .build();
    match built {
        Ok(_) => app.state::<Shell>().log.say("failure window built"),
        Err(e) => {
            eprintln!("panda: the window could not be opened: {e}");
            app.state::<Shell>().log.say(&format!("no window: {e}"));
        }
    }
}

/// What the window does with an address the page asks for (`new_window`:
/// in a window of its own): whether it is shown there (`shell::target`).
/// Any server's page of this run may be shown (a switch loads another
/// library's); one window on the phone: a file of a library on its own
/// (`/library/PATH`, a new tab on a desktop) is not opened yet; a web
/// address goes to the system (Safari).
fn route(app: &AppHandle, url: &Url, new_window: bool) -> bool {
    let shell = app.state::<Shell>();
    let bases = lock(&shell.bases).clone();
    let current = lock(&shell.current).clone();
    let here = lock(&shell.servers)
        .get(&current)
        .map(|s| s.running.base().to_string())
        .unwrap_or_default();
    let target = if bases
        .iter()
        .any(|b| shell::target(b, url.as_str(), new_window) == Target::Here)
    {
        Target::Here
    } else {
        shell::target(&here, url.as_str(), new_window)
    };
    match target {
        Target::Here => true,
        Target::LibraryWindow => {
            shell
                .log
                .say("a file of the library on its own: not opened on the phone");
            false
        }
        Target::Browser => {
            let address = url.to_string();
            let _ = app.run_on_main_thread(move || {
                if !ios::open_in_browser(&address) {
                    eprintln!("panda: the system did not take a web address");
                }
            });
            false
        }
        Target::Refused => false,
    }
}

/// The second gate (DESIGN, "The macOS application"): Tauri lets through,
/// without asking the navigation handler, an address its `url` crate
/// cannot parse, which WebKit may load. So at each load and each change
/// of the page's title the address the window has committed to is read
/// again, and a window that `shell::keeps` would not keep is sent back to
/// the current library's page (the phone's one window is not closed).
/// (From a thread of its own: reading a window's address inside the web
/// view's callback is not safe.)
fn guard(window: WebviewWindow, bases: Arc<Mutex<Vec<String>>>) {
    std::thread::spawn(move || {
        let committed = window.url().ok();
        let bases = lock(&bases).clone();
        if !shell::keeps(&bases, committed.as_ref().map(Url::as_str), false) {
            eprintln!("panda: the window was at an address it may not show: back to its page");
            let app = window.app_handle();
            let shell = app.state::<Shell>();
            let current = lock(&shell.current).clone();
            let page = lock(&shell.servers)
                .get(&current)
                .map(|s| s.running.address());
            if let Some(page) = page.and_then(|p| Url::parse(&p).ok()) {
                let _ = window.navigate(page);
            }
        }
    });
}

// ---- what the presenters hear

/// What a library's file presenter hears goes to its server
/// (`Running::changed`), from the presenter's own queue; a change of the
/// library's folder itself has the library looked at again.
fn heard(app: &AppHandle, key: &str) -> ios::Heard {
    let app = app.clone();
    let key = key.to_string();
    Box::new(move |what, paths| {
        let shell = app.state::<Shell>();
        shell.log.say(&format!("presenter: {what} {paths:?}"));
        if what == "folder" {
            look_again(&app, &key, "the folder changed");
            return;
        }
        if let Some(s) = lock(&shell.servers).get(&key) {
            s.running.changed(&paths);
        }
    })
}

/// The library of `key` looked at again (`Running::recheck`), on a thread
/// of its own; one look at a time, and one more after it when asked again
/// meanwhile (a sync's changes come in bursts).
fn look_again(app: &AppHandle, key: &str, why: &'static str) {
    let shell = app.state::<Shell>();
    let Some(looking) = lock(&shell.servers).get(key).map(|s| s.looking.clone()) else {
        return;
    };
    {
        let mut l = lock(&looking);
        if l.running {
            l.again = true;
            return;
        }
        l.running = true;
    }
    let app = app.clone();
    let key = key.to_string();
    std::thread::spawn(move || {
        loop {
            let shell = app.state::<Shell>();
            let t = Instant::now();
            let r = lock(&shell.servers)
                .get(&key)
                .and_then(|s| s.running.recheck());
            if let Some(r) = r {
                shell.log.say(&format!(
                    "{why}: rechecked in {} ms ({} open, {} changed; {} files listed, {} came, {} went)",
                    t.elapsed().as_millis(),
                    r.open,
                    r.changed,
                    r.files,
                    r.came,
                    r.went
                ));
            }
            let mut l = lock(&looking);
            if l.again {
                l.again = false;
            } else {
                l.running = false;
                break;
            }
        }
    });
}

// ---- off the screen and back

/// The application leaves the screen: every presenter taken away (iOS may
/// terminate an application that enters the background with one: Apple's
/// documentation), a
/// background task asked for, what is not on disk yet written in every
/// library (`Running::flush`, off the main thread), the task ended. So the
/// files are current, for the Files app and for a backup, before iOS
/// suspends the process; a kill while suspended loses nothing
/// acknowledged either way (the journal).
fn leave(app: &AppHandle) {
    let shell = app.state::<Shell>();
    shell.away.store(true, Ordering::SeqCst);
    for s in lock(&shell.servers).values() {
        s.watching.set(false);
    }
    let task = ios::begin_background_task();
    let asked = task.is_some();
    let app = app.clone();
    std::thread::spawn(move || {
        let shell = app.state::<Shell>();
        let t = Instant::now();
        let n = {
            let servers = lock(&shell.servers);
            for s in servers.values() {
                s.running.flush();
            }
            servers.len()
        };
        shell.log.say(&format!(
            "suspended: flushed in {} ms (a background task: {}), {n} libraries",
            t.elapsed().as_millis(),
            if asked { "yes" } else { "no" }
        ));
        if let Some(task) = task {
            let _ = app.run_on_main_thread(move || ios::end(task));
        }
    });
}

/// How long a server is given to answer at its own address on the
/// application's return (`back`): a loopback request is answered in about
/// a millisecond; this only bounds a server that does not answer at all.
const ANSWERS_WITHIN: std::time::Duration = std::time::Duration::from_millis(500);

/// The application is back on the screen after leaving it (`why`: the
/// event that said so; the first of them since it left does this): the
/// presenters registered again; then each server's listener made again if
/// iOS took it while the process was held, and each library looked at
/// again (`Running::recheck`, off the main thread), since nothing watched
/// it meanwhile: an open note another program changed shows the change,
/// merged by the usual rules, and the list what came and went.
fn back(app: &AppHandle, why: &str) {
    let shell = app.state::<Shell>();
    if !shell.away.swap(false, Ordering::SeqCst) {
        return;
    }
    let keys: Vec<String> = {
        let servers = lock(&shell.servers);
        for s in servers.values() {
            s.watching.set(true);
        }
        servers.keys().cloned().collect()
    };
    shell.log.say(why);
    let app = app.clone();
    std::thread::spawn(move || {
        let shell = app.state::<Shell>();
        for key in &keys {
            let servers = lock(&shell.servers);
            // (iOS may take a held application's listening socket away,
            // which the simulator never does: `Running::answers`. The page
            // asks for its server again every few seconds, and finds it.)
            if let Some(s) = servers.get(key)
                && !s.running.answers(ANSWERS_WITHIN)
            {
                match s.running.listen_again() {
                    Ok(()) => shell
                        .log
                        .say("back: a server did not answer: listening again"),
                    Err(e) => shell.log.say(&format!(
                        "back: a server does not answer, and no listener could be made: {e}"
                    )),
                }
            }
        }
        for key in &keys {
            look_again(&app, key, "back");
        }
    });
}

// ---- the library switcher's host

/// The switcher's host of one server (DESIGN, "The library switcher",
/// "Several libraries"): it knows its own library (`key`), the current
/// one of the list its page gets. The calls come on a blocking thread of
/// that server's runtime.
struct IosHost {
    app: AppHandle,
    key: String,
}

impl Host for IosHost {
    fn libraries(&self) -> Vec<HostLibrary> {
        let shell = self.app.state::<Shell>();
        let recent = lock(&shell.recent).clone();
        shell::ios_switcher_list(&self.key, &recent, shell.on_my)
    }

    /// The other library's server started if it is not running, then the
    /// window loads its page: it moves only once that server listens. A
    /// library that cannot be reached: the sentence, the window where it
    /// was, nothing of the library left touched.
    fn switch(&self, key: &str) -> Result<(), String> {
        let shell = self.app.state::<Shell>();
        let t = Instant::now();
        let running = lock(&shell.servers).contains_key(key);
        let (key, address) = serve(&self.app, key)?;
        let served = t.elapsed().as_millis();
        show(&self.app, &key, &address)?;
        shell.log.say(&format!(
            "switch: {} in {served} ms, the window told in {} ms",
            if running {
                "its server was running"
            } else {
                "its server started"
            },
            t.elapsed().as_millis()
        ));
        Ok(())
    }

    /// The system's folder picker over the window, opened where the
    /// library of `key` was (Pick it again…). The folder picked is opened
    /// and shown; what goes wrong then is said in an alert.
    fn open_folder(&self, key: Option<&str>) -> Result<(), String> {
        let at = key
            .filter(|k| *k != OWN)
            .and_then(|k| Path::new(k).ancestors().skip(1).find(|a| a.is_dir()))
            .map(Path::to_path_buf);
        let window = self
            .app
            .get_webview_window("main")
            .ok_or("There is no window to show the folder picker in.")?;
        let app = self.app.clone();
        window
            .with_webview(move |wv| {
                let to = app.clone();
                let picked: ios::Picked = Box::new(move |r| picked(&to, r));
                if let Err(e) = ios::pick_folder(wv.view_controller(), at.as_deref(), picked) {
                    tell(&app, format!("The folder picker could not be shown: {e}."));
                }
            })
            .map_err(|e| format!("The folder picker could not be shown: {e}."))
    }

    /// Off the list, its bookmark let go; its server, kept since it was
    /// opened, stopped (its typing confirmed: a switch waits for it), its
    /// access let go. Its history stays in the data folder.
    fn forget(&self, key: &str) -> Result<(), String> {
        let shell = self.app.state::<Shell>();
        if key == OWN || *lock(&shell.current) == key {
            return Err(
                "The library you are in, and Panda’s own folder, are not forgotten.".into(),
            );
        }
        let path = PathBuf::from(key);
        {
            let mut recent = lock(&shell.recent);
            if !recent.iter().any(|r| r.path == path) {
                return Err("It is no longer in the list.".into());
            }
            *recent = shell::forget(&recent, &path);
        }
        write_recent(&self.app);
        let served = lock(&shell.servers).remove(key);
        if let Some(s) = served {
            s.watching.set(false);
            s.running.stop();
            drop(s.scope);
        }
        shell.log.say("forgotten");
        Ok(())
    }
}

/// What the picker gave, on the main thread: a folder is opened and shown
/// on a thread of its own (Panda's own folder picked is Panda's own
/// library; a folder inside it, or around it, is refused: one library
/// would be inside another).
fn picked(app: &AppHandle, r: Option<Result<ios::Granted, String>>) {
    let granted = match r {
        None => return,
        Some(Err(why)) => {
            tell(app, format!("Panda could not open that folder: {why}."));
            return;
        }
        Some(Ok(g)) => g,
    };
    let app = app.clone();
    std::thread::spawn(move || {
        let shell = app.state::<Shell>();
        let t = Instant::now();
        let own = shell
            .own
            .canonicalize()
            .unwrap_or_else(|_| shell.own.clone());
        let here = granted
            .path
            .canonicalize()
            .unwrap_or_else(|_| granted.path.clone());
        let done = if here == own {
            drop(granted);
            serve(&app, OWN).and_then(|(k, a)| show(&app, &k, &a))
        } else if here.starts_with(&own) {
            Err("That folder is inside Panda’s own folder, which is a library already.".into())
        } else if own.starts_with(&here) {
            Err("That folder holds Panda’s own folder: pick a folder inside it.".into())
        } else {
            let old = granted.path.clone();
            let _one = lock(&shell.opening);
            let done = opened(&app, &old, granted);
            drop(_one);
            done.and_then(|(k, a)| show(&app, &k, &a))
        };
        match done {
            Ok(()) => shell
                .log
                .say(&format!("picked: shown in {} ms", t.elapsed().as_millis())),
            Err(why) => tell(&app, why),
        }
    });
}

/// The bench's build only (`--features bench`): folders given by `PANDA_OPEN` (separated by
/// `:`) opened as if picked, through a bookmark of their path (the
/// simulator does not confine an application; on a phone only folders of
/// the application's own), and with `PANDA_TOUR` set, a tour of them all
/// after the launch: a switch to each in turn, then back to the first,
/// `PANDA_TOUR` seconds apart, the process's footprint said after each.
/// The memory table of DESIGN, "Several libraries", is measured so.
#[cfg(feature = "bench")]
mod bench {
    use super::*;

    /// 200 made-up notes in folders of 50 at `folder`.
    fn made_up(folder: &Path) {
        for i in 0..200 {
            let d = folder.join(format!("f{}", i / 50));
            let _ = std::fs::create_dir_all(&d);
            let _ = std::fs::write(
                d.join(format!("note-{i:03}.md")),
                format!("# Note {i}\n\n{}\n", "Made up. ".repeat(40)),
            );
        }
    }

    pub fn tour(app: &AppHandle) {
        let shell = app.state::<Shell>();
        let Some(list) = std::env::var_os("PANDA_OPEN") else {
            return;
        };
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        for p in std::env::split_paths(&list) {
            // (on a phone, folders of the container: given under HOME, and
            // made with 200 made-up notes when they are not there)
            let p = if p.is_relative() { home.join(p) } else { p };
            if !p.exists() {
                made_up(&p);
            }
            match ios::granted_path(&p) {
                Ok(g) => {
                    let old = g.path.clone();
                    let _one = lock(&shell.opening);
                    // (kept, not started: a switch starts it)
                    let entry = Recent {
                        path: g.path.clone(),
                        bookmark: g.bookmark.clone(),
                    };
                    let mut recent = lock(&shell.recent);
                    let list = shell::forget(&recent, &old);
                    *recent = shell::remember(&list, entry);
                    drop(recent);
                    drop(g);
                    write_recent(app);
                }
                Err(e) => shell.log.say(&format!("PANDA_OPEN {}: {e}", p.display())),
            }
        }
        shell
            .log
            .say(&format!("memory, launched: {}", ios::memory()));
        let Some(wait) = std::env::var("PANDA_TOUR")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
        else {
            return;
        };
        let app = app.clone();
        std::thread::spawn(move || {
            let shell = app.state::<Shell>();
            let pause = std::time::Duration::from_secs(wait);
            std::thread::sleep(pause);
            shell
                .log
                .say(&format!("memory, 1 library: {}", ios::memory()));
            let first = lock(&shell.current).clone();
            let keys: Vec<String> = lock(&shell.recent)
                .iter()
                .rev()
                .filter_map(|r| r.path.to_str().map(String::from))
                .collect();
            let host = IosHost {
                app: app.clone(),
                key: first.clone(),
            };
            for key in keys.iter().chain(std::iter::once(&first)) {
                let t = Instant::now();
                shell.log.say("tour: switch asked");
                let r = host.switch(key);
                shell.log.say(&format!(
                    "tour: switch answered in {} ms: {r:?}",
                    t.elapsed().as_millis()
                ));
                std::thread::sleep(pause);
                shell.log.say(&format!(
                    "memory, {} libraries: {}",
                    lock(&shell.servers).len(),
                    ios::memory()
                ));
            }
            shell.log.say("tour: done");
        });
    }
}
