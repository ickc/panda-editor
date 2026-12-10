//! The Site view (DESIGN.md, "The Site view"): a note of a para site shown
//! as para builds its page, beside the preview, in a sealed frame. Built
//! only with the `site` feature (it links libpandoc through parasite).
//!
//! - **Finding the site** ([`site_of`]): the nearest folder at or above the
//!   note, within the library, that holds `parasite.toml`; looked for when
//!   the note is opened and when its Site view starts, nothing watched.
//! - **Opening it** ([`Sites`]): once per site, lazily, on a blocking
//!   thread, with the library's trust as para's; again when the editor
//!   saves the site's `parasite.toml` or another file of the site that is
//!   not a note, and when the library's trust changes. Its cache is in
//!   Panda's data folder; its output is a folder of that cache that is
//!   never written: the wrapper ([`Pages`]) has no `build` and no `update`.
//! - **Rendering** ([`View`]): the open note's text now, on a blocking
//!   thread, when the view starts and after each pause in typing
//!   ([`SITE_PAUSE`]); one render at a time per site, the newest text of
//!   each view waiting and the older dropped, a result already overtaken
//!   dropped, a render past [`SITE_TIME`] said in words (its page shown
//!   if it ends before a newer text).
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
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, Weak};
use std::time::Duration;

use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use panda_core::protocol::{ErrorCode, Message};
use panda_core::{Kind, Library};
use sha2::{Digest, Sha256};

use crate::AppState;
use crate::docs::{ConnId, Doc, Outbox, RENDERED_MAX, Refusal, Shared};

/// How long typing must pause before the Site view's page is made again:
/// 500 ms after the last change (from
/// `Site::preview` timed on nine sites under load: site medians
/// 21 to 158 ms trusted, 104 to 353 ms untrusted, the worst page 2.2 s;
/// DESIGN, "The Site view", the table). One render at a time per site,
/// the newest text winning, makes a slow page throttle itself.
pub const SITE_PAUSE: Duration = Duration::from_millis(500);

/// How long one page may take before the person is told it is slow: 10 s,
/// five times the worst page seen under load (the same measurement). The
/// render itself cannot be stopped (parasite has no way to): the site's
/// next render waits for it, and its page is shown when it ends unless a
/// newer text came meanwhile.
pub const SITE_TIME: Duration = Duration::from_secs(10);

/// The most a page sent to a page may be, as for the preview.
pub const SITE_MAX: usize = RENDERED_MAX;

/// What the person is told of a render past the limit.
fn too_slow() -> String {
    format!(
        "The site’s page is taking longer than {} s to make: the last page made is shown until \
         it ends. (A filter of the site may be slow, or stuck; the first page in a restricted \
         library may take a minute.)",
        SITE_TIME.as_secs()
    )
}

/// The name of a para site's config, in its folder.
pub const CONFIG: &str = "parasite.toml";

/// The para site a library's file is in: the nearest folder at or above
/// it, within the library, that holds `parasite.toml`, as a path from the
/// library's root (`""`: the root). `None` for a file opened alone or one
/// outside the root (the person's own files).
pub fn site_of(library: &Library, file: &Path) -> Option<String> {
    if library.lone().is_some() {
        return None;
    }
    let root = library.root();
    let rel = file.strip_prefix(root).ok()?;
    let mut dir = rel.parent();
    while let Some(d) = dir {
        if root.join(d).join(CONFIG).is_file() {
            let names: Option<Vec<&str>> = d.components().map(|c| c.as_os_str().to_str()).collect();
            return Some(names?.join("/"));
        }
        dir = d.parent();
    }
    None
}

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

/// What the Site view may ask of an opened site. Never a build or an
/// update: the editor writes nothing of a site's output (DESIGN, "The Site
/// view").
pub trait Pages: Send + Sync {
    /// The page of `source` (from the site's folder) made from `text`.
    fn preview(&self, source: &Path, text: &str) -> Result<Vec<u8>, String>;
    /// What `url` (from the output's root) is, with no build having run.
    fn resource(&self, url: &str) -> Option<Resource>;
    /// The address of `source`'s page, from the output's root.
    fn page_url(&self, source: &Path) -> Option<String>;
    /// What opening the site left out, and why.
    fn warnings(&self) -> Vec<String>;
}

/// How a site is opened: parasite's in the build, a made-up one in tests.
pub trait Opener: Send + Sync {
    /// The site in `root`, as `trusted` says, its cache in `cache`.
    fn open(&self, root: &Path, trusted: bool, cache: &Path) -> Result<Arc<dyn Pages>, String>;
}

/// parasite's: `Site::open` with the library's trust as para's, its cache
/// in Panda's data folder and its output a folder of that cache, never
/// written (only [`Pages`]' four calls are ever made).
struct Para;

