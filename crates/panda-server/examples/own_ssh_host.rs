//! The end-to-end tests' and the launch check's made-up application around
//! Panda's own SSH (DESIGN, "Git in Panda", "Panda's own SSH"): a
//! server of LIBRARY started as the applications start theirs
//! (`shell::sync_by`, then `shell::start`), syncing with Panda's own SSH
//! (its key in a file of DATA: `DATA/ssh/ed25519`, the bench build's
//! store), and the tests' own SSH server (panda-core's
//! `git/test_sshd.rs`) on the loopback, serving the bare repository
//! REMOTE and taking only Panda's key. LIBRARY's `origin` is pointed at
//! it. Built only for the tests (`cargo build --example own_ssh_host`): an
//! example, never part of `panda` nor of an application.
//!
//! Written beside DATA: `url` (the page's address, with its secret) and
//! `host-fingerprint` (the server's key's, for the page's question).
//! Runs until SIGTERM or Ctrl-C.
//!
//!     own_ssh_host LIBRARY --data DIR --ui DIR --remote BARE [--settings FILE]

#[path = "../../panda-core/src/git/test_sshd.rs"]
mod test_sshd;
#[path = "../../panda-core/src/test_system.rs"]
mod test_system;

use std::path::PathBuf;
use std::process::{Command, ExitCode};

use panda_server::git::SyncBy;
use panda_server::shell;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("own_ssh_host: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (mut library, mut data, mut ui, mut settings, mut remote) = (None, None, None, None, None);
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
            "--remote" => remote = Some(value()?),
            a if a.starts_with('-') => return Err(format!("unknown option {a}")),
            _ => library = Some(PathBuf::from(arg)),
        }
    }
    let (Some(library), Some(data), Some(ui), Some(remote)) = (library, data, ui, remote) else {
        return Err(
            "usage: own_ssh_host LIBRARY --data DIR --ui DIR --remote BARE [--settings FILE]"
                .into(),
        );
    };
    std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
    let data = panda_core::paths::real(&data).map_err(|e| e.to_string())?;
    let remote = panda_core::paths::real(&remote).map_err(|e| e.to_string())?;
    let beside = data.parent().ok_or("DATA has no folder")?.to_path_buf();
    let by = SyncBy::own_in_file(&data);
    let SyncBy::Own(own) = &by else {
        return Err("not Panda’s own SSH".into());
    };
    let public = own.key().public()?;
    let served = remote.parent().ok_or("REMOTE has no folder")?;
    let sshd = test_sshd::Sshd::start(served, vec![public], &beside.join("ssh.log"));
    let url = format!("ssh://127.0.0.1:{}{}", sshd.port, remote.display());
    let set = Command::new("git")
        .arg("-C")
        .arg(&library)
        .args(["remote", "set-url", "origin", &url])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .map_err(|e| e.to_string())?;
    if !set.success() {
        return Err("git remote set-url failed".into());
    }
    std::fs::write(
        beside.join("host-fingerprint"),
        panda_core::git::hosts::fingerprint(&sshd.host_key()),
    )
    .map_err(|e| e.to_string())?;
    // as the applications do at their start, then for each library
    shell::sync_by(by);
    let running = shell::start(&library, data, ui, settings, None).map_err(|e| e.to_string())?;
    std::fs::write(beside.join("url"), running.address()).map_err(|e| e.to_string())?;
    println!("own_ssh_host: serving {}", running.library().display());
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(panda_server::stopped());
    running.stop();
    drop(sshd);
    Ok(())
}
