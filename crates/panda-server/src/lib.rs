//! `panda serve`: the first carrier (DESIGN.md, "Architecture"). HTTP for
//! the interface's files and the library's, a WebSocket for protocol 0; all
//! rules about files and text are panda-core's.

#![forbid(unsafe_code)]

pub mod docs;
pub mod git;
pub mod host;
#[cfg(any(feature = "plugins", feature = "site-store"))]
mod https;
pub mod kernel;
pub mod manual;
pub mod menubar;
pub mod open;
mod owner;
#[cfg(feature = "plugins")]
pub mod plugins;
#[cfg(feature = "remote")]
pub mod remote;
pub mod shell;
#[cfg(feature = "site-view")]
pub mod site;
#[cfg(test)]
#[path = "../../panda-core/src/test_system.rs"]
mod test_system;
pub mod trust;
mod ui;
mod user;
mod watch;
mod ws;

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Path as UrlPath, Query, Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use panda_core::history::History;
use panda_core::images::{self, IMAGE_MAX};
use panda_core::memory::Memory;
use panda_core::paths::real;
use panda_core::protocol::ErrorCode;
use panda_core::settings::{self, DataDirError};
use panda_core::{Library, PathError, library, render, save};

use crate::docs::Docs;

/// The size of the pieces a file of the library is sent in.
const CHUNK: usize = 64 << 10;

/// How many images are received at once (`POST /attach`).
pub const UPLOADS_AT_ONCE: usize = 2;

/// How long an image's bytes may take to arrive (`POST /attach`) while it
/// holds one of those places: 20 MB at about 1 Mbit/s.
pub const UPLOAD_TIME: Duration = Duration::from_secs(180);

/// How long after the last change a document is saved.
pub const DEBOUNCE: Duration = Duration::from_millis(300);

/// A file opened alone, with no folder around it (DESIGN, "A file opened
/// alone"): what Panda may not keep beside it goes into folders of its
/// own.
#[derive(Clone, Debug)]
pub struct Lone {
    /// A folder of the application's own on the same disk as the file,
    /// where a save's temporary file is made before it is renamed over the
    /// file (in macOS's sandbox: the container's temporary folder). Made
    /// if missing.
    pub temporary: PathBuf,
    /// Where what cannot be kept beside the file goes (a conflict's second
    /// file): in the application, its Drafts folder, an ordinary library.
    /// Made if missing.
    pub copies: PathBuf,
    /// What the pages call `copies` ("kept whole in NAME, as …"): `None`,
    /// its folder's own name (the Mac's Drafts); on iOS "Panda", as the
    /// Files app names the container's `Documents`.
    pub copies_name: Option<String>,
}

/// The person's own files a library shows ([`Config::own`]).
#[derive(Clone, Debug)]
pub struct Own {
    pub files: Vec<PathBuf>,
    /// A folder of the application's own on the same disk as the files,
    /// where a save of one makes its temporary file (never beside it).
    /// Made if missing.
    pub temporary: PathBuf,
}

/// The system's file coordination for the library ([`Config::coordination`];
/// DESIGN, "Coordinated reads and saves"): what the application does
/// around each read and write of a note (`panda_core::coordinated`), and a
/// folder of its own, on the same disk as the library, where a save's
/// temporary file is made before it is renamed over the note: never in the
/// library. Made if missing.
#[derive(Clone)]
pub struct Coordination {
    pub coordinator: Arc<dyn panda_core::coordinated::Coordinator>,
    pub temporary: PathBuf,
}

impl Lone {
    /// Both folders made if missing, and canonical.
    fn ready(&self) -> std::io::Result<Lone> {
        let ready = |dir: &Path| {
            std::fs::create_dir_all(dir)
                .and_then(|()| real(dir))
                .map_err(|e| std::io::Error::new(e.kind(), format!("{}: {e}", dir.display())))
        };
        Ok(Lone {
            temporary: ready(&self.temporary)?,
            copies: ready(&self.copies)?,
            copies_name: self.copies_name.clone(),
        })
    }
}

pub struct Config {
    /// The library's folder; with `lone`, the file opened alone.
    pub library: PathBuf,
    /// The data folder: the library's history goes in a folder of it named
    /// by the library's identifier. Never inside the library.
    pub data: PathBuf,
    /// The built interface (`ui/dist`).
    pub ui: PathBuf,
    /// With Tailscale in front: every request must carry
    /// `Tailscale-User-Login` with this name.
    pub allow_login: Option<String>,
    /// With `allow_login`: this machine's name in the tailnet, which
    /// Tailscale's requests carry as their `Host`. Every request's `Host`
    /// must then be it or a loopback name (DNS rebinding: another site's
    /// name pointed at 127.0.0.1 would otherwise reach the server).
    pub tailnet_name: Option<String>,
    /// With a proxy in front that adds it (`tailscale serve` given a
    /// backend with a path: `panda open --tailnet`): every request's path
    /// begins with `/SECRET`, and nothing is answered outside it. A program
    /// that reaches the loopback port without knowing it gets nothing.
    pub secret: Option<String>,
    pub debounce: Duration,
    /// Whether to watch the library (rule 6). Without it, a file's size and
    /// time are still checked when a page opens it: the tests turn it off
    /// to test that fallback.
    pub watch: bool,
    /// The person's settings file (`panda_core::user`; `--settings`, by
    /// default the configuration folder's), read at start and watched.
    /// `None`: Panda's defaults, and nothing read.
    pub settings: Option<PathBuf>,
    /// Whether what the page remembers (`panda_core::memory`) is kept in
    /// the data folder and sent with `hello`. Off (`--no-memory`), each
    /// browser keeps its own: the end-to-end tests' shared server, whose
    /// pages would otherwise change each other's switches mid-test.
    pub memory: bool,
    /// Keys that a window around the server takes for itself (the macOS
    /// application's menus: Cmd-S): blocks put before the person's keymap
    /// in what the page gets, each key usually bound to nothing, so that
    /// the page leaves it to the system. Empty for `panda serve`.
    pub shell_keys: Vec<panda_core::keymap::KeyBlock>,
    /// A file opened alone (`library` is the file): nothing is read or
    /// written in its folder but the file itself.
    pub lone: Option<Lone>,
    /// The person's own files the library shows at its root by their names
    /// (`Library::with_own`): the macOS application's Drafts only
    /// (`shell::start_drafts`), with its person's settings file and the
    /// keymap beside it. `None` everywhere else (`panda serve`, `panda
    /// open`, a folder's library, a file opened alone).
    pub own: Option<Own>,
    /// The library is trusted by the shell's word, not by a file's
    /// (DESIGN, "Trusting a library"): the macOS application's Drafts, or
    /// `--trusted` at the person's own command line. Otherwise the data
    /// folder's list decides; a file opened alone is never trusted.
    pub trusted: bool,
    /// The application around the server, for the page's library switcher
    /// (DESIGN, "The library switcher"): the person's libraries listed, a
    /// switch, the folder picker, a library forgotten. `None` for `panda
    /// serve` and `panda open`: the page shows the library's name only,
    /// and the switcher's requests are refused.
    pub host: Option<Arc<dyn host::Host>>,
    /// The system's file coordination (DESIGN, "Coordinated reads and
    /// saves"): on iOS, a folder the person picked. `None` everywhere else
    /// (`panda serve`, `panda open`, the Mac, Panda's own folder on iOS):
    /// every read and write is plain, as always. Not with `own`. With
    /// `lone` (a file opened alone on iOS): the file's reads and saves
    /// coordinated, the saves' temporaries in this `temporary`, a
    /// conflict's copy still in `Lone::copies`, plainly (Panda's own).
    pub coordination: Option<Coordination>,
    /// Nothing is written in the library (DESIGN, "The manual"): every
    /// write the page asks for is refused (`read-only`), no `.panda` is
    /// made in it (its identifier is its path's), and the page's text
    /// takes no typing. The macOS application's manual; `panda serve
    /// --read-only`. Not with `lone`, `own` or `coordination`.
    pub read_only: bool,
    /// Panda may write to the library's git repository (DESIGN, "Git in
    /// Panda", decision 5, and "Commit and discard": Commit…, a note's
    /// changes discarded): the applications' servers, and `panda serve`
    /// and `panda open` started with `--git`. Without it the repository is
    /// shown and nothing is written to it, whatever a page asks.
    pub git: bool,
    /// An application's server (the Mac's, iOS's), by the shell's word:
    /// git's global configuration (`~/.gitconfig`) is not read there (the
    /// Mac's sandbox has its own HOME; iOS has none), so Commit… names
    /// Panda's settings and the repository's own configuration as the
    /// places for a name and an address.
    /// `false`: `panda serve`, `panda open`.
    pub application: bool,
    /// Sync now (DESIGN, "Git in Panda", "Sync"): `panda
    /// serve` and `panda open` started with `--git`, through the system's
    /// `ssh` found then (`git::SyncBy::of_process`). `None`: no sync (the
    /// applications, whatever `git` says).
    pub sync: Option<git::SyncBy>,
}

