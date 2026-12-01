//! Panda for iPhone and iPad (DESIGN, "The iOS application"): the macOS
//! application's shape again. `panda-server` runs inside the application's
//! process (`shell::start`: its own runtime, 127.0.0.1 and a free port, a
//! secret path made for this run), and one web view shows its page. The
//! page never calls Tauri and is given no command. The library is the
//! container's `Documents` ("On My iPhone › Panda" in the Files app); the
//! data folder (the history, the journal) is the core's own place,
//! `Library/Application Support/panda`, never in the library. When the
//! application leaves the screen it asks iOS for a background task and
//! writes what is not on disk yet (`Running::flush`), so that the files
//! are current before iOS suspends the process. Nothing watches the
//! library while the process is held: when it comes back on the screen the
//! server looks at it again (`Running::recheck`: the open notes against
//! their files, and the list). While it is on the screen a file presenter
//! on the library hears other programs' coordinated writes and hands them
//! to the server (`Running::changed`); it is taken away when the
//! application leaves the screen. What is plain Rust is
//! `panda_server::shell`, tested on Linux; this is the thin part.

#![deny(unsafe_code)]

#[cfg(target_os = "ios")]
mod ios;

/// Elsewhere (only so that the crate builds on a desktop): no background
/// task, no system to give an address to, no file presenter.
#[cfg(not(target_os = "ios"))]
mod ios {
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
}

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use panda_server::shell::{self, Running, Target};
use tauri::webview::PageLoadEvent;
use tauri::{
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

/// The application's state: the one server, while it runs.
struct Shell {
    running: Mutex<Option<Running>>,
    /// Its base address, for the second gate (empty when none runs).
    base: Arc<Mutex<String>>,
    /// The file presenter on the library, while the server runs.
    watching: Mutex<Option<ios::Watching>>,
    /// Off the screen since the last return: the next return checks the
    /// library.
    away: AtomicBool,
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
        let line = format!("panda-ios: {:>6} {what}", self.began.elapsed().as_millis());
        eprintln!("{line}");
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file)
        {
            let _ = writeln!(f, "{line}");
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
            let library = home.join("Documents");
            let data =
                panda_core::settings::default_data_dir().ok_or("no data folder is known here")?;
            std::fs::create_dir_all(&library)?;
            std::fs::create_dir_all(&data)?;
            let log = Log {
                #[cfg(feature = "bench")]
                began,
                #[cfg(feature = "bench")]
                file: data.join("bench.log"),
            };
            log.say(&format!("start, pid {}", std::process::id()));
            let ui = app.path().resource_dir()?.join("ui");
            let shell = Shell {
                running: Mutex::new(None),
                base: Arc::new(Mutex::new(String::new())),
                watching: Mutex::new(None),
                away: AtomicBool::new(false),
                log,
            };
            app.manage(shell);
            open(app.handle(), library, data, ui);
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
                if let Some(running) = lock(&shell.running).take() {
                    running.stop();
                }
                shell.log.say("stopped");
            }
        });
}

