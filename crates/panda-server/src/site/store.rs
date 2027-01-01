//! The Site view with no pandoc of Panda's own (the `site-store` feature;
//! DESIGN, "The Site view in the App Store build"): para runs in
//! the server's process, and each of its pandoc calls goes to a page that
//! runs libpandoc.wasm in the browser's own engine (`engine/`: the
//! application's hidden web view, or a test's page), through parasite's
//! `webview` engine and its [`Broker`]. Nothing here starts a program or
//! links libpandoc.
//!
//! The page's routes, under the secret path only: `engine/` (the page,
//! its two scripts, libpandoc.wasm), `engine/next` (the next call, a long
//! poll), `engine/answer/ID`, `engine/host/ID/I` (para's step I of call
//! ID), `engine/fs/ID` (a file of call ID's, within what it may read),
//! `engine/blob/NAME` (a wasm filter's module) and `engine/ready` (the
//! page's times, said on standard error).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as UrlPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use parasite::webview::{Broker, FileAnswer, FileOp, WebView};

use super::whole::Whole;
use super::{Built, Opener, Pages, Resource, SITE_OPEN_TIME, SITE_TIME};
use crate::AppState;
use crate::host::Host;

/// How long the engine page is kept after the last Site view of the
/// library closed (its sites let go, [`super::SITE_IDLE`] after the view):
/// 10 minutes (DESIGN,
/// "The Site view in the App Store build", the table). Kept, it holds
/// WebKit's content process with libpandoc.wasm compiled and started
/// (about 600 MB) so that a Site view opened again within it shows its
/// first page in the time of a refresh, not the 3 s of compiling pandoc
/// again. It is closed at once with the library's server (its window
/// closed, the application quit).
pub const ENGINE_IDLE: Duration = Duration::from_secs(600);

/// [`ENGINE_IDLE`] for every opener made after (the Mac application's
/// bench build, for its launch check); a second call changes nothing.
static IDLE: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();

/// Sets the engine page's idle time of the openers made after this (the
/// launch check's, to see the page closed without waiting 10 minutes).
pub fn set_engine_idle(idle: Duration) {
    let _ = IDLE.set(idle);
}

/// How long the page's `next` waits for a call before it asks again.
const POLL: Duration = Duration::from_secs(25);

/// The most a message between the page and the server may carry: a
/// document's JSON or a page, both bounded before (the preview's 32 MB of
/// text, pandoc's JSON of it a few times that). A transport's bound, not
/// a feature's.
const BODY_MAX: usize = 256 << 20;

/// The page's policy: its own scripts and libpandoc.wasm compiled, its own
/// routes, nothing else.
const ENGINE_CSP: &str = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; \
     worker-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; \
     frame-ancestors 'none'";

const PAGE: &str = include_str!("../../engine/page.html");
const MAIN: &str = include_str!("../../engine/main.js");
const WORKER: &str = include_str!("../../engine/worker.js");

/// The libpandoc.wasm the page runs: `PANDA_LIBPANDOC_WASM` (the tests', a server run by
/// hand), else the one in the bundle's `Resources` (or beside the
/// program), else, once fetching is switched on ([`super::fetch::FETCHED`]),
/// the fetched one in Panda's caches, fetched when first needed.
fn wasm_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PANDA_LIBPANDOC_WASM") {
        return Some(PathBuf::from(p));
    }
    let exe = std::env::current_exe().ok();
    if let Some(p) = exe.as_deref().and_then(super::wasm_beside) {
        return Some(p);
    }
    let package = super::fetch::FETCHED?;
    super::fetch::cache_dir().map(|c| super::fetch::fetched(&c, &package))
}

/// Said when this build has no pandoc for the Site view: none in the
/// bundle, and fetching off (or not done yet).
const NO_PANDOC: &str = "pandoc for the Site view is not on this computer.";

/// The most of a filter's name said, in characters: it is a file's of the
/// library, and a line of the page holds about this.
const NAME_SAID: usize = 60;
/// The most filters named in it; of more, how many.
const NAMES_SAID: usize = 8;

/// The filter that para has built in too: a site that names it as a program
/// is told how to name that one.
const BUILT_IN: &str = "pandoc-xref";