pub struct AppState {
    pub docs: Arc<Docs>,
    ui: Interface,
    allow_login: Option<String>,
    tailnet_name: Option<String>,
    secret: Option<String>,
    /// The history database's identifier (protocol 0's `hello`): versions
    /// mean something only within one.
    instance: String,
    /// The library's identifier (its settings file's `id`), sent with
    /// `hello`: a page left open at an address that begins to serve
    /// another library knows it by this.
    library_id: String,
    /// What the person should know about the settings and the history,
    /// sent with `hello`.
    notes: Vec<String>,
    /// This library's folder in the data folder, if it could be used.
    pub data_dir: Option<PathBuf>,
    /// The images being received at once (`POST /attach`), whichever pages
    /// send them: the others wait, so that what is held in memory is
    /// bounded.
    uploads: tokio::sync::Semaphore,
    /// What the page remembers, when it is kept here (`Config::memory`).
    pub(crate) memory: Option<std::sync::Mutex<Memory>>,
    /// The person's settings file.
    pub(crate) user: Arc<user::UserFile>,
    /// `Config::application`.
    pub(crate) application: bool,
    _user_watcher: Option<user::Watcher>,
    /// Held for the server's life: one server per library and data folder.
    _lock: Option<Lock>,
    /// What tells of other programs' changes (the system, or on iOS the
    /// application: `watch`); none when the library is not watched.
    watcher: Option<watch::Watcher>,
    /// The library switcher's side of the server, when an application is
    /// around it (`Config::host`).
    switcher: Option<host::Switcher>,
    /// The library's para sites and their Site views (DESIGN, "The Site
    /// view").
    #[cfg(feature = "site-view")]
    pub sites: Arc<site::Sites>,
}

/// Locks the library's folder in the data folder, so that a second server on
/// the same library and data folder does not share its journal. (The lock
/// goes with the process, however it ends. On a network's file system,
/// where a lock may reach no other computer, a record beside it: `owner`.)
fn lock_folder(dir: &Path) -> std::io::Result<Option<Lock>> {
    // (the one error of this kind: `remote::connect` waits for the lock)
    let taken = || {
        std::io::Error::new(
            std::io::ErrorKind::ResourceBusy,
            format!(
                "another panda serves this library with the data folder {}",
                dir.display()
            ),
        )
    };
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("lock"))?;
    let file = match file.try_lock() {
        Ok(()) => Some(file),
        Err(std::fs::TryLockError::WouldBlock) => return Err(taken()),
        // a file system without locks: go on, unprotected
        Err(std::fs::TryLockError::Error(e)) => {
            eprintln!("panda: {} cannot be locked ({e})", dir.display());
            None
        }
    };
    let owner = match panda_core::paths::on_network(dir) {
        true => match owner::Owner::take(dir) {
            Ok(owner) => Some(owner.ok_or_else(taken)?),
            Err(e) => {
                eprintln!("panda: {} cannot be marked in use ({e})", dir.display());
                None
            }
        },
        false => None,
    };
    Ok(Some(Lock { owner, file }))
}

/// A data folder that is one server's ([`lock_folder`]).
struct Lock {
    owner: Option<owner::Owner>,
    file: Option<File>,
}

impl Drop for Lock {
    fn drop(&mut self) {
        // (let go of before the lock is)
        self.owner = None;
        // said, not left to the file's closing: a process that this one is
        // starting has the file too, until its program runs
        if let Some(file) = &self.file {
            let _ = file.unlock();
        }
    }
}

