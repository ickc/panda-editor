//! Panda for iPhone and iPad (DESIGN, "The iOS application"), and for
//! Android (DESIGN, "The Android application"): the macOS application's
//! shape again. What follows is said of iOS; Android has Panda's own
//! folder only, so no switcher, picker, bookmark, coordination, presenter
//! or file opened alone, and what it has of its own is `android`.
//! `panda-server` runs inside the application's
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
//!
//! **A file opened alone** (DESIGN, "A file opened alone", on iOS):
//! a file the Files app opens in Panda in place ("Open in…", Share)
//! is a library of that one file, as on the Mac (`shell::start_lone`):
//! its access and its bookmark taken from what UIKit gives
//! (`ios::catch_opened`), its reads and saves coordinated, a conflict's
//! copy in Panda's own folder, kept in the recent list as a picked folder
//! is. A file inside a library that runs (or inside Panda's own folder)
//! opens as a note of that library.

#![deny(unsafe_code)]

#[cfg(target_os = "android")]
mod android;
// Panda's key in the Keychain, as the Mac's application has it
#[cfg(not(target_os = "android"))]
#[path = "../../panda-app/src/keychain.rs"]
mod keychain;
#[cfg(not(target_os = "android"))]
mod remote;
// (a picked folder's reads and saves through the system's file
// coordination: DESIGN, "Coordinated reads and saves")
#[cfg(target_os = "ios")]
mod coordinate;
#[cfg(target_os = "ios")]
mod ios;
// (the bench's probes of a library's first opening and of a listing's
// scale)
#[cfg(all(target_os = "ios", feature = "bench"))]
mod first;

/// Elsewhere: nothing is coordinated.
#[cfg(not(target_os = "ios"))]
#[allow(dead_code)]
mod coordinate {
    pub struct FileCoordination;
    impl FileCoordination {
        pub fn present_as(&self, _: &super::ios::Watching) {}
    }
}

/// Elsewhere (Android, and a desktop, only so that the crate builds there):
/// no background task, no file presenter, no picker.
#[cfg(not(target_os = "ios"))]
mod ios {
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};
    pub struct Task;
    pub fn begin_background_task() -> Option<Task> {
        None
    }
    pub fn end(_: Task) {}
    #[cfg(not(target_os = "android"))]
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
    pub fn catch_opened() -> Result<(), String> {
        Err("no system here".into())
    }
    pub fn take_opened() -> Vec<(PathBuf, Result<Granted, String>)> {
        Vec::new()
    }
    pub fn grant_path(_: &Path) -> Result<Granted, String> {
        Err("no bookmarks here".into())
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

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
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

/// A library's server, while Panda runs. (Its fields are dropped in this
/// order: the server stopped, what was typed written, before the folder's
/// access is let go.)
struct Served {
    running: Running,
    /// The file presenter on its folder (none: another computer's).
    watching: Option<ios::Watching>,
    /// A picked folder's access, held while its server runs (Panda's own
    /// folder needs none).
    scope: Option<ios::Scope>,
    /// One look at the library at a time, one more after it (the
    /// presenter's changes of the folder come in bursts).
    looks: shell::Looks,
}

impl shell::Serving for Served {
    fn running(&self) -> &Running {
        &self.running
    }
}

/// The application's state.
struct Shell {
    data: PathBuf,
    ui: PathBuf,
    /// Panda's own folder (the container's `Documents`).
    own: PathBuf,
    /// "On My iPhone" or "On My iPad" (read on the main thread at launch).
    on_my: &'static str,
    /// The person's `settings.json`.
    settings: Option<PathBuf>,
    /// Each library opened, by its key (Panda's own: [`OWN`]; a picked
    /// folder: its path), until Panda quits or it is forgotten. Its lock is
    /// held only to look one up, add or take one away, never across a
    /// re-scan, a flush or anything that touches the disk (the order of
    /// locks: `shell::Servers`); the others here are held as briefly, and
    /// `opening` alone is held across a server's start, never taken by a
    /// re-scan, a flush or the main thread's leaving.
    servers: shell::Servers<Served>,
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
    /// The near end of a library of another computer that is not open yet
    /// (`remote`); never held while a server is stopped.
    #[cfg(not(target_os = "android"))]
    connecting: Mutex<Option<remote::Connecting>>,
    #[cfg(not(target_os = "android"))]
    ssh: panda_server::remote::OwnSsh,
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

/// Where the application keeps what.
struct Places {
    own: PathBuf,
    data: PathBuf,
    /// The interface's files.
    ui: PathBuf,
    settings: Option<PathBuf>,
}

/// On iOS, in the application's container (HOME).
#[cfg(not(target_os = "android"))]
fn places(app: &AppHandle) -> Result<Places, Box<dyn std::error::Error>> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("HOME is not set")?);
    Ok(Places {
        own: home.join("Documents"),
        data: panda_core::settings::default_data_dir().ok_or("no data folder is known here")?,
        ui: app.path().resource_dir()?.join("ui"),
        settings: panda_core::user::default_path(),
    })
}

