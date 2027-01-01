//! The Site view (DESIGN.md, "The Site view"): a note or a notebook of a
//! para site shown as para builds its page, beside the preview, in a sealed
//! frame. Built
//! only with the `site` feature. para and libpandoc run in a worker, a
//! program of its own (`panda-site`, beside `panda`; [`wire`]): this
//! process never links them.
//!
//! - **Finding the site** ([`site_of`]): the nearest folder at or above the
//!   note, within the library, that holds `parasite.toml`; looked for when
//!   the note is opened and when its Site view starts, nothing watched.
//! - **Opening it** ([`Sites`]): one worker for the library, started
//!   lazily at the first Site view, with the library's trust as para's;
//!   it opens each site at its first view, again when the editor saves
//!   the site's `parasite.toml` or another file of the site that is not a
//!   note. The worker is killed when the library's trust changes, when a
//!   render passes the time limit, and [`SITE_IDLE`] after the last view
//!   of the library's sites ended (a site is let go then too). Its temporary
//!   folder is its own and goes with it ([`Process`]). Its cache is in
//!   Panda's data folder; so is its output, never the site's own.
//! - **The whole site** (`Slot::build`, `site/whole.rs`): built behind the
//!   note's page once that is made, and again [`SITE_BUILD_PAUSE`] after a
//!   save in the site, writing what changed; what only a build makes
//!   (listings, tags, sidebars, search) is served from it.
//! - **Rendering** ([`View`]): the open note's text now, on a blocking
//!   thread, when the view starts and after each pause in typing
//!   ([`SITE_PAUSE`]); one render at a time per site, the newest text of
//!   each view waiting and the older dropped, a result already overtaken
//!   dropped, a render past [`SITE_TIME`] stopped (its worker killed) and
//!   said in words; the first page of a worker may take [`SITE_OPEN_TIME`].
//!   **A notebook's** is the page the last build of the whole site made of
//!   its file ([`Slot::built_page`]): asked for when a build ends, never
//!   for typing.
//! - **Preparing** ([`Opener::prepare`]): before a restricted library's
//!   first worker, libpandoc.wasm compiled for this user if it is not
//!   (`panda-site --prepare`, a process of its own, once per server), said
//!   `preparing`, not counted in the limits.
//!   Nothing of it holds a document's lock while it works.
//! - **The frame** ([`serve`]): the page and what it asks for, under
//!   `/site/CAP/`, where `CAP` is a capability of 128 random bits that
//!   grants that view's page and its site's resources only, for the view's
//!   life and the library's trust at its making; answered outside the
//!   secret path as well, so that the frame's address never holds the
//!   secret. The frame has no origin of the editor's (`sandbox
//!   allow-scripts`), and its policy is the library's ([`policy`]).

use std::borrow::Cow;
use std::collections::HashMap;
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, Weak, mpsc};
use std::time::Duration;

use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use panda_core::Kind;
use panda_core::processes::{self, Started};
use panda_core::protocol::{ErrorCode, Message};
use sha2::{Digest, Sha256};

use crate::AppState;
use crate::docs::{ConnId, Doc, Outbox, RENDERED_MAX, Refusal, Shared};

#[cfg(feature = "site")]
pub mod env;
#[cfg(feature = "site-store")]
pub mod fetch;
#[cfg(feature = "site-store")]
pub mod store;
#[cfg(feature = "site-store")]
pub mod whole;
pub mod wire;

/// How long typing must pause before the Site view's page is made again:
/// 500 ms after the last change (from
/// `Site::preview` timed on nine sites under load: site medians
/// 21 to 158 ms trusted, 104 to 353 ms untrusted, the worst page 2.2 s;
/// DESIGN, "The Site view", the table). One render at a time per site,
/// the newest text winning, makes a slow page throttle itself.
pub const SITE_PAUSE: Duration = Duration::from_millis(500);

/// How long one page may take: 10 s, five times the worst page seen under
/// load (the same measurement). Past it the render is stopped (its worker
/// killed, started again at the next) and the person told.
pub const SITE_TIME: Duration = Duration::from_secs(10);

/// How long a worker's first page may take (it is told slow at
/// [`SITE_TIME`] all the same): its site opened, and libpandoc.wasm mapped
/// (a restricted library's; compiled ahead, [`SITE_PREPARE_TIME`], never by
/// the worker in this time: DESIGN, "The Site view", "Preparing").
pub const SITE_OPEN_TIME: Duration = Duration::from_secs(120);

/// How long preparing a restricted library's Site view may take
/// (`panda-site --prepare`: libpandoc.wasm compiled, once for this user)
/// before it is stopped: measured 12 to 14 s on 8 threads of a desktop, 55 s
/// on one; on GitHub's machines 41 s (Windows) to 98 s (Linux), and 270 s on
/// a busy Mac (DESIGN, "The Site view", "Preparing"); about twice the
/// slowest, since one stopped keeps nothing. Not counted in the page's
/// limits, which start once it is done. Stopped or failed, it is not tried
/// again by this server, and the view says why.
pub const SITE_PREPARE_TIME: Duration = Duration::from_secs(600);

/// How long the worker stays once the last view of the library's sites
/// ended (and a site once its last view ended): 60 s: a note closed and opened again, or another note,
/// finds it open; one left alone gives its memory back.
pub const SITE_IDLE: Duration = Duration::from_secs(60);

/// How long after a save in a site the whole of it is built again: 2 s, so
/// that typing with autosave does not build at each pause. A build that
/// writes one page takes 20 to 400 ms on the largest sites measured.
pub const SITE_BUILD_PAUSE: Duration = Duration::from_secs(2);

/// How long building a whole site may take before it is stopped (its
/// worker killed) and the person told: 10 minutes. A first build of a site
/// of 100 pages takes 1 to 4 s, restricted or not; this is for a filter
/// that never ends, not for a large site.
pub const SITE_BUILD_TIME: Duration = Duration::from_secs(600);

/// The most a page sent to a page may be, as for the preview.
pub const SITE_MAX: usize = RENDERED_MAX;

/// What the person is told of a build past the limit.
fn build_too_slow(limit: Duration) -> String {
    format!(
        "building the site took longer than {} s and was stopped (a filter of it may be stuck); \
         save its parasite.toml to try again",
        limit.as_secs()
    )
}

/// What the person is told of a page of `len` bytes, past [`SITE_MAX`].
fn too_large(len: u64) -> String {
    format!(
        "The site’s page is too large to show ({} MB, up to {} MB).",
        len >> 20,
        SITE_MAX >> 20
    )
}

/// What a build said of the page of `source` at `url` (para's words: a line
/// a page, named by its source or by its file in the output, and pandoc's
/// own lines under it, which start with a space or a `/` as no page's does).
fn failure_of(failed: &str, source: &Path, url: &str) -> Option<String> {
    let source = source.to_str()?.replace('\\', "/");
    let file = match url.is_empty() || url.ends_with('/') {
        true => format!("{url}index.html"),
        false => url.to_string(),
    };
    let mut lines = failed.lines();
    let first = lines.by_ref().find_map(|l| {
        [source.as_str(), &file]
            .iter()
            .find_map(|name| l.strip_prefix(name)?.strip_prefix(": "))
    })?;
    let more = lines
        .take_while(|l| l.starts_with([' ', '/']))
        .map(str::trim)
        .filter(|l| *l != "|");
    let all: Vec<&str> = std::iter::once(first).chain(more.take(2)).collect();
    Some(all.join(" "))
}

/// What the person is told of a render past the limit: stopped, or (a
/// worker's first page) still awaited.
fn too_slow(stopped: bool, limit: Duration) -> String {
    match stopped {
        true => format!(
            "The site’s page took longer than {} s to make and was stopped: the last page made is \
             shown. (A filter of the site may be slow, or stuck.)",
            limit.as_secs()
        ),
        false => format!(
            "The site’s page is taking longer than {} s to make: the last page made is shown until \
             it ends. (The first page in a restricted library may take a minute.)",
            limit.as_secs()
        ),
    }
}

pub use panda_core::site::{CONFIG, site_of};

/// What a page of the site asks for by its address (parasite's `Resource`).
pub enum Resource {
    /// A file of para's own (a built-in theme's asset).
    Bytes(Cow<'static, [u8]>),
    /// A file of the site (a static file, a picture), already confined by
    /// para's rules for the site's trust.
    File(PathBuf),
    /// Another page of the site: its source (absolute, or from the site's
    /// folder), so that a link to it opens that note.
    Page(PathBuf),
}

/// What a build of the whole site did.
#[derive(Clone, Debug, Default)]
pub struct Built {
    /// Whether an output was written.
    pub changed: bool,
    /// What could not be built, in para's words; the rest was.
    pub failed: Option<String>,
}

/// What the Site view may ask of an opened site. A build writes into
/// Panda's own folder for the site, never its output (DESIGN, "The whole
/// site").
pub trait Pages: Send + Sync {
    /// The page of `source` (from the site's folder) made from `text`.
    fn preview(&self, source: &Path, text: &str) -> Result<Vec<u8>, String>;
    /// What `url` (from the output's root) is, with no build having run.
    fn resource(&self, url: &str) -> Option<Resource>;
    /// The address of `source`'s page, from the output's root.
    fn page_url(&self, source: &Path) -> Option<String>;
    /// What opening the site left out, and why.
    fn warnings(&self) -> Vec<String>;
    /// Why this build shows no page of the site at all, in a sentence for
    /// the person (`site-store`: a filter of it is a program).
    fn refusal(&self) -> Option<String> {
        None
    }
    /// Builds what is out of date of the whole site; the answers to the
    /// others are the new build's once it ends, and none waits for it.
    fn build(&self) -> Result<Built, String> {
        Ok(Built::default())
    }
    /// The file the last build made at `url`; none before the first.
    fn output(&self, _url: &str) -> Option<PathBuf> {
        None
    }
    /// Ends it at once (its worker killed, and with it the library's other
    /// sites): what runs fails.
    fn stop(&self) {}
    /// Lets it go (its worker stays for the others).
    fn close(&self) {}
    /// Whether it can still answer (its worker runs).
    fn alive(&self) -> bool {
        true
    }
    /// Its worker's process number, while it runs (the tests').
    fn pid(&self) -> Option<u32> {
        None
    }
}

/// How a site is opened: parasite's in the build, a made-up one in tests.
pub trait Opener: Send + Sync {
    /// Readies what opening a site with `trusted` needs, before the first
    /// (a restricted library's libpandoc.wasm compiled, once; `limit` at
    /// most), calling `preparing` if that takes a while (it is being done,
    /// here or by another caller this one waits for), with a length in bytes
    /// if it is a download. Done, or failed, it is not done again; failed,
    /// `open` is asked all the same, and says why if the site cannot be
    /// opened then, unless [`Opener::failed`] does.
    fn prepare(
        &self,
        _trusted: bool,
        _limit: Duration,
        _preparing: &dyn Fn(Option<u64>),
    ) -> Result<(), String> {
        Ok(())
    }
    /// Why no site can be opened until the person tries again
    /// ([`Opener::retry`]), in sentences for them (`site-store`: pandoc
    /// could not be fetched).
    fn failed(&self) -> Option<String> {
        None
    }
    /// The person asks for the Site view, or presses Retry: what
    /// [`Opener::failed`] says may be tried once more.
    fn retry(&self) {}
    /// The site in `root`, as `trusted` says, its cache in `cache`.
    fn open(&self, root: &Path, trusted: bool, cache: &Path) -> Result<Arc<dyn Pages>, String>;
    /// Ends what it runs (a worker still opening a site included).
    fn stop(&self) {}
    /// The server ends: [`Opener::stop`], waited for, and nothing is started
    /// after it.
    fn end(&self) {
        self.stop();
    }
}

/// The worker's program: `panda-site` beside this one (the macOS
/// application's `Contents/MacOS`, the dev server's build folder), or in
/// `/usr/lib/Panda` of a `/usr/bin/panda-app` (Linux's application).
fn worker_beside() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let name = format!("panda-site{}", std::env::consts::EXE_SUFFIX);
    [dir.join(&name), dir.join("../lib/Panda").join(&name)]
        .into_iter()
        .find(|w| w.is_file())
}