impl AppState {
    /// Opens the library, its settings and its history, cleans what stopped
    /// saves left, and starts watching. Refuses a data folder inside the
    /// library, a library inside the data folder, and a library another server
    /// holds; anything else that goes wrong with the history is reported
    /// (`notes`) and the server runs on, the files being the truth.
    pub fn new(config: Config) -> std::io::Result<Arc<AppState>> {
        let lone = config.lone.as_ref().map(Lone::ready).transpose()?;
        let coordinated = match &config.coordination {
            None => None,
            Some(c) => {
                let temporary = std::fs::create_dir_all(&c.temporary)
                    .and_then(|()| real(&c.temporary))
                    .map_err(|e| {
                        std::io::Error::new(e.kind(), format!("{}: {e}", c.temporary.display()))
                    })?;
                Some(panda_core::coordinated::Coordinated::new(
                    c.coordinator.clone(),
                    temporary,
                ))
            }
        };
        let (library, settings) = if let Some(c) = coordinated.clone() {
            // (refused with the person's own files)
            if config.own.is_some() {
                return Err(std::io::Error::other(
                    "a library with the person’s own files is not coordinated",
                ));
            }
            if config.read_only {
                return Err(std::io::Error::other(
                    "a coordinated library is not read only",
                ));
            }
            if lone.is_some() {
                // a file opened alone on iOS (DESIGN, "A file opened
                // alone"): its folder's `.panda` neither read nor made, as
                // on the Mac; the file read and saved through the system's
                // coordination
                let library = Library::open_lone(&config.library)?.with_coordinated(c)?;
                let settings = settings::lone(&library.home());
                (library, settings)
            } else {
                let library = Library::open(&config.library)?.with_coordinated(c)?;
                let settings = settings::load_coordinated(library.root(), library.coordinated());
                (library, settings)
            }
        } else if config.read_only {
            // (its `.panda` is neither read nor made: its history is tied to
            // its path, as a file opened alone's)
            if lone.is_some() || config.own.is_some() {
                return Err(std::io::Error::other(
                    "a file opened alone, or a library with the person’s own files, is not read \
                     only",
                ));
            }
            let library = Library::open(&config.library)?.read_only()?;
            let settings = settings::lone(&library.home());
            (library, settings)
        } else if lone.is_some() {
            // (its folder's `.panda` is neither read nor made)
            let library = Library::open_lone(&config.library)?;
            let settings = settings::lone(&library.home());
            (library, settings)
        } else {
            let mut library = Library::open(&config.library)?;
            if let Some(own) = &config.own {
                library = library.with_own(&own.files)?;
            }
            let settings = settings::load(library.root());
            (library, settings)
        };
        // what the history belongs to: the folder, or the file alone
        let home = library.home();
        let mut notes = settings.notes.clone();
        let mut format = settings.format.clone();
        let extensions = match render::extensions(&settings.format) {
            Ok(e) => e,
            Err(why) => {
                format = render::DEFAULT_FORMAT.to_string();
                notes.push(format!(
                    "{}: the format {:?} is refused ({why}); the library is read as {}",
                    settings.file,
                    settings.format,
                    render::DEFAULT_FORMAT
                ));
                render::default_extensions()
            }
        };
        let (history, data_dir, lock) =
            match settings::library_data_dir(&config.data, &home, &settings.id) {
                Err(DataDirError::Refused(m)) => return Err(std::io::Error::other(m)),
                Err(DataDirError::Io(m)) => {
                    notes.push(format!(
                        "the data folder cannot be used ({m}): this run keeps history and journal \
                         in memory only, so an edit not yet saved to its file is lost if the \
                         server stops"
                    ));
                    (
                        History::in_memory().map_err(std::io::Error::other)?,
                        None,
                        None,
                    )
                }
                Ok((dir, copy)) => {
                    let lock = lock_folder(&dir)?;
                    let (h, more) = History::open_or_recover(&dir.join(settings::HISTORY_FILE));
                    notes.extend(more);
                    notes.extend(copy);
                    // (a library moved, or a database from before roots were
                    // recorded, takes this root: `settings::history_folder`)
                    if let Err(e) = h.adopt_root(&home) {
                        eprintln!("panda: the library's root could not be recorded: {e}");
                    }
                    (h, Some(dir), lock)
                }
            };
        // (a file alone's temporaries are in Panda's own folder, never
        // beside it; so are a coordinated library's, and nothing in the
        // library is removed or renamed at start)
        let temporaries = match (&lone, library.coordinated()) {
            (_, Some(c)) => c.temporary(),
            (Some(l), None) => &l.temporary,
            (None, None) => library.root(),
        };
        // (a read-only library: nothing removed or renamed in it either)
        let stale = match library.is_read_only() {
            true => Vec::new(),
            false => save::remove_stale_temporaries(temporaries),
        };
        for (path, to) in stale {
            match to {
                None => eprintln!(
                    "panda: removed {}, left by a save that was stopped",
                    path.display()
                ),
                Some(to) => eprintln!(
                    "panda: renamed {} to {}, finishing a rename that was stopped",
                    path.display(),
                    to.display()
                ),
            }
        }
        let watched = if config.watch {
            // (a file alone: that file, not its folder)
            watch::Watcher::new(&home, lone.is_none()).map_err(|e| e.to_string())
        } else {
            Err("not asked to".to_string())
        };
        let (watcher, events) = match watched {
            Ok((w, rx)) => (Some(w), Some(rx)),
            Err(e) if !config.watch => {
                eprintln!("panda: the library is not watched ({e})");
                (None, None)
            }
            Err(e) => {
                notes.push(format!(
                    "the library cannot be watched ({e}): a change made by another program is \
                     noticed when a page opens the file, not before"
                ));
                (None, None)
            }
        };
        for n in &notes {
            eprintln!("panda: {n}");
        }
        let user = Arc::new(user::UserFile::new(config.settings, config.shell_keys));
        for n in user.current().1 {
            eprintln!("panda: {n}");
        }
        // whether it is trusted: the shell's word, or the data folder's
        // list (where `memory.json` is), never the library's
        let source = if lone.is_some() {
            trust::Source::Alone
        } else if config.trusted {
            trust::Source::Shell
        } else {
            trust::Source::List(
                data_dir
                    .as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_path_buf),
            )
        };
        let gate = trust::Gate::new(&home, source);
        let docs = Arc::new(Docs::new(
            library,
            extensions,
            history,
            config.debounce,
            lone,
            config.own.as_ref().map(|o| o.temporary.clone()),
            gate,
        ));
        // what Format Document reads of the library's settings (DESIGN,
        // "Formatting")
        let _ = docs.shared().formatting.set(crate::docs::Formatting {
            format,
            format_on_save: settings.format_on_save,
        });
        // (a file opened alone has no folder that Panda reads; without a
        // data folder nothing can be kept, nor allowed)
        #[cfg(feature = "plugins")]
        if docs.library().lone().is_none()
            && let Some(data) = data_dir.as_deref().and_then(Path::parent)
        {
            let open = Arc::downgrade(&docs);
            let changed = move || {
                if let Some(d) = open.upgrade() {
                    d.show_again();
                }
            };
            let library = plugins::Library::new(data, changed);
            let _ = docs.shared().plugins.set(Arc::new(library));
        }
        // the library's git, read on its own thread (DESIGN, "Git in
        // Panda"), shown with or without `--git`, written to only with it
        let _ = docs.shared().git.set(git::Git::start(
            docs.shared_arc(),
            config.git,
            config.sync.clone(),
            data_dir.as_deref().map(|d| d.join(git::JOURNAL_FILE)),
        ));
        let user_watcher = match user.path() {
            Some(_) => {
                let (d, own) = (docs.clone(), docs.clone());
                let tell = move |m: &panda_core::Message| d.shared().tell_all(m);
                // (the file open as a document, which the macOS application's
                // Drafts shows, `Library::with_own`, follows a change made by
                // another program)
                user::watch(user.clone(), tell, move || own.own_touched())
                    .inspect_err(|e| eprintln!("{}", user::unwatched(e)))
                    .ok()
            }
            None => None,
        };
        let instance = docs.shared().instance();
        // (the device's file beside the libraries' folders: the data folder
        // as `library_data_dir` made it; none without one)
        let memory = config.memory.then(|| {
            std::sync::Mutex::new(Memory::open(
                data_dir.as_deref().and_then(Path::parent),
                data_dir.as_deref(),
            ))
        });
        if let (Some(events), Some(w)) = (events, &watcher) {
            tokio::spawn(watch::run(events, docs.clone(), w.again()));
        }
        // (para's caches in the library's folder of the data folder, never
        // in the library; none without one)
        #[cfg(feature = "site-view")]
        let sites = {
            let sites = site::Sites::new(
                docs.shared_arc().clone(),
                data_dir.as_deref().map(|d| d.join("sites")),
            );
            #[cfg(feature = "site-store")]
            if let Some(h) = &config.host {
                sites.set_host(h.clone());
            }
            let told = Arc::downgrade(&sites);
            let _ = docs.shared().on_save.set(Box::new(move |file: &Path| {
                if let Some(s) = told.upgrade() {
                    s.saved(file);
                }
            }));
            sites
        };
        Ok(Arc::new(AppState {
            docs,
            // (missing is allowed: the WebSocket works without the
            // interface, and its files answer 404)
            ui: Interface::new(config.ui),
            allow_login: config.allow_login,
            tailnet_name: config.tailnet_name,
            secret: config.secret,
            instance,
            library_id: settings.id.clone(),
            notes,
            data_dir,
            uploads: tokio::sync::Semaphore::new(UPLOADS_AT_ONCE),
            memory,
            user,
            application: config.application,
            _user_watcher: user_watcher,
            _lock: lock,
            watcher,
            switcher: config.host.map(host::Switcher::new),
            #[cfg(feature = "site-view")]
            sites,
        }))
    }

    /// The server's end, once no more is typed: what is not on disk yet goes
    /// there, and the Site view's worker ends. Call it off the async threads.
    pub fn end(&self) {
        self.docs.flush_all();
        #[cfg(feature = "site-view")]
        self.sites.end();
    }

    /// Paths another program changed, as a window around the server heard
    /// of them (the iOS application's file presenter): into the watcher's
    /// gathering, handled as the system's reports are; with no watcher, to
    /// the documents at once, on this thread (which must not be one of the
    /// runtime's).
    pub fn report(&self, paths: Vec<PathBuf>) {
        match &self.watcher {
            Some(w) => w.report(paths),
            None => self.docs.changed(&paths),
        }
    }
}

