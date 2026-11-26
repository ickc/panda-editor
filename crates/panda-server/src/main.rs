//! `panda open PATH [--tailnet PORT] [--data DIR] [--port N] [--ui DIR] [--settings FILE]`
//! `panda serve FOLDER [--data DIR] [--port 7263] [--ui DIR] [--allow-login NAME --tailnet-name HOST]
//!     [--secret-file FILE] [--settings FILE]`
//! `panda export-git FOLDER [--data DIR] [-o FILE] [--author "Name <address>"]`

#![forbid(unsafe_code)]

use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use panda_core::history::History;
use panda_core::{Vault, git_export, settings, user};
use panda_server::{AppState, Config, DEBOUNCE, open};

const USAGE: &str =
    "usage: panda open PATH [--tailnet PORT] [--data DIR] [--port N] [--ui DIR] [--settings FILE]
       panda serve FOLDER [--data DIR] [--port 7263] [--ui DIR]
                   [--allow-login NAME --tailnet-name HOST] [--secret-file FILE]
                   [--settings FILE]
       panda export-git FOLDER [--data DIR] [-o FILE] [--author \"Name <address>\"]

open: opens a folder of Markdown files, or one note, for editing in a
browser: prints the address to open and runs until Ctrl-C. PATH is a folder
(the vault), or a file: a note of the nearest folder above it that Panda
has opened before, or else of its own folder. Without --tailnet it listens
on the loopback address only (127.0.0.1), on a free port (or --port N).
With --tailnet PORT it asks Tailscale to publish it at
https://THIS-MACHINE.TAILNET:PORT/ for the machines of your tailnet only
(`tailscale serve`, never `funnel`), accepts your own Tailscale login only,
and takes the port back when it stops.

serve: serves the Markdown files of FOLDER for editing in a browser, on
the loopback address only (127.0.0.1). --data is where the vault's history
is kept, in a folder named by the vault's identifier (default: the
platform's data folder, ~/.local/share/panda on Linux); never inside the
vault. --port 0 takes a free port; the address is printed. --ui is the
built interface (default: the folder ui beside the program, else ui/dist).
--allow-login requires Tailscale's Tailscale-User-Login header to be NAME
on every request (for `tailscale serve`), and the Host to be HOST (this
machine's name in the tailnet, given with --tailnet-name) or a loopback
name. --secret-file names a file (yours alone: mode 600) whose content,
32 to 128 letters, digits, - or _, is a secret path: every request must
begin with /SECRET, which is taken off, and nothing else is answered (for
a proxy that adds it, as `tailscale serve ... http://127.0.0.1:PORT/SECRET`
does). --settings is the person's
settings file, JSON (default: the platform's configuration folder's
settings.json, ~/.config/panda on Linux); read at start and watched, never
written.

export-git: writes the vault's whole history as a `git fast-import` stream,
one commit for each version, oldest first, on the branch main, to standard
output or to FILE. It only reads, and may run while a server has the vault
open. --author is the commits' author and committer (default: Panda
<panda@panda.invalid>). For example:

    git init history && panda export-git FOLDER | git -C history -c core.ignorecase=false fast-import
    git -C history checkout main";

struct ServeArgs {
    vault: PathBuf,
    data: Option<PathBuf>,
    port: u16,
    ui: PathBuf,
    allow_login: Option<String>,
    tailnet_name: Option<String>,
    secret_file: Option<PathBuf>,
    settings: Option<PathBuf>,
}

struct OpenArgs {
    path: PathBuf,
    /// The tailnet's HTTPS port to publish at, if asked.
    tailnet: Option<u16>,
    data: Option<PathBuf>,
    port: u16,
    ui: PathBuf,
    settings: Option<PathBuf>,
}

struct ExportArgs {
    vault: PathBuf,
    data: Option<PathBuf>,
    output: Option<PathBuf>,
    author: String,
}

enum Args {
    Open(OpenArgs),
    Serve(ServeArgs),
    ExportGit(ExportArgs),
}

/// The built interface when none is named: the folder `ui` beside the
/// program (as it is installed), else `ui/dist` (as it is built here).
fn default_ui() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.canonicalize().ok()?.parent()?.join("ui")))
        .filter(|ui| ui.is_dir())
        .unwrap_or_else(|| PathBuf::from("ui/dist"))
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let command = args.next();
    let command = match command.as_deref() {
        Some(c @ ("open" | "serve" | "export-git")) => c.to_string(),
        Some("-h" | "--help") => return Err(String::new()),
        _ => return Err("the commands are `open`, `serve` and `export-git`".into()),
    };
    let (open, serve, export) = (
        command == "open",
        command == "serve",
        command == "export-git",
    );
    let mut vault = None;
    let mut data = None;
    // (`open` takes a free port unless one is named)
    let mut port = if open { 0 } else { 7263 };
    let mut ui = None;
    let mut allow_login = None;
    let mut tailnet_name = None;
    let mut secret_file = None;
    let mut tailnet = None;
    let mut settings = None;
    let mut output = None;
    let mut author = git_export::DEFAULT_IDENTITY.to_string();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--data" => data = Some(PathBuf::from(value()?)),
            "--port" if !export => {
                port = value()?.parse().map_err(|_| "--port takes a number")?;
            }
            "--ui" if !export => ui = Some(PathBuf::from(value()?)),
            "--allow-login" if serve => allow_login = Some(value()?),
            "--tailnet-name" if serve => tailnet_name = Some(value()?),
            "--secret-file" if serve => secret_file = Some(PathBuf::from(value()?)),
            "--tailnet" if open => {
                let port: u16 = value()?
                    .parse()
                    .map_err(|_| "--tailnet takes a port (443, 8443, ...)")?;
                if port == 0 {
                    return Err("--tailnet takes a port (443, 8443, ...)".into());
                }
                tailnet = Some(port);
            }
            "--settings" if !export => settings = Some(PathBuf::from(value()?)),
            "-o" | "--output" if export => output = Some(PathBuf::from(value()?)),
            "--author" if export => author = git_export::parse_identity(&value()?)?,
            "-h" | "--help" => return Err(String::new()),
            a if a.starts_with('-') => return Err(format!("unknown option {a}")),
            _ if vault.is_none() => vault = Some(PathBuf::from(arg)),
            _ => return Err("one folder only".into()),
        }
    }
    if allow_login.is_some() != tailnet_name.is_some() {
        return Err(
            "--allow-login and --tailnet-name go together: the login Tailscale's \
                    requests carry, and this machine's name in the tailnet, their Host"
                .into(),
        );
    }
    let vault = vault.ok_or(if open {
        "which folder, or which note?"
    } else {
        "which folder?"
    })?;
    Ok(if export {
        Args::ExportGit(ExportArgs {
            vault,
            data,
            output,
            author,
        })
    } else if open {
        Args::Open(OpenArgs {
            path: vault,
            tailnet,
            data,
            port,
            ui: ui.unwrap_or_else(default_ui),
            settings,
        })
    } else {
        Args::Serve(ServeArgs {
            vault,
            data,
            port,
            ui: ui.unwrap_or_else(default_ui),
            allow_login,
            tailnet_name,
            secret_file,
            settings,
        })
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
    let done = match args {
        Args::Open(args) => open_path(args).await,
        Args::Serve(args) => serve(args).await,
        Args::ExportGit(args) => export_git(args),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("panda: {e}");
            ExitCode::FAILURE
        }
    }
}