/// An opened site, and only what the Site view may do with it.
struct ParaSite(parasite::Site);

impl Opener for Para {
    fn open(&self, root: &Path, trusted: bool, cache: &Path) -> Result<Arc<dyn Pages>, String> {
        let trust = match trusted {
            true => parasite::Trust::Trusted,
            false => parasite::Trust::Untrusted,
        };
        let options = parasite::Options {
            output: Some(cache.join("output-never-written")),
            cache: Some(cache.join("cache")),
            config: None,
        };
        parasite::Site::open(root, trust, options)
            .map(|s| Arc::new(ParaSite(s)) as Arc<dyn Pages>)
            .map_err(|e| e.to_string())
    }
}

impl Pages for ParaSite {
    fn preview(&self, source: &Path, text: &str) -> Result<Vec<u8>, String> {
        self.0.preview(source, text).map_err(|e| e.to_string())
    }

    fn resource(&self, url: &str) -> Option<Resource> {
        Some(match self.0.resource(url)? {
            parasite::Resource::Bytes { bytes } => Resource::Bytes(bytes),
            parasite::Resource::File(p) => Resource::File(p),
            parasite::Resource::Page(p) => Resource::Page(p),
        })
    }

    fn page_url(&self, source: &Path) -> Option<String> {
        self.0.page_url(source)
    }