/// The server on `library`, and the window on its page; a window that says
/// why when the server cannot start.
fn open(app: &AppHandle, library: PathBuf, data: PathBuf, ui: PathBuf) {
    let shell = app.state::<Shell>();
    // (the bench's build may be asked for a note to open first)
    // (and for another folder, to see the window of a server that did
    // not start)
    #[cfg(feature = "bench")]
    let library = std::env::var_os("PANDA_LIBRARY").map_or(library, PathBuf::from);
    #[cfg(feature = "bench")]
    let path = match std::env::var_os("PANDA_NOTE") {
        Some(note) => library.join(note),
        None => library.clone(),
    };
    #[cfg(not(feature = "bench"))]
    let path = library.clone();
    // (the library is restricted until the person trusts it, as any:
    // DESIGN, "Trusting a library")
    // (no library switcher yet)
    let started = shell::start(&path, data, ui, panda_core::user::default_path(), None);
    let running = match started {
        Ok(running) => running,
        Err(e) => {
            let why = format!(
                "Panda could not open its folder ({}): {e}.",
                library.display()
            );
            eprintln!("panda: {why}");
            shell.log.say(&format!("did not start: {why}"));
            failed(app, &why);
            return;
        }
    };
    shell.log.say("server listening");
    // (the address holds the secret: said by the bench's build only, and
    // not compiled into the shipped one)
    #[cfg(feature = "bench")]
    shell.log.say(&format!("address {}", running.address()));
    *lock(&shell.base) = running.base().to_string();
    let Ok(url) = Url::parse(&running.address()) else {
        return;
    };
    let watching = ios::present(running.library(), heard(app));
    *lock(&shell.running) = Some(running);
    *lock(&shell.watching) = Some(watching);
    let (nav, new) = (app.clone(), app.clone());
    let (base_nav, base_new) = (shell.base.clone(), shell.base.clone());
    let (base_load, base_title) = (shell.base.clone(), shell.base.clone());
    let (log_load, log_down) = (shell.log.clone(), shell.log.clone());
    let built = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
        // WebKit's data not kept: no cache of the page's addresses (the
        // secret) or of the library's files in the container
        .incognito(true)
        .disable_drag_drop_handler()
        .on_navigation(move |url| route(&nav, &base_nav, url, false))
        .on_new_window(move |url, _| {
            route(&new, &base_new, &url, true);
            tauri::webview::NewWindowResponse::Deny
        })
        .on_page_load(move |w, p| {
            if matches!(p.event(), PageLoadEvent::Finished) {
                log_load.say("page loaded");
            }
            guard(w, base_load.clone());
        })
        .on_document_title_changed(move |w, _| guard(w, base_title.clone()))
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
/// One window on the phone: a file of the library on its own
/// (`/library/PATH`, a new tab on a desktop) is not opened yet; a web
/// address goes to the system (Safari).
fn route(app: &AppHandle, base: &Arc<Mutex<String>>, url: &Url, new_window: bool) -> bool {
    let here = lock(base).clone();
    match shell::target(&here, url.as_str(), new_window) {
        Target::Here => true,
        Target::LibraryWindow => {
            app.state::<Shell>()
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
/// its page (the phone's one window is not closed). (From a thread of its
/// own: reading a window's address inside the web view's callback is not
/// safe.)
fn guard(window: WebviewWindow, base: Arc<Mutex<String>>) {
    std::thread::spawn(move || {
        let committed = window.url().ok();
        let base = lock(&base).clone();
        if !shell::keeps(
            std::slice::from_ref(&base),
            committed.as_ref().map(Url::as_str),
            false,
        ) {
            eprintln!("panda: the window was at an address it may not show: back to its page");
            if let Ok(page) = Url::parse(&base) {
                let _ = window.navigate(page);
            }
        }
    });
}

/// What the file presenter hears goes to the server (`Running::changed`),
/// from the presenter's own queue.
fn heard(app: &AppHandle) -> ios::Heard {
    let app = app.clone();
    Box::new(move |what, paths| {
        let shell = app.state::<Shell>();
        shell.log.say(&format!("presenter: {what} {paths:?}"));
        if let Some(running) = lock(&shell.running).as_ref() {
            running.changed(&paths);
        }
    })
}

/// The application leaves the screen: the file presenter taken away (iOS
/// may terminate an application that enters the background with one), a
/// background task asked for, what is not on disk yet written
/// (`Running::flush`, off the main thread), the task ended. So the files
/// are current, for the Files app and for a backup, before iOS suspends
/// the process; a kill while suspended loses nothing acknowledged either
/// way (the journal).
fn leave(app: &AppHandle) {
    let shell = app.state::<Shell>();
    shell.away.store(true, Ordering::SeqCst);
    if let Some(w) = lock(&shell.watching).as_ref() {
        w.set(false);
    }
    let task = ios::begin_background_task();
    let asked = task.is_some();
    let app = app.clone();
    std::thread::spawn(move || {
        let shell = app.state::<Shell>();
        let t = Instant::now();
        if let Some(running) = lock(&shell.running).as_ref() {
            running.flush();
        }
        shell.log.say(&format!(
            "suspended: flushed in {} ms (a background task: {})",
            t.elapsed().as_millis(),
            if asked { "yes" } else { "no" }
        ));
        if let Some(task) = task {
            let _ = app.run_on_main_thread(move || ios::end(task));
        }
    });
}

/// How long the server is given to answer at its own address on the
/// application's return (`back`): a loopback request is answered in about
/// a millisecond; this only bounds a server that does not answer at all.
const ANSWERS_WITHIN: std::time::Duration = std::time::Duration::from_millis(500);

/// The application is back on the screen after leaving it (`why`: the
/// event that said so; the first of them since it left does this): the
/// file presenter registered again, then the library looked at again
/// (`Running::recheck`, off the main thread), since nothing watched it
/// while iOS held the process: an open note another program changed
/// meanwhile shows the change, merged by the usual rules, and the list
/// what came and went. Before that, the server's listener is made again
/// if iOS took it while the process was held.
fn back(app: &AppHandle, why: &str) {
    let shell = app.state::<Shell>();
    if !shell.away.swap(false, Ordering::SeqCst) {
        return;
    }
    if let Some(w) = lock(&shell.watching).as_ref() {
        w.set(true);
    }
    shell.log.say(why);
    let app = app.clone();
    std::thread::spawn(move || {
        let shell = app.state::<Shell>();
        let t = Instant::now();
        let running = lock(&shell.running);
        // (iOS may take a held application's listening socket away, which
        // the simulator never does: `Running::answers`. The page
        // asks for its server again every few seconds, and finds it.)
        if let Some(r) = running.as_ref()
            && !r.answers(ANSWERS_WITHIN)
        {
            match r.listen_again() {
                Ok(()) => shell
                    .log
                    .say("back: the server did not answer: listening again"),
                Err(e) => shell.log.say(&format!(
                    "back: the server does not answer, and no listener could be made: {e}"
                )),
            }
        }
        let r = running.as_ref().and_then(Running::recheck);
        drop(running);
        if let Some(r) = r {
            shell.log.say(&format!(
                "back: rechecked in {} ms ({} open, {} changed; {} files listed, {} came, {} went)",
                t.elapsed().as_millis(),
                r.open,
                r.changed,
                r.files,
                r.came,
                r.went
            ));
        }
    });
}
