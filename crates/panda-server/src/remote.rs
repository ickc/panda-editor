//! A library of another computer, over SSH (DESIGN, "A library over SSH"):
//! `panda open ssh://[USER@]HOST[:PORT]/PATH` here (the near end, [`open`])
//! and `panda connect` there (the far end, [`connect`]), started by the
//! system's `ssh`, which does the signing in, the jump hosts and the
//! encryption. The two speak HTTP/2 over `ssh`'s standard input and output:
//! no port is opened on the other computer, and nothing of the person's
//! goes into a command line there but the one word `connect`.
//!
//! ```text
//! browser ─ HTTP/1.1, loopback, a secret path ─ panda open ═ ssh ═ panda connect ─ the library
//! ```
//!
//! - **The far end** is the ordinary server ([`crate::router`]): the
//!   library, its history and its trust are that computer's.
//! - **The near end** serves the page from its own files, never the other
//!   computer's, and hands on only the requests that are a library's
//!   ([`is_library`]). What comes back is given as data of a stranger: only
//!   the headers named here ([`ANSWER_HEADERS`]), and always in a sandbox
//!   with no origin ([`SEALED`]). No cookie goes over (a browser sends
//!   127.0.0.1's to every port of it, another program's too). The person's
//!   settings, keys and libraries are this computer's (`page`).
//! - **A connection that is lost** is made again without asking anything
//!   where `ssh` can; where it cannot (a code to type), only when the person
//!   says so: a computer's guards may shut out who fails to sign in again
//!   and again.

use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{FromRequestParts, Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::{Router, http};
use hyper::client::conn::http2::SendRequest;
use hyper::ext::Protocol;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use panda_core::git::ssh::{Address, address, clean, find_program};
use panda_core::settings;
use panda_core::user::{GitPerson, UserSettings};
use serde_json::{Value, json};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use crate::{AppState, Interface, frame_sent_itself, headers_of_every_answer, is_loopback_host};

mod page;
mod window;
pub(crate) use page::Own;
pub(crate) use window::Window;
pub use window::{Events, Setup, askpass, forget, kept};

/// What the far end says first, before its line of JSON: what the other
/// computer's shell printed at its start comes before it, and is skipped.
const GREETING: &str = "panda-connect ";

/// Finds `panda` on the other computer, or fetches it, and runs `connect`.
const CONNECT: &str = include_str!("remote-connect.sh");

/// The two ends' way of talking (this file's), which must be the same;
/// what the page and the library say to each other has its own number
/// (`panda_core::protocol::PROTOCOL`).
const WIRE: u64 = 1;

/// The longest line, or start of a shell, read before HTTP/2 begins.
const LINE_MAX: u64 = 64 << 10;

/// Each end asks the other whether it is still there after this long with
/// nothing heard, and gives it up after [`ANSWER_WITHIN`] more. A computer
/// that sleeps is let go of by the far end so, and its library with it.
const ASK_AFTER: Duration = Duration::from_secs(10);
const ANSWER_WITHIN: Duration = Duration::from_secs(20);

/// The same for a connection asked after when the application comes back on
/// the screen.
const BACK_WITHIN: Duration = Duration::from_secs(5);

/// How long the far end waits for a library that another Panda holds: the
/// one of a connection just lost lets go of it within `ASK_AFTER` and
/// `ANSWER_WITHIN`.
const HELD: Duration = Duration::from_secs(45);

/// How long a connection made again finds the library held before the person
/// is told: a network's file system keeps the lock of a computer that
/// stopped dead for a time of its own (NFS 4: 90 s).
const HELD_AGAIN: Duration = Duration::from_secs(180);

/// The longest a connection made again without the person may take ([`HELD`]
/// and the signing in).
const AGAIN_WITHIN: Duration = Duration::from_secs(75);

/// How long the near end, told to stop, waits for the far one to save.
const SAVED_WITHIN: Duration = Duration::from_secs(5);

/// The waits between two such tries: doubled from the first to the last.
const TRY_FIRST: Duration = Duration::from_millis(500);
const TRY_LAST: Duration = Duration::from_secs(30);

// ---- what is asked for ----

/// `ssh://[USER@]HOST[:PORT]/PATH`, checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    at: Address,
    /// The folder or the note on the other computer: absolute, or `~/…`.
    path: String,
}

/// Whether `path` is another computer's.
pub fn is_remote(path: &str) -> bool {
    path.starts_with("ssh://")
}

/// Reads `ssh://[USER@]HOST[:PORT]/PATH`; `/~/PATH` is in the home folder,
/// as in Git's and Zed's addresses. The path is as it is written, or with
/// `%20` and the like, and never in a command line, so any will do.
pub fn target(url: &str) -> Result<Target, String> {
    let form = || {
        format!(
            "{url}: an address is ssh://[USER@]HOST[:PORT]/PATH (/~/PATH is in your home folder there)"
        )
    };
    let rest = url.strip_prefix("ssh://").ok_or_else(form)?;
    let (host, path) = rest.split_at(rest.find('/').ok_or_else(form)?);
    let path = decoded(path);
    let path = match path.strip_prefix("/~") {
        Some(p) if p.is_empty() || p.starts_with('/') => format!("~{p}"),
        _ => path,
    };
    if path == "/" || path.chars().any(char::is_control) {
        return Err(form());
    }
    Ok(Target {
        at: host_of(host).ok_or_else(form)?,
        path,
    })
}

