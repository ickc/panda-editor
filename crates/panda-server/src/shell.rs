//! What a window around the server needs (the macOS application,
//! `crates/panda-app`, and the iOS one, `crates/panda-ios`; DESIGN, "The
//! macOS application", "The iOS application"), in plain Rust so
//! that it is tested here: the server started inside the application's
//! process on a free loopback port under a new secret path, and stopped
//! with what is not on disk saved; where an address the page asks for
//! goes; the keys the application's menus take; the one line the
//! application tells a page by; the notes a window makes and the Drafts
//! server lets go; and the list of folders opened recently.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use panda_core::keymap::KeyBlock;
use panda_core::paths::real;
use panda_core::protocol::{ErrorCode, FileManager};
use panda_core::settings;
use serde_json::{Value, json};

use crate::docs::Rechecked;
use crate::host::{Host, HostLibrary};
use crate::{AppState, Config, Coordination, DEBOUNCE, Lone, Own, open};
use panda_core::protocol::LibraryKind;

/// A server running in this process, on its own runtime.
pub struct Running {
    /// `http://127.0.0.1:PORT/SECRET/`: the page, and every address of
    /// this server, are under it.
    base: String,
    /// The note asked for, as the address's `#fragment` (or empty).
    fragment: String,
    library: PathBuf,
    /// A file opened alone ([`start_lone`]).
    lone: bool,
    /// The Drafts library ([`start_drafts`]): its empty drafts let go.
    drafts: bool,
    /// The loopback port it listens on, and the task that serves it (made
    /// again by [`Running::listen_again`]).
    port: u16,
    serving: Mutex<Option<tokio::task::JoinHandle<io::Result<()>>>>,
    state: Option<Arc<AppState>>,
    /// The near end of another computer's library ([`start_remote`]).
    #[cfg(feature = "remote")]
    near: Option<Arc<crate::remote::Near>>,
    runtime: Option<tokio::runtime::Runtime>,
}

/// Why a server did not start: the folder (it cannot be read, another
/// server holds it, …), or the server itself (no loopback port to listen
/// on, no runtime): not the folder's fault, and said differently.
#[derive(Debug)]
pub enum StartError {
    Folder(io::Error),
    Server(io::Error),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::Folder(e) => write!(f, "{e}"),
            StartError::Server(e) => write!(
                f,
                "the server inside Panda could not start on this computer’s loopback \
                 address: {e}"
            ),
        }
    }
}

impl std::error::Error for StartError {}

/// How the applications' libraries sync (DESIGN, "Git in Panda", "Panda's
/// own SSH"), chosen once by the application at its start: Panda's
/// own SSH, one for the process (its key, its known hosts), shared by
/// every library's server. Not chosen: the libraries do not sync.
static SYNC: std::sync::OnceLock<crate::git::SyncBy> = std::sync::OnceLock::new();

/// The applications' choice of how their libraries sync ([`SYNC`]): the
/// first call holds.
pub fn sync_by(by: crate::git::SyncBy) {
    let _ = SYNC.set(by);
}

/// Panda's own SSH, where the libraries sync with it: what opens another
/// computer's library too, with the same key and the same known hosts.
#[cfg(all(feature = "remote", feature = "own-ssh"))]
pub fn own_ssh() -> Option<crate::remote::OwnSsh> {
    SYNC.get()?.own_ssh().cloned()
}

/// Starts a server for `path` (a folder, or a note of one: as `panda
/// open`), on 127.0.0.1 and a free port, under a secret path of 128 random
/// bits made for this run. `ui` is the built interface; `settings` the
/// person's settings file; `host` what the application does for the
/// page's library switcher (DESIGN, "The library switcher"; `None`: the
/// page shows the library's name only).
pub fn start(
    path: &Path,
    data: PathBuf,
    ui: PathBuf,
    settings: Option<PathBuf>,
    host: Option<Arc<dyn Host>>,
) -> Result<Running, StartError> {
    start_coordinated(path, data, ui, settings, host, None)
}

/// [`start`], every read and write of the library's notes through the
/// system's file coordination when `coordination` is given (DESIGN,
/// "Coordinated reads and saves": the iOS application's folders picked by
/// the person); `None` is [`start`] exactly.
pub fn start_coordinated(
    path: &Path,
    data: PathBuf,
    ui: PathBuf,
    settings: Option<PathBuf>,
    host: Option<Arc<dyn Host>>,
    coordination: Option<Coordination>,
) -> Result<Running, StartError> {
    let (library, note) = open::library_and_note(path).map_err(StartError::Folder)?;
    // a folder that cannot be listed is refused here, not served empty (in
    // macOS's sandbox: a folder the person did not choose)
    std::fs::read_dir(&library).map_err(|e| {
        StartError::Folder(io::Error::new(
            e.kind(),
            format!("{}: {e}", library.display()),
        ))
    })?;
    let fragment = note.as_deref().map(open::fragment).unwrap_or_default();
    run(
        library,
        fragment,
        data,
        ui,
        settings,
        None,
        None,
        None,
        host,
        coordination,
        false,
    )
}

/// How long a draft no page follows waits before it is let go when it is
/// empty ([`start_drafts`]): a page loaded again, or a connection made
/// again, follows its notes again well within it (DESIGN, "Windows, tabs
/// and drafts": measured).
pub const DRAFT_IDLE: Duration = Duration::from_secs(10);

/// Starts the server of the Drafts folder `folder` (the macOS application's
/// own library of new notes), as [`start`] starts one for any folder, with
/// one rule more (DESIGN, "Windows, tabs and drafts"): a note a page
/// followed and let go of (its tab closed, its window closed) that no
/// page has followed again for `idle` ([`DRAFT_IDLE`]), and that is empty
/// once saved, goes to the library's trash (`Docs::let_go_empty`); and at
/// the server's stop, every note a page followed, empty once saved. Only
/// this library's notes; never one with any text, never one a page
/// follows. And it shows the person's settings file (`settings`) and the
/// keymap beside it at its root, by their names (DESIGN, "The person's
/// settings file": Settings… opens it here; `Library::with_own`), their
/// saves' temporary files made in `temporary` (Panda's own folder, on
/// the same disk).
pub fn start_drafts(
    folder: &Path,
    data: PathBuf,
    ui: PathBuf,
    settings: Option<PathBuf>,
    idle: Duration,
    temporary: PathBuf,
    host: Option<Arc<dyn Host>>,
) -> Result<Running, StartError> {
    std::fs::read_dir(folder).map_err(|e| {
        StartError::Folder(io::Error::new(
            e.kind(),
            format!("{}: {e}", folder.display()),
        ))
    })?;
    let library = real(folder).map_err(StartError::Folder)?;
    // (at the first launch nothing has made the settings' folder)
    if let Some(folder) = settings.as_deref().and_then(Path::parent) {
        std::fs::create_dir_all(folder).map_err(StartError::Folder)?;
    }
    let own = settings.as_ref().map(|s| Own {
        files: own_files(s),
        temporary,
    });
    run(
        library,
        String::new(),
        data,
        ui,
        settings,
        None,
        Some(idle),
        own,
        host,
        None,
        false,
    )
}

/// Starts a server for the Markdown file `file` opened alone, with no
/// folder around it (DESIGN, "A file opened alone": in the sandbox, a file
/// the system gave without its folder), as [`start`] starts one for a
/// folder. Nothing in its folder is read or written but the file itself;
/// `lone` names Panda's own folders for what cannot go beside it.
/// [`Running::library`] is then the file's canonical path.
pub fn start_lone(
    file: &Path,
    data: PathBuf,
    ui: PathBuf,
    settings: Option<PathBuf>,
    lone: Lone,
    host: Option<Arc<dyn Host>>,
) -> Result<Running, StartError> {
    start_lone_coordinated(file, data, ui, settings, lone, host, None)
}

/// [`start_lone`], the file's reads and saves through the system's file
/// coordination when `coordination` is given (DESIGN, "A file opened
/// alone", on iOS: a file given by the Files app's "Open in…"); its saves'
/// temporaries then in `coordination`'s folder; `None` is [`start_lone`]
/// exactly.
pub fn start_lone_coordinated(
    file: &Path,
    data: PathBuf,
    ui: PathBuf,
    settings: Option<PathBuf>,
    lone: Lone,
    host: Option<Arc<dyn Host>>,
    coordination: Option<Coordination>,
) -> Result<Running, StartError> {
    let file = real(file).map_err(|e| {
        StartError::Folder(io::Error::new(e.kind(), format!("{}: {e}", file.display())))
    })?;
    let fragment = file
        .file_name()
        .and_then(|n| n.to_str())
        .map(open::fragment)
        .unwrap_or_default();
    run(
        file,
        fragment,
        data,
        ui,
        settings,
        Some(lone),
        None,
        None,
        host,
        coordination,
        false,
    )
}

/// Starts the server of Panda's manual, laid out in `folder` (DESIGN, "The
/// manual": `manual::lay_out`), as [`start`] starts one for any folder,
/// read only: every write is refused, nothing is made in it.
pub fn start_manual(
    folder: &Path,
    data: PathBuf,
    ui: PathBuf,
    settings: Option<PathBuf>,
    host: Option<Arc<dyn Host>>,
) -> Result<Running, StartError> {
    let library = real(folder).map_err(|e| {
        StartError::Folder(io::Error::new(
            e.kind(),
            format!("{}: {e}", folder.display()),
        ))
    })?;
    run(
        library,
        String::new(),
        data,
        ui,
        settings,
        None,
        None,
        None,
        host,
        None,
        true,
    )
}

/// The person's own files the Drafts library shows: the settings file
/// and the keymap beside it (`keymap::FILE_NAME`).
pub fn own_files(settings: &Path) -> Vec<PathBuf> {
    vec![
        settings.to_path_buf(),
        settings.with_file_name(panda_core::keymap::FILE_NAME),
    ]
}

/// The server of [`start`], [`start_lone`] and [`start_drafts`] (`drafts`:
/// the idle time of its rule; `own`: its person's own files).
#[allow(clippy::too_many_arguments)]
fn run(
    library: PathBuf,
    fragment: String,
    data: PathBuf,
    ui: PathBuf,
    settings: Option<PathBuf>,
    lone: Option<Lone>,
    drafts: Option<Duration>,
    own: Option<Own>,
    host: Option<Arc<dyn Host>>,
    coordination: Option<Coordination>,
    read_only: bool,
) -> Result<Running, StartError> {
    let is_lone = lone.is_some();
    let manager = host.as_ref().and_then(|h| h.file_manager());
    let secret = settings::random_id().map_err(StartError::Server)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("panda-server")
        .build()
        .map_err(StartError::Server)?;
    // the loopback address only (DESIGN, "Security rules"), before the
    // folder is opened
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind(SocketAddr::from((
            Ipv4Addr::LOCALHOST,
            0,
        ))))
        .map_err(StartError::Server)?;
    let port = listener.local_addr().map_err(StartError::Server)?.port();
    let state = runtime
        .block_on(async {
            AppState::new(Config {
                library: library.clone(),
                data,
                ui,
                allow_login: None,
                tailnet_name: None,
                secret: Some(secret.clone()),
                debounce: DEBOUNCE,
                watch: true,
                settings,
                memory: true,
                shell_keys: [keys(is_lone), place_keys(manager)].concat(),
                lone,
                own,
                // (the application trusts no folder by its own word, its
                // Drafts neither: the list in the data folder decides)
                trusted: false,
                host,
                coordination,
                read_only,
                // (the person is at the device: Commit… by hand;
                // DESIGN, "Git in Panda", decision 5 is the server build's)
                git: !read_only,
                application: true,
                // (as the application chose at its start: Panda's own SSH;
                // none chosen, none)
                sync: if read_only { None } else { SYNC.get().cloned() },
            })
        })
        .map_err(StartError::Folder)?;
    let serving = runtime.spawn(crate::serve(listener, state.clone()));
    if let Some(idle) = drafts {
        let docs = state.docs.clone();
        runtime.spawn(async move {
            // (a second at most past the idle time)
            let mut tick = tokio::time::interval(idle.min(Duration::from_secs(1)));
            loop {
                tick.tick().await;
                let docs = docs.clone();
                let gone = tokio::task::spawn_blocking(move || docs.let_go_empty(Some(idle)))
                    .await
                    .unwrap_or_default();
                for path in gone {
                    eprintln!("panda: the empty draft {path} was let go");
                }
            }
        });
    }
    Ok(Running {
        base: format!("http://127.0.0.1:{port}/{secret}/"),
        fragment,
        library: state.docs.library().home(),
        lone: is_lone,
        drafts: drafts.is_some(),
        port,
        serving: Mutex::new(Some(serving)),
        state: Some(state),
        #[cfg(feature = "remote")]
        near: None,
        runtime: Some(runtime),
    })
}

