//! The system's `ssh`, started by Panda itself, as libgit2's transport
//! (DESIGN, "Git in Panda", "Sync", and decision 5 of "Git in Panda":
//! the server build syncs through the person's own
//! `ssh`, in batch mode, its own words kept for the person).
//!
//! libgit2 is given a transport of Panda's (`git2::transport`'s smart
//! subtransport, registered once for [`PREFIX`]; the registration's one
//! `unsafe` call is `panda_gitmem::register_transport`'s): for each
//! connection it runs
//!
//! ```text
//! ssh -o BatchMode=yes … -T [-p PORT] [-l USER] -- HOST "git-upload-pack 'PATH'"
//! ```
//!
//! (or `git-receive-pack` for a push), its standard input and output the
//! git protocol's stream, its standard error kept (the last
//! [`STDERR_KEPT`] bytes) for the person. Nothing of the repository's
//! configuration reaches that command line: the program is found by Panda
//! ([`find_program`]), the options are these, the host, the user, the port
//! and the path come from an address Panda has checked ([`address`]), and
//! the remote's command is one of the two names above. libgit2 is handed
//! the remote as the fixed URL [`URL`], never the address, so that no
//! `url.*.insteadOf` of the repository can turn it into another transport.
//!
//! **Bounds** ([`Limits`]): a connection that sends nothing for `idle`, or
//! that moves less than `rate` bytes a second on average after its first
//! `grace`, or more than `bytes` in all, is ended: `ssh` and whatever it
//! started (its process group) are killed, so libgit2's read returns and
//! the operation fails, with the reason ([`Ended`]).

use std::cell::RefCell;
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use git2::transport::{Service, SmartSubtransport, SmartSubtransportStream, Transport};

use crate::processes::{self, Started};

/// The scheme of Panda's transport's URLs (libgit2's "prefix", a
/// scheme's name: `git_transport_register`'s header).
pub const PREFIX: &str = "panda-ssh";

/// The one URL libgit2 is given for a library's remote: the transport
/// takes the address from the sync under way ([`Session`]), never from
/// the URL, and refuses any other URL (a rewritten one).
pub const URL: &str = "panda-ssh://library-remote";

/// How much of `ssh`'s standard error is kept (its last bytes: a banner
/// comes first, the reason last).
pub const STDERR_KEPT: usize = 4096;

/// The longest text from `ssh` or the server shown to the person, in
/// characters ([`clean`]).
pub const WORDS_SHOWN: usize = 400;

/// The words for an address Panda does not sync with.
pub fn not_an_address(url: &str) -> String {
    format!(
        "Panda syncs over ssh only, with an address of the form host:path, user@host:path or \
         ssh://[user@]host[:port]/path; this remote’s is {}. Sync it with git.",
        clean(url, 200)
    )
}

/// A remote's address, checked: what the command line is built from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
    /// The repository's path as the remote's `git-upload-pack` takes it
    /// (relative to the home folder in the `host:path` form, as git sends
    /// it; `~/x` for `ssh://host/~/x`).
    pub path: String,
}

impl Address {
    /// The host as the person reads it (`HOST` in the status line).
    pub fn host(&self) -> &str {
        &self.host
    }
}