/// What is said in place of the page of a site whose every page has a
/// program as a filter: every one of `programs`, those para left out as
/// this build runs none (`Site::programs_left_out`: `[read]`'s and the
/// profile `html`'s, which the Site view shows). One of another profile, or
/// that pages ask for by name, is among para's warnings, the page shown.
///
/// All are named at once: a site is not mended of one to fail of the next.
fn program_filter(programs: &[String]) -> Option<String> {
    let ours = |name: &&String| Path::new(name).file_stem().is_some_and(|s| s == BUILT_IN);
    let config = panda_core::site::CONFIG;
    let others = programs.iter().filter(|p| !ours(p)).count();
    let without = "turn the Site view off for the preview of the note, or get Panda from its website, \
                   which runs them in a library you trust.";
    let what_to_do = match (programs.len(), others) {
        (0, _) => return None,
        (1, 0) => format!(
            "Panda has this one built in: write {{ builtin = \"{BUILT_IN}\" }} in its place in the \
             site’s {config}."
        ),
        (n, others) if others == n => format!("T{}", &without[1..]),
        _ => format!(
            "Panda has {BUILT_IN} built in: write {{ builtin = \"{BUILT_IN}\" }} in its place in \
             the site’s {config}. For the rest, {without}"
        ),
    };
    let mut names: Vec<String> = programs.iter().take(NAMES_SAID).map(|p| said(p)).collect();
    let more = programs.len() - names.len();
    if more > 0 {
        names.push(format!("{more} more"));
    }
    let last = names.pop()?;
    let these = match names.is_empty() {
        true => format!("filter {last} is a program"),
        false => format!("filters {} and {last} are programs", names.join(", ")),
    };
    Some(format!(
        "This site’s {these}, and the Mac App Store’s Panda cannot run programs from your \
         library. {what_to_do}"
    ))
}

/// A filter's name in quotation marks, cut: hostile text, shown as text, on
/// one line, its direction its own.
fn said(name: &str) -> String {
    let mut said: String = name
        .chars()
        .map(|c| match c {
            '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => {
                '\u{fffd}'
            }
            c if c.is_control() => '\u{fffd}',
            c => c,
        })
        .take(NAME_SAID)
        .collect();
    if name.chars().nth(NAME_SAID).is_some() {
        said.push('…');
    }
    format!("“{said}”")
}

/// Opens sites in this process, with pandoc in the engine page.
pub struct StoreOpener {
    broker: Arc<Broker>,
    wasm: Option<PathBuf>,
    host: Mutex<Option<Arc<dyn Host>>>,
    /// The sites opened and not let go: the page is shown while there is
    /// one, and [`ENGINE_IDLE`] after.
    open: AtomicUsize,
    /// Counts the times the last site was let go or a first one opened: a
    /// page's close that is due ends only if this has not moved since.
    turns: AtomicU64,
    /// Whether the page is shown; and what wakes a close that is due when
    /// a site opens (it then ends). Shows and closes are made under it, so
    /// that they reach the application in their order.
    wake: (Mutex<bool>, Condvar),
    /// [`ENGINE_IDLE`], but in the tests.
    idle: Mutex<Duration>,
    /// Itself, for its pages (each lets it go once).
    me: Weak<StoreOpener>,
}

impl StoreOpener {
    /// `None` when this build has no libpandoc.wasm to run (none given,
    /// none in the bundle, fetching off): then it has no Site view.
    pub fn new() -> Option<Arc<StoreOpener>> {
        wasm_path().map(StoreOpener::with_wasm)
    }

    /// Running `wasm`.
    fn with_wasm(wasm: PathBuf) -> Arc<StoreOpener> {
        Arc::new_cyclic(|me| StoreOpener {
            // with no page, a call waits the worker's first page's time
            broker: Broker::new(SITE_TIME, SITE_OPEN_TIME),
            wasm: Some(wasm),
            host: Mutex::new(None),
            open: AtomicUsize::new(0),
            turns: AtomicU64::new(0),
            wake: (Mutex::new(false), Condvar::new()),
            idle: Mutex::new(IDLE.get().copied().unwrap_or(ENGINE_IDLE)),
            me: me.clone(),
        })
    }