/// The keys of the application's page (DESIGN, "The macOS application",
/// "Tabs inside one page"), before the person's keymap. Cmd-S is bound to
/// nothing, so that the web view leaves it to the system, which gives it to
/// File > Save (elsewhere it is the page's `note.save`, which does nothing:
/// typing is saved as it is typed; File > Save asks where a draft goes).
/// The tabs' keys, which a browser keeps for its own tabs, are
/// the page's here: Cmd-W `tab.close`, Cmd-T `tab.new`, Ctrl-Tab and
/// Cmd-Shift-] the next tab, Ctrl-Shift-Tab and Cmd-Shift-[ the one
/// before, Cmd-Shift-T `tab.reopen` (the tab closed last: VS Code's key,
/// and every browser's for its own closed tabs). A page command that does nothing leaves its key (`keymap.ts`):
/// Cmd-W closes the last tab too (the window stays, empty),
/// and with no tab goes on to File > Close Tab, which closes
/// the window; the others with one tab to the system (macOS's own tabs,
/// the libraries; Ctrl-Tab and Ctrl-Shift-Tab are taken by the
/// application before the web view since 2026-12-01 and given to the page
/// as `ToPage::NextTab` and `PreviousTab`: DESIGN, "The menu bar"). A
/// file opened alone (`lone`) has one note and nothing
/// else to open: Cmd-W is not the page's there, so File > Close Tab closes
/// its window at once. Ctrl-R is the library switcher's
/// (`library.switch`: VS Code's Open Recent key, on every platform; DESIGN,
/// "The library switcher"), which a browser keeps for reloading the page;
/// so it keeps Cmd-R and F5, which refresh the preview here (`view.refresh`:
/// DESIGN, "Included files and CSV tables").
/// Cmd-1 to Cmd-8 show the tab of that number and Cmd-9 the last
/// (`tab.show_last`): Safari's, Chrome's and Firefox's rule for their own
/// tabs, which keep the keys in a browser (Ctrl-1 to
/// Ctrl-9, VS Code's, stay the page's: `keymap.ts`).
/// The others the menus take (Cmd-N, Cmd-O, Shift-Cmd-W, Cmd-Q) the page
/// does not bind.
pub fn keys(lone: bool) -> Vec<KeyBlock> {
    let bind = |key: &str, command: Option<&str>| (key.to_string(), command.map(str::to_string));
    vec![KeyBlock {
        context: None,
        bindings: [
            bind("secondary-s", None),
            bind("secondary-w", (!lone).then_some("tab.close")),
            bind("secondary-t", Some("tab.new")),
            bind("ctrl-tab", Some("tab.next")),
            bind("ctrl-shift-tab", Some("tab.previous")),
            bind("secondary-shift-]", Some("tab.next")),
            bind("secondary-shift-[", Some("tab.previous")),
            bind("secondary-shift-t", Some("tab.reopen")),
            bind("ctrl-r", Some("library.switch")),
            bind("cmd-r", Some("view.refresh")),
            bind("f5", Some("view.refresh")),
            bind("secondary-1", Some("tab.show_1")),
            bind("secondary-2", Some("tab.show_2")),
            bind("secondary-3", Some("tab.show_3")),
            bind("secondary-4", Some("tab.show_4")),
            bind("secondary-5", Some("tab.show_5")),
            bind("secondary-6", Some("tab.show_6")),
            bind("secondary-7", Some("tab.show_7")),
            bind("secondary-8", Some("tab.show_8")),
            bind("secondary-9", Some("tab.show_last")),
        ]
        .into(),
    }]
}

/// The keys of a file's place (DESIGN, "A file's place on the computer")
/// where the application shows files in `manager`: VS Code's on that system,
/// where they are free. (On Windows Ctrl-Alt is AltGr, which types letters,
/// so they are Shift-Alt's; VS Code's for the relative path there begins
/// with Ctrl-K, which makes a link here: none.)
pub fn place_keys(manager: Option<FileManager>) -> Vec<KeyBlock> {
    let keys: &[(&str, &str)] = match manager {
        None => return Vec::new(),
        Some(FileManager::Explorer) => &[
            ("shift-alt-r", "files.reveal"),
            ("shift-alt-c", "files.copy_path"),
        ],
        Some(FileManager::Finder | FileManager::Other) => &[
            ("secondary-alt-r", "files.reveal"),
            ("secondary-alt-c", "files.copy_path"),
            ("secondary-shift-alt-c", "files.copy_relative_path"),
        ],
    };
    let bindings = keys
        .iter()
        .map(|(key, command)| (key.to_string(), Some(command.to_string())))
        .collect();
    vec![KeyBlock {
        context: None,
        bindings,
    }]
}

/// What a Linux desktop's file manager is told to show `path` (absolute)
/// selected in its folder: the body of the freedesktop convention's
/// `org.freedesktop.FileManager1.ShowItems`, the files' addresses and a
/// startup identifier (none). Each byte of the path that is not a letter, a
/// digit or one of `-._~/` is percent-encoded, so nothing in a name is read
/// as part of the address.
#[cfg(unix)]
pub fn show_items(path: &Path) -> (Vec<String>, String) {
    use std::fmt::Write;
    use std::os::unix::ffi::OsStrExt;
    let mut uri = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            uri.push(char::from(b));
        } else {
            let _ = write!(uri, "%{b:02X}");
        }
    }
    (vec![uri], String::new())
}

/// `path` named under `root` (canonical), when it is in the library by
/// some name: as given, or with its symbolic links resolved (iOS's `/var`
/// is `/private/var`; the file presenter's addresses may use either). A
/// path that is gone has the nearest folder above it that is there
/// resolved.
fn inside(root: &Path, path: &Path) -> Option<PathBuf> {
    if path.starts_with(root) {
        return Some(path.to_path_buf());
    }
    let mut there = path;
    let mut rest = Vec::new();
    loop {
        if let Ok(there) = real(there) {
            let mut p = there;
            p.extend(rest.iter().rev());
            return p.starts_with(root).then_some(p);
        }
        rest.push(there.file_name()?);
        there = there.parent()?;
    }
}

/// What the application tells a page (DESIGN, "Tabs inside one page",
/// "The menu bar"): a page's command of a fixed few (New Tab, Close
/// Tab, and the commands the menus name), or a note of its library to
/// open in a new tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToPage<'a> {
    /// File > New Tab: `tab.new` (quick open, its choice in a new tab).
    NewTab,
    /// File > Close Tab: `tab.close`.
    CloseTab,
    /// Ctrl-Tab, which the application takes before the web view:
    /// `tab.next` (left with one file tab: macOS's next tab, the next
    /// library).
    NextTab,
    /// Ctrl-Shift-Tab: `tab.previous`.
    PreviousTab,
    /// File > Save in a window whose notes have their place: `note.save`,
    /// which formats the note when `format_on_save` is on (DESIGN,
    /// "Formatting"), and else does nothing.
    Save,
    /// A page's command its menu item names (`menubar::commands`: the
    /// table's, and no other; any other name is told nothing).
    Command(&'a str),
    /// A note of the page's library (its path there) asked for from
    /// outside the page (the Finder, the Dock, File > Open…, New Note):
    /// opened in a new tab, with the cursor in it; a note open already
    /// shows its tab.
    Open(&'a str),
}

/// The one line evaluated in a page to tell it `what`: an event,
/// `panda-app`, dispatched on its window, whose `detail` is
/// `{"command": NAME}` or `{"open": PATH}`, made by `serde_json` from
/// this fixed vocabulary, so a path is a JSON string, never code (and the
/// two line separators JSON leaves bare are escaped too). Its value is
/// whether no listener took the event (it is cancelable: the page's
/// listener prevents its default when it did what was asked), `!!` making
/// it a boolean whatever a script of the page put in `dispatchEvent`'s
/// place (the web view's answer is read as JSON: [`left_by_page`]).
pub fn to_page(what: ToPage<'_>) -> String {
    let detail = match what {
        ToPage::NewTab => json!({ "command": "tab.new" }),
        ToPage::CloseTab => json!({ "command": "tab.close" }),
        ToPage::NextTab => json!({ "command": "tab.next" }),
        ToPage::PreviousTab => json!({ "command": "tab.previous" }),
        ToPage::Save => json!({ "command": "note.save" }),
        ToPage::Open(path) => json!({ "open": path }),
        ToPage::Command(name) if crate::menubar::is_command(name) => json!({ "command": name }),
        // (not the menus': nothing is asked, and nothing is left)
        ToPage::Command(_) => return "false".into(),
    };
    let detail = detail
        .to_string()
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    format!(
        "!!window.dispatchEvent(new CustomEvent(\"panda-app\", {{ detail: {detail}, cancelable: true }}))"
    )
}

/// Whether the page left what [`to_page`]'s line asked (no listener took
/// it), from the web view's answer, the line's value as JSON: `true`
/// only; anything else (`false`, nothing: an exception, a page not loaded)
/// is not. Close Tab on the last tab is left: the window closes.
pub fn left_by_page(answer: &str) -> bool {
    answer.trim() == "true"
}

/// The name of a new note: `Untitled.md`, then `Untitled 2.md`, ….
fn untitled(n: usize) -> String {
    if n <= 1 {
        "Untitled.md".into()
    } else {
        format!("Untitled {n}.md")
    }
}

/// The page of "Open Remote…", under a [`Running::base`] of
/// [`start_remote`]'s.
#[cfg(feature = "remote")]
pub const CONNECT_PAGE: &str = "connect.html";

/// "Open Remote…" (DESIGN, "A library over SSH", "In the applications"): the
/// near end of a library of another computer, with its page
/// ([`CONNECT_PAGE`]) to ask which; `setup.events` hears when it is open.
/// The library is the other computer's: what needs it here
/// ([`Running::new_note`] and the like) says that it is not.
#[cfg(feature = "remote")]
pub fn start_remote(setup: crate::remote::Setup) -> Result<Running, StartError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("panda-remote")
        .build()
        .map_err(StartError::Server)?;
    let at = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind(at))
        .map_err(StartError::Server)?;
    let port = listener.local_addr().map_err(StartError::Server)?.port();
    let ui = setup.ui.clone();
    let own = {
        let _in = runtime.enter();
        let (settings, host) = (setup.settings.clone(), setup.host.clone());
        let mut own = crate::remote::Own::new(settings, Some(&setup.data), keys(false), host);
        own.asks_here = setup.one_window;
        own
    };
    let near = crate::remote::Window::new(setup, port).and_then(|(window, acts)| {
        let window = Some(Arc::new(window));
        Ok((crate::remote::Near::new(ui, own, window)?, acts))
    });
    let (near, acts) = near.map_err(StartError::Server)?;
    let near = Arc::new(near);
    let base = format!("http://127.0.0.1:{port}/{}/", near.secret);
    let kept = near.clone();
    runtime.spawn(async move {
        if let Some(window) = &kept.window {
            window.run(&kept, acts).await;
        }
    });
    let serving = runtime.spawn(crate::remote::serve(listener, near.clone()));
    Ok(Running {
        base,
        fragment: String::new(),
        library: PathBuf::new(),
        lone: false,
        drafts: false,
        port,
        serving: Mutex::new(Some(serving)),
        state: None,
        near: Some(near),
        runtime: Some(runtime),
    })
}

impl Running {
    /// A new empty note at the library's root, `Untitled.md` or, when that
    /// is taken (in any case: the core's rules for names), `Untitled 2.md`
    /// and so on; its path in the library. (The macOS application's New
    /// Note, in its Drafts folder.)
    pub fn new_note(&self) -> Result<String, String> {
        let state = self.state.as_ref().ok_or("the server is stopped")?;
        for n in 1..=1000 {
            match state.docs.create(&untitled(n), "") {
                Ok(rel) => return Ok(rel),
                // (taken, or taken in another case: the only reasons an
                // untitled name is refused)
                Err((ErrorCode::Exists | ErrorCode::BadName, _)) => continue,
                Err((_, why)) => return Err(why),
            }
        }
        Err("a thousand untitled notes are there already".into())
    }

    /// The bytes of the note `rel` once what was typed in it is on disk:
    /// what Save As copies elsewhere.
    pub fn saved_bytes(&self, rel: &str) -> io::Result<Vec<u8>> {
        let state = self
            .state
            .as_ref()
            .ok_or_else(|| io::Error::other("the server is stopped"))?;
        state.docs.flush_all();
        let file = state
            .docs
            .library()
            .resolve_document(rel)
            .map_err(|e| io::Error::other(e.to_string()))?;
        panda_core::library::read_capped(&file.0)
    }

    /// Removes the note `rel` as the page's Remove does (the trash, its
    /// versions in the history): a draft once it is saved elsewhere.
    pub fn remove_note(&self, rel: &str) -> Result<String, String> {
        let state = self.state.as_ref().ok_or("the server is stopped")?;
        state.docs.remove(rel).map_err(|(_, why)| why)
    }

    /// Writes what is not on disk yet, now, and goes on serving: what the
    /// iOS application does when it leaves the screen, since iOS may
    /// suspend the process before a save's time has come (DESIGN, "The
    /// iOS application").
    pub fn flush(&self) {
        if let Some(state) = self.state.as_ref() {
            state.docs.flush_all();
        }
    }