/// Ctrl-C, or (on Unix) SIGTERM as a service manager sends it, or SIGHUP
/// as a terminal that closes does (a connection by SSH that drops). On
/// Windows also Ctrl-Break, the console's window closed, and the session's
/// or the computer's end: Windows waits a few seconds after the last three,
/// in which what is typed is saved.
pub async fn stopped() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match (
            signal(SignalKind::terminate()),
            signal(SignalKind::hangup()),
        ) {
            (Ok(mut term), Ok(mut hup)) => {
                tokio::select! {
                    () = ctrl_c => {}
                    _ = term.recv() => {}
                    _ = hup.recv() => {}
                }
            }
            _ => ctrl_c.await,
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_break, ctrl_close, ctrl_logoff, ctrl_shutdown};
        match (ctrl_break(), ctrl_close(), ctrl_logoff(), ctrl_shutdown()) {
            (Ok(mut pause), Ok(mut close), Ok(mut logoff), Ok(mut shutdown)) => {
                tokio::select! {
                    () = ctrl_c => {}
                    _ = pause.recv() => {}
                    _ = close.recv() => {}
                    _ = logoff.recv() => {}
                    _ = shutdown.recv() => {}
                }
            }
            _ => ctrl_c.await,
        }
    }
}

/// Serves on `listener` until the process ends.
pub async fn serve(listener: tokio::net::TcpListener, state: Arc<AppState>) -> std::io::Result<()> {
    use axum::serve::ListenerExt;
    // Small messages go at once: with Nagle's algorithm on, an event could
    // wait for the acknowledgement of the previous one (40 ms in Firefox).
    let listener = listener.tap_io(|tcp| {
        let _ = tcp.set_nodelay(true);
    });
    axum::serve(listener, router(state)).await
}

pub fn router(state: Arc<AppState>) -> Router {
    let secret = state.secret.clone();
    let app = Router::new()
        .route("/healthz", get(|| async { "ok\n" }))
        // (GET, or over HTTP/2 a CONNECT: the upgrade checks which)
        .route("/ws", any(websocket))
        .route("/library/{*path}", get(library_file))
        .route("/output/{*path}", get(output_image))
        .route("/live/{*path}", get(live_output))
        .route("/tree/{*path}", get(note_trees))
        .route("/attach", post(attach));
    #[cfg(feature = "plugins")]
    let app = app.route("/plugin/{sha}/{name}", get(plugins::filter));
    #[cfg(feature = "site-view")]
    let app = app
        .route("/site/{cap}/", get(site::serve_root))
        .route("/site/{cap}/{*url}", get(site::serve));
    #[cfg(feature = "site-store")]
    let app = app.merge(site::store::routes());
    let app = app
        .fallback(ui_file)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state.clone());
    let Some(secret) = secret else {
        return app;
    };
    // The Site view's frame (DESIGN, "The Site view"): its capability's
    // routes also outside the secret path, so that the frame's address (which
    // its scripts read) holds no secret; a capability grants that view's
    // page and its site's files only.
    #[cfg(feature = "site-view")]
    let sites: Option<Router> = Some(
        Router::new()
            .route("/site/{cap}/", get(site::serve_root))
            .route("/site/{cap}/{*url}", get(site::serve))
            .layer(middleware::from_fn_with_state(state.clone(), guard))
            .with_state(state),
    );
    #[cfg(not(feature = "site-view"))]
    let sites: Option<Router> = {
        let _ = state;
        None
    };
    // Everything under the secret path, and nothing anywhere else: the
    // path is taken off before the routes see the request.
    Router::new().fallback(move |mut req: Request| {
        let app = app.clone();
        let sites = sites.clone();
        let inner = under(&secret, req.uri());
        async move {
            let Some(uri) = inner else {
                if let Some(sites) = sites
                    && req.uri().path().starts_with("/site/")
                {
                    return match tower::ServiceExt::oneshot(sites, req).await {
                        Ok(res) => res,
                        Err(never) => match never {},
                    };
                }
                return StatusCode::NOT_FOUND.into_response();
            };
            *req.uri_mut() = uri;
            match tower::ServiceExt::oneshot(app, req).await {
                Ok(res) => res,
                Err(never) => match never {},
            }
        }
    })
}