/// Where a trusted worker's `PATH` comes from, when the program around the
/// server says (the macOS application's GitHub build: the person's login
/// shell's, as VS Code and Zed find it; DESIGN, "The macOS application",
/// "Two builds"). Asked once, at the first trusted worker; its answer
/// kept for the process's life.
static TRUSTED_PATH_FROM: std::sync::OnceLock<fn() -> Option<std::ffi::OsString>> =
    std::sync::OnceLock::new();
static TRUSTED_PATH: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();

/// Says where a trusted worker's `PATH` comes from (`find`, asked at most
/// once, at the first trusted worker; `None` from it: this process's own
/// `PATH`). A second call changes nothing. A restricted worker always has
/// this process's own: it runs no program of the library.
pub fn set_trusted_path(find: fn() -> Option<std::ffi::OsString>) {
    let _ = TRUSTED_PATH_FROM.set(find);
}

fn trusted_path() -> Option<&'static std::ffi::OsString> {
    let find = TRUSTED_PATH_FROM.get()?;
    TRUSTED_PATH.get_or_init(find).as_ref()
}

/// libpandoc.wasm beside the worker, or in the bundle's `Resources`: given
/// to it as `LIBPANDOC_WASM` (libpandoc-rs otherwise looks only where the
/// build found it).
fn wasm_beside(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    [
        dir.join("libpandoc.wasm"),
        dir.join("../Resources/libpandoc.wasm"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

/// libpandoc.wasm compiled when the application was built, in the bundle's
/// `Resources/libpandoc-compiled` (DESIGN, "The Site view", "The macOS
/// application's worker and libpandoc"): given to the worker as
/// `LIBPANDOC_COMPILED_DIR`, which libpandoc maps read-only before its
/// cache; missing or refused, it compiles into the cache as without it.
fn compiled_beside(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?.join("../Resources/libpandoc-compiled");
    dir.is_dir().then_some(dir)
}

/// Sites opened by a worker, the program `exe`: one at a time, for the
/// library's trust (one with the other trust is ended), started at the
/// first site opened and again after it ended. One per library, not per
/// site: libpandoc loads its wasm module once per process, and a
/// restricted worker's 470 MB of its own are had once (DESIGN, "The Site
/// view"). Before the first restricted one, the module is
/// prepared (compiled for this user, once) by the same program
/// (`--prepare`, [`Opener::prepare`]).
struct WorkerOpener {
    exe: PathBuf,
    library: PathBuf,
    cache: PathBuf,
    worker: Mutex<Option<Arc<Worker>>>,
    /// The server ends: no worker is started any more (set and read with
    /// `worker` held).
    over: AtomicBool,
    /// Each worker's [`Process`] holds a sender until its folder is removed:
    /// the server's end waits until none is left.
    live: Mutex<(Option<mpsc::Sender<Infallible>>, mpsc::Receiver<Infallible>)>,
    /// A restricted worker's libpandoc.wasm prepared by this server, or why
    /// it could not be: held while it is being done, so that a second caller
    /// waits.
    prepared: Mutex<Option<Result<(), String>>>,
    /// It is being prepared, and said so.
    preparing: AtomicBool,
}

impl WorkerOpener {
    fn new(exe: PathBuf, library: &Path, cache: Option<&Path>) -> WorkerOpener {
        let (live, ended) = mpsc::channel();
        WorkerOpener {
            exe,
            library: library.to_path_buf(),
            cache: cache.map(Path::to_path_buf).unwrap_or_default(),
            worker: Mutex::new(None),
            over: AtomicBool::new(false),
            live: Mutex::new((Some(live), ended)),
            prepared: Mutex::new(None),
            preparing: AtomicBool::new(false),
        }
    }

    /// The worker's program, run as a worker or to prepare: the same
    /// libpandoc.wasm (the one beside it) and environment either way.
    fn command(&self) -> std::process::Command {
        let mut cmd = std::process::Command::new(&self.exe);
        if std::env::var_os("LIBPANDOC_WASM").is_none()
            && let Some(wasm) = wasm_beside(&self.exe)
        {
            cmd.env("LIBPANDOC_WASM", wasm);
        }
        if std::env::var_os("LIBPANDOC_COMPILED_DIR").is_none()
            && let Some(dir) = compiled_beside(&self.exe)
        {
            cmd.env("LIBPANDOC_COMPILED_DIR", dir);
        }
        cmd
    }

    /// `panda-site --prepare`, `limit` at most (killed then); `preparing`
    /// called when it says it compiles.
    fn run_prepare(&self, limit: Duration, preparing: &dyn Fn(Option<u64>)) -> Result<(), String> {
        use std::io::BufRead;
        let mut cmd = self.command();
        cmd.arg("--prepare")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut started =
            processes::start(&mut cmd).map_err(|e| format!("{}: {e}", self.exe.display()))?;
        if let Some(err) = started.child.stderr.take() {
            std::thread::spawn(move || relay(err));
        }
        let (said, says) = mpsc::channel();
        if let Some(out) = started.child.stdout.take() {
            std::thread::spawn(move || {
                for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                    if said.send(line).is_err() {
                        return;
                    }
                }
            });
        }
        let until = std::time::Instant::now() + limit;
        loop {
            let left = until.saturating_duration_since(std::time::Instant::now());
            match says.recv_timeout(left.min(Duration::from_millis(100))) {
                Ok(line) if line == "preparing" && !self.preparing.swap(true, Ordering::SeqCst) => {
                    preparing(None);
                }
                Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                // (its output closed: it is ending)
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            if let Ok(Some(status)) = started.child.try_wait() {
                return match status.success() {
                    true => Ok(()),
                    false => Err(format!("panda-site --prepare failed ({status})")),
                };
            }
            if left.is_zero() {
                started.kill();
                let _ = started.child.wait();
                return Err(format!(
                    "preparing took longer than {} s and was stopped",
                    limit.as_secs()
                ));
            }
        }
    }

    /// The worker for `trusted`, started if none runs (one with the other
    /// trust ended first).
    fn worker(&self, trusted: bool) -> Result<Arc<Worker>, String> {
        let mut w = lock(&self.worker);
        let ending = || "Panda is ending.".to_string();
        if self.over.load(Ordering::SeqCst) {
            return Err(ending());
        }
        let live = lock(&self.live).0.clone().ok_or_else(ending)?;
        if let Some(old) = w.as_ref() {
            if old.trusted == trusted && !old.ended.load(Ordering::SeqCst) {
                return Ok(old.clone());
            }
            old.stop();
        }
        let mut cmd = self.command();
        cmd.arg(&self.library)
            .arg(&self.cache)
            .arg(if trusted { "trusted" } else { "restricted" })
            .current_dir(&self.cache)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if trusted && let Some(path) = trusted_path() {
            cmd.env("PATH", path);
        }
        let temp =
            worker_temp().map_err(|e| format!("no temporary folder for the site’s worker: {e}"))?;
        for name in TEMP_NAMES {
            cmd.env(name, temp.path());
        }
        // (its filters end with it)
        let mut started =
            processes::start(&mut cmd).map_err(|e| format!("{}: {e}", self.exe.display()))?;
        if let Some(err) = started.child.stderr.take() {
            std::thread::spawn(move || relay(err));
        }
        let process = Process {
            started,
            temp,
            _live: live,
        };
        let new = Worker::new(process, trusted);
        *w = Some(new.clone());
        Ok(new)
    }
}

/// What names a program's temporary folder: `TMPDIR` on Unix, the others on
/// Windows; but Git's tools and Python read `TMPDIR` first there too, and
/// one left as the server's would lead a filter out of the worker's folder.
const TEMP_NAMES: [&str; 3] = ["TMPDIR", "TMP", "TEMP"];

/// A worker's own temporary folder, the person's alone, in the system's:
/// pandoc writes the note's text there and removes it at the end of a call,
/// which one killed never reaches; what a site's filters leave is there too.
fn worker_temp() -> std::io::Result<tempfile::TempDir> {
    let mut b = tempfile::Builder::new();
    b.prefix("panda-site-");
    #[cfg(unix)]
    b.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
    b.tempdir()
}

/// How long removing a worker's temporary folder is tried: what was killed
/// may be in its last write, or (Windows) hold a file open, a moment longer.
const TEMP_REMOVE_TIME: Duration = Duration::from_secs(5);

/// How long the server's end waits for its workers' ends: more than any
/// should take ([`TEMP_REMOVE_TIME`]), so that a stuck one cannot keep
/// Panda from quitting.
const END_TIME: Duration = Duration::from_secs(10);

/// A worker's process, and the temporary folder that goes with it.
struct Process {
    started: Started,
    temp: tempfile::TempDir,
    /// (last: dropped once the folder is gone; [`WorkerOpener::live`])
    _live: mpsc::Sender<Infallible>,
}

impl Process {
    /// Waits for it, [killed](Started::kill), and removes its folder.
    fn finish(mut self) {
        let _ = self.started.child.wait();
        let temp = self.temp.path();
        let until = std::time::Instant::now() + TEMP_REMOVE_TIME;
        while let Err(e) = std::fs::remove_dir_all(temp)
            && temp.exists()
        {
            if std::time::Instant::now() >= until {
                eprintln!(
                    "panda: {}, a Site view worker's temporary folder, could not be removed ({e})",
                    temp.display()
                );
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The most of a worker's standard error passed on to the server's: a
/// site's filters write there, and may write without end. The rest is
/// read and dropped (so that the worker never waits on it).
const WORKER_STDERR_MAX: usize = 1 << 20;

/// Passes `err` (a worker's standard error) on to this process's, up to
/// [`WORKER_STDERR_MAX`].
fn relay(mut err: impl std::io::Read) {
    use std::io::Write;
    let mut buf = [0u8; 8192];
    let mut passed = 0;
    loop {
        let n = match err.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        if passed < WORKER_STDERR_MAX {
            let take = n.min(WORKER_STDERR_MAX - passed);
            let mut e = std::io::stderr().lock();
            let _ = e.write_all(&buf[..take]);
            passed += take;
            if passed == WORKER_STDERR_MAX {
                let _ = writeln!(e, "\n[panda-site: more not shown]");
            }
        }
    }
}

impl Opener for WorkerOpener {
    fn prepare(
        &self,
        trusted: bool,
        limit: Duration,
        preparing: &dyn Fn(Option<u64>),
    ) -> Result<(), String> {
        if trusted {
            return Ok(());
        }
        // (another caller preparing: this one waits for it, and says so)
        if self.preparing.load(Ordering::SeqCst) {
            preparing(None);
        }
        let mut done = lock(&self.prepared);
        if done.is_some() {
            return Ok(());
        }
        let r = self.run_prepare(limit, preparing);
        *done = Some(r.clone());
        self.preparing.store(false, Ordering::SeqCst);
        r
    }

    fn stop(&self) {
        if let Some(w) = lock(&self.worker).take() {
            w.stop();
        }
    }

    fn end(&self) {
        let last = {
            let mut w = lock(&self.worker);
            self.over.store(true, Ordering::SeqCst);
            w.take()
        };
        if let Some(w) = last {
            w.stop();
        }
        // that one's end, and those of the ones stopped before it (nothing
        // is ever sent: it returns when every sender is dropped)
        let mut live = lock(&self.live);
        live.0 = None;
        let _ = live.1.recv_timeout(END_TIME);
    }

    fn open(&self, root: &Path, trusted: bool, cache: &Path) -> Result<Arc<dyn Pages>, String> {
        let rel = root
            .strip_prefix(&self.library)
            .ok()
            .and_then(Path::to_str)
            .ok_or("The site is not in the library.")?;
        let name = cache
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("No cache for the site.")?;
        // (a worker would start the same compilation over, in the page's
        // time, at every page)
        if !trusted && let Some(Err(why)) = &*lock(&self.prepared) {
            return Err(format!(
                "pandoc could not be compiled for this computer ({why}). \
                 It is tried again when Panda is started next."
            ));
        }
        let worker = self.worker(trusted)?;
        let head = serde_json::json!({"op": "open", "root": rel, "cache": name});
        let answer = worker.call(head, b"", None)?;
        let site = answer
            .head
            .get("site")
            .and_then(serde_json::Value::as_u64)
            .ok_or("The site’s worker answered nothing.")?;
        let warnings: Vec<String> = answer
            .head
            .get("warnings")
            .and_then(|w| w.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Arc::new(WorkerPages {
            worker,
            site,
            warnings,
        }))
    }
}

/// A running worker: its input, and the answers awaited by number.
struct Worker {
    trusted: bool,
    process: Arc<Mutex<Option<Process>>>,
    input: Mutex<Option<std::process::ChildStdin>>,
    pending: Arc<Mutex<HashMap<u64, mpsc::Sender<wire::Frame>>>>,
    ended: Arc<AtomicBool>,
    next: AtomicU64,
}

impl Worker {
    fn new(mut process: Process, trusted: bool) -> Arc<Worker> {
        let pending: Arc<Mutex<HashMap<u64, mpsc::Sender<wire::Frame>>>> = Arc::default();
        let ended = Arc::new(AtomicBool::new(false));
        let input = process.started.child.stdin.take();
        let out = process.started.child.stdout.take();
        let process = Arc::new(Mutex::new(Some(process)));
        if let Some(out) = out {
            let (pending, ended, process) = (pending.clone(), ended.clone(), process.clone());
            std::thread::spawn(move || {
                let mut out = std::io::BufReader::new(out);
                while let Ok(Some(f)) = wire::read(&mut out) {
                    let id = f.head.get("id").and_then(serde_json::Value::as_u64);
                    if let Some(tx) = id.and_then(|i| lock(&pending).remove(&i)) {
                        let _ = tx.send(f);
                    }
                }
                ended.store(true, Ordering::SeqCst);
                lock(&pending).clear();
                // ended by itself (or sent what is no frame): waited for
                // here, so that no dead worker is left in the process table
                let last = lock(&process).take();
                if let Some(mut p) = last {
                    p.started.kill();
                    p.finish();
                }
            });
        } else {
            ended.store(true, Ordering::SeqCst);
        }
        Arc::new(Worker {
            trusted,
            process,
            input: Mutex::new(input),
            pending,
            ended,
            next: AtomicU64::new(1),
        })
    }

    /// Asks, and waits for the answer (`wait` at most).
    fn call(
        &self,
        mut head: serde_json::Value,
        body: &[u8],
        wait: Option<Duration>,
    ) -> Result<wire::Frame, String> {
        const ENDED: &str = "The site’s worker ended.";
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        head["id"] = id.into();
        let (tx, rx) = mpsc::channel();
        lock(&self.pending).insert(id, tx);
        if self.ended.load(Ordering::SeqCst) {
            lock(&self.pending).remove(&id);
            return Err(ENDED.into());
        }
        {
            let mut input = lock(&self.input);
            let Some(w) = input.as_mut() else {
                return Err(ENDED.into());
            };
            if wire::write(w, &head, body).is_err() {
                return Err(ENDED.into());
            }
        }
        let f = match wait {
            Some(d) => rx.recv_timeout(d).map_err(|_| ENDED.to_string())?,
            None => rx.recv().map_err(|_| ENDED.to_string())?,
        };
        if let Some(e) = f.head.get("error") {
            return Err(e.as_str().unwrap_or("para failed").to_string());
        }
        Ok(f)
    }

    /// Kills it and what it started (a trusted site's filters). The rest
    /// (waited for, its temporary folder removed) is done on a thread of
    /// its own, which the server's end waits for ([`WorkerOpener::live`]).
    fn stop(&self) {
        self.ended.store(true, Ordering::SeqCst);
        lock(&self.input).take();
        if let Some(mut p) = lock(&self.process).take() {
            // (before it is waited for: its number is still its own)
            p.started.kill();
            std::thread::spawn(move || p.finish());
        }
        lock(&self.pending).clear();
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

/// An opened site, in its worker, and only what the Site view may do with
/// it.
struct WorkerPages {
    worker: Arc<Worker>,
    /// Its number in the worker.
    site: u64,
    warnings: Vec<String>,
}

impl Pages for WorkerPages {
    fn preview(&self, source: &Path, text: &str) -> Result<Vec<u8>, String> {
        let source = source.to_str().ok_or("The note’s name is not UTF-8.")?;
        let head = serde_json::json!({"op": "preview", "site": self.site, "source": source});
        Ok(self.worker.call(head, text.as_bytes(), None)?.body)
    }

    fn resource(&self, url: &str) -> Option<Resource> {
        let head = serde_json::json!({"op": "resource", "site": self.site, "url": url});
        let f = self.worker.call(head, b"", Some(SITE_TIME)).ok()?;
        let path = || f.head.get("path")?.as_str().map(PathBuf::from);
        match f.head.get("kind")?.as_str()? {
            "bytes" => Some(Resource::Bytes(Cow::Owned(f.body.clone()))),
            "file" => Some(Resource::File(path()?)),
            "page" => Some(Resource::Page(path()?)),
            _ => None,
        }
    }

    fn page_url(&self, source: &Path) -> Option<String> {
        let head =
            serde_json::json!({"op": "page_url", "site": self.site, "source": source.to_str()?});
        let f = self.worker.call(head, b"", Some(SITE_TIME)).ok()?;
        f.head.get("url")?.as_str().map(String::from)
    }

    fn warnings(&self) -> Vec<String> {
        self.warnings.clone()
    }

    fn build(&self) -> Result<Built, String> {
        let head = serde_json::json!({"op": "build", "site": self.site});
        let f = self.worker.call(head, b"", None)?;
        let failed = f.head.get("failed").and_then(serde_json::Value::as_str);
        Ok(Built {
            changed: f.head.get("changed").and_then(serde_json::Value::as_bool) == Some(true),
            failed: failed.map(String::from),
        })
    }

    fn output(&self, url: &str) -> Option<PathBuf> {
        let head = serde_json::json!({"op": "output", "site": self.site, "url": url});
        let f = self.worker.call(head, b"", Some(SITE_TIME)).ok()?;
        f.head.get("path")?.as_str().map(PathBuf::from)
    }

    fn stop(&self) {
        self.worker.stop();
    }

    fn close(&self) {
        let head = serde_json::json!({"op": "close", "site": self.site});
        let _ = self.worker.call(head, b"", Some(SITE_TIME));
    }

    fn alive(&self) -> bool {
        !self.worker.ended.load(Ordering::SeqCst)
    }

    fn pid(&self) -> Option<u32> {
        let ended = self.worker.ended.load(Ordering::SeqCst);
        let process = lock(&self.worker.process);
        let process = process.as_ref().filter(|_| !ended)?;
        Some(process.started.child.id())
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The library's sites and the Site views of its pages.
pub struct Sites {
    shared: Arc<Shared>,
    /// Where each site's cache goes (`sites/` in the library's folder of
    /// the data folder); `None` without a data folder: no Site view.
    cache: Option<PathBuf>,
    /// How sites are opened: a worker beside this program; `None` when
    /// there is none (the Site view then refused, `hello` silent).
    opener: RwLock<Option<Arc<dyn Opener>>>,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    /// The live capabilities, each its view's.
    caps: Mutex<HashMap<String, Arc<View>>>,
    /// The runtime, for the work handed on from a blocking thread.
    runtime: Mutex<Option<tokio::runtime::Handle>>,
    /// [`SITE_TIME`], [`SITE_OPEN_TIME`] and [`SITE_IDLE`], but in the
    /// tests.
    limits: Mutex<(Duration, Duration, Duration)>,
    /// [`SITE_PREPARE_TIME`], but in the tests.
    prepare_limit: Mutex<Duration>,
    /// [`SITE_BUILD_PAUSE`] and [`SITE_BUILD_TIME`], but in the tests.
    build_limits: Mutex<(Duration, Duration)>,
    /// The opener of a build without pandoc (`site-store`): its engine
    /// page's routes reach it here.
    #[cfg(feature = "site-store")]
    pub store: Option<Arc<store::StoreOpener>>,
}

/// One site of the library: its opened state, and the renders waiting.
struct Slot {
    /// Its folder in the library (`""`: the root), and on disk.
    rel: String,
    root: PathBuf,
    state: Mutex<SlotState>,
    /// The opening ([`Opened::open`]) whose first build of the whole site
    /// ended, or was given up; 0: none.
    built: tokio::sync::watch::Sender<u64>,
}

#[derive(Default)]
struct SlotState {
    /// The site as opened, and the trust it was opened with.
    opened: Option<Opened>,
    /// How many times it was opened: a view is told the warnings of each.
    opens: u64,
    /// A render (with an opening) is running: the next waits for it.
    busy: bool,
    /// A page was made by the site as opened now (its worker's first may
    /// take longer).
    rendered: bool,
    /// Its render waits for the opener to prepare (not counted in the
    /// render's limits).
    preparing: bool,
    /// The views of the site that live: none for [`SITE_IDLE`], its
    /// worker ends.
    views: usize,
    /// The newest render each view waits for (one each: the newest text
    /// wins).
    waiting: Vec<Job>,
    /// The whole site is being built, and is to be again after.
    building: bool,
    build_again: bool,
    /// Its build passed the limit: none is started until its config is
    /// saved.
    build_stopped: bool,
    /// What its last build could not make, in para's words.
    failed: Option<String>,
    /// Counts the saves, for the pause after the last.
    saves: u64,
}

#[derive(Clone)]
struct Opened {
    trusted: bool,
    pages: Arc<dyn Pages>,
    open: u64,
}

/// A page to make: a view's text of a version (none for a notebook: the
/// page of its file, as built).
struct Job {
    view: Arc<View>,
    version: u64,
    text: Option<String>,
    source: PathBuf,
}

/// What a render gives.
struct Made {
    view: Arc<View>,
    version: u64,
    trusted: bool,
    url: String,
    /// None: the site's build, not ended yet, makes it, and asks again.
    page: Option<Result<String, String>>,
    warnings: Option<Vec<String>>,
    /// It failed as its worker ended.
    lost: bool,
    /// The failure is all there is to say: no page of the site is shown
    /// ([`Pages::refusal`], [`Opener::failed`]).
    alone: bool,
    /// Asking for the Site view again may mend it.
    retry: bool,
}

/// A connection's Site view of one note or notebook.
pub struct View {
    sites: Weak<Sites>,
    conn: ConnId,
    tx: Outbox,
    doc: Arc<Doc>,
    slot: Arc<Slot>,
    /// Its capability now, the trust its page was made with, and that page.
    cap: Mutex<Cap>,
    ended: AtomicBool,
    end: tokio::sync::Notify,
    /// The last version handed to a render (`u64::MAX`: none).
    asked: AtomicU64,
    /// The site's opening whose warnings this view was told.
    told: AtomicU64,
    /// The last version made again as its worker ended under it.
    retried: AtomicU64,
    /// The version of the page the connection has (`u64::MAX`: none, or
    /// something else was said since).
    has: AtomicU64,
}

struct Cap {
    token: String,
    trusted: bool,
    /// The page made last: its address and its HTML.
    page: Option<(String, Arc<String>)>,
}

/// The Site view a connection holds; dropped, it ends (its capability
/// with it).
pub struct ViewHandle(Arc<View>);

impl Drop for ViewHandle {
    fn drop(&mut self) {
        self.0.finish();
    }
}

impl ViewHandle {
    /// Whether this view follows `doc`.
    pub fn shows(&self, doc: &Arc<Doc>) -> bool {
        Arc::ptr_eq(&self.0.doc, doc)
    }

    /// The view, for work off the connection's path.
    pub fn view(&self) -> Arc<View> {
        self.0.clone()
    }
}

/// A new capability: 128 random bits.
fn token() -> Option<String> {
    panda_core::settings::random_id().ok()
}

impl Sites {
    pub fn new(shared: Arc<Shared>, cache: Option<PathBuf>) -> Arc<Sites> {
        let opener = worker_beside().map(|exe| {
            Arc::new(WorkerOpener::new(
                exe,
                shared.library.root(),
                cache.as_deref(),
            )) as Arc<dyn Opener>
        });
        // (a build without pandoc: para here, pandoc in the engine page)
        #[cfg(feature = "site-store")]
        let store = cache.as_deref().and_then(|_| store::StoreOpener::new());
        #[cfg(feature = "site-store")]
        let opener = match &store {
            Some(s) => Some(s.clone() as Arc<dyn Opener>),
            None => opener,
        };
        Arc::new(Sites {
            shared,
            cache,
            opener: RwLock::new(opener),
            slots: Mutex::new(HashMap::new()),
            caps: Mutex::new(HashMap::new()),
            runtime: Mutex::new(None),
            limits: Mutex::new((SITE_TIME, SITE_OPEN_TIME, SITE_IDLE)),
            prepare_limit: Mutex::new(SITE_PREPARE_TIME),
            build_limits: Mutex::new((SITE_BUILD_PAUSE, SITE_BUILD_TIME)),
            #[cfg(feature = "site-store")]
            store,
        })
    }

    /// What shows the engine page (`site-store`): the application's.
    #[cfg(feature = "site-store")]
    pub fn set_host(&self, host: Arc<dyn crate::host::Host>) {
        if let Some(s) = &self.store {
            s.set_host(host);
        }
    }

    /// The server ends: so does its worker, waited for. Call it off the
    /// async threads.
    pub fn end(&self) {
        if let Some(o) = self.opener() {
            o.end();
        }
    }

    /// Whether this server can show the Site view: a worker beside it.
    pub fn available(&self) -> bool {
        self.opener
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Sites opened by `opener` from now on (the tests' made-up sites).
    #[doc(hidden)]
    pub fn set_opener(&self, opener: Arc<dyn Opener>) {
        *self.opener.write().unwrap_or_else(|e| e.into_inner()) = Some(opener);
        for slot in lock(&self.slots).values() {
            slot.kill();
        }
    }

    /// Sites opened by the worker program `exe` from now on (the tests':
    /// Cargo's build of it is not beside the tests' program).
    #[doc(hidden)]
    pub fn set_worker(&self, exe: PathBuf) {
        self.set_opener(Arc::new(WorkerOpener::new(
            exe,
            self.shared.library.root(),
            self.cache.as_deref(),
        )));
    }

    /// The limits: a page's, a worker's first page's, and a worker's
    /// without a view (the tests': [`SITE_TIME`], [`SITE_OPEN_TIME`],
    /// [`SITE_IDLE`]).
    #[doc(hidden)]
    pub fn set_limits(&self, time: Duration, open_time: Duration, idle: Duration) {
        *lock(&self.limits) = (time, open_time, idle);
    }

    /// How long preparing may take (the tests': [`SITE_PREPARE_TIME`]).
    #[doc(hidden)]
    pub fn set_prepare_limit(&self, limit: Duration) {
        *lock(&self.prepare_limit) = limit;
    }

    /// How long after a save the site is built, and how long that may take
    /// (the tests': [`SITE_BUILD_PAUSE`], [`SITE_BUILD_TIME`]).
    #[doc(hidden)]
    pub fn set_build_limits(&self, pause: Duration, time: Duration) {
        *lock(&self.build_limits) = (pause, time);
    }

    /// The process numbers of the workers running (the tests').
    #[doc(hidden)]
    pub fn worker_pids(&self) -> Vec<u32> {
        let mut pids: Vec<u32> = lock(&self.slots)
            .values()
            .filter_map(|s| lock(&s.state).opened.as_ref().and_then(|o| o.pages.pid()))
            .collect();
        pids.sort_unstable();
        pids.dedup();
        pids
    }

    /// The view of capability `token`, while it lives.
    fn view(&self, token: &str) -> Option<Arc<View>> {
        lock(&self.caps).get(token).cloned()
    }

    /// How many capabilities live (the tests').
    #[doc(hidden)]
    pub fn live_capabilities(&self) -> usize {
        lock(&self.caps).len()
    }

    /// Starts the Site view of `doc` (which connection `conn` follows) and
    /// makes its first page; the site's folder. Call it off the async
    /// threads (it looks for the site's config).
    pub fn start(
        self: &Arc<Sites>,
        conn: ConnId,
        tx: &Outbox,
        doc: Arc<Doc>,
    ) -> Result<(ViewHandle, String), Refusal> {
        let refuse = |why: &str| Err((ErrorCode::Site, why.to_string()));
        if !matches!(doc.kind(), Kind::Markdown | Kind::Notebook) {
            return refuse("The Site view shows the pages of notes and notebooks only.");
        }
        let Some(rel) = site_of(&self.shared.library, &doc.file()) else {
            return refuse(
                "This note is in no para site: no folder at or above it, within the library, \
                 has a parasite.toml.",
            );
        };
        if !self.available() {
            return refuse(
                "This build of Panda has no Site view: its worker (panda-site) is not beside it.",
            );
        }
        if self.cache.is_none() {
            return refuse(
                "The Site view needs Panda’s data folder (for para’s cache), and it cannot be \
                 used.",
            );
        }
        let Some(token) = token() else {
            return Err((ErrorCode::Io, "no random numbers for the Site view".into()));
        };
        if let Ok(h) = tokio::runtime::Handle::try_current() {
            lock(&self.runtime).get_or_insert(h);
        }
        let slot = {
            let mut slots = lock(&self.slots);
            slots
                .entry(rel.clone())
                .or_insert_with(|| {
                    Arc::new(Slot {
                        root: self.shared.library.root().join(&rel),
                        rel: rel.clone(),
                        state: Mutex::default(),
                        built: tokio::sync::watch::Sender::new(0),
                    })
                })
                .clone()
        };
        lock(&slot.state).views += 1;
        // (chosen, or its Retry pressed: this and nothing else tries again)
        if let Some(o) = self.opener() {
            o.retry();
        }
        let view = Arc::new(View {
            sites: Arc::downgrade(self),
            conn,
            tx: tx.clone(),
            doc,
            slot,
            cap: Mutex::new(Cap {
                token: token.clone(),
                trusted: self.shared.trust_now().0.trusted,
                page: None,
            }),
            ended: AtomicBool::new(false),
            end: tokio::sync::Notify::new(),
            asked: AtomicU64::new(u64::MAX),
            told: AtomicU64::new(0),
            retried: AtomicU64::new(u64::MAX),
            has: AtomicU64::new(u64::MAX),
        });
        lock(&self.caps).insert(token, view.clone());
        // (open already, for another view: what another program changed
        // meanwhile; begun before the page is asked for, so that a new
        // notebook's waits for it)
        view.slot.build(self);
        if let Some(h) = lock(&self.runtime).clone() {
            h.spawn(view.clone().follow());
        }
        Ok((ViewHandle(view), rel))
    }

    /// A save of the editor's wrote `file`: a site whose config it is, or
    /// another file of whose (a theme's template, a sidebar's file, its
    /// metadata) that is not a note, is opened again, and its views' pages
    /// made again; a note's is built again. (Nothing on disk is watched: DESIGN, "The Site view".)
    pub fn saved(self: &Arc<Sites>, file: &Path) {
        let note = file
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| panda_core::library::is_markdown(&format!("x.{e}")) || e == "ipynb");
        let slots: Vec<Arc<Slot>> = lock(&self.slots).values().cloned().collect();
        for slot in slots {
            let config =
                file.file_name().is_some_and(|n| n == CONFIG) && file.parent() == Some(&slot.root);
            if !(config || file.starts_with(&slot.root)) {
                continue;
            }
            if !config && note {
                slot.build_later(self);
                continue;
            }
            slot.close();
            lock(&slot.state).build_stopped = false;
            for v in self.views_of(&slot) {
                v.ask(true);
            }
        }
    }

    /// The live views of `slot`'s site.
    fn views_of(&self, slot: &Arc<Slot>) -> Vec<Arc<View>> {
        lock(&self.caps)
            .values()
            .filter(|v| Arc::ptr_eq(&v.slot, slot))
            .cloned()
            .collect()
    }

    fn cache_of(&self, slot: &Slot) -> PathBuf {
        let id = hex(&Sha256::digest(slot.rel.as_bytes()));
        self.cache.clone().unwrap_or_default().join(&id[..16])
    }

    fn opener(&self) -> Option<Arc<dyn Opener>> {
        self.opener
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn spawn_blocking(&self, f: impl FnOnce() + Send + 'static) {
        if let Some(h) = lock(&self.runtime).clone() {
            h.spawn_blocking(f);
        }
    }

    fn spawn(&self, f: impl std::future::Future<Output = ()> + Send + 'static) {
        if let Some(h) = lock(&self.runtime).clone() {
            h.spawn(f);
        }
    }
}

/// A render's result within `limit`, the time its site's opener spends
/// preparing not counted (`limit` starts again once it is done); `Err`
/// past it.
async fn within<T>(
    limit: Duration,
    result: &mut tokio::sync::oneshot::Receiver<T>,
    slot: &Slot,
) -> Result<Result<T, tokio::sync::oneshot::error::RecvError>, ()> {
    loop {
        if let Ok(got) = tokio::time::timeout(limit, &mut *result).await {
            return Ok(got);
        }
        if !slot.preparing() {
            return Err(());
        }
        while slot.preparing() {
            if let Ok(got) = tokio::time::timeout(Duration::from_millis(100), &mut *result).await {
                return Ok(got);
            }
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Slot {
    /// Queues `job` (replacing what its view waited for) and starts a
    /// render if none runs.
    fn queue(self: &Arc<Slot>, sites: &Arc<Sites>, job: Job) {
        let mut s = lock(&self.state);
        s.waiting.retain(|j| !Arc::ptr_eq(&j.view, &job.view));
        s.waiting.push(job);
        self.next(sites, s);
    }

    /// Starts the next render, if none runs and one waits.
    fn next(self: &Arc<Slot>, sites: &Arc<Sites>, mut s: MutexGuard<'_, SlotState>) {
        if s.busy {
            return;
        }
        let job = loop {
            if s.waiting.is_empty() {
                return;
            }
            let job = s.waiting.remove(0);
            if !job.view.ended.load(Ordering::SeqCst) {
                break job;
            }
        };
        s.busy = true;
        let opened = s.opened.clone();
        // a worker's first page may take longer (said slow all the same)
        let trusted = self.shared_trust(sites);
        let fresh = !(s.rendered
            && opened
                .as_ref()
                .is_some_and(|o| o.trusted == trusted && o.pages.alive()));
        drop(s);
        let (done, result) = tokio::sync::oneshot::channel();
        let (slot, sites2, view) = (self.clone(), sites.clone(), job.view.clone());
        let version = job.version;
        let (limit, open_limit, _) = *lock(&sites.limits);
        sites.spawn_blocking(move || {
            let made = slot.render(&sites2, opened, job);
            slot.build_first(&sites2);
            // (overtaken: a newer text of the same view waits; seen before
            // the next render takes it)
            let mut s = lock(&slot.state);
            let stale = s.waiting.iter().any(|j| Arc::ptr_eq(&j.view, &made.view));
            let _ = done.send((made, stale));
            s.busy = false;
            slot.next(&sites2, s);
        });
        let (slot, sites3) = (self.clone(), sites.clone());
        sites.spawn(async move {
            let mut result = result;
            let got = match within(limit, &mut result, &slot).await {
                Ok(got) => got,
                Err(()) if fresh => {
                    view.slow(version, false, limit);
                    match within(open_limit.saturating_sub(limit), &mut result, &slot).await {
                        Ok(got) => got,
                        Err(()) => {
                            slot.drop_again(&view, version);
                            // (a worker still opening is not the slot's
                            // yet: the opener's)
                            slot.kill();
                            if let Some(o) = sites3.opener() {
                                o.stop();
                            }
                            return view.slow(version, true, open_limit);
                        }
                    }
                }
                Err(()) => {
                    // stopped: its worker killed (the render fails at
                    // once, and the next starts another)
                    slot.drop_again(&view, version);
                    slot.kill();
                    if let Some(o) = sites3.opener() {
                        o.stop();
                    }
                    return view.slow(version, true, limit);
                }
            };
            match got {
                // (its worker ended under it, for another site's page past
                // the limit: made again, once)
                Ok((made, false)) if made.lost && view.retry(version) => {
                    if let Some(sites) = view.sites.upgrade() {
                        sites.spawn_blocking(move || view.ask(true));
                    }
                }
                Ok((made, false)) => view.deliver(made),
                _ => {}
            }
        });
    }

    /// Drops the render `view` waits for if it is of `version`'s text again
    /// (a build ended meanwhile: [`View::ask_built`]). That text's was
    /// stopped: another would be too, and the next text wait for it.
    fn drop_again(&self, view: &Arc<View>, version: u64) {
        lock(&self.state)
            .waiting
            .retain(|j| !(Arc::ptr_eq(&j.view, view) && j.version == version && j.text.is_some()));
    }

    fn preparing(&self) -> bool {
        lock(&self.state).preparing
    }

    /// Builds the whole site if it was not since it was opened: behind the
    /// first page, which never waits for it.
    fn build_first(self: &Arc<Slot>, sites: &Arc<Sites>) {
        let new = {
            let s = lock(&self.state);
            let open = s.opened.as_ref().map(|o| o.open);
            open.is_some_and(|o| o != *self.built.borrow()) && !s.building
        };
        if new {
            self.build(sites);
        }
    }

    /// Builds the whole site once no save followed for
    /// [`SITE_BUILD_PAUSE`].
    fn build_later(self: &Arc<Slot>, sites: &Arc<Sites>) {
        let turn = {
            let mut s = lock(&self.state);
            s.saves += 1;
            s.saves
        };
        let pause = lock(&sites.build_limits).0;
        let (slot, sites2) = (self.clone(), sites.clone());
        sites.spawn(async move {
            tokio::time::sleep(pause).await;
            let open = {
                let s = lock(&slot.state);
                if s.saves != turn {
                    return;
                }
                s.opened.is_some()
            };
            if open {
                return slot.build(&sites2);
            }
            // (its worker was ended: a notebook's page opens it again, as a
            // note's next text does)
            for v in sites2.views_of(&slot).into_iter().filter(|v| v.as_saved()) {
                sites2.spawn_blocking(move || v.ask(true));
            }
        });
    }

    /// Builds what is out of date of the whole site, if it is open: one
    /// build at a time, another after it if asked for meanwhile. Its views
    /// are told, and their pages made again if anything was written (what
    /// they show of the other pages).
    fn build(self: &Arc<Slot>, sites: &Arc<Sites>) {
        let opened = {
            let mut s = lock(&self.state);
            if s.build_stopped {
                return;
            }
            if s.building {
                s.build_again = true;
                return;
            }
            let Some(o) = s.opened.clone() else { return };
            // (no page of it is shown: none is built)
            if o.pages.refusal().is_some() {
                return;
            }
            s.building = true;
            o
        };
        let first = *self.built.borrow() != opened.open;
        if first {
            for v in sites.views_of(self) {
                v.built(true, false, None);
            }
        }
        let (done, result) = tokio::sync::oneshot::channel();
        let pages = opened.pages.clone();
        sites.spawn_blocking(move || {
            let _ = done.send(pages.build());
        });
        let limit = lock(&sites.build_limits).1;
        let (slot, sites2) = (self.clone(), sites.clone());
        sites.spawn(async move {
            let result = tokio::time::timeout(limit, result).await;
            let sites = sites2;
            let (now, again) = {
                let mut s = lock(&slot.state);
                s.building = false;
                s.build_stopped = result.is_err();
                // (closed or ended meanwhile: this build says nothing of
                // the site as opened since)
                let now = s.opened.as_ref().is_some_and(|o| o.open == opened.open);
                if let (true, Ok(Ok(r))) = (now, &result) {
                    s.failed = match r {
                        Ok(b) => b.failed.clone(),
                        Err(e) => Some(e.clone()),
                    };
                }
                (now, std::mem::take(&mut s.build_again))
            };
            let told = match result {
                Err(_) => {
                    slot.kill();
                    if let Some(o) = sites.opener() {
                        o.stop();
                    }
                    Some(Err(build_too_slow(limit)))
                }
                Ok(Ok(r)) if now && opened.pages.alive() => Some(r),
                // (its worker ended: the next page opens the site again)
                Ok(_) => None,
            };
            if let Some(r) = told {
                let (changed, failed) = match r {
                    Ok(b) => (b.changed, b.failed),
                    Err(e) => (false, Some(e)),
                };
                {
                    // (`built_page` tells under this lock that a build is
                    // awaited, so before what is told here)
                    let _s = lock(&slot.state);
                    slot.built.send_replace(opened.open);
                }
                for v in sites.views_of(&slot) {
                    v.built(false, changed, failed.as_deref());
                    if changed || v.as_saved() {
                        sites.spawn_blocking(move || v.ask_built());
                    }
                }
            } else if !opened.pages.alive() && opened.trusted == slot.shared_trust(&sites) {
                // (no typing opens the site again for a notebook's page:
                // once here, then said)
                for v in sites.views_of(&slot).into_iter().filter(|v| v.as_saved()) {
                    sites.spawn_blocking(move || v.build_lost());
                }
            }
            if again {
                slot.build(&sites);
            } else {
                slot.build_first(&sites);
            }
        });
    }

    /// Whether what only a build makes is still to come: the site as
    /// opened was not built yet.
    fn unbuilt(&self) -> bool {
        let s = lock(&self.state);
        let open = s.opened.as_ref().map(|o| o.open);
        !s.build_stopped && open.is_some_and(|o| o != *self.built.borrow())
    }

    /// Waits for the site's first build, [`SITE_TIME`] at most.
    async fn first_build(&self) {
        let mut built = self.built.subscribe();
        let wait = async {
            while self.unbuilt() {
                if built.changed().await.is_err() {
                    return;
                }
            }
        };
        let _ = tokio::time::timeout(SITE_TIME, wait).await;
    }

    fn shared_trust(&self, sites: &Sites) -> bool {
        sites.shared.trust_now().0.trusted
    }

    /// Lets the site as opened go (its worker keeps the library's others);
    /// the next render opens it again.
    fn close(&self) {
        let opened = {
            let mut s = lock(&self.state);
            s.rendered = false;
            s.opened.take()
        };
        if let Some(o) = opened {
            o.pages.close();
        }
    }

    /// Ends the site as opened, its worker killed (the library's other
    /// sites then opened again at their next render); the next render
    /// opens it again.
    fn kill(&self) {
        let opened = {
            let mut s = lock(&self.state);
            s.rendered = false;
            s.opened.take()
        };
        if let Some(o) = opened {
            o.pages.stop();
        }
    }

    /// Ends the site as opened if it was opened with another trust.
    fn kill_unless(&self, trusted: bool) {
        let other = lock(&self.state)
            .opened
            .as_ref()
            .is_some_and(|o| o.trusted != trusted);
        if other {
            self.kill();
        }
    }

    /// A view of the site ended: with none left for [`SITE_IDLE`], the site
    /// is let go, and the worker ends if no site of the library has a
    /// view.
    fn left(self: &Arc<Slot>, sites: &Arc<Sites>) {
        let none = {
            let mut s = lock(&self.state);
            s.views = s.views.saturating_sub(1);
            s.views == 0
        };
        if !none {
            return;
        }
        let (slot, sites, idle) = (self.clone(), sites.clone(), lock(&sites.limits).2);
        sites.clone().spawn(async move {
            tokio::time::sleep(idle).await;
            let idle = {
                let s = lock(&slot.state);
                s.views == 0 && !s.busy
            };
            if !idle {
                return;
            }
            let slots: Vec<Arc<Slot>> = lock(&sites.slots).values().cloned().collect();
            let none = slots.iter().all(|s| {
                let s = lock(&s.state);
                s.views == 0 && !s.busy
            });
            if none {
                for s in slots {
                    s.kill();
                }
            } else {
                slot.close();
            }
        });
    }

    /// Makes `job`'s page (on a blocking thread), opening the site first
    /// with the library's trust now if it is not open with it.
    fn render(&self, sites: &Arc<Sites>, opened: Option<Opened>, job: Job) -> Made {
        let trusted = sites.shared.trust_now().0.trusted;
        // (a notebook's page: nothing is built until the config is saved,
        // so the site is not opened for it)
        if job.text.is_none() && lock(&self.state).build_stopped {
            let limit = lock(&sites.build_limits).1;
            return Made {
                view: job.view.clone(),
                version: job.version,
                trusted,
                url: String::new(),
                page: Some(Err(build_too_slow(limit))),
                warnings: None,
                lost: false,
                alone: false,
                retry: false,
            };
        }
        let opened = match opened.filter(|o| o.trusted == trusted && o.pages.alive()) {
            Some(o) => o,
            None => {
                // (one opened with the other trust: its worker ends first)
                self.kill_unless(trusted);
                let opener = sites.opener();
                if let Some(o) = &opener {
                    // (failed: said on the server's standard error, and by
                    // `open` if the site cannot be opened then)
                    lock(&self.state).preparing = true;
                    let limit = *lock(&sites.prepare_limit);
                    let version = job.version;
                    let r = o.prepare(trusted, limit, &|size| job.view.preparing(version, size));
                    lock(&self.state).preparing = false;
                    if let Err(e) = r {
                        eprintln!("panda: the Site view: {e}");
                    }
                    if let Some(why) = o.failed() {
                        return Made {
                            view: job.view.clone(),
                            version: job.version,
                            trusted,
                            url: String::new(),
                            page: Some(Err(why)),
                            warnings: None,
                            lost: false,
                            alone: true,
                            retry: true,
                        };
                    }
                }
                job.view.opening(job.version);
                let cache = sites.cache_of(self);
                let made = std::fs::create_dir_all(&cache)
                    .map_err(|e| format!("{}: {e}", cache.display()))
                    .and_then(|()| match opener {
                        Some(o) => o.open(&self.root, trusted, &cache),
                        None => Err("This build of Panda has no Site view.".into()),
                    });
                match made {
                    Ok(pages) => {
                        let mut s = lock(&self.state);
                        s.opens += 1;
                        s.rendered = false;
                        let o = Opened {
                            trusted,
                            pages,
                            open: s.opens,
                        };
                        s.opened = Some(o.clone());
                        o
                    }
                    Err(why) => {
                        return Made {
                            view: job.view.clone(),
                            version: job.version,
                            trusted,
                            url: String::new(),
                            page: Some(Err(why)),
                            warnings: None,
                            lost: false,
                            alone: false,
                            retry: false,
                        };
                    }
                }
            }
        };
        if let Some(why) = opened.pages.refusal() {
            return Made {
                view: job.view.clone(),
                version: job.version,
                trusted,
                url: String::new(),
                page: Some(Err(why)),
                warnings: None,
                lost: false,
                alone: true,
                retry: false,
            };
        }
        let url = opened.pages.page_url(&job.source).unwrap_or_default();
        let page = match &job.text {
            Some(text) => Some(
                (opened.pages.preview(&job.source, text))
                    .map(|b| String::from_utf8_lossy(&b).into_owned()),
            ),
            None => self.built_page(&opened, &job, &url),
        };
        let warnings = (page.is_some()
            && job.view.told.swap(opened.open, Ordering::SeqCst) != opened.open)
            .then(|| opened.pages.warnings());
        if page.is_some() {
            let mut s = lock(&self.state);
            if s.opened.as_ref().is_some_and(|o| o.open == opened.open) {
                s.rendered = true;
            }
        }
        let lost = matches!(page, Some(Err(_))) && !opened.pages.alive();
        Made {
            view: job.view.clone(),
            version: job.version,
            trusted,
            url,
            page,
            warnings,
            lost,
            alone: false,
            retry: false,
        }
    }

    /// The page the last build made of `job`'s source, at `url`, or why
    /// there is none; `None` while a build that may make it is to come (the
    /// view told so; that build's end asks again).
    fn built_page(&self, opened: &Opened, job: &Job, url: &str) -> Option<Result<String, String>> {
        // (told under the lock below, so before that build's end is; the
        // name first, since a save holds the document's lock and takes the
        // slot's)
        let path = job.view.path();
        let wait = || {
            if let Some(path) = path.clone() {
                job.view.tx.send(&Message::SiteBuilt {
                    path,
                    building: true,
                    changed: false,
                    failed: None,
                });
            }
            None
        };
        let failed = {
            let s = lock(&self.state);
            if *self.built.borrow() != opened.open {
                return wait();
            }
            s.failed.clone()
        };
        // (a source the config leaves out has no address: not the front
        // page's, which is `""` too)
        let named = opened.pages.page_url(&job.source).is_some();
        if let Some(why) = (failed.as_deref())
            .filter(|_| named)
            .and_then(|f| failure_of(f, &job.source, url))
        {
            return Some(Err(why));
        }
        let file = opened.pages.output(url).filter(|f| named && is_html(f));
        // (a new notebook's page may be in the build that runs now)
        if file.is_none() {
            let s = lock(&self.state);
            if s.building {
                return wait();
            }
        }
        Some(match (file, failed) {
            (Some(f), _) => match f.metadata() {
                Ok(m) if m.len() > SITE_MAX as u64 => Err(too_large(m.len())),
                _ => std::fs::read(&f)
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .map_err(|e| e.to_string()),
            },
            (None, None) if named => {
                Err("the site does not publish this notebook: it is a draft.".into())
            }
            // (the build ended early, or said something of other pages)
            (None, Some(why)) if named => Err(format!(
                "it is a draft, or the site’s build failed before it ({}).",
                why.lines().next().unwrap_or_default()
            )),
            (None, _) => Err(
                "the site does not publish this notebook: parasite.toml leaves it out (a \
                 collection takes notebooks when its ext names “.ipynb”)."
                    .into(),
            ),
        })
    }

    /// The site as opened now, if with `trusted`.
    fn pages(&self, trusted: bool) -> Option<Arc<dyn Pages>> {
        lock(&self.state)
            .opened
            .as_ref()
            .filter(|o| o.trusted == trusted && o.pages.alive())
            .map(|o| o.pages.clone())
    }
}

impl View {
    fn frame(token: &str) -> String {
        format!("/site/{token}/")
    }

    /// The name this view's connection follows the note by.
    fn path(&self) -> Option<String> {
        self.doc.followed_as(self.conn)
    }

    fn send(&self, version: u64, f: impl FnOnce(&mut SitePage)) {
        let (frame, url) = {
            let c = lock(&self.cap);
            (
                View::frame(&c.token),
                c.page.as_ref().map(|p| p.0.clone()).unwrap_or_default(),
            )
        };
        self.say(version, frame, url, f);
    }

    /// [`View::send`], naming `frame` and `url`.
    fn say(&self, version: u64, frame: String, url: String, f: impl FnOnce(&mut SitePage)) {
        self.has.store(u64::MAX, Ordering::SeqCst);
        let Some(path) = self.path() else { return };
        let mut m = SitePage {
            path,
            version,
            frame,
            url,
            html: None,
            failed: None,
            slow: false,
            alone: false,
            retry: false,
            opening: false,
            preparing: false,
            fetching: None,
            warnings: None,
        };
        f(&mut m);
        self.tx.send(&Message::SitePage {
            path: m.path,
            version: m.version,
            frame: m.frame,
            url: m.url,
            html: m.html,
            failed: m.failed,
            slow: m.slow,
            alone: m.alone,
            retry: m.retry,
            opening: m.opening,
            preparing: m.preparing,
            fetching: m.fetching,
            warnings: m.warnings,
        });
    }

    /// Whether its page is the built one of the file as saved: a
    /// notebook's, whose text here is not what para reads.
    fn as_saved(&self) -> bool {
        self.doc.kind() == Kind::Notebook
    }

    /// Hands the text now to a render; unless `again`, only when it is not
    /// the version asked for last. A notebook's text is not handed on: the
    /// built page is asked for (`again`), or, its text changed, the site
    /// built if the file changed with it (another program's save; the
    /// editor's own has asked already).
    fn ask(self: &Arc<View>, again: bool) {
        if self.ended.load(Ordering::SeqCst) {
            return;
        }
        let Some(sites) = self.sites.upgrade() else {
            return;
        };
        let now = match self.as_saved() {
            true => self.doc.saved_now().map(|(v, unsaved)| (v, None, unsaved)),
            false => self.doc.text_now().map(|(v, t)| (v, Some(t), false)),
        };
        let Some((version, text, unsaved)) = now else {
            return self.send(0, |m| {
                m.failed = Some("The note was closed.".into());
            });
        };
        if text.is_none() && !again {
            if !unsaved {
                self.slot.build_later(&sites);
            }
            return;
        }
        if !again && self.asked.swap(version, Ordering::SeqCst) == version {
            return;
        }
        self.asked.store(version, Ordering::SeqCst);
        let Ok(source) = self
            .doc
            .file()
            .strip_prefix(&self.slot.root)
            .map(Path::to_path_buf)
        else {
            return self.send(version, |m| {
                m.failed = Some("The note is no longer in the site it was opened in.".into());
            });
        };
        self.slot.clone().queue(
            &sites,
            Job {
                view: self.clone(),
                version,
                text,
                source,
            },
        );
    }

    /// The page again after a build, for what it shows of the others; not
    /// while the note is being typed in, since the pause's page follows.
    fn ask_built(self: &Arc<View>) {
        if self.as_saved() {
            return self.ask(true);
        }
        let now = self.doc.text_now().map(|t| t.0);
        if now == Some(self.asked.load(Ordering::SeqCst)) {
            self.ask(true);
        }
    }

    /// The site's worker ended while it built: asked again, once, then said.
    fn build_lost(self: &Arc<View>) {
        let version = self.doc.saved_now().map_or(0, |s| s.0);
        match self.retry(version) {
            true => self.ask(true),
            false => self.send(version, |m| {
                m.failed = Some("the site’s worker ended while it built the site.".into());
            }),
        }
    }

    /// Follows the note: a page now, then one after each pause in its
    /// changes, and one when the library's trust changes, at once whatever
    /// is being typed.
    async fn follow(self: Arc<View>) {
        let Some(sites) = self.sites.upgrade() else {
            return;
        };
        let mut changes = self.doc.changes();
        let mut trust = sites.shared.trust.watch();
        changes.borrow_and_update();
        trust.borrow_and_update();
        drop(sites);
        let mut again = true;
        loop {
            let me = self.clone();
            let _ = tokio::task::spawn_blocking(move || me.ask(again)).await;
            tokio::select! {
                () = self.end.notified() => return,
                r = changes.changed() => {
                    if r.is_err() {
                        return;
                    }
                    // a pause: no change for SITE_PAUSE. (A change of
                    // trust does not wait for one; the page asked for then
                    // has the text as it is, with what was typed so far.)
                    again = loop {
                        tokio::select! {
                            () = self.end.notified() => return,
                            () = tokio::time::sleep(SITE_PAUSE) => break false,
                            r = changes.changed() => if r.is_err() { return },
                            r = trust.changed() => {
                                if r.is_err() {
                                    return;
                                }
                                self.trust_changed(&mut trust).await;
                                break true;
                            }
                        }
                    };
                }
                r = trust.changed() => {
                    if r.is_err() {
                        return;
                    }
                    self.trust_changed(&mut trust).await;
                    again = true;
                }
            }
        }
    }

    /// The library's trust changed: the frame's capability ends at once (it
    /// was made under the other policy), and so does the site's worker (it
    /// was opened with the other trust). The page is then to be made again.
    async fn trust_changed(&self, trust: &mut tokio::sync::watch::Receiver<bool>) {
        let trusted = *trust.borrow_and_update();
        self.rotate();
        let slot = self.slot.clone();
        let _ = tokio::task::spawn_blocking(move || slot.kill_unless(trusted)).await;
    }

    /// Whether `version` may be made again (once).
    fn retry(&self, version: u64) -> bool {
        self.retried.swap(version, Ordering::SeqCst) != version
    }

    fn opening(&self, version: u64) {
        self.send(version, |m| m.opening = true);
    }

    fn preparing(&self, version: u64, fetching: Option<u64>) {
        self.send(version, |m| {
            m.preparing = true;
            m.fetching = fetching;
        });
    }

    /// A render's result (not overtaken), unless the view ended. One made
    /// under another trust than the library's now is dropped: [`View::follow`]
    /// hears of that change and asks again.
    fn deliver(self: &Arc<View>, made: Made) {
        if self.ended.load(Ordering::SeqCst) {
            return;
        }
        let Some(sites) = self.sites.upgrade() else {
            return;
        };
        // (the list read again: a change made elsewhere is told to `follow`)
        sites.shared.trust_now();
        // (the library's trust changed: a new capability, so that the
        // frame is loaded again under the new policy)
        self.rotate();
        if lock(&self.cap).trusted != made.trusted {
            return;
        }
        let version = made.version;
        let warnings = made.warnings;
        let Some(page) = made.page else { return };
        match page {
            Ok(html) if html.len() > SITE_MAX => self.send(version, |m| {
                m.failed = Some(too_large(html.len() as u64));
                m.warnings = warnings;
            }),
            Ok(html) => {
                let url = made.url;
                let page = Some((url.clone(), Arc::new(html.clone())));
                // (the frame and address that the message names are those
                // of the capability the page is stored in; made again after
                // a build that changed nothing of it: the connection has it)
                let (same, frame) = {
                    let mut c = lock(&self.cap);
                    let now = *sites.shared.trust.watch().borrow();
                    if c.trusted != made.trusted || now != made.trusted {
                        return;
                    }
                    let same = c.page == page;
                    c.page = page;
                    (same, View::frame(&c.token))
                };
                if same && warnings.is_none() && self.has.load(Ordering::SeqCst) == version {
                    return;
                }
                self.say(version, frame, url, |m| {
                    m.html = Some(html);
                    m.warnings = warnings;
                });
                self.has.store(version, Ordering::SeqCst);
            }
            Err(why) => self.send(version, |m| {
                m.failed = Some(why);
                m.alone = made.alone;
                m.retry = made.retry;
                m.warnings = warnings;
            }),
        }
    }

    fn slow(&self, version: u64, stopped: bool, limit: Duration) {
        if self.ended.load(Ordering::SeqCst) {
            return;
        }
        self.send(version, |m| {
            m.failed = Some(too_slow(stopped, limit));
            m.slow = true;
        });
    }

    /// Tells the page of a build of the whole site.
    fn built(&self, building: bool, changed: bool, failed: Option<&str>) {
        if self.ended.load(Ordering::SeqCst) {
            return;
        }
        let Some(path) = self.path() else { return };
        // (para's words: a line a page; the first few)
        let failed = failed.map(|f| {
            let lines: Vec<&str> = f.lines().filter(|l| !l.trim().is_empty()).collect();
            let some: Vec<String> = (lines.iter().take(3))
                .map(|l| l.chars().take(300).collect())
                .collect();
            match lines.len() - some.len() {
                0 => some.join("; "),
                n => format!("{}; and {n} more", some.join("; ")),
            }
        });
        self.tx.send(&Message::SiteBuilt {
            path,
            building,
            changed,
            failed,
        });
    }

    /// A new capability for this view, the old one ended and the last page
    /// forgotten, when the one now was made with another trust than the
    /// library's. Looked at and changed at once (a render's delivery and the
    /// change of trust itself both ask), and never to a trust the library
    /// does not have.
    fn rotate(&self) {
        let Some(sites) = self.sites.upgrade() else {
            return;
        };
        let Some(new) = token() else { return };
        let mut caps = lock(&sites.caps);
        let mut c = lock(&self.cap);
        let trusted = *sites.shared.trust.watch().borrow();
        if c.trusted == trusted {
            return;
        }
        if let Some(me) = caps.remove(&c.token) {
            caps.insert(new.clone(), me);
        }
        c.token = new;
        c.trusted = trusted;
        c.page = None;
    }

    /// Ends the view: its capability, its task, what it waited for.
    fn finish(&self) {
        if self.ended.swap(true, Ordering::SeqCst) {
            return;
        }
        lock(&self.slot.state)
            .waiting
            .retain(|j| !std::ptr::eq(Arc::as_ptr(&j.view), self));
        if let Some(sites) = self.sites.upgrade() {
            let token = lock(&self.cap).token.clone();
            lock(&sites.caps).remove(&token);
            self.slot.left(&sites);
        }
        self.end.notify_one();
    }

    /// `site-link`: where `url` (from the frame's address) leads.
    pub fn link(&self, url: &str) -> Link {
        let note = self.note_at(url);
        if !note.is_empty() {
            return Link::Note(note);
        }
        let trusted = lock(&self.cap).trusted;
        let page = clean_url(url.split(['#', '?']).next().unwrap_or(""))
            .zip(self.slot.pages(trusted))
            .and_then(|(url, pages)| pages.output(&url))
            .is_some_and(|f| is_html(&f));
        match page {
            true => Link::Page,
            false if self.slot.unbuilt() => Link::Building,
            false => Link::None,
        }
    }

    /// The note whose page `url` is, from the library's root; `""` for
    /// anything else.
    fn note_at(&self, url: &str) -> String {
        let Some(url) = clean_url(url.split(['#', '?']).next().unwrap_or("")) else {
            return String::new();
        };
        let trusted = lock(&self.cap).trusted;
        let Some(pages) = self.slot.pages(trusted) else {
            return String::new();
        };
        let source = match pages.resource(&url) {
            Some(Resource::Page(p)) => p,
            _ => return String::new(),
        };
        let file = match source.is_absolute() {
            true => source,
            false => self.slot.root.join(source),
        };
        // (a note of the library, by its own rules)
        let Some(sites) = self.sites.upgrade() else {
            return String::new();
        };
        let lib = &sites.shared.library;
        match file.strip_prefix(lib.root()) {
            Ok(rel) => {
                let rel: Option<Vec<&str>> =
                    rel.components().map(|c| c.as_os_str().to_str()).collect();
                let rel = rel.map(|r| r.join("/")).unwrap_or_default();
                match lib.resolve_document(&rel) {
                    Ok(_) => rel,
                    Err(_) => String::new(),
                }
            }
            Err(_) => String::new(),
        }
    }
}

/// Where a link of the Site view's page leads.
#[derive(Debug, PartialEq, Eq)]
pub enum Link {
    /// The page of this note (its path in the library).
    Note(String),
    /// A page only the site's build makes.
    Page,
    /// Nothing yet: the site is being built.
    Building,
    None,
}

fn is_html(file: &Path) -> bool {
    file.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("html"))
}

/// A `site-page` being made.
struct SitePage {
    path: String,
    version: u64,
    frame: String,
    url: String,
    html: Option<String>,
    failed: Option<String>,
    slow: bool,
    alone: bool,
    retry: bool,
    opening: bool,
    preparing: bool,
    fetching: Option<u64>,
    warnings: Option<Vec<String>>,
}

/// `url` (percent-decoded, from the capability on) if it is a plain
/// address of the site: segments of names, none empty (but a last one,
/// for a folder's page), `.` or `..`, no backslash, no control character.
pub fn clean_url(url: &str) -> Option<String> {
    if url.starts_with('/') || url.len() > 4096 {
        return None;
    }
    let parts: Vec<&str> = url.split('/').collect();
    let last = parts.len() - 1;
    for (i, p) in parts.iter().enumerate() {
        let bad = (p.is_empty() && i != last)
            || *p == "."
            || *p == ".."
            || p.contains('\\')
            || p.chars().any(char::is_control);
        if bad {
            return None;
        }
    }
    Some(url.to_string())
}

/// Panda's own script in the frame (`ui/frame/site.js`; DESIGN, "The Site
/// view", "The frame"): admitted by its hash in a restricted
/// library (where no other inline script runs) and by the trusted policy's
/// `'unsafe-inline'`.
const FRAME_SCRIPT: &str = include_str!("../../../ui/frame/site.js");

/// The frame's script's hash, as a policy names it.
fn script_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| {
        format!(
            "'sha256-{}'",
            base64(&Sha256::digest(FRAME_SCRIPT.as_bytes()))
        )
    })
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The frame's policy (DESIGN, "The Site view", "The policies"). `own` is
/// the capability's address as the browser has it, by both schemes
/// (`http://HOST/site/CAP/ https://HOST/site/CAP/`): a source with a path
/// ending in `/` allows what is under it only, so nothing else of this
/// server, not the editor's routes, not the library's files, not another
/// view's capability.
pub fn policy(own: &str, trusted: bool) -> String {
    let hash = script_hash();
    match trusted {
        // the site's own files; Panda's script by its hash; no inline
        // script of the page, no eval, no other host, no frame, no worker
        false => format!(
            "sandbox allow-scripts; default-src 'none'; script-src {own} {hash}; \
             style-src {own} 'unsafe-inline'; img-src {own} data:; font-src {own} data:; \
             media-src {own}; connect-src {own}; frame-src 'none'; worker-src 'none'; \
             object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'; \
             webrtc 'block'"
        ),
        // as the live site would: the page's own scripts, inline too, and
        // other hosts over https, and wasm (Pagefind's, the site's search);
        // still no origin of the editor's
        true => format!(
            "sandbox allow-scripts; default-src 'none'; \
             script-src {own} 'unsafe-inline' 'wasm-unsafe-eval' https:; \
             style-src {own} 'unsafe-inline' https:; img-src {own} data: https:; \
             font-src {own} data: https:; media-src {own} https:; connect-src {own} https:; \
             frame-src https:; worker-src 'none'; object-src 'none'; base-uri 'none'; \
             form-action 'none'; frame-ancestors 'self'"
        ),
    }
}

/// Whether a request's `Sec-Fetch-Dest` is one that runs what it gets as
/// code: a script, a module, a worker, a worklet, an XSLT sheet.
fn script_destination(dest: &str) -> bool {
    matches!(
        dest,
        "script"
            | "worker"
            | "sharedworker"
            | "serviceworker"
            | "audioworklet"
            | "paintworklet"
            | "xslt"
    )
}

/// What a frame may not use whatever it asks (as a live output's).
const PERMISSIONS: &str = "camera=(), microphone=(), geolocation=(), fullscreen=(), \
     clipboard-read=(), clipboard-write=(), display-capture=(), payment=(), usb=(), serial=(), \
     midi=(), screen-wake-lock=()";

/// A file of the site opened as a page of its own (an HTML or SVG file a
/// frame of the page asks for): no script, no origin.
const FILE_CSP: &str = "sandbox; default-src 'none'; img-src data:; style-src 'unsafe-inline'";

/// The page with Panda's script first in its `<head>`.
fn with_script(html: &str) -> String {
    let script = format!("<script>{FRAME_SCRIPT}</script>");
    let lower = html
        .get(..html.len().min(64 << 10))
        .unwrap_or("")
        .to_ascii_lowercase();
    let at = ["<head", "<html"]
        .iter()
        .find_map(|tag| {
            let i = lower.find(tag)?;
            let after = lower.as_bytes().get(i + tag.len())?;
            (*after == b'>' || after.is_ascii_whitespace())
                .then(|| lower[i..].find('>').map(|j| i + j + 1))
                .flatten()
        })
        .unwrap_or(0);
    let mut out = String::with_capacity(html.len() + script.len());
    out.push_str(&html[..at]);
    out.push_str(&script);
    out.push_str(&html[at..]);
    out
}

/// The browser's name of this server, from `Host` (checked by the guard),
/// if it is plain enough to put into a policy.
fn host(headers: &HeaderMap) -> Option<&str> {
    let h = headers.get(header::HOST)?.to_str().ok()?;
    let plain = !h.is_empty()
        && h.len() <= 255
        && h.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']'));
    plain.then_some(h)
}

fn set(res: &mut Response, name: HeaderName, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        res.headers_mut().insert(name, v);
    }
}

/// `GET /site/CAP/` (the site's root page).
pub async fn serve_root(
    State(state): State<Arc<AppState>>,
    UrlPath(cap): UrlPath<String>,
    headers: HeaderMap,
) -> Response {
    serve_at(state, cap, String::new(), headers).await
}

/// `GET /site/CAP/URL`: the view's page, or what it asks for.
pub async fn serve(
    State(state): State<Arc<AppState>>,
    UrlPath((cap, url)): UrlPath<(String, String)>,
    headers: HeaderMap,
) -> Response {
    serve_at(state, cap, url, headers).await
}

/// A page in the frame: Panda's script first in its head, the policy, and
/// nothing kept by the browser.
fn framed(html: &str, headers: &HeaderMap, cap: &str, trusted: bool) -> Response {
    let Some(host) = host(headers) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let own = format!("http://{host}/site/{cap}/ https://{host}/site/{cap}/");
    let mut res = with_script(html).into_response();
    set(&mut res, header::CONTENT_TYPE, "text/html; charset=utf-8");
    set(
        &mut res,
        header::CONTENT_SECURITY_POLICY,
        &policy(&own, trusted),
    );
    set(
        &mut res,
        HeaderName::from_static("permissions-policy"),
        PERMISSIONS,
    );
    set(&mut res, header::CACHE_CONTROL, "no-store");
    // (no name looked up ahead of a link: Chromium's and Firefox's)
    set(
        &mut res,
        HeaderName::from_static("x-dns-prefetch-control"),
        "off",
    );
    res
}

/// The site's cache, where a preview puts its page's pictures.
fn sites_cache(state: &AppState, view: &View) -> PathBuf {
    state.sites.cache_of(&view.slot)
}

async fn serve_at(state: Arc<AppState>, cap: String, url: String, headers: HeaderMap) -> Response {
    let not_found = || StatusCode::NOT_FOUND.into_response();
    let Some(view) = state.sites.view(&cap) else {
        return not_found();
    };
    let Some(url) = clean_url(&url) else {
        return not_found();
    };
    let (trusted, page) = {
        let c = lock(&view.cap);
        // (a capability rotated meanwhile: this one is over)
        if c.token != cap {
            return not_found();
        }
        (c.trusted, c.page.clone())
    };
    // the page itself (its folder's address, or its file's)
    if let Some((at, html)) = page {
        let same = at == url
            || (at.ends_with('/') && format!("{at}index.html") == url)
            || (url.ends_with('/') && format!("{url}index.html") == at);
        if same {
            return framed(&html, &headers, &cap, trusted);
        }
    }
    let Some(mut pages) = view.slot.pages(trusted) else {
        return not_found();
    };
    let dest = headers.get("sec-fetch-dest").and_then(|v| v.to_str().ok());
    // another page of the site, shown in the frame: as built
    if dest.is_none_or(|d| matches!(d, "iframe" | "frame" | "document")) {
        let (p, u) = (pages.clone(), url.clone());
        let html = tokio::task::spawn_blocking(move || {
            let file = p.output(&u).filter(|f| is_html(f))?;
            let small = file.metadata().is_ok_and(|m| m.len() <= SITE_MAX as u64);
            small.then(|| std::fs::read(file).ok()).flatten()
        });
        if let Some(html) = html.await.ok().flatten() {
            return framed(&String::from_utf8_lossy(&html), &headers, &cap, trusted);
        }
    }
    // what only a build makes (a sidebar's file, the graph's data), asked
    // for by a page shown before the first build ended: waited for
    if view.slot.unbuilt() {
        let (p, u) = (pages.clone(), url.clone());
        let there = tokio::task::spawn_blocking(move || p.resource(&u).is_some());
        if !there.await.unwrap_or(false) {
            view.slot.first_build().await;
            match view.slot.pages(trusted) {
                Some(p) => pages = p,
                None => return not_found(),
            }
        }
    }
    // (a restricted site's own files are never run: below)
    let as_script = dest.is_some_and(script_destination);
    let roots = [view.slot.root.clone(), sites_cache(&state, &view)];
    let looked = tokio::task::spawn_blocking(move || {
        let r = pages.resource(&url)?;
        Some(match r {
            Resource::Bytes(b) => Ok((b.into_owned(), url)),
            Resource::File(p) => {
                // the site's own files only, or a picture a preview put in
                // the site's cache, whatever para said (a link that leads
                // out of the site is not followed); only in a trusted site
                // may para have taken one from elsewhere
                let real = panda_core::paths::real(&p).ok()?;
                let inside = roots
                    .iter()
                    .any(|r| panda_core::paths::real(r).is_ok_and(|r| real.starts_with(r)));
                if !trusted && !inside || !real.is_file() {
                    return None;
                }
                // a restricted site's own file asked for as a script (a
                // note's `<script src>`, a module, a worker): refused;
                // para's own (`Bytes`, a built-in theme's) are not files
                if !trusted && as_script {
                    return None;
                }
                Err(real)
            }
            Resource::Page(_) => return None,
        })
    })
    .await
    .ok()
    .flatten();
    let mut res = match looked {
        None => return not_found(),
        Some(Ok((bytes, url))) => {
            let mut res = bytes.into_response();
            set(
                &mut res,
                header::CONTENT_TYPE,
                crate::content_type(Path::new(&url)),
            );
            res
        }
        Some(Err(file)) => {
            let mut res = crate::file_response(&file, None).await;
            // and, for a browser that does not say what it asks for, a
            // restricted site's file never has a script's type: with
            // `nosniff` (every answer's) no engine runs it as one, and a
            // module needs a script's type anyway
            let script = res
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|t| t.contains("javascript") || t.contains("ecmascript"));
            if !trusted && script {
                set(&mut res, header::CONTENT_TYPE, "text/plain; charset=utf-8");
            }
            res
        }
    };
    // the frame has no origin: what it loads is cross-origin to it
    // (`same-origin`, every other answer's, would refuse it), and a module
    // script or a font is fetched with CORS
    set(
        &mut res,
        HeaderName::from_static("cross-origin-resource-policy"),
        "cross-origin",
    );
    set(&mut res, header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    // (a file of the site opened as a page of its own runs nothing)
    set(&mut res, header::CONTENT_SECURITY_POLICY, FILE_CSP);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_of_the_site_only() {
        for ok in [
            "",
            "a.html",
            "a/",
            "a/b.css",
            "assets/css/all-nocdn.css",
            "ü/é.png",
            "a..b",
        ] {
            assert_eq!(clean_url(ok).as_deref(), Some(ok), "{ok}");
        }
        for bad in [
            "/a",
            "../a",
            "a/../../b",
            "./a",
            "a/./b",
            "a//b",
            "..",
            ".",
            "a\\..\\b",
            "a/\u{0}b",
            "a/\nb",
            "//x",
        ] {
            assert_eq!(clean_url(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_pages_failure_is_found_by_its_source_or_its_file() {
        let said = "posts/a.md: bad\nposts/book/index.html: no filter: x\nposts/b.ipynb: worse\n\
                    /stdin:2:8: open\n  |\n2 | x\nposts/d.md: bad";
        let of = |source: &str, url: &str| failure_of(said, Path::new(source), url);
        let is = |why: &str| Some(why.to_string());
        assert_eq!(of("posts/book.ipynb", "posts/book/"), is("no filter: x"));
        assert_eq!(of("posts/b.ipynb", "b/"), is("worse /stdin:2:8: open"));
        assert_eq!(of("posts/c.ipynb", "c/"), None);
        assert_eq!(of("b.ipynb", ""), None);
    }

    #[test]
    fn the_script_goes_first_in_the_head() {
        assert!(
            with_script("<!DOCTYPE html><html><head><title>t</title>")
                .starts_with("<!DOCTYPE html><html><head><script>")
        );
        assert!(with_script("<html lang=\"en\"><HEAD >x").contains("<HEAD ><script>"));
        assert!(with_script("<p>no head</p>").starts_with("<script>"));
        // (`<header>` is not a head)
        assert!(with_script("<header>x</header>").starts_with("<script>"));
    }

    #[test]
    fn base64_as_policies_read_it() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn the_frame_script_can_be_inline() {
        assert!(!FRAME_SCRIPT.to_ascii_lowercase().contains("</script"));
        assert!(!FRAME_SCRIPT.contains("<!--"));
    }
}
