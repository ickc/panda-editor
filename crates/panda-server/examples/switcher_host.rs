//! The end-to-end tests' made-up application (DESIGN, "The library
//! switcher"): a server of LIBRARY as `panda serve` runs
//! one, with the application's keys (`shell::keys`, Ctrl-R among them) and
//! a host of made-up libraries around it, so that the page's switcher is
//! tested in the browsers. Built only for the tests (`cargo build
//! --example switcher_host`, by `scripts/e2e`): an example, never part of
//! `panda` nor of an application, so a person cannot reach it by accident.
//!
//! Its libraries are names and words only: no path, no folder, nothing on
//! disk is named by them, so it can never point at a real folder. A switch
//! does nothing but write what was asked to RECORD, one line each, for the
//! tests to read: `switch NAME`, `open-folder` or `open-folder NAME`,
//! `forget NAME`. One library cannot be reached ("Old notes"), one is
//! Panda's own folder (never forgotten). With `--menus FILE` it has menus
//! that follow the page (DESIGN, "Menus that say their state"), and
//! writes each state it is told there, a line each: `off NAME… | on
//! NAME…`. With `--file-manager finder|explorer|other` it is a desktop
//! application of that system (DESIGN, "A file's place on the computer"),
//! without it a phone's: it shows nothing and copies nothing, and writes
//! `reveal PATH` and `copy TEXT`.
//!
//!     switcher_host LIBRARY --data DIR --ui DIR --settings FILE --record FILE [--menus FILE] [--file-manager NAME]

use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use panda_core::protocol::{FileManager, LibraryKind};
use panda_server::host::{Host, HostLibrary};
use panda_server::{AppState, Config, DEBOUNCE, shell, stopped};

/// The made-up libraries: the served one's name first (the current), then
/// the others, most recent first, as an application keeps them.
struct MadeUp {
    current: String,
    list: Mutex<Vec<HostLibrary>>,
    record: PathBuf,
    /// Where the menus' states go, when it has menus.
    menus: Option<PathBuf>,
    /// The system's file manager, when it has one.
    manager: Option<FileManager>,
}

/// The library that cannot be reached, and its sentence.
const UNREACHABLE: &str = "Old notes";
const WHY: &str = "Old notes cannot be reached: its folder was moved or removed.";

impl MadeUp {
    fn new(
        current: String,
        record: PathBuf,
        menus: Option<PathBuf>,
        manager: Option<FileManager>,
    ) -> MadeUp {
        let row = |key: &str, place: &str, kind, open, forgettable| HostLibrary {
            key: key.into(),
            name: key.into(),
            place: place.into(),
            kind,
            current: false,
            open,
            forgettable,
        };
        let mut first = row(
            &current,
            "Made up › the test’s library",
            LibraryKind::Folder,
            true,
            true,
        );
        first.current = true;
        MadeUp {
            list: Mutex::new(vec![
                first,
                row(
                    "Research",
                    "Made up › Documents",
                    LibraryKind::Folder,
                    true,
                    true,
                ),
                row(
                    "Panda",
                    "Made up › Panda’s own folder",
                    LibraryKind::Panda,
                    false,
                    false,
                ),
                row(
                    UNREACHABLE,
                    "Made up › a disk unplugged",
                    LibraryKind::Folder,
                    false,
                    true,
                ),
                row("Letter.md", "", LibraryKind::File, false, true),
            ]),
            current,
            record,
            menus,
            manager,
        }
    }

    /// One line of what was asked, for the tests.
    fn said(&self, line: &str) {
        write_line(&self.record, line);
    }

    fn known(&self, key: &str) -> Result<(), String> {
        let list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        if list.iter().any(|l| l.key == key) {
            Ok(())
        } else {
            // (the server gives back only keys it was given: never here)
            Err(format!("no library {key:?} was listed"))
        }
    }
}

/// `line` added to the file `to`.
fn write_line(to: &std::path::Path, line: &str) {
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(to)
        .and_then(|mut f| writeln!(f, "{line}"));
    if let Err(e) = written {
        eprintln!("switcher_host: {}: {e}", to.display());
    }
}