    fn warnings(&self) -> Vec<String> {
        self.0.warnings().to_vec()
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
    opener: RwLock<Arc<dyn Opener>>,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    /// The live capabilities, each its view's.
    caps: Mutex<HashMap<String, Arc<View>>>,
    /// The runtime, for the work handed on from a blocking thread.
    runtime: Mutex<Option<tokio::runtime::Handle>>,
    /// [`SITE_TIME`], but in the tests.
    limit: Mutex<Duration>,
}

/// One site of the library: its opened state, and the renders waiting.
struct Slot {
    /// Its folder in the library (`""`: the root), and on disk.
    rel: String,
    root: PathBuf,
    state: Mutex<SlotState>,
}

#[derive(Default)]
struct SlotState {
    /// The site as opened, and the trust it was opened with.
    opened: Option<Opened>,
    /// How many times it was opened: a view is told the warnings of each.
    opens: u64,
    /// A render (with an opening) is running, past the limit or not: the
    /// next waits for it.
    busy: bool,
    /// The newest render each view waits for (one each: the newest text
    /// wins).
    waiting: Vec<Job>,
}

#[derive(Clone)]
struct Opened {
    trusted: bool,
    pages: Arc<dyn Pages>,
    open: u64,
}

/// A page to make: a view's text of a version.
struct Job {
    view: Arc<View>,
    version: u64,
    text: String,
    source: PathBuf,
}

/// What a render gives.
struct Made {
    view: Arc<View>,
    version: u64,
    trusted: bool,
    url: String,
    page: Result<String, String>,
    warnings: Option<Vec<String>>,
}

/// A connection's Site view of one note.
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
        Arc::new(Sites {
            shared,
            cache,
            opener: RwLock::new(Arc::new(Para)),
            slots: Mutex::new(HashMap::new()),
            caps: Mutex::new(HashMap::new()),
            runtime: Mutex::new(None),
            limit: Mutex::new(SITE_TIME),
        })
    }

    /// Sites opened by `opener` from now on (the tests' made-up sites).
    #[doc(hidden)]
    pub fn set_opener(&self, opener: Arc<dyn Opener>) {
        *self.opener.write().unwrap_or_else(|e| e.into_inner()) = opener;
        for slot in lock(&self.slots).values() {
            lock(&slot.state).opened = None;
        }
    }

    /// A render said to be slow after `limit` (the tests': [`SITE_TIME`]
    /// is 10 s).
    #[doc(hidden)]
    pub fn set_time_limit(&self, limit: Duration) {
        *lock(&self.limit) = limit;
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
        if doc.kind() != Kind::Markdown {
            return refuse(
                "The Site view shows notes: a notebook’s or another file’s page is not shown \
                 there yet.",
            );
        }
        let Some(rel) = site_of(&self.shared.library, &doc.file()) else {
            return refuse(
                "This note is in no para site: no folder at or above it, within the library, \
                 has a parasite.toml.",
            );
        };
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
                    })
                })
                .clone()
        };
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
        });
        lock(&self.caps).insert(token, view.clone());
        if let Some(h) = lock(&self.runtime).clone() {
            h.spawn(view.clone().follow());
        }
        Ok((ViewHandle(view), rel))
    }

    /// A save of the editor's wrote `file`: a site whose config it is, or
    /// another file of whose (a theme's template, a sidebar's file, its
    /// metadata) that is not a note, is opened again, and its views' pages
    /// made again. (Nothing on disk is watched: DESIGN, "The Site view".)
    pub fn saved(&self, file: &Path) {
        let note = file
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| panda_core::library::is_markdown(&format!("x.{e}")) || e == "ipynb");
        let slots: Vec<Arc<Slot>> = lock(&self.slots).values().cloned().collect();
        for slot in slots {
            let config =
                file.file_name().is_some_and(|n| n == CONFIG) && file.parent() == Some(&slot.root);
            if !(config || (!note && file.starts_with(&slot.root))) {
                continue;
            }
            lock(&slot.state).opened = None;
            let views: Vec<Arc<View>> = lock(&self.caps)
                .values()
                .filter(|v| Arc::ptr_eq(&v.slot, &slot))
                .cloned()
                .collect();
            for v in views {
                v.ask(true);
            }
        }
    }

    fn cache_of(&self, slot: &Slot) -> PathBuf {
        let id = hex(&Sha256::digest(slot.rel.as_bytes()));
        self.cache.clone().unwrap_or_default().join(&id[..16])
    }

    fn opener(&self) -> Arc<dyn Opener> {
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
        drop(s);
        let (done, result) = tokio::sync::oneshot::channel();
        let (slot, sites2, view) = (self.clone(), sites.clone(), job.view.clone());
        let version = job.version;
        let limit = *lock(&sites.limit);
        sites.spawn_blocking(move || {
            let made = slot.render(&sites2, opened, job);
            // (overtaken: a newer text of the same view waits; seen before
            // the next render takes it)
            let mut s = lock(&slot.state);
            let stale = s.waiting.iter().any(|j| Arc::ptr_eq(&j.view, &made.view));
            let _ = done.send((made, stale));
            s.busy = false;
            slot.next(&sites2, s);
        });
        sites.spawn(async move {
            let mut result = result;
            let got = match tokio::time::timeout(limit, &mut result).await {
                Ok(got) => got,
                Err(_) => {
                    // said, and still awaited: a page that ends late is
                    // shown if nothing newer came meanwhile (the first
                    // untrusted page of a process, which compiles
                    // libpandoc.wasm, takes longer than the limit when
                    // wasmtime's cache is cold)
                    view.slow(version);
                    result.await
                }
            };
            if let Ok((made, false)) = got {
                view.deliver(made);
            }
        });
    }

    /// Makes `job`'s page (on a blocking thread), opening the site first
    /// with the library's trust now if it is not open with it.
    fn render(&self, sites: &Arc<Sites>, opened: Option<Opened>, job: Job) -> Made {
        let trusted = sites.shared.trust_now().0.trusted;
        let opened = match opened.filter(|o| o.trusted == trusted) {
            Some(o) => o,
            None => {
                job.view.opening(job.version);
                let cache = sites.cache_of(self);
                let made = std::fs::create_dir_all(&cache)
                    .map_err(|e| format!("{}: {e}", cache.display()))
                    .and_then(|()| sites.opener().open(&self.root, trusted, &cache));
                match made {
                    Ok(pages) => {
                        let mut s = lock(&self.state);
                        s.opens += 1;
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
                            page: Err(why),
                            warnings: None,
                        };
                    }
                }
            }
        };
        let warnings = (job.view.told.swap(opened.open, Ordering::SeqCst) != opened.open)
            .then(|| opened.pages.warnings());
        let url = opened.pages.page_url(&job.source).unwrap_or_default();
        let page = opened
            .pages
            .preview(&job.source, &job.text)
            .map(|b| String::from_utf8_lossy(&b).into_owned());
        Made {
            view: job.view.clone(),
            version: job.version,
            trusted,
            url,
            page,
            warnings,
        }
    }

    /// The site as opened now, if with `trusted`.
    fn pages(&self, trusted: bool) -> Option<Arc<dyn Pages>> {
        lock(&self.state)
            .opened
            .as_ref()
            .filter(|o| o.trusted == trusted)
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
        let Some(path) = self.path() else { return };
        let (frame, url) = {
            let c = lock(&self.cap);
            (
                View::frame(&c.token),
                c.page.as_ref().map(|p| p.0.clone()).unwrap_or_default(),
            )
        };
        let mut m = SitePage {
            path,
            version,
            frame,
            url,
            html: None,
            failed: None,
            slow: false,
            opening: false,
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
            opening: m.opening,
            warnings: m.warnings,
        });
    }

    /// Hands the text now to a render; unless `again`, only when it is not
    /// the version asked for last.
    fn ask(self: &Arc<View>, again: bool) {
        if self.ended.load(Ordering::SeqCst) {
            return;
        }
        let Some(sites) = self.sites.upgrade() else {
            return;
        };
        let Some((version, text)) = self.doc.text_now() else {
            return self.send(0, |m| {
                m.failed = Some("The note was closed.".into());
            });
        };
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

    /// Follows the note: a page now, then one after each pause in its
    /// changes, and one when the library's trust changes.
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
                    // a pause: no change for SITE_PAUSE
                    loop {
                        tokio::select! {
                            () = self.end.notified() => return,
                            () = tokio::time::sleep(SITE_PAUSE) => break,
                            r = changes.changed() => if r.is_err() { return },
                        }
                    }
                    again = false;
                }
                r = trust.changed() => {
                    if r.is_err() {
                        return;
                    }
                    // the frame's capability ends at once (it was made
                    // under the other policy); the page made again
                    let trusted = *trust.borrow_and_update();
                    if lock(&self.cap).trusted != trusted {
                        self.rotate(trusted);
                    }
                    again = true;
                }
            }
        }
    }

    fn opening(&self, version: u64) {
        self.send(version, |m| m.opening = true);
    }

    /// A render's result (not overtaken), unless the view ended.
    fn deliver(self: &Arc<View>, made: Made) {
        if self.ended.load(Ordering::SeqCst) {
            return;
        }
        // (the library's trust changed: a new capability, so that the
        // frame is loaded again under the new policy)
        if lock(&self.cap).trusted != made.trusted {
            self.rotate(made.trusted);
        }
        let version = made.version;
        let warnings = made.warnings;
        match made.page {
            Ok(html) if html.len() > SITE_MAX => self.send(version, |m| {
                m.failed = Some(format!(
                    "The site’s page is too large to show ({} MB, up to {} MB).",
                    html.len() >> 20,
                    SITE_MAX >> 20
                ));
                m.warnings = warnings;
            }),
            Ok(html) => {
                lock(&self.cap).page = Some((made.url, Arc::new(html.clone())));
                self.send(version, |m| {
                    m.html = Some(html);
                    m.warnings = warnings;
                });
            }
            Err(why) => self.send(version, |m| {
                m.failed = Some(why);
                m.warnings = warnings;
            }),
        }
    }

    fn slow(&self, version: u64) {
        if self.ended.load(Ordering::SeqCst) {
            return;
        }
        self.send(version, |m| {
            m.failed = Some(too_slow());
            m.slow = true;
        });
    }

    /// A new capability for this view, the old one ended.
    fn rotate(&self, trusted: bool) {
        let Some(sites) = self.sites.upgrade() else {
            return;
        };
        let Some(new) = token() else { return };
        let mut caps = lock(&sites.caps);
        let mut c = lock(&self.cap);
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
        if let Some(sites) = self.sites.upgrade() {
            let token = lock(&self.cap).token.clone();
            lock(&sites.caps).remove(&token);
        }
        lock(&self.slot.state)
            .waiting
            .retain(|j| !std::ptr::eq(Arc::as_ptr(&j.view), self));
        self.end.notify_one();
    }

    /// `site-link`: the note whose page `url` (from the frame's address)
    /// is, from the library's root; `""` for anything else.
    pub fn link(&self, url: &str) -> String {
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

/// A `site-page` being made.
struct SitePage {
    path: String,
    version: u64,
    frame: String,
    url: String,
    html: Option<String>,
    failed: Option<String>,
    slow: bool,
    opening: bool,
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
/// view", "The frame's script"): admitted by its hash in a restricted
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
             object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'"
        ),
        // as the live site would: the page's own scripts, inline too, and
        // other hosts over https; still no origin of the editor's
        true => format!(
            "sandbox allow-scripts; default-src 'none'; script-src {own} 'unsafe-inline' https:; \
             style-src {own} 'unsafe-inline' https:; img-src {own} data: https:; \
             font-src {own} data: https:; media-src {own} https:; connect-src {own} https:; \
             frame-src https:; worker-src 'none'; object-src 'none'; base-uri 'none'; \
             form-action 'none'; frame-ancestors 'self'"
        ),
    }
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
            let Some(host) = host(&headers) else {
                return StatusCode::FORBIDDEN.into_response();
            };
            let own = format!("http://{host}/site/{cap}/ https://{host}/site/{cap}/");
            let mut res = with_script(&html).into_response();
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
            return res;
        }
    }
    let Some(pages) = view.slot.pages(trusted) else {
        return not_found();
    };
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
                let real = p.canonicalize().ok()?;
                let inside = roots
                    .iter()
                    .any(|r| r.canonicalize().is_ok_and(|r| real.starts_with(r)));
                if !trusted && !inside || !real.is_file() {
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
        Some(Err(file)) => crate::file_response(&file, None).await,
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