    /// Looks at the library again, now, and goes on serving: every open
    /// note against its file (its size and time; one that changed is read
    /// and followed, merged as for a change the watcher reports), and the
    /// list (the pages told what came and went). What the iOS application
    /// does when it comes back on the screen, since nothing watched the
    /// library while iOS held the process (DESIGN, "The iOS
    /// application"). Off the runtime's threads (it reads files); `None`
    /// when the server is stopped.
    pub fn recheck(&self) -> Option<Rechecked> {
        self.state.as_ref().map(|state| state.docs.recheck())
    }

    /// Whether the server answers at its address: a request for its
    /// `healthz` under the secret path, answered within `within` (a
    /// connection taken is not enough: the system takes it before the
    /// server does). On an iPhone it may not after the application was
    /// held: iOS may take a held application's listening socket away
    /// (Apple's Technical Note TN2277, "Networking and Multitasking"; the
    /// simulator never does), and the page then finds no server at its
    /// address. Off the runtime's threads.
    pub fn answers(&self, within: Duration) -> bool {
        use std::io::{Read, Write};
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let Ok(mut tcp) = std::net::TcpStream::connect_timeout(&at, within) else {
            return false;
        };
        let _ = tcp.set_read_timeout(Some(within));
        let _ = tcp.set_write_timeout(Some(within));
        let path = self
            .base
            .strip_prefix("http://")
            .and_then(|r| r.split_once('/'));
        let Some((host, under)) = path else {
            return false;
        };
        // (another computer's library: this end alone)
        let own = if self.is_remote() { "connect/" } else { "" };
        let asked = write!(
            tcp,
            "GET /{under}{own}healthz HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        );
        let mut answer = [0u8; 12];
        asked.is_ok() && tcp.read_exact(&mut answer).is_ok() && &answer == b"HTTP/1.1 200"
    }

    /// Listens again at the same address (the same loopback port, the
    /// same secret path), the listener before closed first: what the iOS
    /// application does on its return when [`Running::answers`] says it
    /// does not, so that the page, which asks for its server
    /// again every few seconds, finds it. The documents, their followers
    /// and the connections still alive are untouched: only where new
    /// connections are taken changes. Off the runtime's threads.
    pub fn listen_again(&self) -> io::Result<()> {
        let Some(runtime) = self.runtime.as_ref() else {
            return Err(io::Error::other("the server is stopped"));
        };
        let mut serving = self.serving.lock().unwrap_or_else(PoisonError::into_inner);
        self.unlisten(runtime, &mut serving);
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        // (the port is this process's own, just let go: a moment at most
        // until the system gives it again)
        let mut tries = 0;
        let listener = loop {
            match runtime.block_on(tokio::net::TcpListener::bind(at)) {
                Ok(l) => break l,
                Err(e) if e.kind() == io::ErrorKind::AddrInUse && tries < 40 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(e),
            }
        };
        #[cfg(feature = "remote")]
        if let Some(near) = &self.near {
            *serving = Some(runtime.spawn(crate::remote::serve(listener, near.clone())));
            return Ok(());
        }
        let Some(state) = self.state.as_ref() else {
            return Err(io::Error::other("the server is stopped"));
        };
        *serving = Some(runtime.spawn(crate::serve(listener, state.clone())));
        Ok(())
    }

    /// Whether the library is another computer's ([`start_remote`]).
    pub fn is_remote(&self) -> bool {
        #[cfg(feature = "remote")]
        return self.near.is_some();
        #[cfg(not(feature = "remote"))]
        false
    }

    /// The application is back on the screen: a library of another computer
    /// asks at once whether the connection still holds, and one being made
    /// again is tried at once. Nothing for another.
    pub fn returned(&self) {
        #[cfg(feature = "remote")]
        if let Some(near) = &self.near {
            near.back.notify_one();
        }
    }

    /// Stops taking connections: the serving task ended and waited for,
    /// its listener closed with it.
    fn unlisten(
        &self,
        runtime: &tokio::runtime::Runtime,
        serving: &mut Option<tokio::task::JoinHandle<io::Result<()>>>,
    ) {
        if let Some(old) = serving.take() {
            old.abort();
            let _ = runtime.block_on(old);
        }
    }

    /// Paths of the library another program changed (made, written,
    /// removed, moved), as the window heard of them (the iOS application's
    /// file presenter): the open notes there check their files, and the
    /// pages hear what is there now, as for the system's watcher. A path
    /// may name the library by another of its names (iOS's `/var` for
    /// `/private/var`); one outside it is left. From any thread; it does
    /// not wait for them to be handled.
    pub fn changed(&self, paths: &[PathBuf]) {
        let Some(state) = self.state.as_ref() else {
            return;
        };
        let root = state.docs.library().root();
        let paths: Vec<PathBuf> = paths.iter().filter_map(|p| inside(root, p)).collect();
        if !paths.is_empty() {
            state.report(paths);
        }
    }

    /// Everything this server answers is under this address.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The address to show: the page, and the note asked for.
    pub fn address(&self) -> String {
        format!("{}{}", self.base, self.fragment)
    }

    /// The folder served (the library's root, its links resolved); for a
    /// file opened alone, that file (canonical).
    pub fn library(&self) -> &Path {
        &self.library
    }

    /// Whether it serves a file opened alone ([`start_lone`]).
    pub fn is_lone(&self) -> bool {
        self.lone
    }

    /// Stops the server: its connections are closed first, so that
    /// nothing more arrives, then what is not on disk yet is saved (as
    /// `panda serve` does at Ctrl-C or SIGHUP), and the library is let go.
    /// Dropping a `Running` does the same.
    pub fn stop(mut self) {
        self.stop_now();
    }

    fn stop_now(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            // (a save under way in a blocking task goes on; the flush
            // below waits for its lock)
            runtime.shutdown_timeout(Duration::from_secs(2));
        }
        if let Some(state) = self.state.take() {
            state.end();
            // Drafts: what pages had open and left empty goes too (as
            // when a window closed on it: no page follows any more)
            if self.drafts {
                for path in state.docs.let_go_empty(None) {
                    eprintln!("panda: the empty draft {path} was let go");
                }
            }
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop_now();
    }
}

/// What an application keeps of a library it serves: its server, and
/// whatever goes with it there (the iOS application's file presenter and
/// the folder's access).
pub trait Serving: Send + Sync {
    fn running(&self) -> &Running;
}

impl Serving for Running {
    fn running(&self) -> &Running {
        self
    }
}

/// The libraries an application keeps served, by key (the iOS
/// application's: DESIGN, "Several libraries"), each shared
/// (`Arc`) so that it is used with the list's lock let go.
///
/// **The order of locks** (leaving the screen waited 17 to 22 s
/// behind a re-scan of a large iCloud folder, which held this list's lock
/// for its whole length):
///
/// 1. This list's lock is held only to look a library up, add one or take
///    one away: never across anything that waits (a re-scan, a flush, a
///    listener made again, a server started or stopped, a call into the
///    system). Nothing else is taken while it is held.
/// 2. Below it, a server's own (`Docs`): the open documents' map only
///    while it is copied; one document's lock (`Doc::io`) across one disk
///    operation on its file (a save, a check of it, its coordinated read
///    or write); the history's lock across one call. A re-scan
///    ([`Running::recheck`]) holds none of them across its walk, and a
///    flush ([`Running::flush`]) waits only for a document's own disk
///    operation under way (its file read again by the re-scan when it
///    changed, which the save would wait for anyway).
/// 3. The coordinated answers' map (`Coordinated::remote_of`) only to
///    read or write it, never across a question to the system.
///
/// So the application's main thread never waits on a re-scan, and a flush
/// waits on nothing but the files it writes.
pub struct Servers<T> {
    map: Mutex<HashMap<String, Arc<T>>>,
}

impl<T> Default for Servers<T> {
    fn default() -> Self {
        Servers {
            map: Mutex::new(HashMap::new()),
        }
    }
}

impl<T: Serving> Servers<T> {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<T>>> {
        self.map.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The library of `key`, the lock let go. (Whoever holds the last
    /// clone of a library taken off the list stops its server when it lets
    /// go: an application's main thread reads with [`Servers::read`]
    /// instead, or hands its clones to another thread.)
    pub fn get(&self, key: &str) -> Option<Arc<T>> {
        self.map().get(key).cloned()
    }

    /// What `f` reads of the library of `key` (its address, say), under
    /// the lock: `f` must only read what the library holds, never wait.
    pub fn read<R>(&self, key: &str, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.map().get(key).map(|s| f(s))
    }

    pub fn contains(&self, key: &str) -> bool {
        self.map().contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.map().len()
    }

    pub fn is_empty(&self) -> bool {
        self.map().is_empty()
    }

    /// Every library and its key, the lock let go.
    pub fn all(&self) -> Vec<(String, Arc<T>)> {
        self.map()
            .iter()
            .map(|(k, s)| (k.clone(), s.clone()))
            .collect()
    }

    pub fn insert(&self, key: String, served: T) {
        self.map().insert(key, Arc::new(served));
    }

    /// Taken off the list. Its server stops when the last user of it is
    /// done (a re-scan under way keeps it until it ends): [`Servers::stop`].
    pub fn remove(&self, key: &str) -> Option<Arc<T>> {
        self.map().remove(key)
    }

    /// Every library taken off the list.
    pub fn drain(&self) -> Vec<Arc<T>> {
        self.map().drain().map(|(_, s)| s).collect()
    }

    /// Looks at the library of `key` again ([`Running::recheck`]), the
    /// list's lock let go first: `None` when it is not served (or stopped).
    pub fn recheck(&self, key: &str) -> Option<Rechecked> {
        self.get(key)?.running().recheck()
    }

    /// Writes what is not on disk yet in every library
    /// ([`Running::flush`]), the list's lock let go first: how many.
    pub fn flush(&self) -> usize {
        let all = self.all();
        for (_, s) in &all {
            s.running().flush();
        }
        all.len()
    }

    /// A library taken off the list ([`Servers::remove`], [`Servers::drain`])
    /// stopped: by `stop` at once when nothing else uses it; else what is
    /// not on disk yet written now, and the server stopped when its last
    /// user is done with it (`Running`'s drop, the first of `T`'s fields
    /// to be dropped when it is declared first).
    pub fn stop(served: Arc<T>, stop: impl FnOnce(T)) {
        match Arc::try_unwrap(served) {
            Ok(s) => stop(s),
            Err(shared) => shared.running().flush(),
        }
    }
}

/// One look at a library at a time (a re-scan: [`Servers::recheck`]), and
/// one more after it when it is asked for meanwhile: the changes a sync
/// brings come in bursts, and a look begun before the last of them may
/// have missed it.
#[derive(Default)]
pub struct Looks {
    /// (a look under way, one more asked for)
    state: Mutex<(bool, bool)>,
}

impl Looks {
    /// A look asked for: `true` when the caller is to make it (none under
    /// way); else one more is noted for after the one under way.
    pub fn ask(&self) -> bool {
        let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if s.0 {
            s.1 = true;
            false
        } else {
            s.0 = true;
            true
        }
    }