/// `uri` without the secret path it must begin with (`/SECRET/x?q` is
/// `/x?q`, `/SECRET` is `/`); `None` when it is not under it. The secret
/// is compared in constant time.
fn under(secret: &str, uri: &Uri) -> Option<Uri> {
    let rest = uri.path().strip_prefix('/')?;
    let (first, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if !same_secret(first.as_bytes(), secret.as_bytes()) {
        return None;
    }
    let inner = match uri.query() {
        Some(q) => format!("{path}?{q}"),
        None => path.to_string(),
    };
    inner.parse().ok()
}

/// Whether `a` and `b` are equal, in a time that depends on their
/// lengths only (not on where they first differ): a secret is not found
/// a byte at a time by timing the answers.
pub fn same_secret(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// The secret path in `file` (`panda serve --secret-file`): its content,
/// spaces and line breaks around it dropped; 32 to 128 letters, digits,
/// `-` or `_`. The file must be the person's alone (no access for the group
/// or others, or on Windows for another account), since the secret is all
/// that keeps another program out.
pub fn read_secret_file(file: &Path) -> std::io::Result<String> {
    let named = |m: String| std::io::Error::other(format!("{}: {m}", file.display()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(file)
            .map_err(|e| named(e.to_string()))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(named(format!(
                "others may read it (mode {:o}): `chmod 600` it",
                mode & 0o777
            )));
        }
    }
    #[cfg(windows)]
    {
        let others = panda_core::private::others(file).map_err(|e| named(e.to_string()))?;
        if others.read || others.write {
            return Err(named(format!(
                "other accounts of this computer may read it: `icacls \"{}\" /inheritance:r \
                 /grant:r \"%USERNAME%:F\"` in a command prompt makes it yours alone",
                file.display()
            )));
        }
    }
    let text = std::fs::read_to_string(file).map_err(|e| named(e.to_string()))?;
    let secret = text.trim();
    let ok = (32..=128).contains(&secret.len())
        && secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !ok {
        return Err(named(
            "a secret path is 32 to 128 letters, digits, - or _".to_string(),
        ));
    }
    Ok(secret.to_string())
}

/// The interface's page: only its own scripts, and connections to this
/// server.
///
/// `blob:` images: the plotly figures the page drew (DESIGN, "Plotly
/// figures as pictures"), an SVG made by its sealed frame, which only this
/// page's own script can make an address of, in an `<img>` (in which no
/// script runs and nothing is fetched).
const PAGE_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
     img-src 'self' data: blob:; connect-src 'self'; frame-src 'self'; object-src 'none'; \
     base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
/// The page of "Open Remote…": as [`PAGE_CSP`], and the interface's page may
/// show it in a frame (ui/src/remote.ts).
const CONNECT_CSP: &str = "default-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'";
/// The preview's frame (`preview.html`; DESIGN, decision 7): no script at
/// all, images and styles from this server only, no forms, no `<base>`.
/// The page fills its body; the frame's `sandbox` stops scripts as well.
/// `blob:` images: the plotly figures the page drew, as in [`PAGE_CSP`]
/// (the frame has no script to make one).
const PREVIEW_CSP: &str = "default-src 'none'; img-src 'self' blob:; style-src 'self' 'unsafe-inline'; \
     font-src 'self'; media-src 'self'; base-uri 'none'; form-action 'none'; \
     frame-ancestors 'self'";
/// The sealed frame that draws plotly figures (`assets/figure-frame-….html`,
/// made by the interface's build; DESIGN, "Plotly figures as pictures"):
/// scripts, with no origin (`sandbox allow-scripts`, also when opened on
/// its own), and nothing in or out: no request of any kind, no form, no
/// `<base>`. Its own `<meta>` policy adds the hashes of its two scripts,
/// the only ones that run (both policies hold: a script must pass each).
const FRAME_CSP: &str = "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; \
     style-src 'unsafe-inline'; img-src data: blob:; base-uri 'none'; form-action 'none'; \
     frame-ancestors 'self'";
/// The sealed frame that runs filters (`assets/runner-frame-….html`;
/// DESIGN, "Filters in a sealed frame"): scripts and WebAssembly, with no
/// origin, one Worker made of its own text (which has this policy too), and
/// nothing in or out. Its own `<meta>` policy adds the hash of its script.
const RUNNER_CSP: &str = "sandbox allow-scripts; default-src 'none'; \
     script-src 'unsafe-inline' 'wasm-unsafe-eval'; worker-src blob:; base-uri 'none'; \
     form-action 'none'; frame-ancestors 'self'";
/// The filters' frame's file, as the build names it.
fn is_runner_frame(rel: &str) -> bool {
    built_page(rel, "assets/runner-frame-")
}
/// The sealed frame's file, as the build names it.
fn is_figure_frame(rel: &str) -> bool {
    built_page(rel, "assets/figure-frame-")
}
/// The live frame's file (`assets/live-frame-….html`), as the build names
/// it.
fn is_live_frame(rel: &str) -> bool {
    built_page(rel, "assets/live-frame-")
}
fn built_page(rel: &str, prefix: &str) -> bool {
    rel.strip_prefix(prefix)
        .and_then(|r| r.strip_suffix(".html"))
        .is_some_and(|h| {
            !h.is_empty()
                && h.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
}

/// The hosts a live output's scripts may load libraries from (DESIGN,
/// "Live outputs": each with its reason there). Each serves published
/// packages' files only; none is this server, a library, or a page of the
/// person's.
macro_rules! library_hosts {
    () => {
        "https://cdn.plot.ly https://cdn.jsdelivr.net https://unpkg.com \
         https://cdnjs.cloudflare.com https://cdn.bokeh.org https://code.jquery.com"
    };
}
/// The hosts a live output may show images of and nothing else: map tiles
/// (folium's own two kinds of map).
macro_rules! tile_hosts {
    () => {
        "https://tile.openstreetmap.org https://*.basemaps.cartocdn.com"
    };
}
/// A live output's frame (`assets/live-frame-….html`; DESIGN, "Live
/// outputs"): opened only in a trusted library, at the person's act, one
/// at a time. Its scripts run there with no origin (`sandbox
/// allow-scripts`, also when opened on its own: no popup, no form, no top
/// navigation, no download, no dialog, no storage), inline ones too (an
/// output is HTML with inline scripts), and they may load scripts, styles
/// and fonts from the library hosts only and images from those and the
/// tile hosts; `'unsafe-eval'` (vega, which Altair's HTML loads, makes
/// functions from text: in a frame that runs inline scripts it allows
/// nothing more); no connection of any kind (`connect-src` falls back to
/// `'none'`: no fetch, no WebSocket, no beacon), no frame of another
/// address, nothing of this server (no `'self'`: the frame's address is
/// this server's).
const LIVE_CSP: &str = concat!(
    "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' ",
    library_hosts!(),
    "; style-src 'unsafe-inline' ",
    library_hosts!(),
    "; font-src data: ",
    library_hosts!(),
    "; img-src data: blob: ",
    library_hosts!(),
    " ",
    tile_hosts!(),
    "; base-uri 'none'; form-action 'none'; frame-ancestors 'self'"
);
/// What a live frame may not use whatever it asks (a frame of no origin
/// is given none of these unless its page allows it: this says so again).
const LIVE_PERMISSIONS: &str = "camera=(), microphone=(), geolocation=(), fullscreen=(), \
     clipboard-read=(), clipboard-write=(), display-capture=(), payment=(), usb=(), serial=(), \
     midi=(), screen-wake-lock=()";
/// A library's file opened on its own: whatever it is (an SVG with a
/// script, an HTML file), it runs in a sandbox with no origin.
const LIBRARY_CSP: &str = "sandbox; default-src 'none'; img-src 'self'; style-src 'unsafe-inline'";

/// Every request: the Tailscale login when one is required, else a
/// loopback host name; and headers for every answer.
async fn guard(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let allowed = match &state.allow_login {
        // Tailscale's login, and its name for this machine (or a loopback
        // name: the service's own checks) as the host
        Some(login) => {
            headers
                .get("tailscale-user-login")
                .is_some_and(|v| same_secret(v.as_bytes(), login.as_bytes()))
                && host.is_some_and(|h| {
                    is_loopback_host(h)
                        || state
                            .tailnet_name
                            .as_deref()
                            .is_some_and(|name| host_name(h).eq_ignore_ascii_case(name))
                })
        }
        // Without Tailscale the browser must have asked for a loopback
        // name: another site's name pointed at 127.0.0.1 (DNS rebinding)
        // would otherwise pass the `Origin` check as same-origin.
        None => host.is_some_and(is_loopback_host),
    };
    let mut res = if allowed && !frame_sent_itself(headers) {
        next.run(req).await
    } else {
        (StatusCode::FORBIDDEN, "forbidden\n").into_response()
    };
    headers_of_every_answer(&mut res);
    res
}

fn headers_of_every_answer(res: &mut Response) {
    let h = res.headers_mut();
    // no other site may embed what this server answers (an image, a
    // script, a library's file), whatever it is
    // (the Site view's frame's files say `cross-origin`: that frame has no
    // origin, and is given only what its capability grants; `site.rs`)
    h.entry(HeaderName::from_static("cross-origin-resource-policy"))
        .or_insert(HeaderValue::from_static("same-origin"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.entry(header::REFERRER_POLICY)
        .or_insert(HeaderValue::from_static("no-referrer"));
    // (the interface's built files say they may be kept: `ui.rs`)
    h.entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-cache"));
}

/// Whether a request is a frame's navigation that a document of no
/// origin, or of another site, made: a sealed frame (a live output's, the
/// figures') sending itself, or a frame of its own, to a page of this
/// server (DESIGN, "Live outputs"). The page's own frames are loaded by the
/// page (`same-origin`); nothing else of Panda's is ever framed. Refused,
/// so that nothing a live output does reaches this server's routes. A
/// browser that sends no `Sec-Fetch-*` (none of the three engines today)
/// is not refused.
fn frame_sent_itself(headers: &HeaderMap) -> bool {
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    matches!(
        text("sec-fetch-dest"),
        Some("iframe" | "frame" | "embed" | "object" | "fencedframe")
    ) && matches!(text("sec-fetch-site"), Some("cross-site" | "same-site"))
}

/// The name in a `Host` header, without its port.
fn host_name(host: &str) -> &str {
    match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    }
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host_name(host), "localhost" | "127.0.0.1" | "::1")
}

/// Accepted only from the page this server served: the `Origin`'s host
/// and port are the `Host` (DESIGN, "Security rules").
async fn websocket(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "cross-origin WebSocket refused\n").into_response();
    }
    upgrade.on_upgrade(move |socket| ws::serve(socket, state))
}

/// Whether a request comes from the page this server served: its
/// `Origin`'s host and port are the `Host`. (A browser sends `Origin` with
/// every WebSocket and every `POST`, so another site's page, or a form of
/// it, is refused.)
fn same_origin(headers: &HeaderMap) -> bool {
    let text = |name| {
        headers
            .get(name)
            .and_then(|v: &HeaderValue| v.to_str().ok())
    };
    match (text(header::ORIGIN), text(header::HOST)) {
        (Some(origin), Some(host)) => origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
            .is_some_and(|o| o.eq_ignore_ascii_case(host)),
        _ => false,
    }
}

/// An answer of `POST /attach`: `{"path": …}`, or `{"code": …, "message":
/// …}` with a status that says the kind of refusal.
fn attach_answer(result: Result<String, (ErrorCode, String)>) -> Response {
    match result {
        Ok(path) => axum::Json(serde_json::json!({ "path": path })).into_response(),
        Err((code, message)) => {
            let status = match code {
                ErrorCode::NotFound => StatusCode::NOT_FOUND,
                ErrorCode::Exists => StatusCode::CONFLICT,
                ErrorCode::OutsideLibrary | ErrorCode::Alone | ErrorCode::ReadOnly => {
                    StatusCode::FORBIDDEN
                }
                ErrorCode::Io => StatusCode::INTERNAL_SERVER_ERROR,
                _ => StatusCode::BAD_REQUEST,
            };
            let body = serde_json::json!({ "code": code, "message": message });
            (status, axum::Json(body)).into_response()
        }
    }
}

/// `POST /attach?note=PATH&name=NAME`: an image pasted or dropped into the
/// note `PATH`, its bytes the request's body; `NAME`, optional, the page's
/// suggestion (a dropped file's name). The core decides where it goes and
/// its name (DESIGN, "Images pasted or dropped"). Its own request, not a
/// message of the WebSocket: the bytes travel as they are, and typing and
/// the socket's checks never wait behind a large image.
async fn attach(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    body: axum::body::Body,
) -> Response {
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "cross-origin request refused\n").into_response();
    }
    let Some(note) = query.get("note").cloned() else {
        return attach_answer(Err((ErrorCode::BadRequest, "which note?".to_string())));
    };
    let name = query.get("name").cloned().filter(|n| !n.is_empty());
    let too_large = || {
        let body =
            serde_json::json!({ "code": ErrorCode::BadRequest, "message": images::too_large() });
        (StatusCode::PAYLOAD_TOO_LARGE, axum::Json(body)).into_response()
    };
    let said = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if said.is_some_and(|n| n > IMAGE_MAX as u64) {
        let _ = tokio::time::timeout(UPLOAD_TIME, up_to(body, 0)).await;
        return too_large();
    }
    // (a place among the uploads before the bytes are read)
    let Ok(_place) = state.uploads.acquire().await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    // (and a bound on how long a place is held: a sender that stalls
    // must not keep the others waiting for ever)
    let Ok(read) = tokio::time::timeout(UPLOAD_TIME, up_to(body, IMAGE_MAX)).await else {
        let body = serde_json::json!({
            "code": ErrorCode::BadRequest,
            "message": "the image took too long to arrive",
        });
        return (StatusCode::REQUEST_TIMEOUT, axum::Json(body)).into_response();
    };
    let Some(bytes) = read else {
        return too_large();
    };
    let docs = state.docs.clone();
    let made = tokio::task::spawn_blocking(move || docs.attach(&note, name.as_deref(), &bytes))
        .await
        .unwrap_or_else(|_| Err((ErrorCode::Io, "the request stopped".to_string())));
    attach_answer(made)
}