/// A user name: letters, digits, `.`, `_`, `-`, not first.
fn good_user(u: &str) -> bool {
    !u.is_empty()
        && u.len() <= 64
        && !u.starts_with('-')
        && u.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// A host name, or a name of the person's `~/.ssh/config`: letters,
/// digits, `.`, `_`, `-`, not first (so never an option of `ssh`'s).
fn good_host(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && !h.starts_with('-')
        && !h.starts_with('.')
        && h.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// A repository's path, put in single quotes in the remote's command: no
/// quote, no `!` (csh's history), no backslash, no `%`, no control
/// character; not an option of `git-upload-pack`'s.
fn good_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 4096
        && !p.starts_with('-')
        && !p
            .chars()
            .any(|c| c.is_control() || matches!(c, '\'' | '!' | '\\' | '%'))
}

/// The address of a remote's URL as git writes it, or why Panda does not
/// sync with it. Only two forms: `ssh://[user@]host[:port]/path` and
/// `[user@]host:path` (git's "scp-like" form: a `:` before any `/`).
/// Every other (`file://`, a plain path, `ext::`, `git://`, `https://`,
/// `git+ssh://`, an IPv6 host in brackets) is refused.
pub fn address(url: &str) -> Result<Address, String> {
    let refused = || not_an_address(url);
    let (who, path) = if let Some(rest) = url.strip_prefix("ssh://") {
        let (authority, path) = rest.split_at(rest.find('/').ok_or_else(refused)?);
        // (`/~/x` is the home folder's `x`, as git sends it)
        let path = match path.strip_prefix("/~") {
            Some(p) if p.is_empty() || p.starts_with('/') => format!("~{p}"),
            _ => path.to_string(),
        };
        (authority.to_string(), path)
    } else {
        let colon = url.find(':').ok_or_else(refused)?;
        // (`word::…` is a transport of git's own, `ext::` among them)
        if url[..colon].contains('/') || url.contains("://") || url[colon..].starts_with("::") {
            return Err(refused());
        }
        (url[..colon].to_string(), url[colon + 1..].to_string())
    };
    let (user, hostport) = match who.rsplit_once('@') {
        Some((u, h)) => (Some(u.to_string()), h.to_string()),
        None => (None, who),
    };
    let (host, port) = match (url.starts_with("ssh://"), hostport.rsplit_once(':')) {
        (true, Some((h, p))) => {
            let port: u16 = p.parse().ok().filter(|n| *n > 0).ok_or_else(refused)?;
            (h.to_string(), Some(port))
        }
        _ => (hostport, None),
    };
    // (on Windows `C:/notes` is a path, to git too)
    let drive = cfg!(windows) && !url.starts_with("ssh://") && host.len() == 1;
    if drive
        || user.as_deref().is_some_and(|u| !good_user(u))
        || !good_host(&host)
        || !good_path(&path)
    {
        return Err(refused());
    }
    Ok(Address {
        user,
        host,
        port,
        path,
    })
}

/// Where Panda finds `ssh`: the first `ssh` that is an executable file in
/// a folder of `path` (the process's `PATH`, as git finds it, so that it
/// is the person's own `ssh`), absolute folders only (an empty part or
/// `.` would be the folder Panda was started in); else the usual places.
/// A library has no say in it: `PATH` is the process's, set by whoever
/// starts Panda. On Windows it is `ssh.exe`, and the usual places are
/// Windows' own OpenSSH and Git's.
pub fn find_program(path: Option<&OsStr>) -> Option<PathBuf> {
    let listed = path
        .map(|p| std::env::split_paths(p).collect::<Vec<_>>())
        .unwrap_or_default();
    #[cfg(not(windows))]
    let usual = ["/usr/bin", "/bin", "/usr/local/bin", "/opt/homebrew/bin"]
        .into_iter()
        .map(PathBuf::from);
    #[cfg(windows)]
    let usual = [
        ("SystemRoot", r"System32\OpenSSH"),
        ("ProgramFiles", r"Git\usr\bin"),
        ("LOCALAPPDATA", r"Programs\Git\usr\bin"),
    ]
    .into_iter()
    .filter_map(|(base, at)| Some(PathBuf::from(std::env::var_os(base)?).join(at)));
    listed
        .into_iter()
        .filter(|d| d.is_absolute())
        .chain(usual)
        .map(|d| d.join(if cfg!(windows) { "ssh.exe" } else { "ssh" }))
        .find(|p| executable(p))
}

#[cfg(unix)]
fn executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file())
}

/// The environment `ssh` is started with: these of Panda's own, nothing
/// else (no `GIT_*`, no `SSH_ASKPASS` or `DISPLAY`, so nothing can ask;
/// no `LD_*`).
#[cfg(not(windows))]
pub const ENV_KEPT: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "PATH",
    "SSH_AUTH_SOCK",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "LC_MESSAGES",
    "TMPDIR",
];

/// The same on Windows: where the person's folders, the system's programs
/// and its services (`ssh`'s agent, the network) are found.
#[cfg(windows)]
pub const ENV_KEPT: &[&str] = &[
    "HOME",
    "HOMEDRIVE",
    "HOMEPATH",
    "USERPROFILE",
    "USERNAME",
    "USERDOMAIN",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "ProgramFiles",
    "SystemRoot",
    "SystemDrive",
    "ComSpec",
    "PATH",
    "PATHEXT",
    "SSH_AUTH_SOCK",
    "LANG",
    "LC_ALL",
    "TEMP",
    "TMP",
];

/// The variable that names the person's folder: `ssh` is started there.
const HOME: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

/// The program and its environment, fixed when the server starts.
#[derive(Clone, Debug)]
pub struct Ssh {
    pub program: PathBuf,
    pub env: Vec<(OsString, OsString)>,
}

impl Ssh {
    /// The process's own: `ssh` found on its `PATH`, the environment kept
    /// from its own ([`ENV_KEPT`]). `None`: no `ssh` here.
    pub fn of_process() -> Option<Ssh> {
        let program = find_program(std::env::var_os("PATH").as_deref())?;
        let env = ENV_KEPT
            .iter()
            .filter_map(|k| std::env::var_os(k).map(|v| (OsString::from(k), v)))
            .collect();
        Some(Ssh { program, env })
    }