    /// A look ended: `true` when one more is to be made now.
    pub fn ended(&self) -> bool {
        let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if s.1 {
            s.1 = false;
            true
        } else {
            s.0 = false;
            false
        }
    }
}

/// Where an address the page asks for goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// This server's page, its frame or its files: shown where asked.
    Here,
    /// A file of the library opened on its own (`/library/PATH`, under the
    /// secret path): a plain window of the application, never the
    /// browser, since its address holds the secret.
    LibraryWindow,
    /// `http`, `https` or `mailto` elsewhere: the default browser.
    Browser,
    /// Anything else: nowhere.
    Refused,
}

/// Where `url` goes when a window of the server at `base` asks for it:
/// navigating in place (`new_window` false) or opening a new one (`true`).
/// An empty `base`: no server runs. `url` is as the web view gives it, parsed and normalized (its scheme
/// in lower case, no `..` left in its path), so a prefix is a real one.
pub fn target(base: &str, url: &str, new_window: bool) -> Target {
    // (no server: nothing is this server's)
    if !base.is_empty()
        && let Some(rest) = url.strip_prefix(base)
    {
        return if rest.starts_with("library/") {
            Target::LibraryWindow
        } else if new_window {
            // (the page opens no other window of its own)
            Target::Refused
        } else {
            Target::Here
        };
    }
    // (a frame's empty document)
    if !new_window && (url == "about:blank" || url == "about:srcdoc") {
        return Target::Here;
    }
    // the Site view's frame: this server's `/site/CAP/`, outside the secret
    // path (site.rs, "The frame"); the web view asks for a frame's address
    // as for the window's, and it went to the browser
    if !new_window && site_frame(base, url) {
        return Target::Here;
    }
    let scheme = url.split_once(':').map(|(s, _)| s);
    match scheme {
        Some("http" | "https") if url[scheme.map_or(0, str::len)..].starts_with("://") => {
            Target::Browser
        }
        Some("mailto") => Target::Browser,
        _ => Target::Refused,
    }
}

/// Whether `url` is under `/site/` of the origin of the server at `base`
/// (`http://127.0.0.1:PORT/SECRET/`): the Site view's frame and what its
/// page loads.
fn site_frame(base: &str, url: &str) -> bool {
    let Some(rest) = base.strip_prefix("http://127.0.0.1:") else {
        return false;
    };
    let Some((port, _)) = rest.split_once('/') else {
        return false;
    };
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    url.strip_prefix(&format!("http://127.0.0.1:{port}/site/"))
        .is_some_and(|cap| !cap.is_empty())
}

/// The note an address of the page names (`BASE#PATH`, or
/// `BASE#PATH#PLACE`: each segment encoded as [`crate::open::fragment`]
/// encodes it), if any: what a window shows.
pub fn note_of(url: &str) -> Option<String> {
    let (_, hash) = url.split_once('#')?;
    let path = hash.split('#').next().unwrap_or("");
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = path.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok().filter(|p| !p.is_empty())
}

/// The path in the library at `root` of `file` (both canonical), when it is
/// inside it: a note of an open folder that was opened on its own (the
/// Dock, the Finder) opens in that folder's server, not in one of its own.
pub fn note_in(root: &Path, file: &Path) -> Option<String> {
    let rel = file.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
    let parts = parts?;
    (!parts.is_empty() && parts.iter().all(|p| !p.starts_with('.'))).then(|| parts.join("/"))
}

/// The folder of Panda's own folder (on iOS the container's `Documents`)
/// where iOS puts a copy of a file it gives Panda not in place (a mail's
/// attachment, a file of an application that does not share it in place):
/// Apple lets an application read and remove there, not write.
pub const IOS_INBOX: &str = "Inbox";

/// A copy iOS put in the `Inbox` of Panda's own folder `own` (canonical, as
/// `file` is), moved into `own` itself, where it is a note Panda may save:
/// under its own name, or when that is taken (in any case, as the core's
/// names go) `NAME 2.EXT`, `NAME 3.EXT`, …, never over a file
/// (`save::rename_new`). Its new path; `None` when `file` is not directly
/// in the `Inbox`. (DESIGN, "A file opened alone", on iOS.)
pub fn out_of_inbox(own: &Path, file: &Path) -> Option<io::Result<PathBuf>> {
    if file.parent()? != own.join(IOS_INBOX) {
        return None;
    }
    let name = file.file_name()?.to_str()?;
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    let taken = |candidate: &str| {
        std::fs::read_dir(own).is_ok_and(|entries| {
            entries.flatten().any(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.to_lowercase() == candidate.to_lowercase())
            })
        })
    };
    for n in 1..=1000 {
        let candidate = if n == 1 {
            name.to_string()
        } else {
            format!("{stem} {n}{ext}")
        };
        if taken(&candidate) {
            continue;
        }
        let to = own.join(&candidate);
        return Some(panda_core::save::rename_new(file, &to).map(|()| to));
    }
    Some(Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "a thousand files of that name are there",
    )))
}

/// Whether the file named `name` may be opened alone (the Dock, the
/// Finder, File > Open…): a document of any kind (`kind::kind_of`), as a
/// folder's list would show it. Not a hidden name.
pub fn opens_alone(name: &str) -> bool {
    !name.starts_with('.') && panda_core::kind_of(name).is_some()
}

/// Whether the file handed in as `given` (the name another application or
/// the Finder gave) and found at `real` (its canonical path, every link
/// followed) may be opened alone: both names must (`opens_alone`). A link
/// named `a.md` to a file of another kind, or to a hidden one (Panda's own
/// settings or database in its container, say), is not opened
/// (iOS checked the given name only).
pub fn opens_alone_at(given: &Path, real: &Path) -> bool {
    let name = |p: &Path| p.file_name().and_then(|n| n.to_str()).map(str::to_string);
    name(given).is_some_and(|n| opens_alone(&n)) && name(real).is_some_and(|n| opens_alone(&n))
}

/// Why a file is not opened alone, for the person.
pub const NOT_OPENED_ALONE: &str = "only a Markdown file, a Jupyter notebook, a file of code or plain text Panda knows by \
     its extension, or a folder is opened";

/// The extensions File > Open… offers: every kind's.
pub fn open_extensions() -> Vec<String> {
    panda_core::kind::all_names()
        .into_iter()
        .flat_map(|k| k.extensions)
        .collect()
}

/// The save panel's filter for Save As of the document `name`: its kind's
/// name and its own extension, so that the panel keeps it (`None` for a
/// name with no extension, as `Makefile`: no filter).
pub fn save_filter(name: &str) -> Option<(&'static str, String)> {
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty() || ext.is_empty() {
        return None;
    }
    let what = match panda_core::kind_of(name)? {
        panda_core::Kind::Markdown => "Markdown",
        panda_core::Kind::Text => "Text",
        panda_core::Kind::TaskPaper => "TaskPaper",
        panda_core::Kind::Notebook => "Jupyter notebook",
        panda_core::Kind::Csv => "Comma- or tab-separated values",
    };
    Some((what, ext.to_string()))
}

/// Whether a download the page of the server at `base` starts may be
/// saved: only a `blob:` address of that server's own origin (the report
/// the page makes: "The event record"). Downloads are a path of their own
/// in the web view, apart from navigation, which still refuses every
/// `blob:` address.
pub fn download_allowed(base: &str, url: &str) -> bool {
    let Some(rest) = base.strip_prefix("http://127.0.0.1:") else {
        return false;
    };
    let Some((port, _)) = rest.split_once('/') else {
        return false;
    };
    if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let origin = format!("blob:http://127.0.0.1:{port}/");
    url.strip_prefix(&origin)
        .is_some_and(|id| !id.is_empty() && !id.contains(['/', '?', '#']))
}

/// Whether a window may stay on the address it has committed to (the
/// second gate, after the navigation handler: DESIGN, "The macOS
/// application"). `bases` are the servers of this run, the stopped ones
/// too (a page of a folder just replaced is harmless, and may still be
/// shown while the next one loads); `committed` is `None` when the
/// address could not be read or parsed. The main window keeps only those
/// servers' addresses and an empty page; a window of a library's file only
/// their libraries' files. What is not kept is blanked or closed.
pub fn keeps(bases: &[String], committed: Option<&str>, file_window: bool) -> bool {
    let Some(url) = committed else {
        return false;
    };
    let want = if file_window {
        Target::LibraryWindow
    } else {
        Target::Here
    };
    // ("": no server, so an empty page only; a window never stays on the
    // Site view's frame, which only a frame shows)
    std::iter::once("")
        .chain(bases.iter().map(String::as_str))
        .any(|base| !site_frame(base, url) && target(base, url, false) == want)
}

/// The key the switcher's list gives Panda's own folder (the Mac's
/// Drafts): it is opened by the application's own way, never by a path.
pub const DRAFTS_KEY: &str = "drafts";

/// The person's home folder, from the process's `HOME`: in macOS's sandbox
/// `HOME` is the application's container
/// (`/Users/NAME/Library/Containers/ID/Data`), and the person's own home is
/// the folder above it, the one their paths are under; elsewhere `HOME`
/// itself.
pub fn person_home(home: &Path) -> PathBuf {
    let parts: Vec<_> = home.components().collect();
    let n = parts.len();
    let contained = n >= 4
        && parts[n - 1].as_os_str() == "Data"
        && parts[n - 3].as_os_str() == "Containers"
        && parts[n - 4].as_os_str() == "Library";
    if contained {
        parts[..n - 4].iter().collect()
    } else {
        home.to_path_buf()
    }
}

/// Where `path` is, for a person: its whole path, the home folder `home`
/// written `~` (as the Finder's and a shell's paths are read).
pub fn place(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if !home.as_os_str().is_empty() && home != Path::new("/") => {
            if rest.as_os_str().is_empty() {
                "~".into()
            } else {
                format!("~/{}", rest.display())
            }
        }
        _ => path.display().to_string(),
    }
}

/// The `panda` command's place inside the macOS application's bundle
/// (`crates/panda-app/bin/panda`, put there by Tauri's resources; DESIGN,
/// "The panda command").
pub const COMMAND_IN_BUNDLE: &str = "Contents/Resources/bin/panda";

