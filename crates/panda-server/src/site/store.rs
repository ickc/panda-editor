//! The Site view with no pandoc of Panda's own (the `site-store` feature;
//! DESIGN, "The Site view in the App Store build", a trial): para runs in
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
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as UrlPath, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use parasite::webview::{Broker, FileAnswer, FileOp, WebView};

use super::{Opener, Pages, RESTRICTED_SCRIPTS, Resource, SITE_OPEN_TIME, SITE_TIME};
use crate::AppState;
use crate::host::Host;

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

/// Which pandoc the page runs (a parameter: where it comes from
/// is open): `PANDA_LIBPANDOC_WASM` (libpandoc.wasm, or
/// upstream's pandoc.wasm: the page tells them apart), else
/// `libpandoc.wasm` in Panda's data folder if it is there, else
/// pandoc-forge's pandoc.wasm, fetched into Panda's caches when first
/// needed ([`super::fetch`]).
fn wasm_path(data: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PANDA_LIBPANDOC_WASM") {
        return Some(PathBuf::from(p));
    }
    if let Some(p) = data.map(|d| d.join("libpandoc.wasm")).filter(|p| p.is_file()) {
        return Some(p);
    }
    super::fetch::cache_dir().map(|c| super::fetch::fetched(&c))
}

/// Opens sites in this process, with pandoc in the engine page.
pub struct StoreOpener {
    broker: Arc<Broker>,
    wasm: Option<PathBuf>,
    host: Mutex<Option<Arc<dyn Host>>>,
    /// The sites opened and not let go: the page is shown while there is
    /// one.
    open: AtomicUsize,
    /// Itself, for its pages (each lets it go once).
    me: Weak<StoreOpener>,
}

impl StoreOpener {
    /// `data`: Panda's data folder (the sites' cache's parent).
    pub fn new(data: Option<&Path>) -> Arc<StoreOpener> {
        Arc::new_cyclic(|me| StoreOpener {
            // a call no page takes waits the worker's first page's time
            broker: Broker::new(SITE_TIME, SITE_OPEN_TIME),
            wasm: wasm_path(data),
            host: Mutex::new(None),
            open: AtomicUsize::new(0),
            me: me.clone(),
        })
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

    fn let_go(&self) {
        if self.open.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.show(false);
        }
    }
}

impl Opener for StoreOpener {
    /// pandoc's wasm fetched if it is not here (said as preparing).
    fn prepare(&self, _trusted: bool, limit: Duration, preparing: &dyn Fn()) -> Result<(), String> {
        let Some(path) = &self.wasm else {
            return Err("no folder for pandoc's wasm".into());
        };
        if path.is_file() {
            return Ok(());
        }
        let cache = path.parent().ok_or("no folder for pandoc's wasm")?.to_path_buf();
        preparing();
        let handle = tokio::runtime::Handle::try_current().map_err(|e| e.to_string())?;
        let began = std::time::Instant::now();
        let got = handle.block_on(async {
            tokio::time::timeout(limit, super::fetch::fetch(&cache))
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
            return Err("pandoc for the Site view is not on this computer yet.".into());
        }
        if self.open.fetch_add(1, Ordering::SeqCst) == 0 {
            self.show(true);
        }
        let options = parasite::Options {
            output: Some(cache.join("output-never-written")),
            cache: Some(cache.join("cache")),
            config: None,
            engine: Some(WebView::maker(self.broker.clone())),
        };
        let trust = match trusted {
            true => parasite::Trust::Trusted,
            false => parasite::Trust::Untrusted,
        };
        let site = match parasite::Site::open(root, trust, options) {
            Ok(site) => site,
            Err(e) => {
                self.let_go();
                return Err(e.to_string());
            }
        };
        let mut warnings = site.warnings().to_vec();
        if !trusted {
            warnings.push(RESTRICTED_SCRIPTS.to_string());
        }
        Ok(Arc::new(StorePages {
            site,
            warnings,
            opener: self.me.upgrade().ok_or("Panda is ending.")?,
            gone: AtomicBool::new(false),
        }))
    }
}

struct StorePages {
    site: parasite::Site,
    warnings: Vec<String>,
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
    fn preview(&self, source: &Path, text: &str) -> Result<Vec<u8>, String> {
        self.site.preview(source, text).map_err(|e| e.to_string())
    }

    fn resource(&self, url: &str) -> Option<Resource> {
        Some(match self.site.resource(url)? {
            parasite::Resource::Bytes { bytes } => Resource::Bytes(bytes),
            parasite::Resource::File(p) => Resource::File(p),
            parasite::Resource::Page(p) => Resource::Page(p),
        })
    }

    fn page_url(&self, source: &Path) -> Option<String> {
        self.site.page_url(source)
    }

    fn warnings(&self) -> Vec<String> {
        self.warnings.clone()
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
        .route("/engine/", get(|| async { asset(PAGE, "text/html; charset=utf-8") }))
        .route("/engine/main.js", get(|| async { asset(MAIN, "text/javascript") }))
        .route("/engine/worker.js", get(|| async { asset(WORKER, "text/javascript") }))
        .route("/engine/pandoc.wasm", get(wasm))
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

async fn answer(State(state): State<Arc<AppState>>, UrlPath(id): UrlPath<u64>, body: Bytes) -> Response {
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
        Some(bytes) => ([(header::CONTENT_TYPE, "application/wasm")], bytes.to_vec()).into_response(),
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