/// `[USER@]HOST[:PORT]` by the rule of a repository's address (never an
/// option of `ssh`'s).
fn host_of(host: &str) -> Option<Address> {
    // (what follows a slash would be the path, which is not looked at)
    (!host.contains('/')).then(|| address(&format!("ssh://{host}/x")).ok())?
}

/// `%XX` decoded, as Git does; as it is when that is not a text.
fn decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < bytes.len() {
        let hex = path.get(i + 1..i + 3).filter(|_| bytes[i] == b'%');
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| path.to_string())
}

/// Panda's own SSH, where the build has it (DESIGN, "A library over SSH",
/// "With Panda's own SSH").
#[cfg(feature = "own-ssh")]
pub type OwnSsh = Arc<panda_core::git::own::Own>;
#[cfg(not(feature = "own-ssh"))]
pub type OwnSsh = Arc<std::convert::Infallible>;

/// `panda open ssh://…`, as the command line gives it.
pub struct Remote {
    pub target: Target,
    /// `--jump`: `[USER@]HOST[:PORT]`, several with commas (`ssh -J`).
    /// Without it, `~/.ssh/config`'s `ProxyJump`, as for any `ssh`.
    pub jump: Option<String>,
    /// `--remote-panda`: where `panda` is on the other computer.
    pub program: Option<String>,
    /// Whether Panda is fetched to the other computer where it is missing
    /// (`--remote-install`, or the settings' `remote.install`).
    pub install: bool,
    /// `--git`: Panda may write to the repository there.
    pub git: bool,
    /// The page is in a window of the application's.
    pub application: bool,
    /// What connects, instead of the system's `ssh`.
    pub own_ssh: Option<OwnSsh>,
}

/// Whom `ssh` may ask (for a password, a code, a new host's key).
#[derive(Clone, Copy)]
enum Ask<'a> {
    /// The person, on the terminal, by itself.
    Terminal,
    /// The person, in the application's window.
    Page(&'a Arc<Window>),
    Nobody,
}

/// The jump hosts, each checked.
pub fn jump(hosts: &str) -> Result<String, String> {
    match hosts.split(',').all(|h| host_of(h).is_some()) {
        true => Ok(hosts.to_string()),
        false => Err("--jump takes [USER@]HOST[:PORT], several with commas".into()),
    }
}

/// A program's path that needs no quotes in any shell.
pub fn program(path: &str) -> Result<String, String> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"/._~+-".contains(&b);
    match !path.is_empty() && !path.starts_with('-') && path.bytes().all(plain) {
        true => Ok(path.to_string()),
        false => Err("--remote-panda takes a path of letters, digits and / . _ ~ + - only".into()),
    }
}

impl Remote {
    /// What the other computer's shell is asked to run: `panda connect`, as
    /// [`CONNECT`] finds it.
    fn command(&self) -> String {
        if let Some(p) = &self.program {
            return format!("{p} connect");
        }
        let lines: Vec<&str> = CONNECT.lines().filter(|l| !l.starts_with('#')).collect();
        let how = if self.install { "install" } else { "find" };
        format!("sh -c '{}' {how}", lines.join(" "))
    }

    /// `ssh`'s arguments; `ask`: it may ask the person.
    fn args(&self, ask: bool) -> Vec<OsString> {
        let mut v: Vec<String> = Vec::new();
        for option in [
            // nothing forwarded, nothing else run (the person's
            // configuration may ask for them for their own logins)
            "ForwardAgent=no",
            "ForwardX11=no",
            "ClearAllForwardings=yes",
            "PermitLocalCommand=no",
            "RemoteCommand=none",
            "RequestTTY=no",
            // a dead connection is noticed by `ssh` too
            "ServerAliveInterval=10",
            "ServerAliveCountMax=3",
            "ConnectTimeout=20",
        ] {
            v.extend(["-o".into(), option.into()]);
        }
        if !ask {
            v.extend(["-o".into(), "BatchMode=yes".into()]);
        }
        if let Some(j) = &self.jump {
            v.extend(["-J".into(), j.clone()]);
        }
        if let Some(p) = self.target.at.port {
            v.extend(["-p".into(), p.to_string()]);
        }
        if let Some(u) = &self.target.at.user {
            v.extend(["-l".into(), u.clone()]);
        }
        v.extend(["--".into(), self.target.at.host.clone(), self.command()]);
        v.into_iter().map(OsString::from).collect()
    }
}

// ---- the far end ----

/// What the near end asks of the far one.
pub struct Asked {
    /// The folder or the note, `~` made the home folder.
    pub path: PathBuf,
    pub git: bool,
    /// Who commits where git names no one, by the person's own settings.
    pub person: Option<GitPerson>,
}

impl Asked {
    /// The library opened, for this person.
    pub fn is_for(&self, state: &AppState) {
        if let Some(person) = &self.person {
            let _ = state.user.guest.set(person.clone());
        }
    }
}