#[cfg(target_os = "android")]
fn places(app: &AppHandle) -> Result<Places, Box<dyn std::error::Error>> {
    android::places(app)
}

/// A web address, given to the system's browser. On the main thread.
#[cfg(not(target_os = "android"))]
fn browse(_: &AppHandle, address: String) {
    if !ios::open_in_browser(&address) {
        eprintln!("panda: the system did not take a web address");
    }
}

#[cfg(target_os = "android")]
fn browse(app: &AppHandle, address: String) {
    android::open_in_browser(app, address);
}

/// Tauri's mobile entry point (Xcode's `main` calls it).
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(feature = "bench")]
    let began = Instant::now();
    tauri::Builder::default()
        .setup(move |app| {
            let Places {
                own,
                data,
                ui,
                settings,
            } = places(app.handle())?;
            std::fs::create_dir_all(&own)?;
            std::fs::create_dir_all(&data)?;
            let log = Log {
                #[cfg(feature = "bench")]
                began,
                #[cfg(feature = "bench")]
                file: data.join("bench.log"),
            };
            log.say(&format!("start, pid {}", std::process::id()));
            // a file "Open in…" gives: its access and bookmark taken from
            // UIKit's own URL, before the first one comes (after this
            // launch, when it launched Panda)
            if let Err(e) = ios::catch_opened() {
                log.say(&format!("opened files: {e}"));
            }
            // (the bench's build may be given another folder as Panda's
            // own, to see the window of a server that did not start)
            #[cfg(feature = "bench")]
            let own = std::env::var_os("PANDA_LIBRARY").map_or(own, PathBuf::from);
            let recent = shell::recent(&data);
            let shell = Shell {
                ui,
                own,
                settings,
                on_my: ios::on_my(),
                servers: shell::Servers::default(),
                current: Mutex::new(String::new()),
                recent: Mutex::new(recent),
                bases: Arc::new(Mutex::new(Vec::new())),
                away: AtomicBool::new(false),
                opening: Mutex::new(()),
                #[cfg(not(target_os = "android"))]
                connecting: Mutex::new(None),
                #[cfg(not(target_os = "android"))]
                ssh: remote::own_ssh(&data),
                log,
                data,
            };
            app.manage(shell);
            launch(app.handle());
            #[cfg(feature = "bench")]
            bench::tour(app.handle());
            #[cfg(feature = "bench")]
            bench::opened(app.handle());
            #[cfg(all(target_os = "ios", feature = "bench"))]
            {
                first::at_launch(app.handle());
                first::scale(app.handle());
            }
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
        .run(|app, event| match event {
            // a file the Files app opens in Panda in place ("Open in…",
            // Share): its access was taken as UIKit gave it (`catch_opened`)
            #[cfg(target_os = "ios")]
            RunEvent::Opened { urls } => {
                let paths: Vec<PathBuf> =
                    urls.iter().filter_map(|u| u.to_file_path().ok()).collect();
                open_files(app, paths);
            }
            RunEvent::Exit => {
                // what is not on disk yet goes there before the process ends
                let shell = app.state::<Shell>();
                for s in shell.servers.drain() {
                    shell::Servers::stop(s, |s| s.running.stop());
                }
                shell.log.say("stopped");
                #[cfg(target_os = "android")]
                end_now();
            }
            _ => {}
        });
}

/// Ends the process without C's `exit` (tao's, after [`RunEvent::Exit`]):
/// that destroys what Android's drawing threads still use, and they abort.
/// All is on disk by then.
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
fn end_now() -> ! {
    // SAFETY: `_exit` takes any status, and touches no memory of ours
    unsafe { libc::_exit(0) }
}

// ---- opening a library

/// A library's server, started, by its key; its key afterwards (a picked
/// folder that moved is keyed by where it is now) and its page's address.
/// A library that runs already is only looked up. `Err`: one sentence for
/// the person.
fn serve(app: &AppHandle, key: &str) -> Result<(String, String), String> {
    let shell = app.state::<Shell>();
    let _one = lock(&shell.opening);
    if let Some(address) = shell.servers.read(key, |s| s.running.address()) {
        return Ok((key.to_string(), address));
    }
    if key == OWN {
        // (the bench's build may be asked for a note to open first)
        #[cfg(feature = "bench")]
        let path =
            bench::note(&shell.data).map_or_else(|| shell.own.clone(), |n| shell.own.join(n));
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
        shell.log.say(&format!("{name}’s bookmark: {why}"));
        unreachable(&name, shell::opens_alone(&name))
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
fn opened(
    app: &AppHandle,
    old: &Path,
    mut granted: ios::Granted,
) -> Result<(String, String), String> {
    let shell = app.state::<Shell>();
    // (a file opened alone is keyed by its canonical path, as its server
    // names it: opened again by "Open in…", by whatever spelling iOS gives,
    // it finds the server that runs)
    if granted.path.is_file()
        && let Ok(real) = granted.path.canonicalize()
    {
        granted.path = real;
    }
    let key = granted
        .path
        .to_str()
        .ok_or("Panda cannot open a folder or a file whose name is not UTF-8.")?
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
    if let Some(address) = shell.servers.read(&key, |s| s.running.address()) {
        // (picked again while it runs: its access is held already, the new
        // one let go with `granted`)
        return Ok((key, address));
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
    // (Android has one library: with no host the page shows no switcher)
    let host = (!cfg!(target_os = "android")).then(|| {
        Arc::new(IosHost {
            app: app.clone(),
            key: key.to_string().into(),
        }) as Arc<dyn Host>
    });
    // a picked folder's reads and saves through the system's file
    // coordination (DESIGN, "Coordinated reads and saves"); Panda's own
    // folder plain
    let coordination = scope
        .as_ref()
        .and_then(|_| coordination_of(&shell.log, path));
    // a file opened alone ("Open in…"): a library of that one file, as on
    // the Mac (DESIGN, "A file opened alone"), its saves' temporaries in
    // Panda's own folder for saving, a conflict's copy in Panda's own
    // folder ("Panda" in Files); never Panda's own folder's key (the
    // bench's `PANDA_NOTE` names a note of it)
    let alone = key != OWN && path.is_file();
    // (each library is restricted until the person trusts it, as any; a
    // file alone cannot be trusted by itself: DESIGN, "Trusting a library")
    let started = if alone {
        shell::start_lone_coordinated(
            path,
            shell.data.clone(),
            shell.ui.clone(),
            shell.settings.clone(),
            panda_server::Lone {
                temporary: coordination_temporary(),
                copies: shell.own.clone(),
                copies_name: Some("Panda".into()),
            },
            host,
            coordination.as_ref().map(|(_, c)| c.clone()),
        )
    } else {
        shell::start_coordinated(
            path,
            shell.data.clone(),
            shell.ui.clone(),
            shell.settings.clone(),
            host,
            coordination.as_ref().map(|(_, c)| c.clone()),
        )
    };
    let running = started.map_err(|e| {
        shell.log.say(&format!("did not start: {e}"));
        format!("{} could not be opened: {}.", name_of(path), why_not(&e))
    })?;
    shell.log.say(&format!(
        "server listening in {} ms ({} libraries)",
        t.elapsed().as_millis(),
        shell.servers.len() + 1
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
        shell.log.say(if alone {
            "coordinated: a file alone"
        } else {
            "coordinated: a picked folder"
        });
        #[cfg(all(target_os = "ios", feature = "bench"))]
        if !alone && std::env::var_os("PANDA_COORD_PROBE").is_some() {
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
        #[cfg(all(target_os = "ios", feature = "bench"))]
        if !alone && std::env::var_os("PANDA_LIST_PROBE").is_some() {
            let (log, root, c) = (
                shell.log.clone(),
                running.library().to_path_buf(),
                c.clone(),
            );
            std::thread::spawn(move || {
                // (after the page's first list, not beside it)
                std::thread::sleep(std::time::Duration::from_secs(15));
                coordinate::list_probe(&root, c, &|line| log.say(&line));
            });
        }
        #[cfg(feature = "bench")]
        if !alone {
            bench::rescans(app, key);
        }
    }
    shell.servers.insert(
        key.to_string(),
        Served {
            running,
            watching: Some(watching),
            scope,
            looks: shell::Looks::default(),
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
    go(app, url)
}

/// The window at `url`, made when there is none yet.
fn go(app: &AppHandle, url: Url) -> Result<(), String> {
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

fn unreachable(name: &str, file: bool) -> String {
    if file {
        // (a file is given again by the Files app, not by the folder
        // picker)
        return format!(
            "{name} cannot be reached: it was moved away or removed, or Panda may no longer open \
             it. Open it again from the Files app (Open in… Panda)."
        );
    }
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
    // (another computer's: connected to again, its page saying so, with a way
    // back to Panda's own folder)
    #[cfg(not(target_os = "android"))]
    if let Some(Last::Entry(path)) = &last
        && let Some(key) = path.to_str()
        && remote::kept(&shell).iter().any(|k| k == key)
    {
        match remote::start(app, Some(key.to_string())) {
            Ok(()) => return,
            Err(e) => why = Some(e),
        }
    }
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

/// The window's view controller, which UIKit presents over.
#[cfg(target_os = "ios")]
fn controller(webview: &tauri::webview::PlatformWebview) -> *mut std::ffi::c_void {
    webview.view_controller()
}

/// Elsewhere there is none, and the stubs of `ios` take none.
#[cfg(not(target_os = "ios"))]
fn controller(_: &tauri::webview::PlatformWebview) -> *mut std::ffi::c_void {
    std::ptr::null_mut()
}

/// One sentence in an alert over the window (what has no row of the page's
/// list to be said in: the launch, a folder picked that cannot be opened).
fn tell(app: &AppHandle, what: String) {
    app.state::<Shell>().log.say(&format!("told: {what}"));
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.with_webview(move |wv| ios::alert(controller(&wv), &what));
    }
}

// ---- the window

/// The window on the page at `url`.
fn window(app: &AppHandle, url: Url) {
    let shell = app.state::<Shell>();
    let (nav, new) = (app.clone(), app.clone());
    let (bases_load, bases_title) = (shell.bases.clone(), shell.bases.clone());
    let (log_load, log_down) = (shell.log.clone(), shell.log.clone());
    let log_title = shell.log.clone();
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
        .on_document_title_changed(move |w, title| {
            // (the page names a note here once its scripts have opened it)
            log_title.say(&format!("title: {title}"));
            guard(w, bases_title.clone())
        })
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
    let here = shell
        .servers
        .read(&current, |s| s.running.base().to_string())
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
            let (to, address) = (app.clone(), url.to_string());
            let _ = app.run_on_main_thread(move || browse(&to, address));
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
            let page = shell.servers.read(&current, |s| s.running.address());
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
        if let Some(s) = shell.servers.get(&key) {
            s.running.changed(&paths);
        }
    })
}

/// The library of `key` looked at again (`Running::recheck`), on a thread
/// of its own; one look at a time, and one more after it when asked again
/// meanwhile (`shell::Looks`: a sync's changes come in bursts). The list of
/// libraries is not locked while it looks.
fn look_again(app: &AppHandle, key: &str, why: &'static str) {
    let shell = app.state::<Shell>();
    let Some(served) = shell.servers.get(key) else {
        return;
    };
    if !served.looks.ask() {
        return;
    }
    let log = shell.log.clone();
    let name = name_of(Path::new(key));
    std::thread::spawn(move || {
        loop {
            let t = Instant::now();
            if let Some(r) = served.running.recheck() {
                log.say(&format!(
                    "{why}: rechecked in {} ms ({} open, {} changed; {} files listed, {} came, {} went, {} marks changed; {name})",
                    t.elapsed().as_millis(),
                    r.open,
                    r.changed,
                    r.files,
                    r.came,
                    r.went,
                    r.marked
                ));
            }
            if !served.looks.ended() {
                break;
            }
        }
        // (a library forgotten meanwhile: its server stops here, with
        // this last use of it)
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
    let t = Instant::now();
    // (the list's lock only to copy it: a re-scan under way never holds
    // it, so the main thread waits on none; the copies go to the
    // flush's thread, so that a library forgotten meanwhile is never
    // stopped here)
    let served = shell.servers.all();
    for (_, s) in &served {
        if let Some(w) = &s.watching {
            w.set(false);
        }
    }
    #[cfg(all(target_os = "ios", feature = "bench"))]
    first::screen(false);
    let task = ios::begin_background_task();
    shell.log.say(&format!(
        "leaving: the main thread's part done in {} ms",
        t.elapsed().as_millis()
    ));
    let asked = task.is_some();
    let app = app.clone();
    std::thread::spawn(move || {
        let shell = app.state::<Shell>();
        let t = Instant::now();
        let n = served.len();
        for (_, s) in &served {
            s.running.flush();
        }
        drop(served);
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
    let served = shell.servers.all();
    for (_, s) in &served {
        if let Some(w) = &s.watching {
            w.set(true);
        }
    }
    #[cfg(all(target_os = "ios", feature = "bench"))]
    first::screen(true);
    shell.log.say(why);
    let app = app.clone();
    // (the copies go to the thread: see `leave`)
    std::thread::spawn(move || {
        let shell = app.state::<Shell>();
        let keys: Vec<String> = served.iter().map(|(k, _)| k.clone()).collect();
        for (_, s) in &served {
            // (iOS may take a held application's listening socket away,
            // which the simulator never does: `Running::answers`. The page
            // asks for its server again every few seconds, and finds it.)
            answering(&shell.log, &s.running);
        }
        #[cfg(not(target_os = "android"))]
        if let Some(c) = &*lock(&shell.connecting) {
            answering(&shell.log, c.running());
        }
        for key in &keys {
            look_again(&app, key, "back");
        }
    });
}

/// `running` listening again, if it does not answer; the connection of
/// another computer's library asked after.
fn answering(log: &Log, running: &Running) {
    if !running.answers(ANSWERS_WITHIN) {
        match running.listen_again() {
            Ok(()) => log.say("back: a server did not answer: listening again"),
            Err(e) => log.say(&format!(
                "back: a server does not answer, and no listener could be made: {e}"
            )),
        }
    }
    running.returned();
}

// ---- the library switcher's host

/// The switcher's host of one server (DESIGN, "The library switcher",
/// "Several libraries"): it knows its own library (`key`), the current
/// one of the list its page gets. The calls come on a blocking thread of
/// that server's runtime.
struct IosHost {
    app: AppHandle,
    /// (none yet: another computer's, not open)
    key: OnceLock<String>,
}

impl Host for IosHost {
    fn libraries(&self) -> Vec<HostLibrary> {
        let shell = self.app.state::<Shell>();
        let recent = lock(&shell.recent).clone();
        let key = self.key.get().map_or("", String::as_str);
        #[cfg(not(target_os = "android"))]
        let kept = remote::kept(&shell);
        #[cfg(target_os = "android")]
        let kept = Vec::new();
        shell::ios_switcher_list(key, &recent, &kept, shell.on_my)
    }

    /// The other library's server started if it is not running, then the
    /// window loads its page: it moves only once that server listens. A
    /// library that cannot be reached: the sentence, the window where it
    /// was, nothing of the library left touched.
    fn switch(&self, key: &str) -> Result<(), String> {
        let shell = self.app.state::<Shell>();
        let t = Instant::now();
        let running = shell.servers.contains(key);
        #[cfg(not(target_os = "android"))]
        if !running && panda_server::remote::is_remote(key) {
            return remote::start(&self.app, Some(key.to_string()));
        }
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
                if let Err(e) = ios::pick_folder(controller(&wv), at.as_deref(), picked) {
                    tell(&app, format!("The folder picker could not be shown: {e}."));
                }
            })
            .map_err(|e| format!("The folder picker could not be shown: {e}."))
    }

    #[cfg(not(target_os = "android"))]
    fn has_remote(&self) -> bool {
        true
    }

    #[cfg(not(target_os = "android"))]
    fn open_remote(&self) -> Result<(), String> {
        remote::start(&self.app, None)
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
        #[cfg(not(target_os = "android"))]
        let elsewhere = panda_server::remote::is_remote(key);
        #[cfg(target_os = "android")]
        let elsewhere = false;
        if elsewhere {
            #[cfg(not(target_os = "android"))]
            panda_server::remote::forget(&shell.data, key)
                .map_err(|e| format!("It could not be taken off the list: {e}."))?;
        } else {
            let mut recent = lock(&shell.recent);
            if !recent.iter().any(|r| r.path == path) {
                return Err("It is no longer in the list.".into());
            }
            *recent = shell::forget(&recent, &path);
        }
        write_recent(&self.app);
        let served = shell.servers.remove(key);
        if let Some(s) = served {
            if let Some(w) = &s.watching {
                w.set(false);
            }
            // (a re-scan of it under way: its server stops when that ends)
            shell::Servers::stop(s, |s| {
                s.running.stop();
                drop(s.scope);
            });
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
    // (the bench's build, `PANDA_FIRST`: the first folder picked goes to
    // the probe of its first opening, which reads it instead of Panda)
    #[cfg(all(target_os = "ios", feature = "bench"))]
    let Some(granted) = first::take(app, granted) else {
        return;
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

// ---- a file opened alone ("Open in…" in Files)

/// The files the system opened in Panda (`paths`, Tauri's `Opened`), each
/// with the access UIKit's URL gave (`ios::take_opened`), shown one after
/// the other on a thread of their own; a file whose access was taken but
/// that Tauri did not name (its address spelt otherwise) shown too. On the
/// main thread.
#[cfg_attr(not(any(target_os = "ios", feature = "bench")), allow(dead_code))]
fn open_files(app: &AppHandle, paths: Vec<PathBuf>) {
    let mut given = ios::take_opened();
    if paths.is_empty() && given.is_empty() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        for path in paths {
            let at = given.iter().position(|(p, _)| same_file(p, &path));
            let grant = at.map(|i| given.remove(i).1);
            open_file(&app, &path, grant);
        }
        for (path, grant) in given {
            open_file(&app, &path, Some(grant));
        }
    });
}

/// Whether two paths name one file (iOS's `/var` is `/private/var`).
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// Shows the file the system gave at `path`, with its access (`grant`:
/// none when UIKit's URL was not caught, and then by its path, where Panda
/// may read it anyway: the simulator, its own container); what goes wrong
/// is said in an alert (there is no row for it).
fn open_file(app: &AppHandle, path: &Path, grant: Option<Result<ios::Granted, String>>) {
    let shell = app.state::<Shell>();
    let t = Instant::now();
    let granted = match grant {
        Some(Ok(g)) => {
            shell.log.say("opened: access given with the file");
            Some(g)
        }
        caught => match ios::grant_path(path) {
            Ok(g) => {
                shell.log.say(&format!(
                    "opened: access by its path ({})",
                    match caught {
                        Some(Err(why)) => format!("none given with the file: {why}"),
                        _ => "the file was not caught".into(),
                    }
                ));
                Some(g)
            }
            Err(why) => {
                shell.log.say(&format!(
                    "opened: no access with the file nor by its path ({why})"
                ));
                None
            }
        },
    };
    match show_file(app, path, granted) {
        Ok(how) => shell.log.say(&format!(
            "opened: {how}, shown in {} ms",
            t.elapsed().as_millis()
        )),
        Err(why) => tell(app, why),
    }
}

/// [`open_file`]'s work: a note of a library that runs (Panda's own folder
/// always counts) opens there; any other file is a library of its own
/// (kept in the recent list when it came with a bookmark: without one it
/// opens for this run only, as on the Mac). How it was shown, or the
/// sentence for the person.
fn show_file(
    app: &AppHandle,
    path: &Path,
    granted: Option<ios::Granted>,
) -> Result<&'static str, String> {
    let shell = app.state::<Shell>();
    let name = name_of(path);
    let file = path
        .canonicalize()
        .map_err(|_| format!("{name} could not be opened: Panda may not read it."))?;
    // (both the name given and the file's own, every link followed)
    if !shell::opens_alone_at(path, &file) {
        return Err(format!(
            "{name} was not opened: {}.",
            shell::NOT_OPENED_ALONE
        ));
    }
    // a copy iOS gave (not in place: an attachment, a file of an
    // application that does not share it in place), in Panda's own
    // folder's Inbox, where Panda may not write: moved into Panda's own
    // folder, a note of it
    let own = shell
        .own
        .canonicalize()
        .unwrap_or_else(|_| shell.own.clone());
    let file = match shell::out_of_inbox(&own, &file) {
        None => file,
        Some(Ok(moved)) => {
            shell.log.say("opened: a copy, moved out of the Inbox");
            moved
        }
        Some(Err(e)) => {
            return Err(format!(
                "{name} could not be moved into Panda’s own folder: {e}."
            ));
        }
    };
    if let Some((key, rel)) = holding_library(app, &file) {
        // (its library's own access covers it)
        drop(granted);
        let (key, _) = serve(app, &key)?;
        open_note(app, &key, &rel)?;
        return Ok("a note of a library open");
    }
    let key = file
        .to_str()
        .ok_or("Panda cannot open a file whose name is not UTF-8.")?
        .to_string();
    let one = lock(&shell.opening);
    if let Some(address) = shell.servers.read(&key, |s| s.running.address()) {
        // (its server runs, with an access of its own: this one let go)
        drop(one);
        show(app, &key, &address)?;
        return Ok("its server was running");
    }
    let (key, address) = match granted {
        Some(granted) => opened(app, Path::new(&key), granted)?,
        None => start(app, &key, &file, None)?,
    };
    drop(one);
    show(app, &key, &address)?;
    Ok("its server started")
}

/// The library that runs (not a file alone) holding `file` (canonical),
/// or Panda's own folder when it holds it, running or not: its key and the
/// file's path in it (`shell::note_in`: a hidden one is not a note).
fn holding_library(app: &AppHandle, file: &Path) -> Option<(String, String)> {
    let shell = app.state::<Shell>();
    for (key, s) in shell.servers.all() {
        if s.running.is_lone() {
            continue;
        }
        if let Some(rel) = shell::note_in(s.running.library(), file) {
            return Some((key, rel));
        }
    }
    let own = shell.own.canonicalize().ok()?;
    let own = if own.is_file() {
        // (the bench's `PANDA_NOTE`: a note of it)
        own.parent()?.to_path_buf()
    } else {
        own
    };
    shell::note_in(&own, file).map(|rel| (OWN.to_string(), rel))
}

/// The note `rel` of the library of `key` (its server running) in the
/// window: told to the page that shows it (a new tab, or the note's own:
/// the page's rule, `shell::ToPage::Open`), else that library's page
/// loaded on the note.
fn open_note(app: &AppHandle, key: &str, rel: &str) -> Result<(), String> {
    let shell = app.state::<Shell>();
    let base = shell
        .servers
        .read(key, |s| s.running.base().to_string())
        .ok_or("That library stopped.")?;
    let here = *lock(&shell.current) == key;
    if here && let Some(w) = app.get_webview_window("main") {
        return w
            .eval(shell::to_page(shell::ToPage::Open(rel)))
            .map_err(|e| format!("The page could not be told to open {rel}: {e}"));
    }
    show(
        app,
        key,
        &format!("{base}{}", panda_server::open::fragment(rel)),
    )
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

    /// The note to open first: `PANDA_NOTE`, or what `bench.note` in the
    /// data folder says (Android gives an application no environment).
    pub fn note(data: &Path) -> Option<String> {
        std::env::var("PANDA_NOTE").ok().or_else(|| {
            let note = std::fs::read_to_string(data.join("bench.note")).ok()?;
            Some(note.trim().to_string())
        })
    }

    /// With `PANDA_RESCANS=SECONDS` (a measurement on a phone): the
    /// library of `key` looked at again and again, back to back, for that
    /// long, from 3 s after its server started (the page has listed it by
    /// then), so that leaving the screen falls during a re-scan.
    pub fn rescans(app: &AppHandle, key: &str) {
        let Some(seconds) = std::env::var("PANDA_RESCANS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
        else {
            return;
        };
        let (app, key) = (app.clone(), key.to_string());
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(3));
            let t = Instant::now();
            app.state::<Shell>().log.say("rescans: began");
            while t.elapsed().as_secs() < seconds {
                look_again(&app, &key, "rescans");
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            app.state::<Shell>().log.say("rescans: ended");
        });
    }

    /// With `PANDA_OPENED` (paths separated by `:`): those files opened
    /// after the launch as "Open in…" opens a file in place, after the
    /// system's URL (`simctl openurl` gives a copy in the Inbox, never a
    /// file in place; the simulator does not confine an application, so
    /// the path itself is accessed and bookmarked).
    pub fn opened(app: &AppHandle) {
        let Some(list) = std::env::var_os("PANDA_OPENED") else {
            return;
        };
        let paths: Vec<PathBuf> = std::env::split_paths(&list).collect();
        let to = app.clone();
        let _ = app.run_on_main_thread(move || open_files(&to, paths));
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
                key: first.clone().into(),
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
                    shell.servers.len(),
                    ios::memory()
                ));
            }
            shell.log.say("tour: done");
        });
    }
}