fn data_folder(given: Option<PathBuf>) -> std::io::Result<PathBuf> {
    given
        .or_else(settings::default_data_dir)
        .ok_or_else(|| std::io::Error::other("no data folder is known here: give one with --data"))
}

async fn serve(args: ServeArgs) -> std::io::Result<()> {
    let data = data_folder(args.data)?;
    // (read from a file: a command's arguments are anyone's to see)
    let secret = match &args.secret_file {
        Some(file) => Some(panda_server::read_secret_file(file)?),
        None => None,
    };
    let state = AppState::new(Config {
        vault: args.vault,
        data,
        ui: args.ui,
        allow_login: args.allow_login,
        tailnet_name: args.tailnet_name,
        secret,
        debounce: DEBOUNCE,
        watch: true,
        settings: args.settings.or_else(user::default_path),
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

/// `panda open` (DESIGN, "Opening a folder: `panda open`").
async fn open_path(args: OpenArgs) -> std::io::Result<()> {
    let (vault, note) = open::vault_and_note(&args.path)?;
    let data = data_folder(args.data)?;
    // Before anything is opened: is Tailscale there, and the port free?
    let tailnet = match args.tailnet {
        Some(port) => {
            let tailnet = open::tailnet()?;
            open::port_is_free(&tailnet, port)?;
            Some((port, tailnet, settings::random_id()?))
        }
        None => None,
    };
    let state = AppState::new(Config {
        vault,
        data,
        ui: args.ui,
        allow_login: tailnet.as_ref().map(|(_, t, _)| t.login.clone()),
        tailnet_name: tailnet.as_ref().map(|(_, t, _)| t.name.clone()),
        secret: tailnet.as_ref().map(|(_, _, secret)| secret.clone()),
        debounce: DEBOUNCE,
        watch: true,
        settings: args.settings.or_else(user::default_path),
    })?;
    // the loopback address only (DESIGN, "Security rules")
    let listener =
        tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, args.port))).await?;
    let local = listener.local_addr()?;
    let address = match &tailnet {
        Some((port, t, secret)) => {
            open::publish(*port, local.port(), secret)?;
            match port {
                443 => format!("https://{}/", t.name),
                _ => format!("https://{}:{port}/", t.name),
            }
        }
        None => format!("http://{local}/"),
    };
    println!("panda: {}", state.docs.vault().root().display());
    println!(
        "  {address}{}",
        note.as_deref().map(open::fragment).unwrap_or_default()
    );
    match &tailnet {
        Some((_, t, _)) => println!(
            "panda: for the machines of your tailnet, as {} only; Ctrl-C stops it",
            t.login
        ),
        None => println!("panda: for this machine only; Ctrl-C stops it"),
    }
    if let Some(dir) = &state.data_dir {
        println!("panda: its history is in {}", dir.display());
    }
    let served = tokio::select! {
        served = panda_server::serve(listener, state.clone()) => served,
        () = stopped() => Ok(()),
    };
    // what is not on disk yet goes there before the process ends
    let docs = state.docs.clone();
    let _ = tokio::task::spawn_blocking(move || docs.flush_all()).await;
    if let Some((port, _, _)) = &tailnet
        && let Err(e) = open::unpublish(*port)
    {
        eprintln!("panda: {e}: `tailscale serve --https={port} off` takes the port back");
    }
    served
}

