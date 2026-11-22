//! `panda serve FOLDER [--data DIR] [--port 7263] [--ui DIR] [--allow-login NAME]`

#![forbid(unsafe_code)]

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use panda_core::settings;
use panda_server::{AppState, Config, DEBOUNCE};

const USAGE: &str =
    "usage: panda serve FOLDER [--data DIR] [--port 7263] [--ui DIR] [--allow-login NAME]

Serves the Markdown files of FOLDER for editing in a browser, on the
loopback address only (127.0.0.1). --data is where the vault's history is
kept, in a folder named by the vault's identifier (default: the
platform's data folder, ~/.local/share/panda on Linux); never inside the
vault. --port 0 takes a free port; the address is printed. --ui is the
built interface (default ui/dist). --allow-login requires Tailscale's
Tailscale-User-Login header to be NAME on every request (for `tailscale
serve`).";

struct Args {
    vault: PathBuf,
    data: Option<PathBuf>,
    port: u16,
    ui: PathBuf,
    allow_login: Option<String>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    if args.next().as_deref() != Some("serve") {
        return Err("the only command is `serve`".into());
    }
    let mut vault = None;
    let mut data = None;
    let mut port = 7263;
    let mut ui = PathBuf::from("ui/dist");
    let mut allow_login = None;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--port" => port = value()?.parse().map_err(|_| "--port takes a number")?,
            "--ui" => ui = PathBuf::from(value()?),
            "--data" => data = Some(PathBuf::from(value()?)),
            "--allow-login" => allow_login = Some(value()?),
            "-h" | "--help" => return Err(String::new()),
            a if a.starts_with('-') => return Err(format!("unknown option {a}")),
            _ if vault.is_none() => vault = Some(PathBuf::from(arg)),
            _ => return Err("one folder only".into()),
        }
    }
    Ok(Args {
        vault: vault.ok_or("which folder?")?,
        data,
        port,
        ui,
        allow_login,
    })
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = match parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("panda: {e}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("panda: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: Args) -> std::io::Result<()> {
    let data = args
        .data
        .or_else(settings::default_data_dir)
        .ok_or_else(|| {
            std::io::Error::other("no data folder is known here: give one with --data")
        })?;
    let state = AppState::new(Config {
        vault: args.vault,
        data,
        ui: args.ui,
        allow_login: args.allow_login,
        debounce: DEBOUNCE,
        watch: true,
    })?;
    // the loopback address only (DESIGN, "Security rules")
    let listener =
        tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, args.port))).await?;
    println!(
        "panda: serving {} at http://{}/",
        state.docs.vault().root().display(),
        listener.local_addr()?
    );
    if let Some(dir) = &state.data_dir {
        println!("panda: its history is in {}", dir.display());
    }
    tokio::select! {
        served = panda_server::serve(listener, state.clone()) => served?,
        () = stopped() => {}
    }
    // what is not on disk yet goes there before the process ends
    let docs = state.docs.clone();
    let _ = tokio::task::spawn_blocking(move || docs.flush_all()).await;
    Ok(())
}

/// Ctrl-C, or (on Unix) SIGTERM as a service manager sends it.
async fn stopped() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    () = ctrl_c => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => ctrl_c.await,
        }
    }
    #[cfg(not(unix))]
    ctrl_c.await;
}
