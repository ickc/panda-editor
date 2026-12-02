//! The end-to-end tests' made-up application (DESIGN, "The library
//! switcher", "The test host"): a server of LIBRARY as `panda serve` runs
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
//! Panda's own folder (never forgotten).
//!
//!     switcher_host LIBRARY --data DIR --ui DIR --settings FILE --record FILE

use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use panda_core::protocol::LibraryKind;
use panda_server::host::{Host, HostLibrary};
use panda_server::{AppState, Config, DEBOUNCE, shell, stopped};

/// The made-up libraries: the served one's name first (the current), then
/// the others, most recent first, as an application keeps them.
struct MadeUp {
    current: String,
    list: Mutex<Vec<HostLibrary>>,
    record: PathBuf,
}

/// The library that cannot be reached, and its sentence.
const UNREACHABLE: &str = "Old notes";
const WHY: &str = "Old notes cannot be reached: its folder was moved or removed.";

impl MadeUp {
    fn new(current: String, record: PathBuf) -> MadeUp {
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
        }
    }

    /// One line of what was asked, for the tests.
    fn said(&self, line: &str) {
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.record)
            .and_then(|mut f| writeln!(f, "{line}"));
        if let Err(e) = written {
            eprintln!("switcher_host: {}: {e}", self.record.display());
        }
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

impl Host for MadeUp {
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
    let (mut library, mut data, mut ui, mut settings, mut record) = (None, None, None, None, None);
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
            a if a.starts_with('-') => return Err(format!("unknown option {a}")),
            _ => library = Some(PathBuf::from(arg)),
        }
    }
    let (Some(library), Some(data), Some(ui), Some(record)) = (library, data, ui, record) else {
        return Err(
            "usage: switcher_host LIBRARY --data DIR --ui DIR [--settings FILE] --record FILE"
                .into(),
        );
    };
    let name = library
        .canonicalize()
        .ok()
        .and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned()))
        .ok_or("which folder?")?;
    let host = Arc::new(MadeUp::new(name, record));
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
        shell_keys: shell::keys(false),
        lone: None,
        own: None,
        trusted: false,
        host: Some(host),
        coordination: None,
        read_only: false,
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