    /// How long the page is kept after the last site is let go (the tests').
    pub fn set_idle(&self, idle: Duration) {
        *self.idle.lock().unwrap_or_else(|e| e.into_inner()) = idle;
    }

    pub fn set_host(&self, host: Arc<dyn Host>) {
        *self.host.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
    }

    fn show(&self, shown: bool) {
        let host = self.host.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(h) = host {
            h.engine(shown);
        }
    }

    /// A site opened: the page shown, a close that was due called off.
    fn take(&self) {
        let mut shown = self.wake.0.lock().unwrap_or_else(|e| e.into_inner());
        if self.open.fetch_add(1, Ordering::SeqCst) == 0 {
            self.turns.fetch_add(1, Ordering::SeqCst);
            self.wake.1.notify_all();
        }
        if !*shown {
            *shown = true;
            self.show(true);
        }
    }

    /// A site let go: with none left, the page closed [`ENGINE_IDLE`]
    /// after, unless a site opens meanwhile.
    fn let_go(&self) {
        if self.open.fetch_sub(1, Ordering::SeqCst) != 1 {
            return;
        }
        let turn = self.turns.fetch_add(1, Ordering::SeqCst) + 1;
        let idle = *self.idle.lock().unwrap_or_else(|e| e.into_inner());
        let me = self.me.clone();
        let spawned = std::thread::Builder::new()
            .name("panda-engine-idle".into())
            .spawn(move || {
                let deadline = std::time::Instant::now() + idle;
                let Some(s) = me.upgrade() else { return };
                let mut guard = s.wake.0.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if s.turns.load(Ordering::SeqCst) != turn {
                        return;
                    }
                    let left = deadline.saturating_duration_since(std::time::Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    guard = s
                        .wake
                        .1
                        .wait_timeout(guard, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
                if s.open.load(Ordering::SeqCst) == 0
                    && s.turns.load(Ordering::SeqCst) == turn
                    && *guard
                {
                    *guard = false;
                    s.show(false);
                }
                drop(guard);
            });
        if spawned.is_err() {
            let mut shown = self.wake.0.lock().unwrap_or_else(|e| e.into_inner());
            if self.open.load(Ordering::SeqCst) == 0 && *shown {
                *shown = false;
                self.show(false);
            }
        }
    }
}

impl Opener for StoreOpener {
    /// pandoc's wasm fetched if it is not here and fetching is on (said as
    /// preparing).
    fn prepare(&self, _trusted: bool, limit: Duration, preparing: &dyn Fn()) -> Result<(), String> {
        let Some(path) = &self.wasm else {
            return Err(NO_PANDOC.into());
        };
        if path.is_file() {
            return Ok(());
        }
        let Some(package) = super::fetch::FETCHED else {
            return Err(NO_PANDOC.into());
        };
        let cache = path.parent().ok_or(NO_PANDOC)?.to_path_buf();
        preparing();
        let handle = tokio::runtime::Handle::try_current().map_err(|e| e.to_string())?;
        let began = std::time::Instant::now();
        let got = handle.block_on(async {
            tokio::time::timeout(limit, super::fetch::fetch(&cache, package))
                .await
                .map_err(|_| format!("fetching pandoc took longer than {} s", limit.as_secs()))?
        });
        match &got {
            Ok(p) => eprintln!(
                "panda: pandoc's wasm fetched into {} in {:.1} s",
                p.display(),
                began.elapsed().as_secs_f64()
            ),
            Err(e) => eprintln!("panda: pandoc's wasm could not be fetched: {e}"),
        }
        got.map(|_| ())
    }

    fn open(&self, root: &Path, trusted: bool, cache: &Path) -> Result<Arc<dyn Pages>, String> {
        if !self.wasm.as_deref().is_some_and(Path::is_file) {
            return Err(NO_PANDOC.into());
        }
        self.take();
        let options = parasite::Options {
            engine: Some(WebView::maker(self.broker.clone())),
            ..parasite::Options::default()
        };
        let trust = match trusted {
            true => parasite::Trust::Trusted,
            false => parasite::Trust::Untrusted,
        };
        // (a view waits for it: before another site's build)
        let opened = (self.broker).first(|| Whole::open(root.to_path_buf(), trust, cache, options));
        let site = match opened {
            Ok(site) => site,
            Err(e) => {
                self.let_go();
                return Err(e);
            }
        };
        let warnings = site.site().warnings().to_vec();
        let refusal = program_filter(site.site().programs_left_out());
        Ok(Arc::new(StorePages {
            site,
            warnings,
            refusal,
            opener: self.me.upgrade().ok_or("Panda is ending.")?,
            gone: AtomicBool::new(false),
        }))
    }
}

struct StorePages {
    site: Whole,
    warnings: Vec<String>,
    /// What is said in place of its pages, if each goes through a program.
    refusal: Option<String>,
    opener: Arc<StoreOpener>,
    gone: AtomicBool,
}

impl StorePages {
    fn gone(&self) {
        if !self.gone.swap(true, Ordering::SeqCst) {
            self.opener.let_go();
        }
    }
}

impl Drop for StorePages {
    fn drop(&mut self) {
        self.gone();
    }
}

impl Pages for StorePages {
    /// Its calls go before a build's, which wait until it ends.
    fn preview(&self, source: &Path, text: &str) -> Result<Vec<u8>, String> {
        let site = self.site.site();
        (self.opener.broker)
            .first(|| site.preview(source, text))
            .map_err(|e| e.to_string())
    }

    fn resource(&self, url: &str) -> Option<Resource> {
        Some(match self.site.resource(url)? {
            parasite::Resource::Bytes { bytes } => Resource::Bytes(bytes),
            parasite::Resource::File(p) => Resource::File(p),
            parasite::Resource::Page(p) => Resource::Page(p),
            _ => return None, // (of a kind this build does not know)
        })
    }

    fn page_url(&self, source: &Path) -> Option<String> {
        self.site.site().page_url(source)
    }

    fn build(&self) -> Result<Built, String> {
        let b = self.site.build()?;
        Ok(Built {
            changed: b.changed,
            failed: b.failed,
        })
    }

    fn output(&self, url: &str) -> Option<PathBuf> {
        self.site.output(url)
    }

    fn warnings(&self) -> Vec<String> {
        self.warnings.clone()
    }

    fn refusal(&self) -> Option<String> {
        self.refusal.clone()
    }

    fn stop(&self) {
        self.gone();
    }

    fn close(&self) {
        self.gone();
    }

    fn alive(&self) -> bool {
        !self.gone.load(Ordering::SeqCst)
    }
}

/// The engine page's routes (under the secret path).
pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/engine/",
            get(|| async { asset(PAGE, "text/html; charset=utf-8") }),
        )
        .route(
            "/engine/main.js",
            get(|| async { asset(MAIN, "text/javascript") }),
        )
        .route(
            "/engine/worker.js",
            get(|| async { asset(WORKER, "text/javascript") }),
        )
        .route("/engine/libpandoc.wasm", get(wasm))
        .route("/engine/next", get(next))
        .route("/engine/answer/{id}", post(answer))
        .route("/engine/host/{id}/{index}", post(host))
        .route("/engine/fs/{id}", get(fs))
        .route("/engine/blob/{name}", get(blob))
        .route("/engine/ready", post(ready))
        .layer(DefaultBodyLimit::max(BODY_MAX))
}