/// Ctrl-C, or (on Unix) SIGTERM as a service manager sends it, or SIGHUP
/// as a terminal that closes does (a connection by SSH that drops).
async fn stopped() {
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
    #[cfg(not(unix))]
    ctrl_c.await;
}

/// `panda export-git` (DESIGN, "Exporting the history to Git"). Reads the
/// settings file and the database and changes neither: no settings file is
/// made, no lock is taken (a server may hold it; SQLite's WAL lets this
/// read go on beside its writes), and the database is opened read only.
fn export_git(args: ExportArgs) -> std::io::Result<()> {
    let vault = Vault::open(&args.vault)
        .map_err(|e| std::io::Error::other(format!("{}: {e}", args.vault.display())))?;
    let found = settings::peek(vault.root());
    let data = data_folder(args.data)?;
    // (the folder a server would use: a copy of a vault has its own)
    let data = data.canonicalize().unwrap_or(data);
    let (dir, _) = settings::history_folder(&data, vault.root(), &found.id);
    let db = dir.join(settings::HISTORY_FILE);
    if !db.is_file() {
        let mut why = format!(
            "no history of {} in {} (the vault's identifier is {})",
            vault.root().display(),
            data.display(),
            found.id
        );
        for n in &found.notes {
            why.push_str("; ");
            why.push_str(n);
        }
        why.push_str(": has `panda serve` opened it with this data folder?");
        return Err(std::io::Error::other(why));
    }
    let history = History::open_read_only(&db)
        .map_err(|e| std::io::Error::other(format!("{}: {e}", db.display())))?;
    let written = match &args.output {
        Some(path) => {
            let file = std::fs::File::create(path)
                .map_err(|e| std::io::Error::other(format!("{}: {e}", path.display())))?;
            let written = git_export::write_stream(&history, &file, &args.author);
            // a stream that is complete is on the disk before we say so
            written.and_then(|s| Ok(file.sync_all().map(|()| s)?))
        }
        None => git_export::write_stream(&history, std::io::stdout().lock(), &args.author),
    };
    let summary = written.map_err(|e| {
        let incomplete = match &args.output {
            Some(p) => format!(
                "; {} is incomplete (it has no `done`, so git fast-import refuses it)",
                p.display()
            ),
            None => String::new(),
        };
        std::io::Error::other(format!("{e}{incomplete}"))
    })?;
    let mut err = std::io::stderr();
    let _ = writeln!(
        err,
        "panda: exported {} versions ({} bytes of stream) from {}",
        summary.versions,
        summary.bytes,
        db.display()
    );
    if summary.skipped > 0 {
        let _ = writeln!(
            err,
            "panda: {} versions were left out: their paths have a name Git refuses (.git or \
             git~1, in any of their spellings)",
            summary.skipped
        );
    }
    Ok(())
}