/// The body's bytes, `None` past `max` (or cut short). What is past it is
/// still read, and dropped, up to four times the largest image: a
/// connection closed on bytes not read is reset, and the answer lost with
/// it before the sender reads it (always on Windows).
async fn up_to(body: axum::body::Body, max: usize) -> Option<Vec<u8>> {
    use futures_util::StreamExt;
    let mut pieces = body.into_data_stream();
    let (mut bytes, mut seen) = (Vec::new(), 0);
    while let Some(piece) = pieces.next().await {
        let piece = piece.ok()?;
        seen += piece.len();
        if seen <= max {
            bytes.extend_from_slice(&piece);
        } else if seen > 4 * IMAGE_MAX {
            return None;
        } else {
            bytes = Vec::new();
        }
    }
    (seen <= max).then_some(bytes)
}

fn content_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "wasm" => "application/wasm",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "md" | "markdown" | "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// The file at `path`, streamed in chunks of [`CHUNK`] bytes: a large file
/// of the library is never read whole into memory.
async fn file_response(path: &Path, csp: Option<&'static str>) -> Response {
    let opened = match tokio::fs::File::open(path).await {
        Ok(file) => file.metadata().await.map(|m| (file, m.len())),
        Err(e) => Err(e),
    };
    match opened {
        Ok((file, len)) => {
            // (its length as it was when opened: no more is sent, so that
            // the length said is never exceeded if the file grows)
            use tokio::io::AsyncReadExt;
            let chunks = futures_util::stream::try_unfold(file.take(len), |mut file| async move {
                let mut buf = vec![0; CHUNK];
                let n = file.read(&mut buf).await?;
                if n == 0 {
                    return Ok::<_, std::io::Error>(None);
                }
                buf.truncate(n);
                Ok(Some((axum::body::Bytes::from(buf), file)))
            });
            let mut res = axum::body::Body::from_stream(chunks).into_response();
            let h = res.headers_mut();
            h.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(content_type(path)),
            );
            h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
            if let Some(csp) = csp {
                h.insert(
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static(csp),
                );
            }
            res
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn refusal(e: &PathError) -> Response {
    match e {
        PathError::Outside => StatusCode::FORBIDDEN.into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `GET /library/PATH`: a file of the library, read only, confined (rule 7).
async fn library_file(
    State(state): State<Arc<AppState>>,
    UrlPath(path): UrlPath<String>,
) -> Response {
    match state.docs.library().resolve(&path) {
        Ok(file) => file_response(&file, Some(LIBRARY_CSP)).await,
        Err(e) => refusal(&e),
    }
}

/// `GET /output/PATH?cell=N&output=M&type=png&hash=H`: an image of the
/// outputs of the notebook `PATH` (added 2026-11-27; DESIGN, "Notebooks in
/// the editor"), read only, from the notebook as the core holds it (it
/// must be open): only when its cell `N`'s output `M` is there with the
/// hash `H` and has an image of that type, one of `png`, `jpeg`, `gif`,
/// `webp`, `svg` (served as an image's type only, so that it can only ever
/// be an image), or `plotly`, a plotly figure's JSON (as its own type,
/// `application/vnd.plotly.v1+json`, which no browser runs or shows as a
/// page: the page fetches it for its sealed frame to draw; 2026-11-28,
/// DESIGN, "Plotly figures as pictures"), with the library's files' headers
/// (a sandbox), and kept by the browser for good: the hash names its
/// bytes.
async fn output_image(
    State(state): State<Arc<AppState>>,
    UrlPath(path): UrlPath<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let number = |k: &str| query.get(k).and_then(|v| v.parse::<usize>().ok());
    let (Some(cell), Some(output), Some(mime), Some(hash)) = (
        number("cell"),
        number("output"),
        query
            .get("type")
            .and_then(|t| panda_core::shown::output_type(t)),
        query.get("hash").cloned(),
    ) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let file = match state.docs.library().resolve_document(&path) {
        Ok((file, panda_core::Kind::Notebook)) => file,
        Ok(_) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return refusal(&e),
    };
    let docs = state.docs.clone();
    let image =
        tokio::task::spawn_blocking(move || docs.output_image(&file, cell, output, mime, &hash))
            .await
            .ok()
            .flatten();
    let Some(bytes) = image else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut res = axum::body::Body::from(bytes).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(LIBRARY_CSP),
    );
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    res
}

/// `GET /tree/PATH`: the open note's blocks as pandoc's JSON, a line for
/// each piece of its last rendering, whose version is in `x-panda-version`
/// (DESIGN, "Filters in the preview"): what the page's filters are given.
/// Asked for once when a note is opened; then typing sends what changed.
async fn note_trees(
    State(state): State<Arc<AppState>>,
    UrlPath(path): UrlPath<String>,
    headers: HeaderMap,
) -> Response {
    let file = match state.docs.library().resolve_document(&path) {
        Ok((file, _)) => file,
        Err(e) => return refusal(&e),
    };
    let docs = state.docs.clone();
    let gzip = ui::accepts_gzip(&headers);
    let made = tokio::task::spawn_blocking(move || {
        let (version, trees) = docs.trees(&file)?;
        // (five times the size of the HTML, and a tenth when compressed)
        Some(match gzip.then(|| ui::gzipped(trees.as_bytes())) {
            Some(Ok(z)) => (version, true, z),
            _ => (version, false, trees.into_bytes()),
        })
    });
    let Some((version, zipped, bytes)) = made.await.ok().flatten() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut res = axum::body::Body::from(bytes).into_response();
    let h = res.headers_mut();
    if zipped {
        h.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(LIBRARY_CSP),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        HeaderName::from_static("x-panda-version"),
        HeaderValue::from(version),
    );
    res
}

/// `GET /live/PATH?cell=N&hash=H`: what a live opening of the cell `N` of
/// the open notebook `PATH` hands its frame (2026-11-28; DESIGN, "Live
/// outputs"), as JSON (`{"before": [...], "outputs": [...]}`, each
/// `{"mime", "text"}`): only in a trusted library (else 403, the core's
/// gate asked before anything is read), only when that cell has an output
/// of that hash that brings its own scripts, only to the page itself (a
/// request another document made is refused), within `LIVE_MAX` (else 413,
/// its size said), never kept by the browser.
async fn live_output(
    State(state): State<Arc<AppState>>,
    UrlPath(path): UrlPath<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    // (the page's own `fetch`; a browser that says nothing is an old one,
    // or not a browser)
    if headers
        .get("sec-fetch-site")
        .is_some_and(|v| v.as_bytes() != b"same-origin")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let (Some(cell), Some(hash)) = (
        query.get("cell").and_then(|v| v.parse::<usize>().ok()),
        query.get("hash").cloned(),
    ) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let file = match state.docs.library().resolve_document(&path) {
        Ok((file, panda_core::Kind::Notebook)) => file,
        Ok(_) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => return refusal(&e),
    };
    let docs = state.docs.clone();
    let live = tokio::task::spawn_blocking(move || docs.live(&file, cell, &hash)).await;
    let json = |status: StatusCode, body: serde_json::Value| {
        let mut res = (status, axum::Json(body)).into_response();
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        res.headers_mut().insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(LIBRARY_CSP),
        );
        res
    };
    match live {
        Ok(Ok(Some(live))) => {
            let bytes = live.bytes();
            if bytes > panda_core::notebook::LIVE_MAX {
                return json(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    serde_json::json!({ "code": "large", "bytes": bytes, "max": panda_core::notebook::LIVE_MAX }),
                );
            }
            json(StatusCode::OK, serde_json::json!(live))
        }
        Ok(Err((_, message))) => json(
            StatusCode::FORBIDDEN,
            serde_json::json!({ "code": "restricted", "message": message }),
        ),
        Ok(Ok(None)) | Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `GET /` and the interface's files.
async fn ui_file(
    State(state): State<Arc<AppState>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    state.ui.answer(&method, &uri, &headers).await
}

/// The built interface (`ui/dist`), as it is sent: of a server, and of the
/// near end of a library over SSH (`remote`), which has no library of its
/// own.
struct Interface {
    root: PathBuf,
    files: ui::Cache,
}

impl Interface {
    /// (A folder that is missing is allowed: its files answer 404.)
    fn new(root: PathBuf) -> Interface {
        Interface {
            root: real(&root).unwrap_or(root),
            files: ui::Cache::default(),
        }
    }

    async fn answer(&self, method: &Method, uri: &Uri, headers: &HeaderMap) -> Response {
        if *method != Method::GET && *method != Method::HEAD {
            return StatusCode::METHOD_NOT_ALLOWED.into_response();
        }
        let rel = match uri.path().trim_start_matches('/') {
            "" => "index.html",
            rel => rel,
        };
        let csp = match rel {
            "index.html" => Some(PAGE_CSP),
            "connect.html" => Some(CONNECT_CSP),
            "preview.html" => Some(PREVIEW_CSP),
            rel if is_figure_frame(rel) => Some(FRAME_CSP),
            rel if is_live_frame(rel) => Some(LIVE_CSP),
            rel if is_runner_frame(rel) => Some(RUNNER_CSP),
            _ => None,
        };
        match library::confine(&self.root, rel) {
            Ok(file) => {
                let file_type = content_type(&file);
                let mut res = ui::respond(&self.files, file, rel, file_type, csp, headers).await;
                if is_live_frame(rel) {
                    res.headers_mut().insert(
                        HeaderName::from_static("permissions-policy"),
                        HeaderValue::from_static(LIVE_PERMISSIONS),
                    );
                    // reached by a loopback name, the origin only, never the
                    // path (which can hold the secret path): it says nothing,
                    // and OpenStreetMap's tile server refused Firefox's
                    // requests that named no page (folium's maps); reached by any other
                    // name (the tailnet's: a private name), nothing, as every
                    // other answer (`guard`, which keeps what is set here)
                    let loopback = headers
                        .get(header::HOST)
                        .and_then(|h| h.to_str().ok())
                        .is_some_and(is_loopback_host);
                    res.headers_mut().insert(
                        header::REFERRER_POLICY,
                        HeaderValue::from_static(if loopback {
                            "strict-origin"
                        } else {
                            "no-referrer"
                        }),
                    );
                }
                res
            }
            Err(e) => refusal(&e),
        }
    }
}

#[cfg(test)]
mod lock_tests {
    use super::*;

    #[test]
    fn a_librarys_lock_ends_with_its_server_whatever_still_has_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let lock = lock_folder(dir.path()).unwrap().unwrap();
        // (as a process this one starts has it, until its program runs)
        let childs = lock.file.as_ref().unwrap().try_clone().unwrap();
        assert!(lock_folder(dir.path()).is_err());
        drop(lock);
        assert!(lock_folder(dir.path()).is_ok());
        drop(childs);
    }
}