/// `text` as one word of a POSIX shell's (sh, bash, zsh): in single
/// quotes, where nothing is special but the quote itself, each `'` written
/// `'\''` (the quotes closed, an escaped quote, the quotes opened again).
pub fn shell_word(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The line Panda > Install Command Line Tool… gives for the bundle at
/// `bundle` (its real place): the bundle's own `panda` command, run with
/// `--install`, which links `~/.local/bin/panda` to it. The command
/// decides what may be replaced (a link to a
/// Panda's command is; anything else, the server build's `panda` for one,
/// is asked about at the terminal), as the sandboxed application cannot
/// look in `~/.local/bin`. One word, so any shell runs it. `None` for a
/// path that is not UTF-8, which the line could not name.
pub fn install_line(bundle: &Path) -> Option<String> {
    let command = bundle.join(COMMAND_IN_BUNDLE);
    let command = command.to_str()?;
    Some(format!("{} --install", shell_word(command)))
}

/// What the sheet of Panda > Install Command Line Tool… says around the
/// line (`install_line`). Whether `~/.local/bin` is on the person's
/// `PATH` cannot be known from inside the sandbox (the application does
/// not see the shell's `PATH`), so the word on it is always there.
pub fn install_text(line: &str) -> String {
    format!(
        "To open folders and notes in Panda from a terminal (`panda .` opens \
         the folder you are in as a library), run this line in a terminal:\n\n\
         {line}\n\n\
         Copy puts it on the clipboard. It makes ~/.local/bin/panda a link to \
         this copy of Panda: if Panda is moved, install again. A link to \
         another Panda there is replaced; anything else there (another \
         program named panda) is named first and replaced only if you \
         answer y. If ~/.local/bin is not on your PATH, \
         add it in your shell’s startup file (export \
         PATH=\"$HOME/.local/bin:$PATH\")."
    )
}

/// The library switcher's list as an application of windows has it (the
/// Mac's; DESIGN, "The library switcher"): the library of the page that
/// asks (`current`) first; then the libraries a window shows (`open`, each
/// with its kind, the one in front last first); then the recent list's
/// that no window shows, most recent first; then other computers' folders
/// (`remote::kept`'s, which are their addresses); Panda's own folder (Drafts)
/// last when no window shows it. Each named by its path (Drafts by
/// [`DRAFTS_KEY`]), where it is written with `home` as `~`, a dot for the
/// open ones; any but Panda's own folder and an open one may be forgotten
/// (forgetting an open library would leave it in the list, by its window).
/// A path that is not UTF-8 is left out: its key could not name it again.
pub fn switcher_list(
    current: Option<&Path>,
    open: &[(PathBuf, LibraryKind)],
    recent: &[Recent],
    remote: &[String],
    home: &Path,
) -> Vec<HostLibrary> {
    let row = |root: &Path, kind: LibraryKind, is_open: bool| -> Option<HostLibrary> {
        if kind == LibraryKind::Panda {
            return Some(HostLibrary {
                key: DRAFTS_KEY.into(),
                name: "Drafts".into(),
                place: "Panda’s own folder".into(),
                kind,
                current: false,
                open: is_open,
                forgettable: false,
            });
        }
        Some(HostLibrary {
            key: root.to_str()?.to_string(),
            name: root.file_name().map_or_else(
                || root.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
            place: match kind {
                LibraryKind::Remote => root.to_str()?.to_string(),
                _ => place(root, home),
            },
            kind,
            current: false,
            open: is_open,
            forgettable: !is_open,
        })
    };
    // (a recent entry no window shows: a file alone, else a folder, gone or
    // not)
    let kind_on_disk = |p: &Path| {
        if p.is_file() {
            LibraryKind::File
        } else {
            LibraryKind::Folder
        }
    };
    let mut out: Vec<HostLibrary> = Vec::new();
    if let Some(current) = current {
        let kind = open
            .iter()
            .find(|(r, _)| r == current)
            .map_or_else(|| kind_on_disk(current), |(_, k)| *k);
        let is_open = open.iter().any(|(r, _)| r == current);
        if let Some(mut first) = row(current, kind, is_open) {
            first.current = true;
            first.forgettable = false;
            out.push(first);
        }
    }
    for (root, kind) in open {
        if Some(root.as_path()) != current
            && let Some(r) = row(root, *kind, true)
        {
            out.push(r);
        }
    }
    for entry in recent {
        if Some(entry.path.as_path()) == current || open.iter().any(|(r, _)| r == &entry.path) {
            continue;
        }
        if let Some(r) = row(&entry.path, kind_on_disk(&entry.path), false) {
            out.push(r);
        }
    }
    // (one that a window shows is in the list by now)
    out.extend(
        remote
            .iter()
            .filter_map(|r| row(Path::new(r), LibraryKind::Remote, false)),
    );
    if !out.iter().any(|r| r.key == DRAFTS_KEY) {
        out.extend(row(Path::new(""), LibraryKind::Panda, false));
    }
    // (one row a library)
    let mut seen = std::collections::HashSet::new();
    out.retain(|r| seen.insert(r.key.clone()));
    out
}

/// Where a folder of an iPhone or iPad is, in Files' words, from its path
/// alone (DESIGN, "The iOS application":
/// iOS names iCloud Drive but never another application's folder, only
/// its container's number): `on_my` is "On My iPhone" or "On My iPad".
///
/// - in iCloud Drive (`…/Mobile Documents/com~apple~CloudDocs/…`):
///   "iCloud Drive", then the folders above it there ("iCloud Drive ›
///   Notes" for `…/CloudDocs/Notes/Work`);
/// - in another application's iCloud folder (`…/Mobile Documents/ID/…`):
///   "iCloud Drive" (its application's name is not in the path);
/// - in an application's container (`…/Containers/Data/Application/…`,
///   another application's folder in Files): `on_my` alone;
/// - elsewhere (another provider): nothing.
pub fn ios_place(path: &Path, on_my: &str) -> String {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let at = |name: &str| parts.iter().position(|p| p == name);
    if let Some(i) = at("Mobile Documents") {
        let mut out = vec!["iCloud Drive".to_string()];
        if parts.get(i + 1).map(String::as_str) == Some("com~apple~CloudDocs") {
            // (the folders between iCloud Drive and this one)
            let above = parts.len().saturating_sub(1);
            out.extend(parts[(i + 2).min(above)..above].iter().cloned());
        }
        return out.join(" › ");
    }
    let contained = parts
        .windows(3)
        .any(|w| w[0] == "Containers" && w[1] == "Data" && w[2] == "Application");
    if contained {
        return on_my.to_string();
    }
    String::new()
}

/// The library switcher's list as the iOS application has it (DESIGN, "The
/// iOS application", "Several libraries"): the library of the page that
/// asks (`current`, a key of this list) first; then the folders picked,
/// most recent first (`recent`, each named by its path); then other
/// computers' (`remote`, by their addresses); Panda's own folder
/// (key [`DRAFTS_KEY`], the container's `Documents`: "Panda", "On My
/// iPhone") last when it is not the current one. No dot: every library of
/// the list is a switch away, none has a window of its own. Any but Panda's
/// own folder and the current one may be forgotten. A path that is not
/// UTF-8 is left out. A file opened alone ("Open in…" in Files) is in
/// `recent` too, its kind told by its name (`opens_alone`): the list
/// resolves no bookmark, and without one iOS may not even let its path be
/// looked at (a folder picked with such a name, `notes.md`, would show a
/// file's icon: only the icon).
pub fn ios_switcher_list(
    current: &str,
    recent: &[Recent],
    remote: &[String],
    on_my: &str,
) -> Vec<HostLibrary> {
    let own = || HostLibrary {
        key: DRAFTS_KEY.into(),
        name: "Panda".into(),
        place: on_my.to_string(),
        kind: LibraryKind::Panda,
        current: current == DRAFTS_KEY,
        open: false,
        forgettable: false,
    };
    let picked = |r: &Recent| -> Option<HostLibrary> {
        let key = r.path.to_str()?.to_string();
        Some(HostLibrary {
            current: key == current,
            forgettable: key != current,
            name: r
                .path
                .file_name()
                .map_or_else(|| key.clone(), |n| n.to_string_lossy().into_owned()),
            place: ios_place(&r.path, on_my),
            kind: if r
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(opens_alone)
            {
                LibraryKind::File
            } else {
                LibraryKind::Folder
            },
            open: false,
            key,
        })
    };
    let mut out: Vec<HostLibrary> = recent.iter().filter_map(picked).collect();
    out.extend(remote.iter().map(|key| HostLibrary {
        current: key == current,
        forgettable: key != current,
        name: key.rsplit('/').next().unwrap_or(key).to_string(),
        place: key.clone(),
        kind: LibraryKind::Remote,
        open: false,
        key: key.clone(),
    }));
    out.push(own());
    // (the current one first, the rest in their order; one row a library)
    out.sort_by_key(|r| !r.current);
    let mut seen = std::collections::HashSet::new();
    out.retain(|r| seen.insert(r.key.clone()));
    out
}

/// The recent folders' file, in the data folder.
pub const RECENT_FILE: &str = "recent.json";

/// How many folders the list keeps.
pub const RECENT_MAX: usize = 10;

/// A folder opened recently: its path, and what lets the sandboxed
/// application open it again (a security-scoped bookmark: bytes the system
/// made and signed, kept as they are). The bookmark is what is opened; the
/// path is for the menu. There is no entry without one: a path alone
/// would let a changed `recent.json` point the application at any folder
/// its sandbox reaches (its own container, say).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    pub path: PathBuf,
    pub bookmark: Vec<u8>,
}

/// The list in `data`'s recent file, most recent first; empty when there is
/// none or it cannot be read (it is a convenience, not a record). An entry
/// without a bookmark, or with one that is not hexadecimal, is left out.
pub fn recent(data: &Path) -> Vec<Recent> {
    let Ok(text) = std::fs::read_to_string(data.join(RECENT_FILE)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let Some(folders) = v["folders"].as_array() else {
        return Vec::new();
    };
    folders
        .iter()
        .filter_map(|f| {
            let path = PathBuf::from(f["path"].as_str()?);
            let bookmark = unhex(f["bookmark"].as_str()?).filter(|b| !b.is_empty())?;
            Some(Recent { path, bookmark })
        })
        .take(RECENT_MAX)
        .collect()
}

/// `list` with `entry` first (an older entry of its path taken out), at
/// most [`RECENT_MAX`] long.
pub fn remember(list: &[Recent], entry: Recent) -> Vec<Recent> {
    let mut out: Vec<Recent> = list
        .iter()
        .filter(|r| r.path != entry.path)
        .cloned()
        .collect();
    out.insert(0, entry);
    out.truncate(RECENT_MAX);
    out
}

/// What a window showed last (the window in front, when it changed):
/// what the next launch opens. A folder or a file of the recent list,
/// by its path, opened through that entry's bookmark only; or the Drafts
/// folder, which is the application's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Last {
    Drafts,
    Entry(PathBuf),
}

/// What `data`'s recent file says was shown last, if anything.
pub fn last(data: &Path) -> Option<Last> {
    let text = std::fs::read_to_string(data.join(RECENT_FILE)).ok()?;
    let v = serde_json::from_str::<Value>(&text).ok()?;
    match &v["last"] {
        Value::String(s) if s == "drafts" => Some(Last::Drafts),
        Value::Object(o) => Some(Last::Entry(PathBuf::from(o.get("path")?.as_str()?))),
        _ => None,
    }
}

/// The entry of `list` that `last` names: a path alone opens nothing.
pub fn last_entry(list: &[Recent], last: &Last) -> Option<Recent> {
    match last {
        Last::Drafts => None,
        Last::Entry(path) => list.iter().find(|r| &r.path == path).cloned(),
    }
}

/// `list` without `path`.
pub fn forget(list: &[Recent], path: &Path) -> Vec<Recent> {
    list.iter().filter(|r| r.path != path).cloned().collect()
}

/// Writes `list`, and `last`, to `data`'s recent file (a new file renamed
/// over the old one: a stop half way leaves one or the other). Paths that
/// are not UTF-8 are left out.
pub fn write_recent(data: &Path, list: &[Recent], last: Option<&Last>) -> io::Result<()> {
    let folders: Vec<Value> = list
        .iter()
        .filter_map(|r| {
            let path = r.path.to_str()?;
            Some(json!({ "path": path, "bookmark": hex(&r.bookmark) }))
        })
        .collect();
    std::fs::create_dir_all(data)?;
    let file = data.join(RECENT_FILE);
    let new = data.join(format!("{RECENT_FILE}.new"));
    let last = match last {
        Some(Last::Drafts) => json!("drafts"),
        Some(Last::Entry(p)) => p.to_str().map_or(Value::Null, |p| json!({ "path": p })),
        None => Value::Null,
    };
    let text = serde_json::to_string_pretty(&json!({ "folders": folders, "last": last }))?;
    std::fs::write(&new, text + "\n")?;
    std::fs::rename(&new, &file)
}

/// The record of a carry-over ([`carry_over`]), in the data folder: when,
/// from where, what. Its presence is not what decides (the data folder's
/// is); it is for the person.
pub const CARRIED_FILE: &str = "carried-over.txt";

/// The macOS application's GitHub build, at its start (DESIGN, "The macOS
/// application", "Two builds", "What the sandboxed builds kept"): when its
/// own data folder `data` is not there yet and the sandboxed build's
/// container (`container`, `~/Library/Containers/dev.kolen.panda/Data`)
/// is, what the sandboxed build kept is **copied**, never moved (that
/// build may still be used): its data folder (the histories, the trust
/// list, the recent list, the person's settings and keymap, the zoom,
/// what the page remembers, Panda's SSH key and known hosts) to `data`,
/// and its Drafts folder to `drafts` (unless `drafts` is there already).
/// Each is copied into a folder beside it and renamed into place, Drafts
/// first, the data folder last: a stop half way leaves nothing, and the
/// next start does it again. Then the Drafts library's history and trust
/// are moved to its new place (its old place still being a library, its
/// history would otherwise be taken for a copy's). Symbolic links are
/// not followed (left out). Not carried: the manual (made again from the
/// bundle), the caches (libpandoc's compiled module is in the bundle; the
/// web views keep nothing), temporary files, the system's preferences of
/// the application (`NSUserDefaults`: Check Spelling While Typing).
///
/// Says what was done, for the log and the person; `None` when there was
/// nothing to do (`data` there, or no container).
pub fn carry_over(container: &Path, data: &Path, drafts: &Path) -> Option<Result<String, String>> {
    if std::fs::symlink_metadata(data).is_ok() {
        return None;
    }
    let from_data = container.join("Library/Application Support/panda");
    let from_drafts = container.join("Documents/Drafts");
    if !from_data.is_dir() && !from_drafts.is_dir() {
        return None;
    }
    Some(carry(&from_data, &from_drafts, data, drafts, container))
}

fn carry(
    from_data: &Path,
    from_drafts: &Path,
    data: &Path,
    drafts: &Path,
    container: &Path,
) -> Result<String, String> {
    let beside = |p: &Path| {
        let mut name = p.file_name().unwrap_or_default().to_os_string();
        name.push(".carrying");
        p.with_file_name(name)
    };
    let said = |p: &Path, e: io::Error| format!("{}: {e}", p.display());
    let copy_in = |from: &Path, to: &Path| -> Result<u64, String> {
        let tmp = beside(to);
        if std::fs::symlink_metadata(&tmp).is_ok() {
            // (a stop half way, at an earlier start)
            std::fs::remove_dir_all(&tmp).map_err(|e| said(&tmp, e))?;
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| said(parent, e))?;
        }
        let files = copy_tree(from, &tmp).inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&tmp);
        })?;
        std::fs::rename(&tmp, to).map_err(|e| said(to, e))?;
        Ok(files)
    };
    let mut done = Vec::new();
    let drafts_carried = from_drafts.is_dir() && std::fs::symlink_metadata(drafts).is_err();
    if drafts_carried {
        let n = copy_in(from_drafts, drafts)?;
        done.push(format!("Drafts ({n} files) to {}", drafts.display()));
    }
    let n = if from_data.is_dir() {
        copy_in(from_data, data)?
    } else {
        std::fs::create_dir_all(data).map_err(|e| said(data, e))?;
        0
    };
    done.insert(
        0,
        format!("the data folder ({n} files) to {}", data.display()),
    );
    if drafts_carried {
        // the Drafts library in its new place: its history follows it, and
        // its trust (one decision for every draft)
        let (old, new) = (real(from_drafts), real(drafts));
        if let (Ok(old), Ok(new)) = (old, new) {
            let id = settings::peek(&new).id;
            let history = data.join(&id).join(settings::HISTORY_FILE);
            if settings::valid_id(&id) && history.is_file() {
                panda_core::history::History::open(&history)
                    .and_then(|h| h.adopt_root(&new))
                    .map_err(|e| format!("{}: {e}", history.display()))?;
            }
            if panda_core::trust::is_trusted(data, &old) == Ok(true) {
                panda_core::trust::set(data, &new, true).map_err(|e| said(data, e))?;
            }
        }
    }
    let text = format!(
        "Carried over from the sandboxed Panda’s container {} (copied; left there as it \
         was): {}.\nNot carried: the manual (made again), caches, temporary files, the \
         system’s preferences of the application.\n",
        container.display(),
        done.join("; ")
    );
    std::fs::write(data.join(CARRIED_FILE), &text).map_err(|e| said(data, e))?;
    Ok(text.trim_end().replace('\n', " "))
}