    /// The arguments for `service` (`git-upload-pack`,
    /// `git-receive-pack`) at `a`.
    pub fn args(&self, a: &Address, service: &str, connect: Duration) -> Vec<String> {
        let mut v: Vec<String> = [
            // never asks: no passphrase, no password, no host key accepted
            "-o",
            "BatchMode=yes",
            // nothing forwarded, nothing run here (the person's config may
            // ask for them for their own logins: not for a sync)
            "-o",
            "ForwardAgent=no",
            "-o",
            "ForwardX11=no",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "PermitLocalCommand=no",
            "-T",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        v.push("-o".into());
        v.push(format!("ConnectTimeout={}", connect.as_secs().max(1)));
        if let Some(p) = a.port {
            v.push("-p".into());
            v.push(p.to_string());
        }
        if let Some(u) = &a.user {
            v.push("-l".into());
            v.push(u.clone());
        }
        v.push("--".into());
        v.push(a.host.clone());
        v.push(format!("{service} '{}'", a.path));
        v
    }
}

/// How a sync reaches its remote: the system's `ssh` started by Panda (the
/// server build), or Panda's own SSH (the applications:
/// `own.rs`). Chosen by the build that calls, never by a library or
/// a page.
#[derive(Clone)]
pub enum Connect {
    System(Ssh),
    #[cfg(feature = "own-ssh")]
    Own(Arc<super::own::Own>),
}

impl std::fmt::Debug for Connect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Connect::System(s) => f.debug_tuple("System").field(&s.program).finish(),
            #[cfg(feature = "own-ssh")]
            Connect::Own(_) => f.write_str("Own"),
        }
    }
}

/// A host's key as the person is shown it (Panda's own SSH: a new host's
/// question, a changed key's refusal).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HostKey {
    /// The host as the address names it.
    pub host: String,
    pub port: u16,
    /// The key's type (`ssh-ed25519`, `ssh-rsa`).
    pub kind: String,
    /// OpenSSH's fingerprint: `SHA256:` and unpadded base64.
    pub fingerprint: String,
    /// The key itself, OpenSSH's one line (a public key).
    pub key: String,
}

/// What went wrong in Panda's own SSH, for the person's words (the
/// system's `ssh` says its own, in [`Outcome::stderr`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The host's name not found, no route: this device seems offline.
    Offline(String),
    /// Refused, reset, or no answer in time.
    NotAnswering(String),
    /// A host Panda has never connected to: the person is asked.
    NewHost(HostKey),
    /// A host whose key is not the one Panda knows.
    Changed {
        seen: HostKey,
        known: Vec<String>,
        built_in: bool,
    },
    /// No algorithm in common with the ones Panda accepts.
    Weak {
        /// What kind: the key exchange, the host's key, the cipher.
        what: String,
        /// What the host offers (cleaned).
        theirs: String,
    },
    /// The host refused Panda's key.
    AuthRefused { user: String },
    /// Panda's key could not be made or read (the words).
    Key(String),
    /// The host refused to run git's command.
    ExecRefused,
    /// Anything else of the protocol, in words.
    Protocol(String),
}

/// A connection's bounds.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Nothing received or sent for this long, while Panda waits on the
    /// connection: ended. (Time libgit2 spends on what came, indexing a
    /// pack, is its own, not the connection's: not counted.)
    pub idle: Duration,
    /// After this long spent waiting on the connection…
    pub grace: Duration,
    /// …at least this many bytes a second of it, on average.
    pub rate: u64,
    /// At most this many bytes received.
    pub bytes: u64,
    /// `ssh`'s own `ConnectTimeout`.
    pub connect: Duration,
}

/// Why Panda ended a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Nothing came for [`Limits::idle`].
    Idle,
    /// Too slow for [`Limits::rate`].
    Slow,
    /// More than [`Limits::bytes`].
    TooLarge,
    /// Stopped by the person (the page's stop).
    Stopped,
}

/// What a connection left: how it ended, `ssh`'s exit and its words.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub ended: Option<Ended>,
    /// `ssh`'s exit code (`None`: still running when looked at, killed, or
    /// never started).
    pub code: Option<i32>,
    /// `ssh`'s standard error, cleaned ([`clean`]).
    pub stderr: String,
    pub received: u64,
    pub sent: u64,
    /// Whether `ssh` was started at all (Panda's own SSH: whether a
    /// connection was tried).
    pub started: bool,
    /// What Panda's own SSH saw go wrong (`None` with the system's `ssh`).
    pub failure: Option<Failure>,
    /// Through Panda's own SSH: `stderr` is the remote command's alone
    /// (no `ssh` of the device's own to have said anything).
    pub own: bool,
}

/// One sync's connections: what the transport needs, and what they left.
/// One `Session` serves a whole sync (fetch, push, and a second round):
/// with the system's `ssh`, each operation is an `ssh` of its own; with
/// Panda's own SSH, one connection carries them all, a channel each.
pub struct Session {
    connect: Connect,
    address: Address,
    limits: Limits,
    inner: Mutex<Inner>,
    received: AtomicU64,
    sent: AtomicU64,
    /// Called (at most once a second) while bytes move: the server's git
    /// thread's allowance renewed.
    alive: Option<Box<dyn Fn() + Send + Sync>>,
    /// Set by the person's stop: the connection under way is ended at the
    /// watchdog's next look (a tenth of a second), as a bound ends it.
    stop: Option<Arc<AtomicBool>>,
    /// Panda's own SSH: the connection kept for the sync.
    #[cfg(feature = "own-ssh")]
    pub(super) own: super::own::State,
}

