//! `panda open PATH [--tailnet PORT] [--data DIR] [--port N] [--ui DIR] [--settings FILE] [--git]`
//! `panda open ssh://HOST/PATH [--jump HOST] [--remote-panda PATH] [--port N] [--ui DIR] [--git]`
//! `panda connect [--data DIR] [--settings FILE]` (what `ssh` starts on HOST)
//! `panda try [FOLDER]`, and `open`'s options
//! `panda serve FOLDER [--data DIR] [--port 7263] [--ui DIR] [--allow-login NAME --tailnet-name HOST]
//!     [--secret-file FILE] [--settings FILE] [--no-memory] [--trusted] [--read-only] [--git]`
//! `panda export-git FOLDER [--data DIR] [-o FILE] [--author "Name <address>"]`

#![forbid(unsafe_code)]

use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use panda_core::history::History;
use panda_core::paths::real;
use panda_core::{Library, git_export, settings, user};
#[cfg(feature = "remote")]
use panda_server::remote;
use panda_server::{AppState, Config, DEBOUNCE, manual, open, stopped};

/// musl's allocator makes threads wait for one another.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

const USAGE: &str =
    "usage: panda open PATH [--tailnet PORT] [--data DIR] [--port N] [--ui DIR] [--settings FILE]
                  [--git]
       panda open ssh://[USER@]HOST[:PORT]/PATH [--jump [USER@]HOST[:PORT]]
                  [--remote-panda PATH] [--remote-install true|false]
                  [--port N] [--ui DIR] [--git]
       panda try [FOLDER]    (and open's options)
       panda serve FOLDER [--data DIR] [--port 7263] [--ui DIR]
                   [--allow-login NAME --tailnet-name HOST] [--secret-file FILE]
                   [--settings FILE] [--no-memory] [--trusted] [--read-only] [--git]
       panda export-git FOLDER [--data DIR] [-o FILE] [--author \"Name <address>\"]

open: opens a folder of Markdown files, or one note, for editing in a
browser: prints the address to open and runs until Ctrl-C. The address holds
a secret, new at each run: without it nothing is answered. PATH is a folder
(the library), or a file: a note of the nearest folder above it that Panda
has opened before, or else of its own folder. Without --tailnet it listens
on the loopback address only (127.0.0.1), on a free port (or --port N).
With --tailnet PORT it asks Tailscale to publish it at
https://THIS-MACHINE.TAILNET:PORT/ for the machines of your tailnet only
(`tailscale serve`, never `funnel`), accepts your own Tailscale login only,
and takes the port back when it stops.

With ssh://HOST/PATH the folder or note is another computer's, reached by
your own `ssh`, which reads ~/.ssh/config and asks here what it must; /~/PATH
is in your home folder there. `ssh` starts `panda connect` there; where Panda
is not installed it is fetched from its releases first, into
~/.local/share/panda-remote, unless --remote-install false or your settings
(remote.install in settings.json) say no. --jump goes through another computer
first (as `ssh -J`; ~/.ssh/config's ProxyJump needs no option);
--remote-panda says where `panda` is there, if not on its PATH.

try: Panda's manual, copied into FOLDER (default: \"Panda manual\" here) and
opened as `open` does, on a page with one of everything to change. A copy
made before is opened as you left it.

serve: serves the Markdown files of FOLDER for editing in a browser, on
the loopback address only (127.0.0.1). --data is where the library's history
is kept, in a folder named by the library's identifier (default: the
platform's data folder, ~/.local/share/panda on Linux,
%LOCALAPPDATA%\\panda on Windows); never inside the
library. --port 0 takes a free port; the address is printed. --ui is the
built interface (default: the folder ui beside the program, else ui/dist).
--allow-login requires Tailscale's Tailscale-User-Login header to be NAME
on every request (for `tailscale serve`), and the Host to be HOST (this
machine's name in the tailnet, given with --tailnet-name) or a loopback
name. --secret-file names a file (yours alone: mode 600, or on Windows an
access list that names nobody else) whose content,
32 to 128 letters, digits, - or _, is a secret path: every request must
begin with /SECRET, which is taken off, and nothing else is answered (for
a proxy that adds it, as `tailscale serve ... http://127.0.0.1:PORT/SECRET`
does). --settings is the person's
settings file, JSON (default: the platform's configuration folder's
settings.json, ~/.config/panda on Linux, %APPDATA%\\panda on Windows); read at start and watched, and
written when the text's size or light and dark is chosen in the page. --no-memory: what the page remembers (the files shown, the preview,
the right sidebar, the view's switches, the last note) is not kept in the data folder;
each browser keeps its own where it can (for a server many test pages share
at once). --trusted: FOLDER is trusted for this run, its notebooks' cells
may run (power mode), whatever this device's list of trusted libraries
says; without it a folder is restricted until it is trusted from its page,
once, on this device. --read-only: nothing in FOLDER is written (no edit, no
note made, renamed, moved or removed, no .panda), as the Mac application's
manual.

--git (open and serve): the page may commit to the library's git repository
and discard a note's changes (Commit...). Without it Panda shows the
repository (the branch, what changed, a note's commits) and writes nothing to
it, whatever the page asks; the page cannot turn it on. Commits are by
user.name and user.email as git reads them; no hook runs.

export-git: writes the library's whole history as a `git fast-import` stream,
one commit for each version, oldest first, on the branch main, to standard
output or to FILE. It only reads, and may run while a server has the library
open. --author is the commits' author and committer (default: Panda
<panda@panda.invalid>). For example:

    git init history && panda export-git FOLDER | git -C history -c core.ignorecase=false fast-import
    git -C history checkout main";

struct ServeArgs {
    library: PathBuf,
    data: Option<PathBuf>,
    port: u16,
    ui: PathBuf,
    allow_login: Option<String>,
    tailnet_name: Option<String>,
    secret_file: Option<PathBuf>,
    settings: Option<PathBuf>,
    /// Whether what the page remembers is kept in the data folder.
    memory: bool,
    /// The folder trusted for this run, by the person's command.
    trusted: bool,
    /// Nothing written in the folder (`Config::read_only`).
    read_only: bool,
    /// Git that writes (`Config::git`).
    git: bool,
}

struct OpenArgs {
    /// `panda try`: `path` is the copy's folder, made first.
    to_try: bool,
    path: PathBuf,
    /// The tailnet's HTTPS port to publish at, if asked.
    tailnet: Option<u16>,
    data: Option<PathBuf>,
    port: u16,
    ui: PathBuf,
    settings: Option<PathBuf>,
    /// Git that writes (`Config::git`).
    git: bool,
}

/// `panda connect`, the far end of `panda open ssh://…`.
#[cfg(feature = "remote")]
struct ConnectArgs {
    data: Option<PathBuf>,
    settings: Option<PathBuf>,
}

struct ExportArgs {
    library: PathBuf,
    data: Option<PathBuf>,
    output: Option<PathBuf>,
    author: String,
}

enum Args {
    Open(OpenArgs),
    #[cfg(feature = "remote")]
    OpenRemote(remote::Remote, PathBuf, u16, Option<PathBuf>),
    #[cfg(feature = "remote")]
    Connect(ConnectArgs),
    Serve(ServeArgs),
    ExportGit(ExportArgs),
}

/// The built interface when none is named: the folder `ui` beside the
/// program (as it is installed), else `ui/dist` (as it is built here).
fn default_ui() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| Some(real(&exe).ok()?.parent()?.join("ui")))
        .filter(|ui| ui.is_dir())
        .unwrap_or_else(|| PathBuf::from("ui/dist"))
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let command = args.next();
    let command = match command.as_deref() {
        Some(c @ ("open" | "try" | "serve" | "export-git")) => c.to_string(),
        #[cfg(feature = "remote")]
        Some(c @ "connect") => c.to_string(),
        Some("-h" | "--help") => return Err(String::new()),
        _ => return Err("the commands are `open`, `try`, `serve` and `export-git`".into()),
    };
    let (open, serve, export) = (
        command == "open" || command == "try",
        command == "serve",
        command == "export-git",
    );
    let mut library = None;
    let mut data = None;
    // (`open` takes a free port unless one is named)
    let mut port = if open { 0 } else { 7263 };
    let mut ui = None;
    let mut allow_login = None;
    let mut tailnet_name = None;
    let mut secret_file = None;
    let mut tailnet = None;
    let mut settings = None;
    let mut memory = true;
    let mut trusted = false;
    let mut read_only = false;
    let mut git = false;
    let mut jump = None;
    let mut remote_panda = None;
    let mut remote_install = None;
    let mut output = None;
    let mut author = git_export::DEFAULT_IDENTITY.to_string();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--data" => data = Some(PathBuf::from(value()?)),
            "--port" if open || serve => {
                port = value()?.parse().map_err(|_| "--port takes a number")?;
            }
            "--ui" if open || serve => ui = Some(PathBuf::from(value()?)),
            "--allow-login" if serve => allow_login = Some(value()?),
            "--tailnet-name" if serve => tailnet_name = Some(value()?),
            "--secret-file" if serve => secret_file = Some(PathBuf::from(value()?)),
            "--no-memory" if serve => memory = false,
            "--trusted" if serve => trusted = true,
            "--read-only" if serve => read_only = true,
            "--git" if open || serve => git = true,
            "--jump" if open => jump = Some(value()?),
            "--remote-panda" if open => remote_panda = Some(value()?),
            "--remote-install" if open => {
                let v = value()?;
                remote_install = Some(
                    v.parse::<bool>()
                        .map_err(|_| format!("--remote-install: {v:?} is not true or false"))?,
                );
            }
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
            _ if library.is_none() => library = Some(PathBuf::from(arg)),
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
    if command == "try" && library.is_none() {
        library = Some(PathBuf::from("Panda manual"));
    }
    #[cfg(feature = "remote")]
    if command == "connect" {
        return match library {
            None => Ok(Args::Connect(ConnectArgs { data, settings })),
            Some(_) => Err("`connect` is told the folder by the other computer".into()),
        };
    }
    #[cfg(feature = "remote")]
    if command == "open"
        && let Some(url) = library.as_ref().and_then(|l| l.to_str())
        && remote::is_remote(url)
    {
        if tailnet.is_some() || data.is_some() {
            return Err(
                "--tailnet and --data are not for a library of another computer: its history is \
                 there"
                    .into(),
            );
        }
        let settings = settings.or_else(user::default_path);
        let remote = remote::Remote {
            target: remote::target(url)?,
            jump: jump.as_deref().map(remote::jump).transpose()?,
            program: remote_panda.as_deref().map(remote::program).transpose()?,
            install: remote_install.unwrap_or_else(|| installs(settings.as_deref())),
            git,
            application: false,
            own_ssh: None,
        };
        return Ok(Args::OpenRemote(
            remote,
            ui.unwrap_or_else(default_ui),
            port,
            settings,
        ));
    }
    if jump.is_some() || remote_panda.is_some() || remote_install.is_some() {
        return Err("--jump, --remote-panda and --remote-install go with ssh://HOST/PATH".into());
    }
    let library = library.ok_or(if open {
        "which folder, or which note?"
    } else {
        "which folder?"
    })?;
    Ok(if export {
        Args::ExportGit(ExportArgs {
            library,
            data,
            output,
            author,
        })
    } else if open {
        Args::Open(OpenArgs {
            path: library,
            to_try: command == "try",
            tailnet,
            data,
            port,
            ui: ui.unwrap_or_else(default_ui),
            settings,
            git,
        })
    } else {
        Args::Serve(ServeArgs {
            library,
            data,
            port,
            ui: ui.unwrap_or_else(default_ui),
            allow_login,
            tailnet_name,
            secret_file,
            settings,
            memory,
            trusted,
            read_only,
            git,
        })
    })
}

fn main() -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("panda: {e}");
            return ExitCode::FAILURE;
        }
    };
    let code = runtime.block_on(run());
    // (a reading that never ends must not keep `panda serve` from ending
    // on SIGTERM or Ctrl-C: the runtime waits at most this long for its
    // blocking threads, as the applications' does)
    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
    code
}

