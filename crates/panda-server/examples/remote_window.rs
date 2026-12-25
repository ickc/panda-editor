//! The tests' stand-in for a desktop application's "Open Remote…" (DESIGN,
//! "A library over SSH", "In the applications"): the near end with its page,
//! as the application starts it, and what it is told written to standard
//! output, a line each: `at ADDRESS`, `opened KEY NOTE`, `asks`, `settled`.
//! Started by `ssh` it is the program that asks, as the application is.
//! Never part of `panda` nor of an application.
//!
//!     remote_window --data DIR --ui DIR [--settings FILE]

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use panda_server::remote::{Events, Setup};
use panda_server::shell;

struct Told;

fn say(line: String) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

impl Events for Told {
    fn is_open(&self, _: &str) -> bool {
        false
    }
    fn opened(&self, key: &str, note: Option<String>) {
        say(format!("opened {key} {}", note.unwrap_or_default()));
    }
    fn asks(&self) {
        say("asks".into());
    }
    fn settled(&self) {
        say("settled".into());
    }
}

fn main() {
    if let Some(status) = panda_server::remote::askpass() {
        std::process::exit(status);
    }
    let mut args = std::env::args().skip(1);
    let (mut data, mut ui, mut settings) = (None, None, None);
    while let Some(arg) = args.next() {
        let value = args.next().map(PathBuf::from);
        match arg.as_str() {
            "--data" => data = value,
            "--ui" => ui = value,
            "--settings" => settings = value,
            _ => panic!("remote_window --data DIR --ui DIR [--settings FILE]"),
        }
    }
    let running = shell::start_remote(Setup {
        ui: ui.expect("--ui"),
        data: data.expect("--data"),
        settings,
        path: Box::new(|| None),
        askpass: std::env::current_exe().unwrap(),
        events: Arc::new(Told),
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
