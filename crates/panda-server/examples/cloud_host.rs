//! The end-to-end tests' made-up application around a coordinated
//! library (DESIGN, "Coordinated reads and saves"): a server of LIBRARY as
//! `panda serve` runs one, its reads and writes through a made-up file
//! coordinator that plays iCloud Drive's part, so that the page's marks of
//! notes not downloaded, the opening that waits while one is fetched, and
//! the search that leaves them are tested in the browsers. Built only for
//! the tests (`cargo build --example cloud_host`, by `scripts/e2e`): an
//! example, never part of `panda` nor of an application.
//!
//! The notes "not downloaded" are those named in REMOTE (paths of the
//! library, one a line, read at each question), until one is read through
//! the coordinator (an opening: it then waits [`FETCH`], as iOS fetching
//! it does) or a search asks for them to be fetched. Every call is written
//! to RECORD, one line each (`read PATH`, `write PATH`, `move FROM -> TO`,
//! `fetch N`), for the tests to read.
//!
//! With `--hold FILE`, a listing is made slow as iOS makes a library's
//! first one (DESIGN, "The first opening of a library, shown as it
//! happens"): a page's listing (its threads,
//! `panda_server::docs::LISTING_THREAD`) does not read a folder named in
//! FILE (a path of the library, one a line, read again every 50 ms) while
//! it is named there (`Coordinator::reading_folder`). Nothing else waits:
//! a file the watcher reports there is listed at once.
//!
//!     cloud_host LIBRARY --data DIR --ui DIR --settings FILE --temporary DIR --remote FILE --record FILE [--hold FILE]

use std::collections::HashSet;
use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use panda_core::coordinated::Coordinator;
use panda_server::{AppState, Config, Coordination, DEBOUNCE, stopped};

/// How long a note not downloaded takes to read: on a phone, iCloud
/// Drive took 1.0 to 1.4 s.
const FETCH: Duration = Duration::from_millis(1200);

struct MadeUp {
    root: PathBuf,
    remote: PathBuf,
    record: PathBuf,
    /// The folders whose listing is held (`--hold`).
    hold: Option<PathBuf>,
    /// Read since (or fetched): on the device now.
    downloaded: Mutex<HashSet<PathBuf>>,
}

impl MadeUp {
    fn rel(&self, p: &Path) -> String {
        p.strip_prefix(&self.root)
            .unwrap_or(p)
            .to_string_lossy()
            .into_owned()
    }

    fn said(&self, line: &str) {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.record)
        {
            let _ = writeln!(f, "{line}");
        }
    }

    fn named(&self, file: &Path) -> bool {
        let rel = self.rel(file);
        std::fs::read_to_string(&self.remote)
            .unwrap_or_default()
            .lines()
            .any(|l| l.trim() == rel)
    }

    /// `file`'s content on the device now: its change time moved, as the
    /// system's fetch moves it (the content written, its "dataless" flag
    /// cleared), which has the core ask about it again.
    fn downloaded(&self, file: &Path) {
        self.downloaded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(file.to_path_buf());
        if let Ok(m) = std::fs::metadata(file) {
            let _ = std::fs::set_permissions(file, m.permissions());
        }
    }

    /// Whether the folder `dir` is named in the hold file.
    fn held(&self, dir: &Path) -> bool {
        let Some(hold) = &self.hold else {
            return false;
        };
        let dir = self.rel(dir);
        std::fs::read_to_string(hold)
            .unwrap_or_default()
            .lines()
            .any(|l| !l.trim().is_empty() && l.trim() == dir)
    }

    fn is_remote(&self, file: &Path) -> bool {
        self.named(file)
            && !self
                .downloaded
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(file)
    }
}

impl Coordinator for MadeUp {
    fn read(&self, file: &Path, read: &mut dyn FnMut(&Path)) -> io::Result<()> {
        self.said(&format!("read {}", self.rel(file)));
        if self.is_remote(file) {
            std::thread::sleep(FETCH);
            self.downloaded(file);
        }
        read(file);
        Ok(())
    }

    fn write(&self, item: &Path, write: &mut dyn FnMut(&Path)) -> io::Result<()> {
        self.said(&format!("write {}", self.rel(item)));
        write(item);
        Ok(())
    }

    fn moving(
        &self,
        from: &Path,
        to: &Path,
        f: &mut dyn FnMut(&Path, &Path) -> bool,
    ) -> io::Result<()> {
        self.said(&format!("move {} -> {}", self.rel(from), self.rel(to)));
        f(from, to);
        Ok(())
    }

    fn remote(&self, file: &Path) -> bool {
        self.is_remote(file)
    }

    fn reading_folder(&self, dir: &Path) {
        let listing = std::thread::current().name() == Some(panda_server::docs::LISTING_THREAD);
        while listing && self.held(dir) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn fetch(&self, files: &[PathBuf]) {
        self.said(&format!("fetch {}", files.len()));
        for f in files {
            self.downloaded(f);
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cloud_host: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (mut library, mut data, mut ui, mut settings) = (None, None, None, None);
    let (mut temporary, mut remote, mut record, mut hold) = (None, None, None, None);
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
            "--temporary" => temporary = Some(value()?),
            "--remote" => remote = Some(value()?),
            "--record" => record = Some(value()?),
            "--hold" => hold = Some(value()?),
            a if a.starts_with('-') => return Err(format!("unknown option {a}")),
            _ => library = Some(PathBuf::from(arg)),
        }
    }
    let (Some(library), Some(data), Some(ui), Some(temporary), Some(remote), Some(record)) =
        (library, data, ui, temporary, remote, record)
    else {
        return Err(
            "usage: cloud_host LIBRARY --data DIR --ui DIR [--settings FILE] \
                    --temporary DIR --remote FILE --record FILE [--hold FILE]"
                .into(),
        );
    };
    let root = panda_core::paths::real(&library).map_err(|e| e.to_string())?;
    let made_up = Arc::new(MadeUp {
        root: root.clone(),
        remote,
        record,
        hold,
        downloaded: Mutex::new(HashSet::new()),
    });
    let state = AppState::new(Config {
        library: root,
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
        shell_keys: Vec::new(),
        lone: None,
        own: None,
        trusted: false,
        host: None,
        coordination: Some(Coordination {
            coordinator: made_up,
            temporary,
        }),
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
        "cloud_host: serving {} at http://{at}/",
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
