//! The tests' stand-in for a desktop application's "Open Remote…" (DESIGN,
//! "A library over SSH", "In the applications"): the near end with its page,
//! as the application starts it, and what it is told written to standard
//! output, a line each: `at ADDRESS`, `opened KEY NOTE`, `asks`, `settled`,
//! and for the library's page `switch KEY`, `open-remote`, `settings`,
//! `menus`.
//! Started by `ssh` it is the program that asks, as the application is.
//! Never part of `panda` nor of an application.
//!
//! `--one-window` (last): as a phone's, whose lost connection is asked about
//! in the library's page.
//! `--own-ssh USER` (with the feature of that name): through Panda's own SSH,
//! as USER where an address names none, its key in a file of the data folder.
//!
//!     remote_window --data DIR --ui DIR [--settings FILE] [--connect KEY] [--own-ssh USER] [--one-window]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use panda_core::protocol::LibraryKind;
use panda_server::host::{Host, HostLibrary};
use panda_server::remote::{Events, Setup};
use panda_server::shell;

/// Its window, which has the library of this key.
struct Page(Arc<OnceLock<PathBuf>>);

/// Its libraries: the ones connected to, and one of this computer.
struct Around {
    data: PathBuf,
    /// The library shown.
    key: Arc<OnceLock<PathBuf>>,
}

impl Host for Around {
    fn libraries(&self) -> Vec<HostLibrary> {
        let mut open = vec![(PathBuf::from("/here/Of here"), LibraryKind::Folder)];
        open.extend(self.key.get().map(|k| (k.clone(), LibraryKind::Remote)));
        let current = self.key.get().map(PathBuf::as_path);
        let kept = panda_server::remote::kept(&self.data);
        shell::switcher_list(current, &open, &[], &kept, Path::new("/here"))
    }
    fn switch(&self, key: &str) -> Result<(), String> {
        say(format!("switch {key}"));
        Ok(())
    }
    fn open_folder(&self, _: Option<&str>) -> Result<(), String> {
        say("open-folder".into());
        Ok(())
    }
    fn has_remote(&self) -> bool {
        true
    }
    fn open_remote(&self) -> Result<(), String> {
        say("open-remote".into());
        Ok(())
    }
    fn forget(&self, key: &str) -> Result<(), String> {
        panda_server::remote::forget(&self.data, key).map_err(|e| e.to_string())
    }
    fn has_settings(&self) -> bool {
        true
    }
    fn settings(&self) -> Result<(), String> {
        say("settings".into());
        Ok(())
    }
    fn wants_menus(&self) -> bool {
        true
    }
    fn menus(&self, _: panda_server::menubar::MenuState) {
        say("menus".into());
    }
}

fn say(line: String) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

impl Events for Page {
    fn is_open(&self, _: &str) -> bool {
        false
    }
    fn opened(&self, key: &str, note: Option<String>) {
        let _ = self.0.set(key.into());
        say(format!("opened {key} {}", note.unwrap_or_default()));
    }
    fn asks(&self) {
        say("asks".into());
    }
    fn settled(&self) {
        say("settled".into());
    }
    fn left(&self) {
        say("left".into());
    }
}

#[cfg(feature = "own-ssh")]
fn own(data: &Path, user: &Path) -> Option<panda_server::remote::OwnSsh> {
    use panda_core::git::{key::FileStore, own::Own};
    let folder = data.join("ssh");
    let store = Arc::new(FileStore::new(&folder));
    let user = user.to_str().unwrap().to_string();
    Some(Arc::new(Own::new(store, &folder, user)))
}

#[cfg(not(feature = "own-ssh"))]
fn own(_: &Path, _: &Path) -> Option<panda_server::remote::OwnSsh> {
    panic!("not built with own-ssh")
}

fn main() {
    if let Some(status) = panda_server::remote::askpass() {
        std::process::exit(status);
    }
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    let one_window = args.last().is_some_and(|a| a == "--one-window");
    args.truncate(args.len() - usize::from(one_window));
    let mut args = args.into_iter();
    let (mut data, mut ui, mut settings, mut connect, mut user) = (None, None, None, None, None);
    while let Some(arg) = args.next() {
        let value = args.next().map(PathBuf::from);
        match arg.as_str() {
            "--data" => data = value,
            "--ui" => ui = value,
            "--settings" => settings = value,
            "--connect" => connect = value,
            "--own-ssh" => user = value,
            _ => panic!(
                "remote_window --data DIR --ui DIR [--settings FILE] [--connect KEY] [--own-ssh USER] [--one-window]"
            ),
        }
    }
    let data = data.expect("--data");
    let key = Arc::new(OnceLock::new());
    let around = Around {
        data: data.clone(),
        key: key.clone(),
    };
    let own_ssh = user.and_then(|u| own(&data, &u));
    let running = shell::start_remote(Setup {
        ui: ui.expect("--ui"),
        data,
        settings,
        path: Box::new(|| None),
        askpass: std::env::current_exe().unwrap(),
        own_ssh,
        one_window,
        host: Some(Arc::new(around)),
        connect: connect.map(|c| c.to_str().unwrap().to_string()),
        events: Arc::new(Page(key)),
    })
    .unwrap();
    say(format!("at {}{}", running.base(), shell::CONNECT_PAGE));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(panda_server::stopped());
    running.stop();
}