impl Host for MadeUp {
    fn file_manager(&self) -> Option<FileManager> {
        self.manager
    }

    fn reveal(&self, path: &std::path::Path) -> Result<(), String> {
        self.said(&format!("reveal {}", path.display()));
        Ok(())
    }

    fn copy(&self, text: &str) -> Result<(), String> {
        self.said(&format!("copy {text}"));
        Ok(())
    }

    fn wants_menus(&self) -> bool {
        self.menus.is_some()
    }

    fn menus(&self, state: panda_server::menubar::MenuState) {
        if let Some(file) = &self.menus {
            write_line(
                file,
                &format!("off {} | on {}", state.off.join(" "), state.on.join(" ")),
            );
        }
    }

    fn libraries(&self) -> Vec<HostLibrary> {
        self.list.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn switch(&self, key: &str) -> Result<(), String> {
        self.known(key)?;
        self.said(&format!("switch {key}"));
        if key == UNREACHABLE {
            return Err(WHY.into());
        }
        Ok(())
    }

    fn open_folder(&self, key: Option<&str>) -> Result<(), String> {
        match key {
            Some(key) => {
                self.known(key)?;
                self.said(&format!("open-folder {key}"));
            }
            None => self.said("open-folder"),
        }
        Ok(())
    }

    fn forget(&self, key: &str) -> Result<(), String> {
        self.known(key)?;
        if key == self.current {
            return Err("the current library is never forgotten".into());
        }
        self.said(&format!("forget {key}"));
        self.list
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|l| l.key != key);
        Ok(())
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("switcher_host: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (mut library, mut data, mut ui, mut settings, mut record, mut menus) =
        (None, None, None, None, None, None);
    let mut manager = None;
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .map(PathBuf::from)
                .ok_or(format!("{arg} needs a value"))
        };
        match arg.as_str() {
            "--data" => data = Some(value()?),
            "--ui" => ui = Some(value()?),
            "--settings" => settings = Some(value()?),
            "--record" => record = Some(value()?),
            "--menus" => menus = Some(value()?),
            "--file-manager" => {
                manager = Some(match value()?.to_str() {
                    Some("finder") => FileManager::Finder,
                    Some("explorer") => FileManager::Explorer,
                    Some("other") => FileManager::Other,
                    _ => return Err("--file-manager is finder, explorer or other".into()),
                });
            }
            a if a.starts_with('-') => return Err(format!("unknown option {a}")),
            _ => library = Some(PathBuf::from(arg)),
        }
    }
    let (Some(library), Some(data), Some(ui), Some(record)) = (library, data, ui, record) else {
        return Err(
            "usage: switcher_host LIBRARY --data DIR --ui DIR [--settings FILE] --record FILE [--menus FILE] [--file-manager NAME]"
                .into(),
        );
    };
    let name = panda_core::paths::real(&library)
        .ok()
        .and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
        .ok_or("which folder?")?;
    let host = Arc::new(MadeUp::new(name, record, menus, manager));
    let state = AppState::new(Config {
        library,
        data,
        ui,
        allow_login: None,
        tailnet_name: None,
        secret: None,
        debounce: DEBOUNCE,
        watch: true,
        settings,
        // (each browser keeps its own: the tests' pages run at once)
        memory: false,
        // the application's keys: Ctrl-R is the switcher's
        shell_keys: [shell::keys(false), shell::place_keys(manager)].concat(),
        lone: None,
        own: None,
        trusted: false,
        host: Some(host),
        coordination: None,
        read_only: false,
        git: false,
        application: false,
        sync: None,
    })
    .map_err(|e| e.to_string())?;
    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .map_err(|e| e.to_string())?;
    let at = listener.local_addr().map_err(|e| e.to_string())?;
    println!(
        "switcher_host: serving {} at http://{at}/",
        state.docs.library().root().display()
    );
    tokio::select! {
        served = panda_server::serve(listener, state.clone()) => served.map_err(|e| e.to_string())?,
        () = stopped() => {}
    }
    let docs = state.docs.clone();
    let _ = tokio::task::spawn_blocking(move || docs.flush_all()).await;
    Ok(())
}