#[derive(Default)]
struct Inner {
    child: Option<Started>,
    stdin: Option<ChildStdin>,
    started_at: Option<Instant>,
    last: Option<Instant>,
    alive_at: Option<Instant>,
    /// Panda waits on the connection (in a read or a write) since then.
    wait_start: Option<Instant>,
    /// The time Panda waited on the connection, the wait under way aside.
    waited: Duration,
    ended: Option<Ended>,
    code: Option<i32>,
    stderr: Arc<Mutex<Vec<u8>>>,
    /// The thread reading `ssh`'s standard error, and its sign that
    /// `ssh` has ended ([`STDERR_AFTER`]).
    stderr_thread: Option<std::thread::JoinHandle<()>>,
    stderr_done: Arc<AtomicBool>,
    started: bool,
    /// A connection under way: its number (the watchdog's).
    generation: u64,
    failure: Option<Failure>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Session {
    pub fn new(
        connect: Connect,
        address: Address,
        limits: Limits,
        alive: Option<Box<dyn Fn() + Send + Sync>>,
        stop: Option<Arc<AtomicBool>>,
    ) -> Arc<Session> {
        Arc::new(Session {
            connect,
            address,
            limits,
            inner: Mutex::new(Inner::default()),
            received: AtomicU64::new(0),
            sent: AtomicU64::new(0),
            alive,
            stop,
            #[cfg(feature = "own-ssh")]
            own: super::own::State::new(limits.bytes),
        })
    }

    fn is_own(&self) -> bool {
        match &self.connect {
            Connect::System(_) => false,
            #[cfg(feature = "own-ssh")]
            Connect::Own(_) => true,
        }
    }

    #[cfg_attr(not(feature = "own-ssh"), allow(dead_code))]
    pub(super) fn limits(&self) -> Limits {
        self.limits
    }

    #[cfg_attr(not(feature = "own-ssh"), allow(dead_code))]
    /// Whether the person stopped the sync.
    pub(super) fn stopped(&self) -> bool {
        self.stop
            .as_ref()
            .is_some_and(|s| s.load(Ordering::Relaxed))
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    /// What the last connection left (`ssh` waited for a little if it is
    /// still ending).
    pub fn outcome(&self) -> Outcome {
        let mut i = lock(&self.inner);
        if let Some(c) = i.child.as_mut() {
            for _ in 0..20 {
                if let Ok(Some(s)) = c.child.try_wait() {
                    i.code = s.code();
                    i.stderr_done.store(true, Ordering::Relaxed);
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        // (`ssh`'s last words read: at most [`STDERR_AFTER`] once it ended)
        if i.stderr_done.load(Ordering::Relaxed)
            && let Some(t) = i.stderr_thread.take()
        {
            drop(i);
            let _ = t.join();
            i = lock(&self.inner);
        }
        let stderr = lock(&i.stderr).clone();
        Outcome {
            ended: i.ended,
            code: i.code,
            stderr: clean(&String::from_utf8_lossy(&stderr), WORDS_SHOWN),
            received: self.received.load(Ordering::Relaxed),
            sent: self.sent.load(Ordering::Relaxed),
            started: i.started,
            failure: i.failure.clone(),
            own: self.is_own(),
        }
    }

    /// The stream libgit2 reads and writes for `service`
    /// (`git-upload-pack`, `git-receive-pack`): a new `ssh`, or a channel
    /// on the connection Panda's own SSH keeps for the sync.
    fn start(self: &Arc<Self>, service: &str) -> std::io::Result<Box<dyn SmartSubtransportStream>> {
        match &self.connect {
            Connect::System(ssh) => {
                let ssh = ssh.clone();
                Ok(Box::new(self.start_ssh(&ssh, service)?))
            }
            #[cfg(feature = "own-ssh")]
            Connect::Own(own) => {
                let own = own.clone();
                super::own::start(self, &own, service)
            }
        }
    }

    /// A new operation's counts and state (each operation is bounded on
    /// its own, as each `ssh` is).
    pub(super) fn begin(&self) -> u64 {
        let mut i = lock(&self.inner);
        let now = Instant::now();
        self.received.store(0, Ordering::Relaxed);
        self.sent.store(0, Ordering::Relaxed);
        i.generation += 1;
        i.started_at = Some(now);
        i.last = Some(now);
        i.wait_start = None;
        i.waited = Duration::ZERO;
        i.stderr = Arc::new(Mutex::new(Vec::new()));
        i.started = true;
        i.ended = None;
        i.code = None;
        i.failure = None;
        i.generation
    }

    #[cfg_attr(not(feature = "own-ssh"), allow(dead_code))]
    /// Panda's own SSH: what went wrong, for the words.
    pub(super) fn failed(&self, f: Failure) {
        lock(&self.inner).failure = Some(f);
    }

    #[cfg_attr(not(feature = "own-ssh"), allow(dead_code))]
    /// Panda's own SSH: the remote command's exit status.
    pub(super) fn exited(&self, code: i32) {
        lock(&self.inner).code = Some(code);
    }

    #[cfg_attr(not(feature = "own-ssh"), allow(dead_code))]
    /// Panda's own SSH: the remote command's standard error (its last
    /// [`STDERR_KEPT`] bytes kept).
    pub(super) fn said(&self, bytes: &[u8]) {
        let i = lock(&self.inner);
        let mut k = lock(&i.stderr);
        k.extend_from_slice(bytes);
        if k.len() > STDERR_KEPT {
            let cut = k.len() - STDERR_KEPT;
            k.drain(..cut);
        }
    }

    #[cfg_attr(not(feature = "own-ssh"), allow(dead_code))]
    /// Bytes received for the operation under way: past the bound, it is
    /// ended (`Err`).
    pub(super) fn received(&self, n: usize) -> std::io::Result<()> {
        let total = self.received.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
        if total > self.limits.bytes {
            lock(&self.inner).ended = Some(Ended::TooLarge);
            return Err(std::io::Error::other("ended by Panda (TooLarge)"));
        }
        if n > 0 {
            self.moved();
        }
        Ok(())
    }

    #[cfg_attr(not(feature = "own-ssh"), allow(dead_code))]
    /// Bytes sent for the operation under way.
    pub(super) fn sent_bytes(&self, n: usize) {
        self.sent.fetch_add(n as u64, Ordering::Relaxed);
        self.moved();
    }

    #[cfg_attr(not(feature = "own-ssh"), allow(dead_code))]
    /// Whether a bound (or the person's stop) ends the operation under
    /// way now, and why (kept: [`Session::ended_already`]).
    pub(super) fn bounds(&self) -> Option<Ended> {
        let mut i = lock(&self.inner);
        if let Some(e) = i.ended {
            return Some(e);
        }
        let why = self.bounds_of(&i, Instant::now());
        if why.is_some() {
            i.ended = why;
        }
        why
    }

    /// The bounds' verdict on `i` at `now`: the person's stop, nothing
    /// moved for `idle` while Panda waits, too slow after `grace`.
    fn bounds_of(&self, i: &Inner, now: Instant) -> Option<Ended> {
        if self.stopped() {
            return Some(Ended::Stopped);
        }
        let (Some(_), Some(last)) = (i.started_at, i.last) else {
            return None;
        };
        // (not waiting on the connection: libgit2 at work on what came)
        let waiting = i.wait_start?;
        let moved = self.received.load(Ordering::Relaxed) + self.sent.load(Ordering::Relaxed);
        let waited = i.waited + (now - waiting);
        if now - last.max(waiting) >= self.limits.idle {
            Some(Ended::Idle)
        } else if waited >= self.limits.grace
            && (moved as f64) < self.limits.rate as f64 * waited.as_secs_f64()
        {
            Some(Ended::Slow)
        } else {
            None
        }
    }

    /// Starts `ssh` for `service`, the stream libgit2 reads and writes.
    fn start_ssh(self: &Arc<Self>, ssh: &Ssh, service: &str) -> std::io::Result<Pipe> {
        // (one connection at a time: an earlier one ended first)
        self.finish();
        if self.stopped() {
            lock(&self.inner).ended = Some(Ended::Stopped);
            return Err(std::io::Error::other("stopped by the person"));
        }
        let mut cmd = Command::new(&ssh.program);
        cmd.args(ssh.args(&self.address, service, self.limits.connect))
            .env_clear()
            .envs(ssh.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(home) = ssh.env.iter().find(|(k, _)| k == HOME) {
            cmd.current_dir(&home.1);
        }
        // (so that a ProxyCommand it starts is ended with it, and the
        // terminal's Ctrl-C is not its)
        let mut child = processes::start(&mut cmd)?;
        let stdout = child.child.stdout.take();
        let stdin = child.child.stdin.take();
        let mut err = child.child.stderr.take();
        let kept = Arc::new(Mutex::new(Vec::new()));
        let done = Arc::new(AtomicBool::new(false));
        let reader = {
            let (kept, done) = (kept.clone(), done.clone());
            std::thread::Builder::new()
                .name("ssh-stderr".into())
                .spawn(move || {
                    if let Some(e) = err.take() {
                        read_errors(e, &kept, &done);
                    }
                })
                .ok()
        };
        let generation = self.begin();
        {
            let mut i = lock(&self.inner);
            i.child = Some(child);
            i.stdin = stdin;
            i.stderr = kept;
            i.stderr_thread = reader;
            i.stderr_done = done;
        }
        let me = Arc::downgrade(self);
        let _ = std::thread::Builder::new()
            .name("ssh-watch".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(100));
                    let Some(s) = me.upgrade() else { return };
                    if !s.watch(generation) {
                        return;
                    }
                }
            });
        Ok(Pipe {
            out: stdout,
            session: self.clone(),
        })
    }

    /// One look of the watchdog: `false` when there is nothing more to
    /// watch (ended, or another connection).
    fn watch(&self, generation: u64) -> bool {
        let mut guard = lock(&self.inner);
        let i = &mut *guard;
        if i.generation != generation {
            return false;
        }
        let Some(child) = i.child.as_mut() else {
            return false;
        };
        if let Ok(Some(s)) = child.child.try_wait() {
            i.code = s.code();
            i.stderr_done.store(true, Ordering::Relaxed);
            return false;
        }
        if i.started_at.is_none() || i.last.is_none() {
            return false;
        }
        let why = self.bounds_of(i, Instant::now());
        let Some(w) = why else {
            return true;
        };
        i.ended = Some(w);
        if let Some(child) = i.child.as_mut() {
            child.kill();
        }
        false
    }

    /// Panda begins to wait on the connection (a read, a write).
    pub(super) fn wait(&self) {
        lock(&self.inner).wait_start = Some(Instant::now());
    }

    /// Panda's wait on the connection ended.
    pub(super) fn waited(&self) {
        let mut i = lock(&self.inner);
        if let Some(w) = i.wait_start.take() {
            i.waited += w.elapsed();
        }
    }

    /// A byte count went up: the connection is alive.
    pub(super) fn moved(&self) {
        let now = Instant::now();
        let mut i = lock(&self.inner);
        i.last = Some(now);
        let tell = i.alive_at.is_none_or(|t| now - t >= Duration::from_secs(1));
        if tell {
            i.alive_at = Some(now);
        }
        drop(i);
        if tell && let Some(a) = &self.alive {
            a();
        }
    }

    /// Ends the connection under way: its input closed, a little time to
    /// end on its own, then killed.
    fn finish(&self) {
        let mut guard = lock(&self.inner);
        let i = &mut *guard;
        i.stdin = None;
        let Some(child) = i.child.as_mut() else {
            return;
        };
        let mut exited = false;
        for _ in 0..40 {
            if let Ok(Some(s)) = child.child.try_wait() {
                i.code = s.code();
                exited = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        if !exited {
            child.kill();
            if let Ok(s) = child.child.wait() {
                i.code = s.code();
            }
        }
        i.stderr_done.store(true, Ordering::Relaxed);
    }

    fn write(&self, buf: &[u8]) -> std::io::Result<()> {
        // (the input taken out while written: the watchdog may look meanwhile)
        let stdin = lock(&self.inner).stdin.take();
        let Some(mut stdin) = stdin else {
            return Err(std::io::Error::other("the connection is closed"));
        };
        self.wait();
        let r = stdin.write_all(buf).and_then(|()| stdin.flush());
        self.waited();
        {
            let mut i = lock(&self.inner);
            if i.stdin.is_none() && i.ended.is_none() {
                i.stdin = Some(stdin);
            }
        }
        r?;
        self.sent.fetch_add(buf.len() as u64, Ordering::Relaxed);
        self.moved();
        Ok(())
    }

    #[cfg_attr(not(feature = "own-ssh"), allow(dead_code))]
    pub(super) fn ended(&self, why: Ended) {
        let mut i = lock(&self.inner);
        i.ended = Some(why);
        if let Some(c) = i.child.as_mut() {
            c.kill();
        }
    }

    #[cfg_attr(not(feature = "own-ssh"), allow(dead_code))]
    pub(super) fn ended_already(&self) -> Option<Ended> {
        lock(&self.inner).ended
    }
}

/// `ssh`'s standard error kept (its last [`STDERR_KEPT`] bytes) until
/// it closes, or until [`STDERR_AFTER`] once `done` says `ssh` has ended:
/// a process it left behind (`ControlPersist`'s master, a `ProxyCommand`
/// of another group) may hold the pipe open for hours, and is not waited
/// for.
fn read_errors(mut e: std::process::ChildStderr, kept: &Mutex<Vec<u8>>, done: &AtomicBool) {
    let mut buf = [0u8; 4096];
    let mut ended: Option<Instant> = None;
    loop {
        #[cfg(unix)]
        let ready = {
            use rustix::event::{PollFd, PollFlags, Timespec};
            let mut fds = [PollFd::new(&e, PollFlags::IN)];
            let tick = Timespec {
                tv_sec: 0,
                tv_nsec: 50_000_000,
            };
            match rustix::event::poll(&mut fds, Some(&tick)) {
                Ok(n) => n > 0,
                Err(rustix::io::Errno::INTR) => false,
                Err(_) => break,
            }
        };
        #[cfg(windows)]
        let ready = {
            // (a pipe cannot be waited on with a time bound: looked at)
            let there = panda_windows::readable(&e).unwrap_or(true);
            if !there {
                std::thread::sleep(Duration::from_millis(25));
            }
            there
        };
        if ready {
            match e.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut k = lock(kept);
                    k.extend_from_slice(&buf[..n]);
                    if k.len() > STDERR_KEPT {
                        let cut = k.len() - STDERR_KEPT;
                        k.drain(..cut);
                    }
                }
            }
        }
        if done.load(Ordering::Relaxed) {
            let at = *ended.get_or_insert_with(Instant::now);
            if at.elapsed() >= STDERR_AFTER && !ready {
                break;
            }
        }
    }
}

/// How long `ssh`'s standard error is still read once `ssh` has ended:
/// what it wrote before it ended is in the pipe already and read at
/// once; this only ends the wait for a process it left holding the pipe.
pub const STDERR_AFTER: Duration = Duration::from_millis(200);

/// The stream libgit2 reads and writes: `ssh`'s output and input.
struct Pipe {
    out: Option<ChildStdout>,
    session: Arc<Session>,
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if let Some(e) = self.session.ended_already() {
            return Err(std::io::Error::other(format!("ended by Panda ({e:?})")));
        }
        let Some(out) = self.out.as_mut() else {
            return Ok(0);
        };
        self.session.wait();
        let n = out.read(buf);
        self.session.waited();
        let n = n?;
        if let Some(e) = self.session.ended_already() {
            return Err(std::io::Error::other(format!("ended by Panda ({e:?})")));
        }
        let total = self.session.received.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
        if total > self.session.limits.bytes {
            self.session.ended(Ended::TooLarge);
            return Err(std::io::Error::other("ended by Panda (TooLarge)"));
        }
        if n > 0 {
            self.session.moved();
        }
        Ok(n)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.session.write(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// libgit2's subtransport: one `ssh` a connection.
struct Sub {
    session: Arc<Session>,
}

impl SmartSubtransport for Sub {
    fn action(
        &self,
        url: &str,
        action: Service,
    ) -> Result<Box<dyn SmartSubtransportStream>, git2::Error> {
        if url != URL {
            return Err(git2::Error::from_str(
                "Panda’s ssh transport was handed another address than the library’s remote",
            ));
        }
        let service = match action {
            Service::UploadPackLs => "git-upload-pack",
            Service::ReceivePackLs => "git-receive-pack",
            // (a stateful transport: libgit2 goes on on the same stream)
            Service::UploadPack | Service::ReceivePack => {
                return Err(git2::Error::from_str("no connection to go on with"));
            }
        };
        self.session
            .start(service)
            .map_err(|e| git2::Error::from_str(&format!("ssh could not be started: {e}")))
    }

    fn close(&self) -> Result<(), git2::Error> {
        self.session.finish();
        Ok(())
    }
}

thread_local! {
    /// The sync under way on this thread (libgit2 calls the transport on
    /// the thread that fetches or pushes).
    static CURRENT: RefCell<Option<Arc<Session>>> = const { RefCell::new(None) };
}

fn factory(remote: &git2::Remote<'_>) -> Result<Transport, git2::Error> {
    let session = CURRENT
        .with(|c| c.borrow().clone())
        .ok_or_else(|| git2::Error::from_str("no sync under way on this thread"))?;
    Transport::smart(remote, false, Sub { session })
}

/// Runs `f` (a fetch or a push of libgit2's on [`URL`]) with `session` as
/// the transport's: registered once for the process, the session this
/// thread's for the time of `f`. `None`: libgit2 refused the transport.
pub fn with_session<T>(session: &Arc<Session>, f: impl FnOnce() -> T) -> Option<T> {
    if !panda_gitmem::register_transport(PREFIX, factory) {
        return None;
    }
    CURRENT.with(|c| *c.borrow_mut() = Some(session.clone()));
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            CURRENT.with(|c| *c.borrow_mut() = None);
        }
    }
    let _clear = Clear;
    let r = f();
    session.finish();
    Some(r)
}

/// Text from `ssh` or a server, for the person: control characters (an
/// escape sequence's included) taken out, blanks made one space, at most
/// `max` characters (`…` after). A server's banner is hostile text.
pub fn clean(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    let mut blank = false;
    let mut n = 0;
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // an escape sequence: ESC [ … final byte, or ESC and one more
            if chars.peek() == Some(&'[') {
                chars.next();
                for d in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&d) {
                        break;
                    }
                }
            } else {
                chars.next();
            }
            continue;
        }
        if c.is_whitespace() {
            blank = !out.is_empty();
            continue;
        }
        if c.is_control() || is_format(c) {
            continue;
        }
        if blank {
            out.push(' ');
            n += 1;
            blank = false;
        }
        if n >= max {
            out.push('…');
            return out;
        }
        out.push(c);
        n += 1;
    }
    out
}