/// `panda connect`: says it is there, is told which library, opens it by
/// `open` (which gives the note to begin with too), and serves it on its
/// standard input and output until they close, the other end is silent
/// ([`ASK_AFTER`]), or the process is told to stop. The caller then saves
/// what is not on disk yet.
pub async fn connect(
    open: impl Fn(&Asked) -> io::Result<(Arc<AppState>, Option<String>)>,
) -> io::Result<Option<Arc<AppState>>> {
    if io::stdin().is_terminal() {
        return Err(io::Error::other(
            "`connect` is what `panda open ssh://THIS-COMPUTER/PATH` starts here, from another one",
        ));
    }
    let mut input = BufReader::new(tokio::io::stdin());
    let mut output = tokio::io::stdout();
    let hello = json!({ "wire": WIRE, "version": env!("CARGO_PKG_VERSION") });
    say(&mut output, &format!("{GREETING}{hello}")).await?;
    let Some(line) = line(&mut input, LINE_MAX).await? else {
        return Ok(None);
    };
    let asked = asked(&line);
    let opened = match &asked {
        Ok(asked) => held(|| open(asked)).await,
        Err(why) => Err(io::Error::other(why.clone())),
    };
    let (state, note) = match opened {
        Ok(opened) => opened,
        Err(e) => {
            let held = e.kind() == io::ErrorKind::ResourceBusy;
            let refusal = json!({ "error": e.to_string(), "held": held });
            say(&mut output, &refusal.to_string()).await?;
            return Err(e);
        }
    };
    let root = state.docs.library().root().display().to_string();
    let opened = json!({ "library": root, "note": note });
    say(&mut output, &opened.to_string()).await?;
    let app = crate::router(state.clone());
    let service = hyper::service::service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
        let app = app.clone();
        async move { tower::ServiceExt::oneshot(app, with_host(req.map(Body::new))).await }
    });
    let mut server = hyper::server::conn::http2::Builder::new(TokioExecutor::new());
    server
        .timer(TokioTimer::new())
        .enable_connect_protocol()
        .adaptive_window(true)
        .keep_alive_interval(ASK_AFTER)
        .keep_alive_timeout(ANSWER_WITHIN);
    let pipe = TokioIo::new(tokio::io::join(input, output));
    tokio::select! {
        // (however it ends, the connection is over: a lost one is no fault
        // of this end's)
        _ = server.serve_connection(pipe, service) => {}
        () = crate::stopped() => {}
    }
    Ok(Some(state))
}

/// The near end's one line.
fn asked(line: &str) -> Result<Asked, String> {
    let v: Value = serde_json::from_str(line).map_err(|e| format!("not a request: {e}"))?;
    if v["wire"] != WIRE {
        return Err(different(env!("CARGO_PKG_VERSION"), &v));
    }
    let path = v["path"].as_str().ok_or("which folder, or which note?")?;
    let path = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => std::env::home_dir()
            .ok_or("no home folder is known here")?
            .join(rest.trim_start_matches('/')),
        _ => PathBuf::from(path),
    };
    Ok(Asked {
        path,
        git: v["git"] == true,
        person: person(&v["person"]),
    })
}

/// Read as the settings file's `git` is, by its rules.
fn person(v: &Value) -> Option<GitPerson> {
    let file = json!({ "git": v }).to_string();
    let read = panda_core::user::parse(&file, &UserSettings::default());
    read.settings.git
}

fn different(here: &str, theirs: &Value) -> String {
    let theirs = clean(theirs["version"].as_str().unwrap_or("unknown"), 40);
    format!(
        "the two computers' Pandas are too different to talk ({here} and {theirs}): bring the \
         older one up to date"
    )
}