fn asset(text: &'static str, kind: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CONTENT_SECURITY_POLICY, ENGINE_CSP),
            (header::CACHE_CONTROL, "no-store"),
        ],
        text,
    )
        .into_response()
}

fn store(state: &AppState) -> Option<Arc<StoreOpener>> {
    state.sites.store.clone()
}

async fn wasm(State(state): State<Arc<AppState>>) -> Response {
    let Some(path) = store(&state).and_then(|s| s.wasm.clone()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::fs::read(&path).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, "application/wasm")], bytes).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn next(State(state): State<Arc<AppState>>) -> Response {
    let Some(s) = store(&state) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::task::spawn_blocking(move || s.broker.next(POLL)).await {
        Ok(Some(message)) => ([(header::CACHE_CONTROL, "no-store")], message).into_response(),
        _ => StatusCode::NO_CONTENT.into_response(),
    }
}

async fn answer(
    State(state): State<Arc<AppState>>,
    UrlPath(id): UrlPath<u64>,
    body: Bytes,
) -> Response {
    if let Some(s) = store(&state) {
        s.broker.answer(id, body.to_vec());
    }
    StatusCode::NO_CONTENT.into_response()
}

async fn host(
    State(state): State<Arc<AppState>>,
    UrlPath((id, index)): UrlPath<(u64, usize)>,
    body: Bytes,
) -> Response {
    let Some(s) = store(&state) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::task::spawn_blocking(move || s.broker.host(id, index, body.to_vec())).await {
        Ok(Ok(doc)) => doc.into_response(),
        Ok(Err(why)) => (StatusCode::UNPROCESSABLE_ENTITY, why).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn fs(
    State(state): State<Arc<AppState>>,
    UrlPath(id): UrlPath<u64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(s) = store(&state) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let (Some(op), Some(path)) = (q.get("op"), q.get("path").cloned()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let op = match op.as_str() {
        "open" => FileOp::Open,
        "stat" => FileOp::Stat,
        "list" => FileOp::List,
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    let found = tokio::task::spawn_blocking(move || s.broker.file(id, op, &path)).await;
    match found {
        Ok(FileAnswer::File(bytes)) => ([("x-kind", "file")], bytes).into_response(),
        Ok(FileAnswer::Stat { dir, size }) => (
            [("x-kind", if dir { "dir" } else { "file" })],
            serde_json::json!({"dir": dir, "size": size}).to_string(),
        )
            .into_response(),
        Ok(FileAnswer::List(entries)) => serde_json::to_string(&entries)
            .unwrap_or_default()
            .into_response(),
        Ok(FileAnswer::Missing) => StatusCode::NOT_FOUND.into_response(),
        Ok(FileAnswer::Refused) | Err(_) => StatusCode::FORBIDDEN.into_response(),
    }
}

async fn blob(State(state): State<Arc<AppState>>, UrlPath(name): UrlPath<String>) -> Response {
    match store(&state).and_then(|s| s.broker.blob(&name)) {
        Some(bytes) => {
            ([(header::CONTENT_TYPE, "application/wasm")], bytes.to_vec()).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn ready(body: Bytes) -> StatusCode {
    let said: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    eprintln!(
        "panda: the Site view's pandoc ready ({} {}): compiled in {:.0} ms, started in {:.0} ms",
        said["kind"].as_str().unwrap_or("?"),
        said["version"].as_str().unwrap_or("?"),
        said["compile_ms"].as_f64().unwrap_or(-1.0),
        said["start_ms"].as_f64().unwrap_or(-1.0)
    );
    StatusCode::NO_CONTENT
}

#[cfg(test)]
mod tests {
    use parasite::webview::{frame, unframe};
    use serde_json::json;

    use super::*;

    /// The engine page's shows and closes, in order.
    #[derive(Default)]
    struct Seen(Mutex<Vec<bool>>);

    impl Host for Seen {
        fn libraries(&self) -> Vec<crate::host::HostLibrary> {
            Vec::new()
        }
        fn switch(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn open_folder(&self, _: Option<&str>) -> Result<(), String> {
            Ok(())
        }
        fn forget(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn engine(&self, shown: bool) {
            self.0.lock().unwrap().push(shown);
        }
    }

    fn seen(h: &Seen) -> Vec<bool> {
        h.0.lock().unwrap().clone()
    }

    /// Shown at the first site, kept while one is open and for the idle
    /// time after the last; a site opened within it keeps the same page.
    #[test]
    fn the_page_is_kept_for_the_idle_time_after_the_last_site() {
        let host = Arc::new(Seen::default());
        let s = StoreOpener::with_wasm(PathBuf::from("libpandoc.wasm"));
        s.set_host(host.clone());
        s.set_idle(Duration::from_millis(300));
        s.take();
        s.take();
        s.let_go();
        assert_eq!(seen(&host), [true]);
        s.let_go();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(seen(&host), [true], "kept within the idle time");
        s.take();
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(
            seen(&host),
            [true],
            "a site opened within it: the same page, no close due"
        );
        s.let_go();
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(
            seen(&host),
            [true, false],
            "closed once the idle time passed"
        );
        s.take();
        assert_eq!(seen(&host), [true, false, true], "shown again after");
        s.let_go();
    }

    /// The engine page's stand-in: as `engine/main.js`, it asks for the
    /// next call while one runs and runs one at a time, `each` long. What it
    /// ran, in order: whether the call was of the text typed ([`TYPED`]).
    fn page(broker: Arc<Broker>, each: Duration) -> Arc<Mutex<Vec<bool>>> {
        let ran = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        let (b, r) = (broker.clone(), ran.clone());
        std::thread::spawn(move || {
            while let Some(m) = b.next(Duration::from_secs(20)) {
                let _ = tx.send(m);
            }
        });
        std::thread::spawn(move || {
            for m in rx {
                let (head, input) = unframe(&m).unwrap();
                let typed = String::from_utf8_lossy(input).contains(TYPED);
                r.lock().unwrap().push(typed);
                std::thread::sleep(each);
                let word = if typed { TYPED } else { "saved" };
                let out = if head.get("query").is_some() {
                    json!("3.0").to_string()
                } else if head["options"]["to"] == "json" {
                    json!({"pandoc-api-version": [1, 23, 1], "meta": {},
                        "blocks": [{"t": "Para", "c": [{"t": "Str", "c": word}]}]})
                    .to_string()
                } else {
                    format!("<p>{word}</p>")
                };
                let id = head["id"].as_u64().unwrap();
                broker.answer(id, frame(&json!({"ok": true}), out.as_bytes()));
            }
        });
        ran
    }

    const TYPED: &str = "typednow";

    /// While the whole site is built, the open note's page waits for the
    /// call that runs and for no other of the build's; the build then ends
    /// with every page made.
    #[test]
    fn a_notes_page_goes_before_the_builds() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("site");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            root.join("parasite.toml"),
            "[site]\ntitle = \"Made up\"\ntheme = \"para\"\n",
        )
        .unwrap();
        for i in 0..24 {
            std::fs::write(root.join(format!("n{i}.md")), format!("Note {i}.\n")).unwrap();
        }
        let wasm = tmp.path().join("libpandoc.wasm");
        std::fs::write(&wasm, "").unwrap();
        let s = StoreOpener::with_wasm(wasm);
        let ran = page(s.broker.clone(), Duration::from_millis(30));
        let pages = s.open(&root, false, &tmp.path().join("cache")).unwrap();
        let building = {
            let pages = pages.clone();
            std::thread::spawn(move || pages.build())
        };
        let before = ran.lock().unwrap().len();
        while ran.lock().unwrap().len() < before + 4 {
            std::thread::sleep(Duration::from_millis(5));
        }
        for _ in 0..3 {
            let asked = ran.lock().unwrap().len();
            let html = pages.preview(&root.join("n0.md"), TYPED).unwrap();
            assert!(String::from_utf8_lossy(&html).contains(TYPED));
            let after = ran.lock().unwrap()[asked..].to_vec();
            let last = after.iter().rposition(|t| *t).unwrap();
            // (one may have started as the page was asked for)
            let waited = after[..last].iter().filter(|t| !**t).count();
            assert!(waited <= 1, "the note's calls (true) waited: {after:?}");
        }
        assert!(!building.is_finished(), "previews came during the build");
        let built = building.join().unwrap().unwrap();
        assert_eq!(built.failed, None);
        for i in 0..24 {
            assert!(pages.output(&format!("n{i}/")).is_some(), "n{i} is built");
        }
    }

    /// A filter that is a program is said in place of the page, in either
    /// trust; a wasm or Lua filter is not one, nor para's own; its name is
    /// cut; the one para has built in is said to be.
    #[test]
    fn a_program_filter_is_said_in_place_of_the_page() {
        let tmp = tempfile::tempdir().unwrap();
        let wasm = tmp.path().join("libpandoc.wasm");
        std::fs::write(&wasm, "").unwrap();
        let s = StoreOpener::with_wasm(wasm);
        page(s.broker.clone(), Duration::ZERO);
        let site = |name: &str, config: &str, trusted: bool| {
            let root = tmp.path().join(name);
            std::fs::create_dir(&root).unwrap();
            std::fs::write(root.join("f.lua"), "").unwrap();
            // (the smallest wasm module)
            std::fs::write(root.join("f.wasm"), b"\0asm\x01\0\0\0").unwrap();
            std::fs::write(
                root.join("parasite.toml"),
                format!("[site]\ntitle = \"Made up\"\ntheme = \"para\"\n{config}\n"),
            )
            .unwrap();
            std::fs::write(root.join("n.md"), "Note.\n").unwrap();
            let cache = tmp.path().join(format!("{name}-cache"));
            s.open(&root, trusted, &cache).unwrap()
        };
        let open = |name: &str, filter: &str, trusted: bool| {
            site(name, &format!("[read]\nfilters = [{filter}]"), trusted).refusal()
        };
        for trusted in [false, true] {
            let said = open(
                &format!("program-{trusted}"),
                r#"{ wasm = "f.wasm" }, { external = "pandoc-crossref" }"#,
                trusted,
            )
            .unwrap();
            assert!(
                said.starts_with("This site’s filter “pandoc-crossref” is a program"),
                "{said}"
            );
        }
        let ours = r#"{ wasm = "f.wasm" }, { lua = "f.lua" }, { builtin = "pandoc-xref" }"#;
        assert_eq!(open("ours", ours, true), None);
        let said = open("xref", r#"{ external = "pandoc-xref" }"#, true).unwrap();
        assert!(
            said.ends_with(
                "Panda has this one built in: write { builtin = \"pandoc-xref\" } in its place \
                 in the site’s parasite.toml."
            ),
            "{said}"
        );
        // several are all named, the built-in one's way out with them
        let two = r#"{ external = "pandoc-crossref" }, { external = "pantable" }"#;
        let said = open("two", two, true).unwrap();
        assert!(
            said.starts_with(
                "This site’s filters “pandoc-crossref” and “pantable” are programs, and"
            ) && said.contains("library. Turn the Site view off"),
            "{said}"
        );
        let three = r#"{ external = "a.py" }, { external = "pandoc-xref" }, { external = "b.py" }"#;
        let said = open("three", three, true).unwrap();
        assert!(
            said.starts_with(
                "This site’s filters “a.py”, “pandoc-xref” and “b.py” are programs, and"
            ) && said.contains("Panda has pandoc-xref built in")
                && said.contains("For the rest, turn the Site view off"),
            "{said}"
        );
        let many: Vec<String> = (0..40)
            .map(|i| format!(r#"{{ external = "f{i}.py" }}"#))
            .collect();
        let said = open("many", &many.join(", "), true).unwrap();
        assert!(said.contains("“f7.py” and 32 more are programs"), "{said}");
        assert_eq!(open("restricted", r#"{ lua = "f.lua" }"#, false), None);
        // one that the page shown does not go through is a warning alone
        for (name, config) in [
            (
                "another-profile",
                "[profiles.latex]\nwriter = \"latex\"\ntemplate = \"page.html\"\nfile = \"a.tex\"\n\
                 filters = [{ external = \"f.py\" }]",
            ),
            ("by-name", "[filters]\nf = { external = \"f.py\" }"),
        ] {
            let pages = site(name, config, true);
            assert_eq!(pages.refusal(), None, "{name}");
            let warnings = pages.warnings();
            assert!(
                warnings.len() == 1 && warnings[0].contains("`f.py`"),
                "{warnings:?}"
            );
        }
        let html = "[profiles.html]\nfilters = [{ external = \"f.py\" }]";
        assert!(site("html", html, true).refusal().is_some());
        let long = "x".repeat(500);
        let said = open(
            "long",
            &format!(r#"{{ external = "a\u202Eb{long}" }}"#),
            true,
        )
        .unwrap();
        assert!(
            said.contains(&format!("“a\u{fffd}b{}…”", "x".repeat(NAME_SAID - 3))),
            "{said}"
        );
    }
}