/// Characters that change how text around them is shown (directions,
/// invisible joiners): taken out of a server's words.
fn is_format(c: char) -> bool {
    matches!(c,
        '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ssh` with `ControlPersist` in the person's configuration leaves a
    /// master behind that may hold its standard error open: a stand-in
    /// that leaves such a process. `ssh`'s words are kept, and nothing
    /// waits for the process left behind: the reader ends soon after
    /// `ssh` (no thread left per sync).
    #[test]
    fn a_process_ssh_leaves_holding_its_errors_is_not_waited_for() {
        let d = tempfile::tempdir().unwrap();
        let p = crate::test_system::script(
            &d.path().join("ssh"),
            "sleep 30 </dev/null >/dev/null &\necho 'ssh: the words before it ends' >&2\nexit 255\n",
        );
        let s = Session::new(
            Connect::System(Ssh {
                program: p,
                env: crate::test_system::environment(),
            }),
            address("ssh://test/x").unwrap(),
            Limits {
                idle: Duration::from_secs(60),
                grace: Duration::from_secs(60),
                rate: 1,
                bytes: 1 << 20,
                connect: Duration::from_secs(5),
            },
            None,
            None,
        );
        let t = Instant::now();
        let mut pipe = s.start("git-upload-pack").unwrap();
        let mut out = Vec::new();
        let _ = pipe.read_to_end(&mut out);
        s.finish();
        let o = s.outcome();
        assert!(o.stderr.contains("the words before it ends"), "{o:?}");
        // (the reader ended, and was waited for, within its bound)
        let reader = lock(&s.inner).stderr_thread.take();
        assert!(reader.is_none_or(|r| r.is_finished()));
        // (half the time it sleeps, not less: a busy machine takes seconds to
        // start the stand-in)
        assert!(
            cfg!(all(target_os = "macos", target_arch = "x86_64"))
                || t.elapsed() < Duration::from_secs(15),
            "the reader waited {:?} for the process left behind",
            t.elapsed()
        );
    }

    #[test]
    fn the_two_forms_are_taken() {
        let a = address("git@github.com:example/notes.git").unwrap();
        assert_eq!(a.user.as_deref(), Some("git"));
        assert_eq!(a.host, "github.com");
        assert_eq!(a.port, None);
        assert_eq!(a.path, "example/notes.git");
        let a = address("ssh://me@box:2222/srv/git/notes.git").unwrap();
        assert_eq!(
            (a.user.as_deref(), a.host.as_str(), a.port, a.path.as_str()),
            (Some("me"), "box", Some(2222), "/srv/git/notes.git")
        );
        let a = address("ssh://box/~/notes.git").unwrap();
        assert_eq!(a.path, "~/notes.git");
        let a = address("box:notes").unwrap();
        assert_eq!(
            (a.user, a.host.as_str(), a.path.as_str()),
            (None, "box", "notes")
        );
    }

    #[test]
    fn every_other_address_is_refused() {
        for url in [
            "",
            "/srv/git/notes.git",
            "./notes",
            "../notes.git",
            "file:///srv/git/notes.git",
            "file://localhost/x",
            "ext::sh -c touch% /tmp/pwned",
            "ext::ssh -oProxyCommand=x host",
            "git://host/x",
            "https://github.com/a/b.git",
            "http://host/x",
            "git+ssh://host/x",
            "ssh+git://host/x",
            "ssh://-oProxyCommand=touch%20x/y",
            "-oProxyCommand=touch x:y",
            "ssh://host:-22/x",
            "ssh://host:0/x",
            "ssh://host:99999/x",
            "ssh://-l@host/x",
            "-u@host:x",
            "host:-x",
            "host:--upload-pack=touch",
            "host:x'; touch y; '",
            "host:x!y",
            "host:x\\y",
            "host:x%20y",
            "host:x\ny",
            "host:",
            "ssh://host",
            "ssh://[::1]/x",
            "ssh://ho st/x",
            "a/b:c",
            "C:\\notes",
            #[cfg(windows)]
            "C:/notes",
            "ssh://host/x\u{0}y",
            "ho;st:x",
            "$(touch x):y",
            "`touch x`:y",
        ] {
            assert!(address(url).is_err(), "{url:?} was taken");
        }
    }

    #[test]
    fn the_command_line_is_panda_s() {
        let ssh = Ssh {
            program: "/usr/bin/ssh".into(),
            env: vec![],
        };
        let a = address("ssh://git@github.com:22/ickc/x.git").unwrap();
        let args = ssh.args(&a, "git-upload-pack", Duration::from_secs(20));
        let dashes = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(
            &args[dashes..],
            ["--", "github.com", "git-upload-pack '/ickc/x.git'"]
        );
        assert!(args.windows(2).any(|w| w == ["-o", "BatchMode=yes"]));
        assert!(args.windows(2).any(|w| w == ["-l", "git"]));
        assert!(args.windows(2).any(|w| w == ["-p", "22"]));
    }

    #[test]
    fn ssh_is_found_on_absolute_folders_only() {
        let d = tempfile::tempdir().unwrap();
        let fake = d.path().join(if cfg!(windows) { "ssh.exe" } else { "ssh" });
        std::fs::write(&fake, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = std::env::join_paths([d.path(), Path::new("/usr/bin")]).unwrap();
        assert_eq!(find_program(Some(&path)), Some(fake.clone()));
        // a relative folder, or an empty part, is never looked in
        let rel = OsString::from(format!(".:{}:", "relative/bin"));
        assert!(find_program(Some(&rel)).is_none_or(|p| p.is_absolute()));
        #[cfg(windows)]
        assert!(find_program(None).unwrap().starts_with(r"C:\Windows"));
        // a file that is not executable is not taken
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert_ne!(find_program(Some(&path)), Some(fake));
        }
    }

    #[test]
    fn words_from_a_server_are_cleaned() {
        assert_eq!(
            clean("\u{1b}[31mWelcome\u{1b}[0m\r\n\tto  \u{7}x\u{202e}y", 100),
            "Welcome to xy"
        );
        let long = "a".repeat(1000);
        assert_eq!(clean(&long, 10).chars().count(), 11);
        assert_eq!(
            clean("Permission denied (publickey).\n", 100),
            "Permission denied (publickey)."
        );
    }
}