/// `open`, again for as long as [`HELD`] while another Panda holds the
/// library.
async fn held<T>(open: impl Fn() -> io::Result<T>) -> io::Result<T> {
    let until = tokio::time::Instant::now() + HELD;
    let mut said = false;
    loop {
        match open() {
            Err(e) if e.kind() == io::ErrorKind::ResourceBusy => {
                if tokio::time::Instant::now() >= until {
                    return Err(e);
                }
                if !said {
                    eprintln!("panda: {e}; waiting for it to end…");
                    said = true;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            done => return done,
        }
    }
}

/// HTTP/2 names the host in the request's address; the server's checks read
/// the header `Host`.
fn with_host(mut req: Request) -> Request {
    if let Some(host) = req
        .uri()
        .authority()
        .and_then(|a| HeaderValue::from_str(a.as_str()).ok())
    {
        req.headers_mut().insert(header::HOST, host);
    }
    req
}

async fn say(output: &mut (impl tokio::io::AsyncWrite + Unpin), line: &str) -> io::Result<()> {
    output.write_all(line.as_bytes()).await?;
    output.write_all(b"\n").await?;
    output.flush().await
}

/// A line, without its end; `None` when the stream ended before one.
async fn line(input: &mut (impl AsyncBufRead + Unpin), max: u64) -> io::Result<Option<String>> {
    let mut bytes = Vec::new();
    input.take(max).read_until(b'\n', &mut bytes).await?;
    if bytes.pop() != Some(b'\n') {
        return Ok(None);
    }
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

// ---- the near end ----

/// What `hyper` runs for a connection, `ssh`'s input and output in one of
/// them: ended when this is let go of, and the two closed with it.
#[derive(Clone, Default)]
struct Tasks(Arc<Mutex<JoinSet<()>>>);

impl<F> hyper::rt::Executor<F> for Tasks
where
    F: Future + Send + 'static,
{
    fn execute(&self, task: F) {
        let mut set = lock(&self.0);
        while set.try_join_next().is_some() {}
        set.spawn(async move {
            task.await;
        });
    }
}

/// HTTP/2 over `ssh`, and what the far end opened.
struct Pipe {
    send: SendRequest<Body>,
    /// Ends when the connection does.
    ended: tokio::task::JoinHandle<()>,
    tasks: Tasks,
    library: String,
    note: Option<String>,
}

/// What carries a connection.
enum Carrier {
    Ssh(Box<Child>),
    #[cfg(feature = "own-ssh")]
    Own(panda_core::git::run::Running),
}

impl Carrier {
    /// How it ended, once it has; `None`: not by the far end's doing.
    async fn code(&mut self) -> Option<i32> {
        match self {
            Carrier::Ssh(ssh) => ssh.wait().await.ok().and_then(|s| s.code()),
            #[cfg(feature = "own-ssh")]
            Carrier::Own(running) => running.status().await.and_then(|s| s.try_into().ok()),
        }
    }
}

/// A command just started on the other computer.
struct Started {
    carrier: Carrier,
    input: Box<dyn AsyncWrite + Send + Unpin>,
    output: Box<dyn AsyncRead + Send + Unpin>,
    /// The lines of its standard error, and of `ssh`'s.
    heard: mpsc::Receiver<String>,
}

/// A connection.
struct Link {
    carrier: Carrier,
    pipe: Pipe,
}

impl Link {
    /// Closes the far end's input, as at the end of a file: it saves and
    /// ends, and what carries it after it. Past [`SAVED_WITHIN`], without it (the far
    /// end saves all the same, once it finds the connection gone).
    async fn close(mut self) {
        lock(&self.pipe.tasks.0).abort_all();
        self.pipe.ended.abort();
        let _ = tokio::time::timeout(SAVED_WITHIN, self.carrier.code()).await;
    }
}

/// Why there is no connection.
#[derive(Debug)]
struct NoLink {
    why: String,
    /// Trying again by itself is of no use, or does harm: the person first.
    person: bool,
    /// Another Panda has the library, which may be the one just lost.
    held: bool,
    /// The computer whose key is not the one Panda's own SSH knows, by its
    /// name in the known hosts.
    changed: Option<String>,
}

impl NoLink {
    fn person(why: impl Into<String>) -> NoLink {
        NoLink {
            why: why.into(),
            person: true,
            held: false,
            changed: None,
        }
    }
}

/// What `ssh` says when who signs in, or the host, is refused.
const REFUSED: &[&str] = &[
    "Permission denied",
    "Host key verification failed",
    "IDENTIFICATION HAS CHANGED",
    "Too many authentication failures",
];

/// What `ssh` left when it ended with no library opened.
fn no_link(host: &str, code: Option<i32>, said: &str) -> NoLink {
    let last = said.lines().rfind(|l| !l.trim().is_empty());
    match code {
        // (`ssh`'s own failures; its words are on the terminal when it could
        // ask)
        Some(255) | None => NoLink {
            why: match last {
                Some(l) => format!("no connection to {host}: {}", clean(l, 300)),
                None => format!("no connection to {host}"),
            },
            person: REFUSED.iter().any(|r| said.contains(r)),
            held: false,
            changed: None,
        },
        Some(126 | 127) => NoLink::person(format!(
            "no `panda` was found on {host}: install it there, say where it is with \
             --remote-panda PATH, or let Panda fetch it with --remote-install true"
        )),
        // (`remote-connect.sh`'s, which said why)
        Some(125) => NoLink::person(match last {
            Some(l) => format!("{host}: {}", clean(l.trim_start_matches("panda: "), 300)),
            None => format!("Panda could not be installed on {host}"),
        }),
        Some(code) => NoLink::person(format!(
            "`panda connect` on {host} ended with status {code}: is the Panda there an older one?"
        )),
    }
}

impl Remote {
    fn host(&self) -> &str {
        self.target.at.host()
    }

    /// The far end started through the system's `ssh`, looked for on `path`.
    fn by_ssh(&self, path: Option<&OsStr>, ask: Ask<'_>) -> Result<Started, NoLink> {
        let ssh = find_program(path)
            .ok_or_else(|| NoLink::person("no `ssh` was found on this computer"))?;
        let mut command = Command::new(&ssh);
        command
            .args(self.args(!matches!(ask, Ask::Nobody)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(match ask {
                Ask::Terminal => Stdio::inherit(),
                _ => Stdio::piped(),
            })
            .kill_on_drop(true);
        if let Some(path) = path {
            command.env("PATH", path);
        }
        match ask {
            Ask::Page(window) => {
                command.envs(window.environment());
            }
            // (`BatchMode` does not reach the `ssh` that `ssh` starts for a
            // jump host: what it asks is answered by nothing)
            Ask::Nobody => {
                command.env("SSH_ASKPASS", "false");
                command.env("SSH_ASKPASS_REQUIRE", "force");
            }
            Ask::Terminal => {}
        }
        // (no console window beside the application's)
        #[cfg(windows)]
        if self.application {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command
            .spawn()
            .map_err(|e| NoLink::person(format!("{}: {e}", ssh.display())))?;
        // (read for as long as `ssh` runs, so that it never waits for it)
        let (lines, heard) = mpsc::channel(16);
        if let Some(err) = child.stderr.take() {
            tokio::spawn(async move {
                let mut err = BufReader::new(err);
                while let Ok(Some(l)) = line(&mut err, LINE_MAX).await {
                    let _ = lines.send(l).await;
                }
            });
        }
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(NoLink::person("`ssh` could not be started"));
        };
        Ok(Started {
            carrier: Carrier::Ssh(Box::new(child)),
            input: Box::new(input),
            output: Box::new(output),
            heard,
        })
    }

    /// The far end started through Panda's own SSH.
    #[cfg(feature = "own-ssh")]
    async fn by_own(&self, ssh: &OwnSsh, ask: Ask<'_>) -> Result<Started, NoLink> {
        let hosts = self.jump.as_deref().unwrap_or_default().split(',');
        let through: Vec<Address> = hosts.filter_map(host_of).collect();
        let asks = match ask {
            Ask::Page(window) => Some(window.asks()),
            _ => None,
        };
        let command = self.command();
        let run = panda_core::git::run::run(ssh, &self.target.at, &through, &command, asks);
        let command = run.await.map_err(|no| NoLink {
            why: no.why,
            person: no.person,
            held: false,
            changed: no.changed,
        })?;
        let (output, input) = tokio::io::split(command.stream);
        Ok(Started {
            carrier: Carrier::Own(command.running),
            input: Box::new(input),
            output: Box::new(output),
            heard: command.said,
        })
    }

    #[cfg(not(feature = "own-ssh"))]
    async fn by_own(&self, ssh: &OwnSsh, _: Ask<'_>) -> Result<Started, NoLink> {
        match **ssh {}
    }

    /// `path`: where `ssh` is looked for.
    /// `own`: whose the page is.
    async fn link(&self, path: Option<&OsStr>, ask: Ask<'_>, own: &Own) -> Result<Link, NoLink> {
        let started = match &self.own_ssh {
            Some(ssh) => self.by_own(ssh, ask).await?,
            None => self.by_ssh(path, ask)?,
        };
        let Started {
            mut carrier,
            input,
            output,
            mut heard,
        } = started;
        let said = Mutex::new(String::new());
        let hear = async |heard: &mut mpsc::Receiver<String>| {
            while let Some(l) = heard.recv().await {
                if let Ask::Page(window) = ask {
                    window.said(&l);
                }
                let mut s = lock(&said);
                if s.len() < 4096 {
                    s.push_str(&l);
                    s.push('\n');
                }
            }
        };
        let agreed = self.agree(input, BufReader::new(output), own);
        tokio::pin!(agreed);
        let agreed = tokio::select! {
            agreed = &mut agreed => agreed,
            () = hear(&mut heard) => agreed.await,
        };
        match agreed {
            Ok(Some(pipe)) => {
                // (what it says later is read too, so that it never waits)
                tokio::spawn(async move { while heard.recv().await.is_some() {} });
                Ok(Link { carrier, pipe })
            }
            Ok(None) | Err(None) => {
                let code = tokio::time::timeout(Duration::from_secs(5), carrier.code()).await;
                let code = code.ok().flatten();
                // (its last words; a process of its own may hold the pipe)
                let _ = tokio::time::timeout(Duration::from_millis(500), hear(&mut heard)).await;
                let said = lock(&said).clone();
                Err(no_link(self.host(), code, &said))
            }
            Err(Some(no)) => Err(no),
        }
    }

    /// The lines before HTTP/2, and its beginning. `Ok(None)` and
    /// `Err(None)`: `ssh` ended, and says why.
    async fn agree(
        &self,
        mut input: Box<dyn AsyncWrite + Send + Unpin>,
        mut output: BufReader<Box<dyn AsyncRead + Send + Unpin>>,
        own: &Own,
    ) -> Result<Option<Pipe>, Option<NoLink>> {
        let ended = |_| None;
        let mut left = LINE_MAX;
        let hello = loop {
            let Some(l) = line(&mut output, left).await.map_err(ended)? else {
                return Ok(None);
            };
            left = left.saturating_sub(l.len() as u64 + 1);
            if let Some(hello) = l.strip_prefix(GREETING) {
                break serde_json::from_str::<Value>(hello).unwrap_or_default();
            }
        };
        if hello["wire"] != WIRE {
            let why = different(env!("CARGO_PKG_VERSION"), &hello);
            return Err(Some(NoLink::person(why)));
        }
        let ask = json!({
            "wire": WIRE,
            "version": env!("CARGO_PKG_VERSION"),
            "path": self.target.path,
            "git": self.git,
            "person": own.git_person().map(|p| json!({ "name": p.name, "email": p.email })),
        });
        say(&mut input, &ask.to_string()).await.map_err(ended)?;
        let Some(answer) = line(&mut output, LINE_MAX).await.map_err(ended)? else {
            return Ok(None);
        };
        let answer: Value = serde_json::from_str(&answer).unwrap_or_default();
        let Some(library) = answer["library"].as_str() else {
            let why = answer["error"].as_str().unwrap_or("no answer to read");
            let why = format!("{}: {}", self.host(), clean(why, 1000));
            return Err(Some(NoLink {
                held: answer["held"] == true,
                ..NoLink::person(why)
            }));
        };
        let io = TokioIo::new(tokio::io::join(output, input));
        let tasks = Tasks::default();
        let (send, connection) = hyper::client::conn::http2::Builder::new(tasks.clone())
            .timer(TokioTimer::new())
            .adaptive_window(true)
            .keep_alive_interval(ASK_AFTER)
            .keep_alive_timeout(ANSWER_WITHIN)
            .keep_alive_while_idle(true)
            .handshake(io)
            .await
            .map_err(|_| None)?;
        Ok(Some(Pipe {
            send,
            ended: tokio::spawn(async move {
                let _ = connection.await;
            }),
            tasks,
            library: clean(library, 1000),
            note: answer["note"].as_str().map(str::to_string),
        }))
    }
}

/// `panda open ssh://…`: connects (`ssh` asks what it must on the terminal),
/// prints the address to open, and serves until it is told to stop.
/// `settings`, `data`: the person's, on this computer.
pub async fn open(
    remote: Remote,
    ui: PathBuf,
    port: u16,
    settings: Option<PathBuf>,
    data: Option<PathBuf>,
) -> io::Result<()> {
    let path = std::env::var_os("PATH");
    // the loopback address only (DESIGN, "Security rules")
    let listener =
        tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?;
    let local = listener.local_addr()?;
    let own = Own::new(settings, data.as_deref(), Vec::new(), None);
    let near = Arc::new(Near::new(ui, own, None)?);
    let stop = crate::stopped();
    tokio::pin!(stop);
    let mut link = None;
    let done = tokio::select! {
        done = keep(&remote, path.as_deref(), &near, local, &mut link) => done,
        served = serve(listener, near.clone()) => served,
        () = &mut stop => Ok(()),
    };
    if let Some(link) = link {
        link.close().await;
    }
    done
}

/// Keeps a connection, for as long as it can be had.
async fn keep(
    remote: &Remote,
    path: Option<&OsStr>,
    near: &Near,
    local: SocketAddr,
    kept: &mut Option<Link>,
) -> io::Result<()> {
    let host = remote.host();
    let first = remote.link(path, Ask::Terminal, &near.own).await;
    let link = kept.insert(first.map_err(|no| io::Error::other(no.why))?);
    println!("panda: {host}:{}", link.pipe.library);
    println!(
        "  http://{local}/{}/{}",
        near.secret,
        link.pipe
            .note
            .as_deref()
            .map(crate::open::fragment)
            .unwrap_or_default()
    );
    println!("panda: over SSH, for this machine only; Ctrl-C stops it");
    loop {
        if let Some(link) = kept {
            *lock(&near.send) = Some(link.pipe.send.clone());
            let _ = (&mut link.pipe.ended).await;
        }
        *lock(&near.send) = None;
        // (`ssh` ended with it)
        *kept = None;
        println!("panda: the connection to {host} was lost; what is typed stays in the page");
        *kept = Some(again(remote, path, &near.own).await?);
        println!("panda: connected again");
    }
}

impl Remote {
    /// The connection made again without asking anything; or why that is of
    /// no use.
    async fn by_itself(&self, path: Option<&OsStr>, own: &Own) -> Result<Link, String> {
        let mut wait = TRY_FIRST;
        let held_until = tokio::time::Instant::now() + HELD_AGAIN;
        loop {
            let again = self.link(path, Ask::Nobody, own);
            match tokio::time::timeout(AGAIN_WITHIN, again).await {
                Ok(Ok(link)) => return Ok(link),
                Ok(Err(no)) if no.held && tokio::time::Instant::now() < held_until => {}
                Ok(Err(no)) if no.person => return Err(no.why),
                Ok(Err(_)) | Err(_) => {}
            }
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(TRY_LAST);
        }
    }
}

/// The connection made again: by itself, or once the person says so.
async fn again(remote: &Remote, path: Option<&OsStr>, own: &Own) -> io::Result<Link> {
    let mut why = match remote.by_itself(path, own).await {
        Ok(link) => return Ok(link),
        Err(why) => why,
    };
    loop {
        if !io::stdin().is_terminal() {
            return Err(io::Error::other(why));
        }
        println!("panda: {why}");
        print!("panda: press Enter to connect again ");
        let _ = io::stdout().flush();
        let read = tokio::task::spawn_blocking(|| io::stdin().read_line(&mut String::new()));
        if !matches!(read.await, Ok(Ok(n)) if n > 0) {
            return Err(io::Error::other(why));
        }
        match remote.link(path, Ask::Terminal, own).await {
            Ok(link) => return Ok(link),
            Err(no) => why = no.why,
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- what the browser asks the near end ----

pub(crate) struct Near {
    pub(crate) secret: String,
    ui: Interface,
    /// The connection's, while there is one.
    send: Mutex<Option<SendRequest<Body>>>,
    /// What of the pages is this computer's.
    own: Arc<Own>,
    /// The application's window, which asks what the terminal does for the
    /// command.
    pub(crate) window: Option<Arc<Window>>,
    /// The application is back on the screen, where the system may have held
    /// it ([`crate::shell::Running::returned`]).
    pub(crate) back: tokio::sync::Notify,
}

pub(crate) async fn serve(listener: tokio::net::TcpListener, near: Arc<Near>) -> io::Result<()> {
    use axum::serve::ListenerExt;
    // (small messages at once, as `crate::serve`)
    let listener = listener.tap_io(|tcp| {
        let _ = tcp.set_nodelay(true);
    });
    axum::serve(listener, Router::new().fallback(answer).with_state(near)).await
}

async fn answer(State(near): State<Arc<Near>>, mut req: Request) -> Response {
    let headers = req.headers();
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let mut res = if !host.is_some_and(is_loopback_host) || frame_sent_itself(headers) {
        (StatusCode::FORBIDDEN, "forbidden\n").into_response()
    } else if let Some(uri) = crate::under(&near.secret, req.uri()) {
        *req.uri_mut() = uri;
        let asked = match &near.window {
            Some(window) => window.answer(&mut req).await,
            None => None,
        };
        match asked {
            Some(res) => res,
            None if is_library(req.uri().path()) => near.over(req).await,
            None => near.ui.answer(req.method(), req.uri(), req.headers()).await,
        }
    } else if let Some(window) = &near.window
        && let Some(res) = window.askpass(&mut req).await
    {
        res
    } else if req.uri().path().starts_with("/site/") {
        // (the Site view's frame: its own capability is in its address, as
        // in `crate::router`)
        near.over(req).await
    } else {
        StatusCode::NOT_FOUND.into_response()
    };
    headers_of_every_answer(&mut res);
    res
}

/// The requests that are the library's: the routes of [`crate::router`]
/// but the interface's files.
fn is_library(path: &str) -> bool {
    matches!(path, "/ws" | "/attach" | "/healthz")
        || [
            "/library/",
            "/output/",
            "/live/",
            "/tree/",
            "/plugin/",
            "/site/",
        ]
        .iter()
        .any(|p| path.starts_with(p))
}

/// What of a request goes over: what the server reads. Not the cookies.
const REQUEST_HEADERS: &[&str] = &[
    "accept",
    "accept-encoding",
    "content-length",
    "content-type",
    "if-none-match",
    "origin",
    "range",
    "sec-fetch-dest",
    "sec-fetch-mode",
    "sec-fetch-site",
];

/// What of an answer is given on: what the server's own say. (No cookie is
/// set, and nothing said of this machine's other pages.)
const ANSWER_HEADERS: &[&str] = &[
    "access-control-allow-origin",
    "cache-control",
    "content-encoding",
    "content-length",
    "content-security-policy",
    "content-type",
    "etag",
    "referrer-policy",
    "vary",
    "cross-origin-resource-policy",
    "permissions-policy",
    "x-dns-prefetch-control",
];

/// A policy added to the answer's own (a browser holds a page to both): a
/// page that comes over has no origin, whatever the other computer says, so
/// it is never one of this machine's. Nor does it run a script, but in the
/// Site view, whose address holds no secret.
fn sealed(path: &str) -> HeaderValue {
    HeaderValue::from_static(match path.starts_with("/site/") {
        true => "sandbox allow-scripts",
        false => "sandbox",
    })
}

fn only(from: &HeaderMap, names: &[&'static str]) -> HeaderMap {
    let mut to = HeaderMap::new();
    for name in names {
        for value in from.get_all(*name) {
            to.append(HeaderName::from_static(name), value.clone());
        }
    }
    to
}

impl Near {
    pub(crate) fn new(ui: PathBuf, own: Own, window: Option<Arc<Window>>) -> io::Result<Near> {
        Ok(Near {
            secret: settings::random_id()?,
            ui: Interface::new(ui),
            send: Mutex::new(None),
            own: Arc::new(own),
            window,
            back: tokio::sync::Notify::new(),
        })
    }

    /// Over once the other computer does not answer, asked when the
    /// application is back: a phone that slept may hold a connection that is
    /// gone, and would find out only after [`ANSWER_WITHIN`].
    async fn unanswered(&self) {
        loop {
            self.back.notified().await;
            let Some(mut send) = lock(&self.send).clone() else {
                return;
            };
            let asked = async {
                let mut ask = http::Request::new(Body::empty());
                *ask.uri_mut() = Uri::from_static("http://127.0.0.1/healthz");
                *ask.version_mut() = http::Version::HTTP_2;
                send.ready().await.ok()?;
                send.send_request(ask).await.ok()
            };
            if !matches!(tokio::time::timeout(BACK_WITHIN, asked).await, Ok(Some(_))) {
                return;
            }
        }
    }

    /// `req` answered by the other computer.
    async fn over(&self, req: Request) -> Response {
        let none = || (StatusCode::BAD_GATEWAY, "not connected\n").into_response();
        let Some(mut send) = lock(&self.send).clone() else {
            return none();
        };
        let (mut parts, body) = req.into_parts();
        // (this computer's part of the page is asked through it: for the
        // page alone, never for what the other computer had it show)
        if parts.uri.path() == "/ws" && !crate::same_origin(&parts.headers) {
            return StatusCode::FORBIDDEN.into_response();
        }
        let sealed = sealed(parts.uri.path());
        let socket = match parts.uri.path() {
            "/ws" => match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
                Ok(socket) => Some(socket),
                Err(no) => return no.into_response(),
            },
            _ => None,
        };
        let Some(over) = request(Request::from_parts(parts, body), socket.is_some()) else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        if send.ready().await.is_err() {
            return none();
        }
        let Ok(mut res) = send.send_request(over).await else {
            return none();
        };
        if let Some(socket) = socket
            && res.status() == StatusCode::OK
        {
            let far = hyper::upgrade::on(&mut res);
            let own = self.own.clone();
            return socket.on_upgrade(async move |browser| {
                if let Ok(far) = far.await {
                    page::carry(own, browser, far).await;
                }
            });
        }
        let (parts, body) = res.into_parts();
        let mut res = Response::new(Body::new(body));
        *res.status_mut() = parts.status;
        *res.headers_mut() = only(&parts.headers, ANSWER_HEADERS);
        res.headers_mut()
            .append(header::CONTENT_SECURITY_POLICY, sealed);
        res
    }
}

/// The browser's request as HTTP/2 has it: the host in its address, and a
/// WebSocket's a `CONNECT` (RFC 8441).
fn request(req: Request, socket: bool) -> Option<http::Request<Body>> {
    let (parts, body) = req.into_parts();
    let host = parts.headers.get(header::HOST)?.to_str().ok()?;
    let path = parts.uri.path_and_query()?.as_str();
    let uri: Uri = format!("http://{host}{path}").parse().ok()?;
    let mut over = http::Request::new(if socket { Body::empty() } else { body });
    *over.method_mut() = parts.method;
    *over.uri_mut() = uri;
    *over.version_mut() = http::Version::HTTP_2;
    *over.headers_mut() = only(&parts.headers, REQUEST_HEADERS);
    if socket {
        *over.method_mut() = Method::CONNECT;
        over.extensions_mut()
            .insert(Protocol::from_static("websocket"));
        over.headers_mut().insert(
            header::SEC_WEBSOCKET_VERSION,
            HeaderValue::from_static("13"),
        );
    }
    Some(over)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote(url: &str) -> Remote {
        Remote {
            target: target(url).unwrap(),
            jump: None,
            program: None,
            install: false,
            git: false,
            application: false,
            own_ssh: None,
        }
    }

    #[test]
    fn an_address_names_a_computer_and_a_path_of_it() {
        let t = target("ssh://me@box.example:2222/~/My Notes/a.md").unwrap();
        assert_eq!(t.at.user.as_deref(), Some("me"));
        assert_eq!((t.at.host.as_str(), t.at.port), ("box.example", Some(2222)));
        assert_eq!(t.path, "~/My Notes/a.md");
        for (url, path) in [
            ("ssh://box/srv/notes", "/srv/notes"),
            ("ssh://box/~", "~"),
            ("ssh://box/~other/x", "/~other/x"),
            ("ssh://box/My%20Notes", "/My Notes"),
            ("ssh://box/caf%C3%A9", "/café"),
            ("ssh://box/100% sure", "/100% sure"),
            ("ssh://box/%ff", "/%ff"),
            ("ssh://box/it's $HOME;`x`", "/it's $HOME;`x`"),
        ] {
            assert_eq!(target(url).unwrap().path, path, "{url}");
        }
        for url in [
            "ssh://box",
            "ssh://box/",
            "ssh:///x",
            "ssh://-oProxyCommand=x/y",
            "ssh://a b/x",
            "ssh://-l@box/x",
            "ssh://box:0/x",
            "ssh://box:x/y",
            "ssh://box/a\nb",
            "ssh://box/a%0Ab",
        ] {
            assert!(target(url).is_err(), "{url}");
        }
    }

    #[test]
    fn ssh_is_asked_for_one_command_and_never_given_the_path() {
        let mut r = remote("ssh://me@box:2222/~/it's; mine");
        r.jump = Some(jump("gate,me@inner:22").unwrap());
        let text = |r: &Remote, ask| -> Vec<String> {
            let args = r.args(ask).into_iter();
            args.map(|a| a.into_string().unwrap()).collect()
        };
        let args = text(&r, true);
        let end = [
            "-J",
            "gate,me@inner:22",
            "-p",
            "2222",
            "-l",
            "me",
            "--",
            "box",
        ];
        assert_eq!(args[args.len() - 9..args.len() - 1], end);
        assert!(args.last().unwrap().starts_with("sh -c 'PATH="));
        assert!(args.last().unwrap().ends_with("connect' find"));
        assert!(!args.iter().any(|a| a.contains("mine")), "{args:?}");
        assert!(!args.contains(&"BatchMode=yes".to_string()));
        assert!(text(&r, false).contains(&"BatchMode=yes".to_string()));
        r.program = Some(program("~/bin/panda").unwrap());
        assert_eq!(text(&r, true).last().unwrap(), "~/bin/panda connect");
        for bad in ["", "-x", "a b", "$(x)", "a;b", "a'b"] {
            assert!(program(bad).is_err(), "{bad}");
        }
        for bad in [
            "",
            "-oProxyCommand=x",
            "a,,b",
            "a b",
            "a,-J",
            "x/;touch x;@gate",
            "gate/",
        ] {
            assert!(jump(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn what_is_run_there_is_one_line_that_any_shell_reads() {
        let mut r = remote("ssh://box/x");
        r.install = true;
        let command = r.command();
        assert_eq!(command.matches('\'').count(), 2);
        assert!(!command.contains(['\n', '\\', '!', '#']), "{command}");
        assert!(command.ends_with("connect' install"));
    }

    #[test]
    fn who_is_refused_is_not_tried_again_unasked() {
        let said = "me@box: Permission denied (publickey,keyboard-interactive).\n";
        assert!(no_link("box", Some(255), said).person);
        let lost = no_link(
            "box",
            Some(255),
            "ssh: connect to host box: No route to host\n",
        );
        assert!(!lost.person);
        assert!(lost.why.contains("No route to host"), "{}", lost.why);
        assert!(no_link("box", Some(127), "").why.contains("--remote-panda"));
        assert!(no_link("box", Some(2), "").person);
    }

    #[test]
    fn no_cookie_goes_over_and_none_comes_back() {
        let req = Request::builder()
            .uri("/library/a.md?x=1")
            .header("Host", "127.0.0.1:5000")
            .header("Cookie", "other=secret")
            .header("Authorization", "x")
            .header("Accept", "*/*")
            .body(Body::empty())
            .unwrap();
        let over = request(req, false).unwrap();
        assert_eq!(over.uri(), "http://127.0.0.1:5000/library/a.md?x=1");
        assert_eq!(over.headers().len(), 1);
        let mut from = HeaderMap::new();
        from.insert(header::SET_COOKIE, HeaderValue::from_static("a=b"));
        from.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html"));
        assert_eq!(only(&from, ANSWER_HEADERS).len(), 1);
    }

    #[test]
    fn the_pages_own_files_are_never_the_other_computers() {
        for path in [
            "/ws",
            "/attach",
            "/library/a.md",
            "/live/n.ipynb",
            "/site/x/",
        ] {
            assert!(is_library(path), "{path}");
        }
        for path in [
            "/",
            "/index.html",
            "/assets/x.js",
            "/preview.html",
            "/library",
            "/ws/x",
        ] {
            assert!(!is_library(path), "{path}");
        }
    }
}