async fn run() -> ExitCode {
    // (double-clicked on Windows: the window is Panda's own, and would go
    // before a word of it is read)
    #[cfg(windows)]
    if std::env::args_os().len() == 1 && panda_windows::own_console() {
        println!(
            "Panda is a command: type it in a terminal (Windows Terminal, PowerShell), with \
             the folder of your notes:\n\n    panda open FOLDER\n\nor, for a manual to try \
             it on,\n\n    panda try\n\nPress Enter to close this window."
        );
        let _ = std::io::stdin().read_line(&mut String::new());
        return ExitCode::from(2);
    }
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
        #[cfg(feature = "remote")]
        Args::OpenRemote(remote, ui, port, settings) => {
            remote::open(remote, ui, port, settings, settings::default_data_dir()).await
        }
        #[cfg(feature = "remote")]
        Args::Connect(args) => connect(args).await,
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
        library: args.library,
        data,
        ui: args.ui,
        allow_login: args.allow_login,
        tailnet_name: args.tailnet_name,
        secret,
        debounce: DEBOUNCE,
        watch: true,
        settings: args.settings.or_else(user::default_path),
        memory: args.memory,
        shell_keys: Vec::new(),
        lone: None,
        own: None,
        trusted: args.trusted,
        host: None,
        coordination: None,
        read_only: args.read_only,
        git: args.git && !args.read_only,
        application: false,
        // Sync now through the system's ssh: with --git only
        sync: (args.git && !args.read_only).then(panda_server::git::SyncBy::of_process),
    })?;
    // the loopback address only (DESIGN, "Security rules")
    let listener =
        tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, args.port))).await?;
    println!(
        "panda: serving {} at http://{}/",
        state.docs.library().root().display(),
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

/// The settings' `remote.install` (what is wrong in the file is said).
#[cfg(feature = "remote")]
fn installs(settings: Option<&std::path::Path>) -> bool {
    let defaults = user::UserSettings::default();
    let Some(path) = settings else {
        return defaults.remote.install;
    };
    let loaded = user::read(path, &defaults);
    for n in &loaded.notes {
        eprintln!("panda: {n}");
    }
    loaded.settings.remote.install
}

/// A folder as `panda open` opens it, here or for another computer.
fn opened(
    library: PathBuf,
    data: PathBuf,
    ui: PathBuf,
    settings: Option<PathBuf>,
    git: bool,
) -> Config {
    Config {
        library,
        data,
        ui,
        allow_login: None,
        tailnet_name: None,
        secret: None,
        debounce: DEBOUNCE,
        watch: true,
        settings: settings.or_else(user::default_path),
        memory: true,
        shell_keys: Vec::new(),
        lone: None,
        own: None,
        trusted: false,
        host: None,
        coordination: None,
        read_only: false,
        git,
        application: false,
        sync: git.then(panda_server::git::SyncBy::of_process),
    }
}

/// `panda connect` (DESIGN, "A library over SSH").
#[cfg(feature = "remote")]
async fn connect(args: ConnectArgs) -> std::io::Result<()> {
    let data = data_folder(args.data)?;
    let state = remote::connect(|asked| {
        let (library, note) = open::library_and_note(&asked.path)?;
        // (the page is the other computer's: none is served from here)
        let ui = PathBuf::from("/nonexistent");
        let config = opened(library, data.clone(), ui, args.settings.clone(), asked.git);
        let state = AppState::new(config)?;
        asked.is_for(&state);
        Ok((state, note))
    })
    .await?;
    // what is not on disk yet goes there before the process ends
    if let Some(state) = state {
        let _ = tokio::task::spawn_blocking(move || state.docs.flush_all()).await;
    }
    Ok(())
}

/// `panda open` (DESIGN, "Opening a folder: `panda open`").
async fn open_path(args: OpenArgs) -> std::io::Result<()> {
    let mut path = args.path;
    if args.to_try {
        manual::copy_to_try(&path)?;
        // (its tour; or the folder, if the person removed that)
        let tour = path.join(manual::TOUR);
        if tour.is_file() {
            path = tour;
        }
    }
    let (library, note) = open::library_and_note(&path)?;
    let data = data_folder(args.data)?;
    // Before anything is opened: is Tailscale there, and the port free?
    let tailnet = match args.tailnet {
        Some(port) => {
            let tailnet = open::tailnet()?;
            open::port_is_free(&tailnet, port)?;
            Some((port, tailnet))
        }
        None => None,
    };
    // a secret path, new at each run: another program or account of this
    // computer that finds the port gets nothing
    let secret = settings::random_id()?;
    let state = AppState::new(Config {
        allow_login: tailnet.as_ref().map(|(_, t)| t.login.clone()),
        tailnet_name: tailnet.as_ref().map(|(_, t)| t.name.clone()),
        secret: Some(secret.clone()),
        ..opened(library, data, args.ui, args.settings, args.git)
    })?;
    // the loopback address only (DESIGN, "Security rules")
    let listener =
        tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, args.port))).await?;
    let local = listener.local_addr()?;
    let address = match &tailnet {
        // (Tailscale adds the secret: no browser's address holds it)
        Some((port, t)) => {
            open::publish(*port, local.port(), &secret)?;
            match port {
                443 => format!("https://{}/", t.name),
                _ => format!("https://{}:{port}/", t.name),
            }
        }
        None => format!("http://{local}/{secret}/"),
    };
    println!("panda: {}", state.docs.library().root().display());
    println!(
        "  {address}{}",
        note.as_deref().map(open::fragment).unwrap_or_default()
    );
    match &tailnet {
        Some((_, t)) => println!(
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
    if let Some((port, _)) = &tailnet
        && let Err(e) = open::unpublish(*port)
    {
        eprintln!("panda: {e}: `tailscale serve --https={port} off` takes the port back");
    }
    served
}

/// `panda export-git` (DESIGN, "Exporting the history to Git"). Reads the
/// settings file and the database and changes neither: no settings file is
/// made, no lock is taken (a server may hold it; SQLite's WAL lets this
/// read go on beside its writes), and the database is opened read only.
fn export_git(args: ExportArgs) -> std::io::Result<()> {
    let library = Library::open(&args.library)
        .map_err(|e| std::io::Error::other(format!("{}: {e}", args.library.display())))?;
    let found = settings::peek(library.root());
    let data = data_folder(args.data)?;
    // (the folder a server would use: a copy of a library has its own)
    let data = real(&data).unwrap_or(data);
    let (dir, _) = settings::history_folder(&data, library.root(), &found.id);
    let db = dir.join(settings::HISTORY_FILE);
    if !db.is_file() {
        let mut why = format!(
            "no history of {} in {} (the library's identifier is {})",
            library.root().display(),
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