/// Copies the folder `from` to `to` (made), files and folders, symbolic
/// links and anything else left out; how many files.
fn copy_tree(from: &Path, to: &Path) -> Result<u64, String> {
    let said = |p: &Path, e: io::Error| format!("{}: {e}", p.display());
    std::fs::create_dir(to).map_err(|e| said(to, e))?;
    let mut files = 0;
    for entry in std::fs::read_dir(from).map_err(|e| said(from, e))? {
        let entry = entry.map_err(|e| said(from, e))?;
        let kind = entry.file_type().map_err(|e| said(&entry.path(), e))?;
        let dest = to.join(entry.file_name());
        if kind.is_dir() {
            files += copy_tree(&entry.path(), &dest)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &dest).map_err(|e| said(&entry.path(), e))?;
            files += 1;
        }
    }
    Ok(files)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "http://127.0.0.1:4321/0123456789abcdef0123456789abcdef/";

    /// A path the file presenter gives may name the library by another of
    /// its names (iOS's `/var` is `/private/var`): it is named under the
    /// library's own, even when it is gone; one outside it is left.
    #[test]
    fn a_reported_path_under_the_library_by_another_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("library");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/a.md"), "a").unwrap();
        let root = panda_core::paths::real(&root).unwrap();
        crate::test_system::symlink(&root, dir.path().join("link"));
        let link = dir.path().join("link");
        assert_eq!(inside(&root, &root.join("a.md")), Some(root.join("a.md")));
        assert_eq!(
            inside(&root, &link.join("sub/a.md")),
            Some(root.join("sub/a.md"))
        );
        // gone, and its folder too
        assert_eq!(
            inside(&root, &link.join("gone/b.md")),
            Some(root.join("gone/b.md"))
        );
        assert_eq!(inside(&root, &link), Some(root.clone()));
        assert_eq!(inside(&root, dir.path()), None);
        assert_eq!(inside(&root, Path::new("/nonexistent/x.md")), None);
    }

    /// The listener gone (as iOS may take it from a held application):
    /// nothing answers; made again, the same address answers, and a
    /// second time does no harm.
    #[test]
    fn the_listener_made_again_at_the_same_address() {
        let library = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(library.path().join("a.md"), "one\n").unwrap();
        let running = start(
            library.path(),
            data.path().to_path_buf(),
            "/nonexistent".into(),
            None,
            None,
        )
        .unwrap();
        let within = Duration::from_secs(2);
        /// `GET PATH` under the server's secret path: the status line.
        fn get(running: &Running, path: &str) -> String {
            use std::io::{Read, Write};
            let rest = running.base().strip_prefix("http://").unwrap();
            let (host, under) = rest.split_once('/').unwrap();
            let mut tcp = std::net::TcpStream::connect(host).unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            write!(
                tcp,
                "GET /{under}{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            let mut answer = String::new();
            let _ = tcp.read_to_string(&mut answer);
            answer.lines().next().unwrap_or_default().to_string()
        }
        assert!(running.answers(within));
        assert_eq!(get(&running, "healthz"), "HTTP/1.1 200 OK");
        {
            let mut serving = running.serving.lock().unwrap();
            running.unlisten(running.runtime.as_ref().unwrap(), &mut serving);
        }
        assert!(!running.answers(within), "nothing listens");
        running.listen_again().unwrap();
        assert!(running.answers(within));
        assert_eq!(get(&running, "healthz"), "HTTP/1.1 200 OK");
        // (a listener that was fine, made again: the same)
        running.listen_again().unwrap();
        assert_eq!(get(&running, "healthz"), "HTTP/1.1 200 OK");
        assert_eq!(get(&running, "library/a.md"), "HTTP/1.1 200 OK");
        running.stop();
    }

    #[test]
    fn where_an_address_goes() {
        let at = |rest: &str, new_window| target(BASE, &format!("{BASE}{rest}"), new_window);
        assert_eq!(at("", false), Target::Here);
        assert_eq!(at("#notes/a.md", false), Target::Here);
        assert_eq!(at("preview.html", false), Target::Here);
        assert_eq!(at("library/a/b.pdf", true), Target::LibraryWindow);
        assert_eq!(at("library/a/b.pdf", false), Target::LibraryWindow);
        // the page opens no other window of its own
        assert_eq!(at("", true), Target::Refused);
        assert_eq!(target(BASE, "about:blank", false), Target::Here);
        // with no server, nothing is its
        assert_eq!(
            target("", &format!("{BASE}library/a"), true),
            Target::Browser
        );
        assert_eq!(target("", "about:blank", false), Target::Here);
        assert_eq!(target(BASE, "about:blank", true), Target::Refused);
        // the Site view's frame, outside the secret path; never a
        // window of its own, never another port's
        assert_eq!(
            target(BASE, "http://127.0.0.1:4321/site/c4p/posts/a.html", false),
            Target::Here
        );
        assert_eq!(
            target(BASE, "http://127.0.0.1:4321/site/c4p/", true),
            Target::Browser
        );
        assert_eq!(
            target(BASE, "http://127.0.0.1:4322/site/c4p/", false),
            Target::Browser
        );
        assert_eq!(
            target(BASE, "http://127.0.0.1:4321/site/", false),
            Target::Browser
        );
        for web in [
            "https://example.com/",
            "http://example.com/a?b#c",
            "mailto:someone@example.com",
            // this machine's other servers, and this one without the secret
            "http://127.0.0.1:4321/",
            "http://127.0.0.1:8000/x",
        ] {
            assert_eq!(target(BASE, web, false), Target::Browser, "{web}");
            assert_eq!(target(BASE, web, true), Target::Browser, "{web}");
        }
        for not in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,x",
            "blob:http://127.0.0.1:4321/x",
            "tauri://localhost/",
            "ftp://example.com/",
            "http:example.com",
        ] {
            assert_eq!(target(BASE, not, true), Target::Refused, "{not}");
            assert_eq!(target(BASE, not, false), Target::Refused, "{not}");
        }
        // under another secret, or the secret not first: not this
        // server's, so the browser's (which gets nothing from it)
        for other in [
            "http://127.0.0.1:4321/0123456789abcdef0123456789abcdee/library/a",
            "http://127.0.0.1:4321/x/0123456789abcdef0123456789abcdef/library/a",
            "http://127.0.0.1:4322/0123456789abcdef0123456789abcdef/library/a",
        ] {
            assert_eq!(target(BASE, other, true), Target::Browser, "{other}");
        }
    }

    #[test]
    fn what_a_window_may_stay_on() {
        let old = "http://127.0.0.1:1234/ffffffffffffffffffffffffffffffff/".to_string();
        let bases = [old.clone(), BASE.to_string()];
        let main = |u: Option<&str>| keeps(&bases, u, false);
        let file = |u: Option<&str>| keeps(&bases, u, true);
        // a folder replaced: its page may show while the next one loads
        assert!(main(Some(&old)));
        assert!(main(Some(BASE)));
        assert!(main(Some(&format!("{BASE}#a.md"))));
        assert!(main(Some("about:blank")));
        assert!(file(Some(&format!("{BASE}library/a.pdf"))));
        // a file's window never becomes the page, nor blank (it is closed)
        assert!(!file(Some(BASE)));
        assert!(!file(Some("about:blank")));
        assert!(!main(Some(&format!("{BASE}library/a.pdf"))));
        // an address that could not be read (the `url` crate refuses hosts
        // that WebKit loads, as `http://xn--a.com/`): never kept
        assert!(!main(None));
        assert!(!file(None));
        // and those hosts, read: elsewhere, so not kept either
        for host in [
            "http://xn--a.com/",
            "http://xn--/",
            "http://a..b/",
            "https://xn--a.com/x",
            "http://127.0.0.1:4321/xn--a/",
        ] {
            assert!(!main(Some(host)), "{host}");
            assert!(!file(Some(host)), "{host}");
        }
        // the Site view's frame, which a frame shows, never the window
        assert!(!main(Some("http://127.0.0.1:4321/site/c4p/a.html")));
        // with no server, only an empty page
        assert!(keeps(&[], Some("about:blank"), false));
        assert!(!keeps(&[], Some(BASE), false));
    }

    #[test]
    fn the_note_an_address_names() {
        assert_eq!(note_of(&format!("{BASE}#a.md")).as_deref(), Some("a.md"));
        assert_eq!(
            note_of(&format!("{BASE}#sub%20dir/a%20b.md#heading")).as_deref(),
            Some("sub dir/a b.md")
        );
        assert_eq!(
            note_of(&format!("{BASE}{}", crate::open::fragment("é/#1?.md"))).as_deref(),
            Some("é/#1?.md")
        );
        assert_eq!(note_of(BASE), None);
        assert_eq!(note_of(&format!("{BASE}#")), None);
        assert_eq!(note_of(&format!("{BASE}#%zz.md")), None);
        assert_eq!(note_of(&format!("{BASE}#%ff.md")), None);
        assert_eq!(note_of(&format!("{BASE}#a%2")), None);
    }

    #[test]
    fn a_link_opens_alone_only_to_a_document() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::write(d.join("note.md"), "a\n").unwrap();
        std::fs::write(d.join(".settings.json"), "{}\n").unwrap();
        std::fs::write(d.join("state.sqlite"), "x").unwrap();
        for (link, to, ok) in [
            ("a.md", "note.md", true),
            ("b.md", ".settings.json", false),
            ("c.md", "state.sqlite", false),
            ("d.sqlite", "note.md", false),
        ] {
            let given = d.join(link);
            crate::test_system::symlink(d.join(to), &given);
            let real = panda_core::paths::real(&given).unwrap();
            assert_eq!(opens_alone_at(&given, &real), ok, "{link} -> {to}");
        }
        let plain = d.join("note.md");
        assert!(opens_alone_at(
            &plain,
            &panda_core::paths::real(&plain).unwrap()
        ));
    }

    #[test]
    fn what_opens_alone() {
        // (a notebook too, since 2026-11-27: DESIGN, "Notebooks in the
        // editor")
        for name in ["a.md", "b.qmd", "c.py", "Makefile", "d.csv", "e.ipynb"] {
            assert!(opens_alone(name), "{name}");
        }
        for name in [".a.md", "x.png", "x.ipynb.bak", "noext", ".py"] {
            assert!(!opens_alone(name), "{name}");
        }
        let exts = open_extensions();
        for e in ["md", "markdown", "qmd", "rmd", "py", "txt", "json", "ipynb"] {
            assert!(exts.iter().any(|x| x == e), "{e}");
        }
        assert_eq!(save_filter("a.md"), Some(("Markdown", "md".into())));
        assert_eq!(save_filter("x/a.Rmd"), Some(("Markdown", "Rmd".into())));
        assert_eq!(save_filter("a.py"), Some(("Text", "py".into())));
        assert_eq!(
            save_filter("n.ipynb"),
            Some(("Jupyter notebook", "ipynb".into()))
        );
        assert_eq!(save_filter("Makefile"), None);
        assert_eq!(save_filter("a.png"), None);
    }

    #[test]
    fn only_the_servers_own_blobs_are_downloaded() {
        let id = "550e8400-e29b-41d4-a716-446655440000";
        assert!(download_allowed(
            BASE,
            &format!("blob:http://127.0.0.1:4321/{id}")
        ));
        for not in [
            format!("blob:http://127.0.0.1:4322/{id}"),
            format!("blob:http://localhost:4321/{id}"),
            format!("blob:https://example.com/{id}"),
            "blob:http://127.0.0.1:4321/".to_string(),
            format!("blob:http://127.0.0.1:4321/{id}/x"),
            format!("{BASE}library/a.md"),
            "data:text/plain,x".to_string(),
            format!("http://127.0.0.1:4321/{id}"),
        ] {
            assert!(!download_allowed(BASE, &not), "{not}");
        }
        assert!(!download_allowed(
            "",
            &format!("blob:http://127.0.0.1:4321/{id}")
        ));
    }

    #[test]
    fn a_file_in_an_open_folder() {
        assert_eq!(
            note_in(Path::new("/v"), Path::new("/v/a/b.md")).as_deref(),
            Some("a/b.md")
        );
        assert_eq!(note_in(Path::new("/v"), Path::new("/w/b.md")), None);
        assert_eq!(note_in(Path::new("/v"), Path::new("/v")), None);
        // (hidden: not the library's to open)
        assert_eq!(
            note_in(Path::new("/v"), Path::new("/v/.panda/trash/x.md")),
            None
        );
        assert_eq!(note_in(Path::new("/v/a"), Path::new("/v/ab.md")), None);
    }

    #[test]
    fn the_shells_keys_leave_cmd_s_to_the_menu_and_take_the_tabs() {
        // a file opened alone: Cmd-W is the menu's (its window closes)
        let lone = keys(true);
        assert_eq!(lone[0].bindings.get("secondary-w"), Some(&None));
        assert_eq!(
            lone[0].bindings.get("secondary-t"),
            Some(&Some("tab.new".into()))
        );
        let k = keys(false);
        assert_eq!(k.len(), 1);
        assert_eq!(k[0].context, None);
        let bound = |key: &str| k[0].bindings.get(key).cloned();
        assert_eq!(bound("secondary-s"), Some(None));
        assert_eq!(bound("secondary-w"), Some(Some("tab.close".into())));
        assert_eq!(bound("secondary-t"), Some(Some("tab.new".into())));
        assert_eq!(bound("ctrl-tab"), Some(Some("tab.next".into())));
        assert_eq!(bound("secondary-shift-]"), Some(Some("tab.next".into())));
        assert_eq!(bound("ctrl-shift-tab"), Some(Some("tab.previous".into())));
        assert_eq!(
            bound("secondary-shift-["),
            Some(Some("tab.previous".into()))
        );
        assert_eq!(bound("secondary-shift-t"), Some(Some("tab.reopen".into())));
        // the library switcher: the application's key only (a browser's
        // Ctrl-R reloads), for a file opened alone too
        assert_eq!(bound("ctrl-r"), Some(Some("library.switch".into())));
        assert_eq!(
            lone[0].bindings.get("ctrl-r"),
            Some(&Some("library.switch".into()))
        );
        // the tab of a number: Cmd-1 to Cmd-8, and Cmd-9 the last, as in a
        // browser
        assert_eq!(bound("secondary-1"), Some(Some("tab.show_1".into())));
        assert_eq!(bound("secondary-8"), Some(Some("tab.show_8".into())));
        assert_eq!(bound("secondary-9"), Some(Some("tab.show_last".into())));
        // (Cmd-N, Cmd-O and Shift-Cmd-W are the menus' alone; Ctrl-1 to
        // Ctrl-9 the page's own on an Apple keyboard: keymap.ts)
        assert_eq!(bound("cmd-r"), Some(Some("view.refresh".into())));
        assert_eq!(k[0].bindings.len(), 20);
    }

    #[test]
    fn the_keys_of_a_files_place_are_vs_codes_and_free() {
        assert!(place_keys(None).is_empty());
        let of = |m| place_keys(Some(m))[0].bindings.clone();
        let mac = of(FileManager::Finder);
        assert_eq!(mac["secondary-alt-r"].as_deref(), Some("files.reveal"));
        assert_eq!(mac["secondary-alt-c"].as_deref(), Some("files.copy_path"));
        assert_eq!(
            mac["secondary-shift-alt-c"].as_deref(),
            Some("files.copy_relative_path")
        );
        assert_eq!(of(FileManager::Other), mac);
        // (AltGr types with Ctrl and Alt on Windows: no such key there)
        let windows = of(FileManager::Explorer);
        assert_eq!(windows.len(), 2);
        assert!(windows.keys().all(|k| k.starts_with("shift-alt-")));
        // none is another of the application's, nor a menu's
        for block in [&mac, &windows] {
            for key in block.keys() {
                assert!(!keys(false)[0].bindings.contains_key(key), "{key}");
                let pressed = crate::menubar::key(key).unwrap();
                assert_eq!(crate::menubar::action_of(&pressed, &[]), None, "{key}");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_manager_is_told_an_address_with_nothing_of_a_name_left_bare() {
        let uri = |p: &str| show_items(Path::new(p)).0.remove(0);
        assert_eq!(uri("/home/me/Notes/a.md"), "file:///home/me/Notes/a.md");
        assert_eq!(
            uri("/n/two words, #1 100%?.md"),
            "file:///n/two%20words%2C%20%231%20100%25%3F.md"
        );
        assert_eq!(uri("/n/日 é.md"), "file:///n/%E6%97%A5%20%C3%A9.md");
        assert_eq!(
            uri("/n/a\n';$(x)`&"),
            "file:///n/a%0A%27%3B%24%28x%29%60%26"
        );
        assert_eq!(
            show_items(Path::new("/n")),
            (vec!["file:///n".to_string()], String::new())
        );
    }

    #[test]
    fn the_line_a_page_is_told_by() {
        let line = |what| to_page(what);
        assert_eq!(
            line(ToPage::CloseTab),
            r#"!!window.dispatchEvent(new CustomEvent("panda-app", { detail: {"command":"tab.close"}, cancelable: true }))"#
        );
        assert_eq!(
            line(ToPage::NewTab),
            r#"!!window.dispatchEvent(new CustomEvent("panda-app", { detail: {"command":"tab.new"}, cancelable: true }))"#
        );
        // a path is a JSON string, whatever its name holds: nothing in it
        // ends the string or the line
        let hostile = "a\"); alert(1); (\"\\\n</script>\u{2028}\u{2029}`${x}`'.md";
        let told = line(ToPage::Open(hostile));
        let detail = told
            .strip_prefix(r#"!!window.dispatchEvent(new CustomEvent("panda-app", { detail: "#)
            .and_then(|r| r.strip_suffix(", cancelable: true }))"))
            .unwrap();
        let value: Value = serde_json::from_str(detail).unwrap();
        assert_eq!(value, json!({ "open": hostile }));
        // (one JSON string: every quote in it escaped, no bare line
        // separator, which older JavaScript took for a line's end)
        assert_eq!(
            detail.matches('"').count() - detail.matches("\\\"").count(),
            4
        );
        assert!(!detail.contains(['\n', '\u{2028}', '\u{2029}']), "{detail}");
        assert!(detail.contains("\\u2028") && detail.contains("\\u2029"));
        assert!(line(ToPage::NextTab).contains(r#"{"command":"tab.next"}"#));
        assert!(line(ToPage::PreviousTab).contains(r#"{"command":"tab.previous"}"#));
        assert!(line(ToPage::Save).contains(r#"{"command":"note.save"}"#));
        // a menu's command: the table's only (`menubar`)
        assert_eq!(
            line(ToPage::Command("format.strong")),
            r#"!!window.dispatchEvent(new CustomEvent("panda-app", { detail: {"command":"format.strong"}, cancelable: true }))"#
        );
        for not in [
            "files.removed",
            "debug.record",
            "tab.close\"",
            "",
            "format.strong ",
        ] {
            assert_eq!(line(ToPage::Command(not)), "false", "{not}");
        }
        for name in crate::menubar::commands() {
            assert!(line(ToPage::Command(name)).contains(&format!(r#"{{"command":"{name}"}}"#)));
        }
        // what the page answered
        assert!(left_by_page("true"));
        assert!(left_by_page(" true\n"));
        for not in ["false", "", "null", "\"true\"", "1", "{}"] {
            assert!(!left_by_page(not), "{not}");
        }
    }

    #[test]
    fn the_persons_home_and_a_place_by_it() {
        let container = Path::new("/Users/me/Library/Containers/dev.kolen.panda/Data");
        assert_eq!(person_home(container), Path::new("/Users/me"));
        assert_eq!(person_home(Path::new("/home/me")), Path::new("/home/me"));
        assert_eq!(
            person_home(Path::new("/Users/me/Library/Containers")),
            Path::new("/Users/me/Library/Containers")
        );
        let home = Path::new("/Users/me");
        assert_eq!(place(Path::new("/Users/me/Notes"), home), "~/Notes");
        assert_eq!(place(Path::new("/Users/me/a b/c.md"), home), "~/a b/c.md");
        assert_eq!(place(home, home), "~");
        // (a name that only begins as the home's is not under it)
        assert_eq!(
            place(Path::new("/Users/meg/Notes"), home),
            "/Users/meg/Notes"
        );
        assert_eq!(
            place(Path::new("/Volumes/Disk/Notes"), home),
            "/Volumes/Disk/Notes"
        );
        assert_eq!(place(Path::new("/x"), Path::new("")), "/x");
    }

    #[test]
    fn where_a_folder_of_the_phone_is() {
        let on = "On My iPhone";
        let cloud = "/private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs";
        assert_eq!(
            ios_place(Path::new(&format!("{cloud}/Notes")), on),
            "iCloud Drive"
        );
        assert_eq!(
            ios_place(Path::new(&format!("{cloud}/Notes/Work/Week")), on),
            "iCloud Drive › Notes › Work"
        );
        // (iOS's `/var` is `/private/var`: either)
        assert_eq!(
            ios_place(
                Path::new("/var/mobile/Library/Mobile Documents/com~apple~CloudDocs/A"),
                on
            ),
            "iCloud Drive"
        );
        // another application's iCloud folder: its name is not in the path
        assert_eq!(
            ios_place(
                Path::new(
                    "/private/var/mobile/Library/Mobile Documents/iCloud~com~example~app/Documents/Vault"
                ),
                on
            ),
            "iCloud Drive"
        );
        // another application's folder: iOS gives its number, not its name
        assert_eq!(
            ios_place(
                Path::new(
                    "/private/var/mobile/Containers/Data/Application/00000000-0000-0000-0000-000000000000/Documents/Notes"
                ),
                "On My iPad"
            ),
            "On My iPad"
        );
        assert_eq!(ios_place(Path::new("/somewhere/else"), on), "");
    }

    /// A copy iOS gave in the Inbox goes to Panda's own folder, under a free
    /// name, never over a file; anything else is left where it is.
    #[test]
    fn a_copy_in_the_inbox_is_moved_into_pandas_own_folder() {
        let dir = tempfile::tempdir().unwrap();
        let own = panda_core::paths::real(dir.path()).unwrap();
        let inbox = own.join(IOS_INBOX);
        std::fs::create_dir(&inbox).unwrap();
        std::fs::write(own.join("Letter 2.md"), "there already").unwrap();
        std::fs::write(own.join("letter.md"), "there already, in another case").unwrap();
        std::fs::write(inbox.join("Letter.md"), "given").unwrap();
        // (Letter.md is taken in another case, Letter 2.md as it is)
        let moved = out_of_inbox(&own, &inbox.join("Letter.md"))
            .unwrap()
            .unwrap();
        assert_eq!(moved, own.join("Letter 3.md"));
        assert_eq!(std::fs::read_to_string(&moved).unwrap(), "given");
        assert!(!inbox.join("Letter.md").exists());
        assert_eq!(
            std::fs::read_to_string(own.join("Letter 2.md")).unwrap(),
            "there already"
        );
        // a name with no extension
        std::fs::write(inbox.join("Makefile"), "m").unwrap();
        assert_eq!(
            out_of_inbox(&own, &inbox.join("Makefile"))
                .unwrap()
                .unwrap(),
            own.join("Makefile")
        );
        // not in the Inbox itself: left
        std::fs::create_dir(inbox.join("sub")).unwrap();
        std::fs::write(inbox.join("sub/x.md"), "x").unwrap();
        assert!(out_of_inbox(&own, &inbox.join("sub/x.md")).is_none());
        assert!(out_of_inbox(&own, &own.join("Letter 2.md")).is_none());
        assert!(out_of_inbox(&own, Path::new("/elsewhere/Inbox/a.md")).is_none());
    }

    #[test]
    fn the_phones_switcher_list() {
        let entry = |p: &str| Recent {
            path: PathBuf::from(p),
            bookmark: vec![1],
        };
        let cloud = "/private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs";
        let recent = vec![
            entry(&format!("{cloud}/Work")),
            entry("/private/var/mobile/Containers/Data/Application/X/Documents/Notes"),
            entry(&format!("{cloud}/Old")),
        ];
        let rows = |current: &str| {
            ios_switcher_list(
                current,
                &recent,
                &["ssh://me@box/~/notes".into()],
                "On My iPhone",
            )
        };
        let summary = |rows: Vec<HostLibrary>| -> Vec<(String, String, bool, bool)> {
            rows.into_iter()
                .map(|r| (r.name, r.place, r.current, r.forgettable))
                .collect()
        };
        let s = |a: &str, b: &str, c, f| (a.to_string(), b.to_string(), c, f);
        // in Panda's own folder: it first, the picked ones most recent first
        assert_eq!(
            summary(rows(DRAFTS_KEY)),
            vec![
                s("Panda", "On My iPhone", true, false),
                s("Work", "iCloud Drive", false, true),
                s("Notes", "On My iPhone", false, true),
                s("Old", "iCloud Drive", false, true),
                s("notes", "ssh://me@box/~/notes", false, true),
            ]
        );
        // in a picked folder: it first, the others in their order, Panda last
        let all = rows(&format!("{cloud}/Old"));
        assert_eq!(
            summary(all.clone()),
            vec![
                s("Old", "iCloud Drive", true, false),
                s("Work", "iCloud Drive", false, true),
                s("Notes", "On My iPhone", false, true),
                s("notes", "ssh://me@box/~/notes", false, true),
                s("Panda", "On My iPhone", false, false),
            ]
        );
        assert_eq!(all[3].kind, LibraryKind::Remote);
        assert_eq!(all[4].kind, LibraryKind::Panda);
        assert_eq!(rows("ssh://me@box/~/notes")[0].kind, LibraryKind::Remote);
        assert!(all.iter().all(|r| !r.open));
        assert_eq!(all[1].key, format!("{cloud}/Work"));
        assert!(all.iter().all(|r| r.kind != LibraryKind::File));
        // nothing picked yet
        assert_eq!(
            summary(ios_switcher_list(DRAFTS_KEY, &[], &[], "On My iPad")),
            vec![s("Panda", "On My iPad", true, false)]
        );
        // a file opened alone ("Open in…"): a file's row, named and placed
        // as a folder is, by its path alone
        let with_file = vec![
            entry(&format!("{cloud}/Notes/Letter.md")),
            entry(&format!("{cloud}/Work")),
        ];
        let rows = ios_switcher_list(
            &format!("{cloud}/Notes/Letter.md"),
            &with_file,
            &[],
            "On My iPhone",
        );
        assert_eq!(
            summary(rows.clone()),
            vec![
                s("Letter.md", "iCloud Drive › Notes", true, false),
                s("Work", "iCloud Drive", false, true),
                s("Panda", "On My iPhone", false, false),
            ]
        );
        assert_eq!(
            rows.iter().map(|r| r.kind).collect::<Vec<_>>(),
            [LibraryKind::File, LibraryKind::Folder, LibraryKind::Panda]
        );
    }

    #[test]
    fn the_macs_switcher_list() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let (notes, work, old, letter, gone) = (
            home.join("Notes"),
            home.join("Work"),
            home.join("Old"),
            home.join("Letter.md"),
            home.join("Gone"),
        );
        for d in [&notes, &work, &old] {
            std::fs::create_dir(d).unwrap();
        }
        std::fs::write(&letter, "x").unwrap();
        let entry = |p: &Path| Recent {
            path: p.to_path_buf(),
            bookmark: vec![1],
        };
        let recent = [
            entry(&work),
            entry(&notes),
            entry(&letter),
            entry(&old),
            entry(&gone),
        ];
        let open = [
            (work.clone(), LibraryKind::Folder),
            (PathBuf::from("/c/Documents/Drafts"), LibraryKind::Panda),
            (notes.clone(), LibraryKind::Folder),
        ];
        let rows = switcher_list(Some(&notes), &open, &recent, &[], home);
        let seen: Vec<(&str, &str, LibraryKind, bool, bool, bool)> = rows
            .iter()
            .map(|r| {
                (
                    r.name.as_str(),
                    r.place.as_str(),
                    r.kind,
                    r.current,
                    r.open,
                    r.forgettable,
                )
            })
            .collect();
        assert_eq!(
            seen,
            vec![
                ("Notes", "~/Notes", LibraryKind::Folder, true, true, false),
                ("Work", "~/Work", LibraryKind::Folder, false, true, false),
                (
                    "Drafts",
                    "Panda’s own folder",
                    LibraryKind::Panda,
                    false,
                    true,
                    false
                ),
                (
                    "Letter.md",
                    "~/Letter.md",
                    LibraryKind::File,
                    false,
                    false,
                    true
                ),
                ("Old", "~/Old", LibraryKind::Folder, false, false, true),
                ("Gone", "~/Gone", LibraryKind::Folder, false, false, true),
            ]
        );
        assert_eq!(rows[0].key, notes.to_str().unwrap());
        assert_eq!(rows[2].key, DRAFTS_KEY);
        // Drafts' page: Drafts first; every other open one after it
        let rows = switcher_list(
            Some(Path::new("/c/Documents/Drafts")),
            &open,
            &recent,
            &[],
            home,
        );
        assert_eq!(rows[0].key, DRAFTS_KEY);
        assert!(rows[0].current && !rows[0].forgettable);
        assert_eq!(rows.iter().filter(|r| r.key == DRAFTS_KEY).count(), 1);
        // no window on Drafts: it comes last, never forgettable
        let rows = switcher_list(
            Some(&letter),
            &[(letter.clone(), LibraryKind::File)],
            &recent,
            &[],
            home,
        );
        assert_eq!(rows[0].name, "Letter.md");
        assert_eq!(rows[0].kind, LibraryKind::File);
        let last = rows.last().unwrap();
        assert_eq!(
            (last.key.as_str(), last.open, last.forgettable),
            (DRAFTS_KEY, false, false)
        );
        assert_eq!(rows.len(), 6);
    }

    #[test]
    fn untitled_notes_are_numbered() {
        assert_eq!(untitled(1), "Untitled.md");
        assert_eq!(untitled(2), "Untitled 2.md");
    }

    /// Other computers' folders: by their addresses, after this one's, and
    /// once.
    #[test]
    fn the_switchers_list_has_other_computers_folders() {
        let (home, notes) = (Path::new("/h"), PathBuf::from("/h/notes"));
        let (box_, gone) = ("ssh://me@box/~/notes", "ssh://far:22/srv/a b");
        let kept = [box_.to_string(), gone.to_string()];
        let open = [
            (PathBuf::from(box_), LibraryKind::Remote),
            (notes.clone(), LibraryKind::Folder),
        ];
        let rows = switcher_list(Some(Path::new(box_)), &open, &[], &kept, home);
        let said = |r: &HostLibrary| (r.name.clone(), r.place.clone(), r.kind, r.forgettable);
        let said: Vec<_> = rows.iter().map(said).collect();
        let row = |name: &str, place: &str, kind, forget| (name.into(), place.into(), kind, forget);
        assert!(rows[0].current && rows[0].open);
        assert_eq!(
            said,
            [
                row("notes", box_, LibraryKind::Remote, false),
                row("notes", "~/notes", LibraryKind::Folder, false),
                row("a b", gone, LibraryKind::Remote, true),
                row("Drafts", "Panda’s own folder", LibraryKind::Panda, false),
            ]
        );
    }

    #[test]
    fn the_recent_list() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        // none yet, or unreadable: empty
        assert!(recent(&data).is_empty());
        let a = Recent {
            path: "/v/a".into(),
            bookmark: vec![0, 1, 0xfe, 0xff],
        };
        let b = Recent {
            path: "/v/b".into(),
            bookmark: vec![7],
        };
        let list = remember(&remember(&[], a.clone()), b.clone());
        assert_eq!(list, vec![b.clone(), a.clone()]);
        // again: first, once
        let list = remember(&list, a.clone());
        assert_eq!(list, vec![a.clone(), b.clone()]);
        write_recent(&data, &list, None).unwrap();
        assert_eq!(recent(&data), list);
        assert_eq!(last(&data), None);
        // what was shown last: an entry, opened through its bookmark only,
        // or the Drafts folder
        write_recent(&data, &list, Some(&Last::Entry("/v/b".into()))).unwrap();
        assert_eq!(recent(&data), list);
        assert_eq!(last(&data), Some(Last::Entry("/v/b".into())));
        assert_eq!(
            last_entry(&list, &Last::Entry("/v/b".into())),
            Some(b.clone())
        );
        assert_eq!(last_entry(&list, &Last::Entry("/v/zz".into())), None);
        assert_eq!(last_entry(&list, &Last::Drafts), None);
        write_recent(&data, &list, Some(&Last::Drafts)).unwrap();
        assert_eq!(last(&data), Some(Last::Drafts));
        assert!(!data.join("recent.json.new").exists());
        assert_eq!(forget(&list, Path::new("/v/a")), vec![b.clone()]);
        // at most RECENT_MAX
        let mut long = list.clone();
        for i in 0..20 {
            long = remember(
                &long,
                Recent {
                    path: format!("/v/{i}").into(),
                    bookmark: vec![1],
                },
            );
        }
        assert_eq!(long.len(), RECENT_MAX);
        assert_eq!(long[0].path, Path::new("/v/19"));
        // a damaged file, or a damaged entry
        std::fs::write(data.join(RECENT_FILE), "{").unwrap();
        assert!(recent(&data).is_empty());
        // an entry without a bookmark is never kept or opened: a changed
        // file cannot point the application at a folder by its path alone
        // (its container, say)
        let container = "/Users/x/Library/Containers/dev.kolen.panda/Data";
        std::fs::write(
            data.join(RECENT_FILE),
            format!(
                r#"{{"folders": [{{"path": "/v/x", "bookmark": "zz"}}, {{"path": "{container}"}},
                {{"path": "/v/e", "bookmark": ""}}, {{"path": "/v/n", "bookmark": null}}, {{}},
                {{"path": "/v/y", "bookmark": "0a0b"}}]}}"#
            ),
        )
        .unwrap();
        let read = recent(&data);
        assert_eq!(
            read,
            vec![Recent {
                path: "/v/y".into(),
                bookmark: vec![10, 11]
            }]
        );
        // and what is written again holds only that
        write_recent(&data, &read, None).unwrap();
        let text = std::fs::read_to_string(data.join(RECENT_FILE)).unwrap();
        assert!(
            !text.contains(container) && !text.contains("/v/n"),
            "{text}"
        );
    }

    #[test]
    fn a_server_started_and_stopped_in_this_process() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("library");
        std::fs::create_dir(&library).unwrap();
        std::fs::write(library.join("a.md"), "# A\n").unwrap();
        let data = dir.path().join("data");
        let get = |addr: &str, path: &str| -> String {
            use std::io::{Read, Write};
            let mut s = std::net::TcpStream::connect(addr).unwrap();
            write!(
                s,
                "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        let running = start(
            &library.join("a.md"),
            data.clone(),
            "/nonexistent".into(),
            None,
            None,
        )
        .unwrap();
        let base = running.base().to_string();
        let rest = base.strip_prefix("http://127.0.0.1:").unwrap();
        let (port, secret) = rest.split_once('/').unwrap();
        let secret = secret.trim_end_matches('/');
        assert_eq!(secret.len(), 32);
        assert!(running.address().ends_with("/#a.md"));
        assert_eq!(
            running.library(),
            panda_core::paths::real(&library).unwrap()
        );
        let addr = format!("127.0.0.1:{port}");
        assert!(get(&addr, &format!("/{secret}/healthz")).contains("200 OK"));
        assert!(get(&addr, &format!("/{secret}/library/a.md")).ends_with("# A\n"));
        assert!(get(&addr, "/healthz").starts_with("HTTP/1.1 404"));
        // a second server on the same library and data folder is refused
        // while the first holds it, and allowed once it stopped
        // (the folder's fault: another server holds it)
        assert!(matches!(
            start(&library, data.clone(), "/nonexistent".into(), None, None),
            Err(StartError::Folder(_))
        ));
        running.stop();
        assert!(std::net::TcpStream::connect(&addr).is_err());
        let again = start(&library, data.clone(), "/nonexistent".into(), None, None).unwrap();
        assert_ne!(again.base(), base);
        drop(again);
        // a folder that cannot be listed is refused, as it is
        use crate::test_system::{Access, access};
        let closed = dir.path().join("closed");
        std::fs::create_dir(&closed).unwrap();
        access(&closed, Access::Unlisted);
        if std::fs::read_dir(&closed).is_err() {
            // (not as root, which may list anything)
            let e = start(&closed, data, "/nonexistent".into(), None, None)
                .err()
                .unwrap();
            match e {
                StartError::Folder(e) => {
                    assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}")
                }
                StartError::Server(e) => panic!("the folder's fault, not the server's: {e}"),
            }
        }
        access(&closed, Access::Mine);
    }

    /// The install line, run by `sh` in a made-up home, makes the link to
    /// the bundle's command, whatever the bundle's name holds (a space, a
    /// quote, a `$`, a backquote, non-ASCII letters); run again for a new
    /// place of the application, it replaces the link.
    #[cfg(unix)]
    #[test]
    fn the_install_line_makes_the_link() {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(shell_word("a b"), "'a b'");
        assert_eq!(shell_word("it's"), r"'it'\''s'");
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir(&home).unwrap();
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../panda-app/bin/panda");
        let link = home.join(".local/bin/panda");
        // the line run by `sh`, with no terminal: its status
        let run = |bundle: &Path| -> bool {
            std::fs::create_dir_all(bundle.join("Contents/Resources/bin")).unwrap();
            std::fs::write(bundle.join("Contents/Info.plist"), "<plist/>\n").unwrap();
            let command = bundle.join(COMMAND_IN_BUNDLE);
            std::fs::copy(&script, &command).unwrap();
            std::fs::set_permissions(&command, std::fs::Permissions::from_mode(0o755)).unwrap();
            let line = install_line(bundle).unwrap();
            std::process::Command::new("sh")
                .arg("-c")
                .arg(&line)
                .env("HOME", &home)
                .stdin(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        // (the real path, which the line writes: a Mac's temporary folder is
        // reached through a link)
        let real = panda_core::paths::real(dir.path()).unwrap();
        let first = real.join("Apps/Pan'da $HOME `x` \"q\" é 日本.app");
        assert!(run(&first));
        assert_eq!(
            std::fs::read_link(&link).unwrap(),
            first.join(COMMAND_IN_BUNDLE)
        );
        // again: the same link, said and kept
        assert!(run(&first));
        // a Panda moved: its link replaced
        let moved = real.join("Moved/-Panda.app");
        assert!(run(&moved));
        assert_eq!(
            std::fs::read_link(&link).unwrap(),
            moved.join(COMMAND_IN_BUNDLE)
        );
        // the server build's program there (a file): left, status 1
        std::fs::remove_file(&link).unwrap();
        std::fs::write(&link, "server build\n").unwrap();
        assert!(!run(&moved));
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "server build\n");
        // a link to something else: left too
        std::fs::remove_file(&link).unwrap();
        crate::test_system::symlink("/opt/other/panda", &link);
        assert!(!run(&moved));
        assert_eq!(
            std::fs::read_link(&link).unwrap(),
            Path::new("/opt/other/panda")
        );
        let text = install_text("LINE");
        assert!(text.contains("\n\nLINE\n\n"));
        assert!(text.contains("PATH"));
    }
}
