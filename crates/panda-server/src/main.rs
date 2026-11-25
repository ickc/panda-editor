//! `panda serve FOLDER [--data DIR] [--port 7263] [--ui DIR] [--allow-login NAME] [--settings FILE]`
//! `panda export-git FOLDER [--data DIR] [-o FILE] [--author "Name <address>"]`

#![forbid(unsafe_code)]

use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use panda_core::history::History;
use panda_core::{Vault, git_export, settings, user};
use panda_server::{AppState, Config, DEBOUNCE};

const USAGE: &str =
    "usage: panda serve FOLDER [--data DIR] [--port 7263] [--ui DIR] [--allow-login NAME]
                   [--settings FILE]
       panda export-git FOLDER [--data DIR] [-o FILE] [--author \"Name <address>\"]

serve: serves the Markdown files of FOLDER for editing in a browser, on
the loopback address only (127.0.0.1). --data is where the vault's history
is kept, in a folder named by the vault's identifier (default: the
platform's data folder, ~/.local/share/panda on Linux); never inside the
vault. --port 0 takes a free port; the address is printed. --ui is the
built interface (default ui/dist). --allow-login requires Tailscale's
Tailscale-User-Login header to be NAME on every request (for `tailscale
serve`). --settings is the person's settings file, JSON (default: the
platform's configuration folder's settings.json, ~/.config/panda on Linux);
read at start and watched, never written.

export-git: writes the vault's whole history as a `git fast-import` stream,
one commit for each version, oldest first, on the branch main, to standard
output or to FILE. It only reads, and may run while a server has the vault
open. --author is the commits' author and committer (default: Panda
<panda@panda.invalid>). For example:

    git init history && panda export-git FOLDER | git -C history fast-import
    git -C history checkout main";

struct ServeArgs {
    vault: PathBuf,
    data: Option<PathBuf>,
    port: u16,
    ui: PathBuf,
    allow_login: Option<String>,
    settings: Option<PathBuf>,
}

struct ExportArgs {
    vault: PathBuf,
    data: Option<PathBuf>,
    output: Option<PathBuf>,
    author: String,
}

enum Args {
    Serve(ServeArgs),
    ExportGit(ExportArgs),
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let command = args.next();
    let export = match command.as_deref() {
        Some("serve") => false,
        Some("export-git") => true,
        Some("-h" | "--help") => return Err(String::new()),
        _ => return Err("the commands are `serve` and `export-git`".into()),
    };
    let mut vault = None;
    let mut data = None;
    let mut port = 7263;
    let mut ui = PathBuf::from("ui/dist");
    let mut allow_login = None;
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
            "--ui" if !export => ui = PathBuf::from(value()?),
            "--allow-login" if !export => allow_login = Some(value()?),
            "--settings" if !export => settings = Some(PathBuf::from(value()?)),
            "-o" | "--output" if export => output = Some(PathBuf::from(value()?)),
            "--author" if export => author = git_export::parse_identity(&value()?)?,
            "-h" | "--help" => return Err(String::new()),
            a if a.starts_with('-') => return Err(format!("unknown option {a}")),
            _ if vault.is_none() => vault = Some(PathBuf::from(arg)),
            _ => return Err("one folder only".into()),
        }
    }
    let vault = vault.ok_or("which folder?")?;
    Ok(if export {
        Args::ExportGit(ExportArgs {
            vault,
            data,
            output,
            author,
        })
    } else {
        Args::Serve(ServeArgs {
            vault,
            data,
            port,
            ui,
            allow_login,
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
    let state = AppState::new(Config {
        vault: args.vault,
        data,
        ui: args.ui,
        allow_login: args.allow_login,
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

/// `panda export-git` (DESIGN, "Exporting the history to Git"). Reads the
/// settings file and the database and changes neither: no settings file is
/// made, no lock is taken (a server may hold it; SQLite's WAL lets this
/// read go on beside its writes), and the database is opened read only.
fn export_git(args: ExportArgs) -> std::io::Result<()> {
    let vault = Vault::open(&args.vault)
        .map_err(|e| std::io::Error::other(format!("{}: {e}", args.vault.display())))?;
    let found = settings::peek(vault.root());
    let data = data_folder(args.data)?;
    let db = data.join(&found.id).join("history.sqlite");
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
            "panda: {} versions were left out: their files are in a folder named .git, which Git \
             refuses",
            summary.skipped
        );
    }
    Ok(())
}
