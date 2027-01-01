//! A library's plugins, served (DESIGN, "Plugins"): `panda-plugins` says
//! which packages they are, the core which of them the person allowed on
//! this device; here they are fetched, when the person asks and never
//! otherwise, and their filters handed to the page, which runs them in its
//! sealed frame.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use panda_core::allowed::{self, Allowed};
use panda_core::protocol::{
    Answer, ErrorCode, Message, Plugin, PluginOffer, PluginState, Plugins, Request,
};
use panda_core::render::api_version;
use panda_core::settings::{read_own, write_own};
use panda_plugins::lock::{self, INDEX_MAX, Index, Lock, Locked};
use panda_plugins::manifest::{self, Manifest};
use panda_plugins::package::{self, Kind};
use panda_plugins::store::{Sha, Store};
use serde_json::{Value, json};

use crate::AppState;
use crate::docs::{Docs, Refusal, Shared};
use crate::https::REQUEST_TIME;

/// The store's folder in the data folder.
const STORE: &str = "plugins";

/// How long a package is kept that no library asked for: it can be fetched
/// again.
const KEPT: Duration = Duration::from_secs(90 * 24 * 3600);

/// Where prefix.dev has its channels, and the API that describes them; the
/// most read of its answer, and how long that is waited for.
const PREFIX: &str = "https://prefix.dev/";
const SUMMARIES_MAX: usize = 1 << 20;
const SUMMARIES_TIME: Duration = Duration::from_secs(5);

const MANIFEST: &str = "pixi.toml";
const LOCK: &str = "pixi.lock";

type Fetched = Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send>>;
/// The bytes at an address (for the JSON posted there, if any), at most so
/// many.
pub type Get = Box<dyn Fn(String, Option<String>, usize) -> Fetched + Send + Sync>;

/// The plugins as they are now.
#[derive(Default)]
pub struct Now {
    told: Plugins,
    /// The filters that every note goes through, each `SHA256/NAME`.
    pub run: Vec<String>,
}

/// When the files behind [`Now`] were last written, and their sizes.
type Stamp = [Option<(SystemTime, u64)>; 4];

pub struct Library {
    /// The device's data folder, for all libraries.
    data: PathBuf,
    store: Store,
    /// (without a stamp: what was not read, to be tried again)
    now: Mutex<Option<(Option<Stamp>, Arc<Now>)>>,
    /// One change at a time.
    changing: tokio::sync::Mutex<()>,
    get: OnceLock<Get>,
    /// Told when what notes go through is another: the open ones are shown
    /// again.
    changed: Box<dyn Fn() + Send + Sync>,
}

fn refused(why: impl ToString) -> Refusal {
    (ErrorCode::Plugin, why.to_string())
}

/// `f` off the async threads.
async fn off<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    tokio::task::spawn_blocking(f)
        .await
        .unwrap_or_else(|_| Err(refused("The request stopped.")))
}

/// What the library asks for, as its two files have it.
struct Asked {
    text: Option<String>,
    manifest: Manifest,
    lock: Option<Lock>,
}

/// Why they cannot be told. `unread`: a file was not read (iCloud Drive
/// has not fetched it, say), which another try may do; else it is not
/// understood, until it is changed.
struct Cannot {
    why: String,
    unread: bool,
}

impl From<String> for Cannot {
    fn from(why: String) -> Self {
        Cannot { why, unread: false }
    }
}

impl std::fmt::Display for Cannot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

fn asked(shared: &Shared) -> Result<Asked, Cannot> {
    let read = |name: &str| {
        read_own(shared.library.root(), name, shared.library.coordinated()).map_err(|e| Cannot {
            why: format!(".panda/{name}: {e}"),
            unread: true,
        })
    };
    let text = read(MANIFEST)?;
    let manifest = match &text {
        Some(t) => Manifest::read(t)?,
        None => Manifest {
            channels: vec![panda_plugins::CHANNEL.into()],
            wants: Vec::new(),
            foreign: None,
        },
    };
    let lock = match text {
        Some(_) => read(LOCK)?.map(|t| Lock::read(&t)).transpose()?,
        None => None,
    };
    Ok(Asked {
        text,
        manifest,
        lock,
    })
}

/// The filters that Panda can run of a package, by their names; else why
/// it has none.
fn runnable(bytes: &[u8]) -> Result<Vec<package::Filter>, String> {
    let all = package::filters(bytes)?;
    if all.is_empty() {
        return Err("it has no pandoc filter in it".into());
    }
    let wasm: Vec<_> = all.into_iter().filter(|f| f.kind == Kind::Wasm).collect();
    match wasm.is_empty() {
        true => Err("its filter is in Lua, which Panda cannot run yet".into()),
        false => Ok(wasm),
    }
}

impl Library {
    pub fn new(data: &Path, changed: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            data: data.to_path_buf(),
            store: Store::new(data.join(STORE)),
            now: Mutex::new(None),
            changing: tokio::sync::Mutex::new(()),
            get: OnceLock::new(),
            changed: Box::new(changed),
        }
    }

    /// Fetches with `get` instead of over the network (the tests).
    pub fn fetch_with(&self, get: Get) {
        let _ = self.get.set(get);
    }

    async fn get(&self, url: String, max: usize) -> Result<Vec<u8>, Refusal> {
        match self.get.get() {
            Some(get) => get(url, None, max).await,
            None => {
                (crate::https::get(&url, None, max, REQUEST_TIME).await).map_err(|e| e.to_string())
            }
        }
        .map_err(refused)
    }

    fn stamp(&self, shared: &Shared) -> Stamp {
        let panda = shared.library.root().join(".panda");
        [
            panda.join(MANIFEST),
            panda.join(LOCK),
            self.data.join(allowed::ALLOWED_FILE),
            self.data.join(STORE),
        ]
        .map(|p| {
            let m = std::fs::metadata(p).ok()?;
            Some((m.modified().ok()?, m.len()))
        })
    }

    /// The plugins now: read again when a file behind them changed, whoever
    /// changed it, and then every page is told, and the open notes are
    /// shown again. Off the async threads, no document's state held.
    pub fn now(&self, shared: &Shared) -> Arc<Now> {
        let stamp = self.stamp(shared);
        let mut kept = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((s, now)) = &*kept
            && *s == Some(stamp)
        {
            return now.clone();
        }
        // (no `pixi.toml`, as in most libraries: nothing is read, which a
        // file coordinator would be asked for)
        let (now, unread) = match stamp[0] {
            None => (Now::default(), false),
            Some(_) => self.read(shared),
        };
        let now = Arc::new(now);
        let was = kept.replace(((!unread).then_some(stamp), now.clone()));
        drop(kept);
        if let Some((_, was)) = was {
            if was.told != now.told {
                shared.tell_all(&Message::Plugins(now.told.clone()));
            }
            if was.run != now.run {
                (self.changed)();
            }
        }
        now
    }

    /// (and whether they could not be read)
    fn read(&self, shared: &Shared) -> (Now, bool) {
        match asked(shared) {
            Ok(a) => (self.of(&a), false),
            Err(Cannot { why, unread }) => {
                let told = Plugins {
                    fixed: why.clone(),
                    note: why,
                    ..Plugins::default()
                };
                (
                    Now {
                        told,
                        run: Vec::new(),
                    },
                    unread,
                )
            }
        }
    }

    fn of(&self, a: &Asked) -> Now {
        let mut told = Plugins::default();
        let none = |told| Now {
            told,
            run: Vec::new(),
        };
        if let Some(what) = &a.manifest.foreign {
            told.fixed = format!(
                "pixi.toml has {what}, which Panda does not change: use pixi to add or remove \
                 plugins."
            );
        }
        if a.manifest.wants.is_empty() {
            return none(told);
        }
        let Some(lock) = &a.lock else {
            told.note = "The plugins were not chosen yet: there is no .panda/pixi.lock. Update \
                         them, or run pixi lock."
                .into();
            return none(told);
        };
        if let Err(why) = lock.agrees(&a.manifest, &api_version()) {
            told.note = format!("The plugins are not used: {why}. Update them, or run pixi lock.");
            return none(told);
        }
        let allowed = allowed::all(&self.data).unwrap_or_else(|why| {
            told.note = why;
            Vec::new()
        });
        let mut run = Vec::new();
        for p in wanted(&a.manifest, lock) {
            let bytes = self.store.get(&p.sha);
            let about = bytes
                .as_deref()
                .and_then(|b| package::about(b).ok())
                .unwrap_or_default();
            let (state, why) = if !allowed.iter().any(|a| a == p.sha.as_str()) {
                (PluginState::NotAllowed, String::new())
            } else {
                match bytes.as_deref().map(runnable) {
                    None => (PluginState::Missing, String::new()),
                    Some(Err(why)) => (PluginState::Unusable, why),
                    Some(Ok(filters)) => {
                        run.extend(
                            filters
                                .iter()
                                .map(|f| format!("{}/{}", p.sha.as_str(), f.name)),
                        );
                        (PluginState::On, String::new())
                    }
                }
            };
            told.plugins.push(Plugin {
                name: p.name,
                version: p.version,
                sha256: p.sha.as_str().into(),
                from: p.url,
                state,
                why,
                summary: about.summary,
                home: about.home,
                licence: about.licence,
            });
        }
        Now { told, run }
    }

    /// Answers a request for or of the plugins.
    pub async fn answer(
        self: &Arc<Self>,
        docs: &Arc<Docs>,
        request: Request,
    ) -> Result<Answer, Refusal> {
        if matches!(request, Request::PluginsOffered { .. }) {
            let offered = self.offered(docs).await?;
            return Ok(Answer::PluginsOffered { offered });
        }
        if !matches!(request, Request::Plugins { .. }) {
            let _one = self.changing.lock().await;
            let done = self.change(docs, request).await;
            // (told whatever came of it: a package may be here now)
            let (me, d) = (self.clone(), docs.clone());
            off(move || {
                me.now(d.shared());
                Ok(())
            })
            .await?;
            done?;
        }
        let (me, d) = (self.clone(), docs.clone());
        off(move || Ok(Answer::Plugins(me.now(d.shared()).told.clone()))).await
    }

    async fn asked(&self, docs: &Arc<Docs>) -> Result<Asked, Refusal> {
        let d = docs.clone();
        off(move || asked(d.shared()).map_err(refused)).await
    }

    async fn indexes(&self, channels: &[String]) -> Result<Vec<Index>, Refusal> {
        let mut out = Vec::new();
        for c in channels {
            let json = self.get(lock::index_url(c), INDEX_MAX).await?;
            let c = c.clone();
            out.push(off(move || Index::read(&c, &json).map_err(refused)).await?);
        }
        Ok(out)
    }

    /// What a channel's packages say of themselves, by their names. A
    /// channel's index does not have it; prefix.dev, which has
    /// pandoc-forge, answers it apart. Nothing where it does not.
    async fn summaries(&self, channel: &str) -> HashMap<String, String> {
        let Some(name) = channel.strip_prefix(PREFIX) else {
            return HashMap::new();
        };
        let ask = json!({"variables": {"channel": name}, "query": "query($channel: String!) { \
            channel(name: $channel) { packages(limit: 200) { page { name summary } } } }"});
        let (url, ask) = (format!("{PREFIX}api/graphql"), ask.to_string());
        let asked = async {
            match self.get.get() {
                Some(get) => get(url, Some(ask), SUMMARIES_MAX).await,
                None => (crate::https::get(&url, Some(&ask), SUMMARIES_MAX, REQUEST_TIME).await)
                    .map_err(|e| e.to_string()),
            }
        };
        let Ok(Ok(bytes)) = tokio::time::timeout(SUMMARIES_TIME, asked).await else {
            return HashMap::new();
        };
        let said: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        (said["data"]["channel"]["packages"]["page"]
            .as_array()
            .into_iter()
            .flatten())
        .filter_map(|p| Some((p["name"].as_str()?.into(), p["summary"].as_str()?.into())))
        .collect()
    }

    async fn offered(&self, docs: &Arc<Docs>) -> Result<Vec<PluginOffer>, Refusal> {
        let channels = self.asked(docs).await?.manifest.channels;
        let indexes = self.indexes(&channels).await?;
        let mut said = HashMap::new();
        for c in &channels {
            said.extend(self.summaries(c).await);
        }
        off(move || {
            let offers = lock::offers(&channels, &indexes, &api_version());
            Ok(offers
                .into_iter()
                .map(|o| PluginOffer {
                    summary: said.remove(&o.locked.name).unwrap_or_default(),
                    name: o.locked.name,
                    version: o.locked.version,
                })
                .collect())
        })
        .await
    }

    async fn change(self: &Arc<Self>, docs: &Arc<Docs>, request: Request) -> Result<(), Refusal> {
        if let Request::PluginAllow {
            sha256, allowed, ..
        } = request
        {
            return self.allow(docs, &sha256, allowed).await;
        }
        docs.shared().writable()?;
        let before = self.asked(docs).await?;
        let (text, added) = match &request {
            Request::PluginAdd { name, .. } => (
                manifest::with(before.text.as_deref(), name, "*").map_err(refused)?,
                Some(name.clone()),
            ),
            Request::PluginRemove { name, .. } => {
                let Some(text) = &before.text else {
                    return Ok(());
                };
                let text = manifest::without(text, name).map_err(refused)?;
                return self.remove(docs, before, text).await;
            }
            _ => match &before.text {
                Some(text) => (text.clone(), None),
                None => return Ok(()),
            },
        };
        let manifest = Manifest::read(&text).map_err(refused)?;
        if let (None, Some(what)) = (&added, &manifest.foreign) {
            return Err(refused(format!(
                "pixi.toml has {what}, which Panda does not change: use pixi update"
            )));
        }
        let indexes = self.indexes(&manifest.channels).await?;
        let (manifest, lock, now, was) = off(move || {
            let keep = before.lock.as_ref().filter(|_| added.is_some());
            let lock = lock::resolve(&manifest, &indexes, keep, &api_version()).map_err(refused)?;
            let was = match &before.lock {
                Some(l) => wanted(&before.manifest, l),
                None => Vec::new(),
            };
            let now = wanted(&manifest, &lock);
            Ok((manifest, lock, (now, added), was))
        })
        .await?;
        let (now, added) = now;

        // what the person asks for here is allowed by that: the one added,
        // and the next version of one that was allowed, where it comes from
        // Panda's own channel (a stranger's library names its channels)
        let ours = format!("{}/", panda_plugins::CHANNEL);
        let data = self.data.clone();
        let allowed = off(move || Ok(allowed::all(&data).unwrap_or_default())).await?;
        let mut new = Vec::new();
        for p in now {
            let old = was.iter().find(|w| w.name == p.name);
            let theirs = added.as_ref() == Some(&p.name)
                || p.url.starts_with(&ours)
                    && old.is_some_and(|o| {
                        o.sha != p.sha && allowed.iter().any(|a| a == o.sha.as_str())
                    });
            if theirs {
                self.fetch(&p).await?;
                new.push(p);
            }
        }
        let (me, docs) = (self.clone(), docs.clone());
        off(move || {
            me.set_allowed(&new, true)?;
            // (the lock file first: with it alone, what the library asked
            // for before still holds)
            let lock = lock.write(&manifest).map_err(refused)?;
            write(docs.shared(), LOCK, &lock)?;
            if before.text.as_deref() != Some(&text) {
                write(docs.shared(), MANIFEST, &text)?;
            }
            me.store.sweep(KEPT);
            Ok(())
        })
        .await
    }

    async fn remove(&self, docs: &Arc<Docs>, before: Asked, text: String) -> Result<(), Refusal> {
        let docs = docs.clone();
        off(move || {
            let manifest = Manifest::read(&text).map_err(refused)?;
            let lock = match &before.lock {
                Some(l) => Some(
                    l.less(&manifest, &api_version())
                        .and_then(|l| l.write(&manifest))
                        .map_err(refused)?,
                ),
                None => None,
            };
            write(docs.shared(), MANIFEST, &text)?;
            match lock {
                Some(l) => write(docs.shared(), LOCK, &l),
                None => Ok(()),
            }
        })
        .await
    }

    async fn allow(
        self: &Arc<Self>,
        docs: &Arc<Docs>,
        sha: &str,
        allowed: bool,
    ) -> Result<(), Refusal> {
        let a = self.asked(docs).await?;
        let plugin = a
            .lock
            .iter()
            .flat_map(|l| wanted(&a.manifest, l))
            .find(|p| p.sha.as_str() == sha)
            .ok_or_else(|| refused("This library has no such plugin any more."))?;
        if allowed {
            self.fetch(&plugin).await?;
        }
        let me = self.clone();
        off(move || me.set_allowed(&[plugin], allowed)).await
    }

    fn set_allowed(&self, plugins: &[Locked], allowed: bool) -> Result<(), Refusal> {
        if plugins.is_empty() {
            return Ok(());
        }
        let list: Vec<Allowed> = plugins
            .iter()
            .map(|p| Allowed {
                sha256: p.sha.as_str().into(),
                name: p.name.clone(),
                version: p.version.clone(),
            })
            .collect();
        allowed::set(&self.data, &list, allowed).map_err(|e| (ErrorCode::Io, e.to_string()))
    }

    /// The package in the store, fetched if it is not there; refused when
    /// Panda could run nothing of it.
    async fn fetch(self: &Arc<Self>, p: &Locked) -> Result<(), Refusal> {
        let (me, sha) = (self.clone(), p.sha.clone());
        let here = off(move || Ok(me.store.get(&sha))).await?;
        let had = here.is_some();
        let bytes = match here {
            Some(b) => b,
            None => self.get(p.url.clone(), package::MAX).await?,
        };
        let (me, sha, name) = (self.clone(), p.sha.clone(), p.name.clone());
        off(move || {
            let said = |why: String| refused(format!("{name} cannot be used: {why}."));
            // (what was meant, before anything reads it)
            if Sha::of(&bytes) != sha {
                return Err(said("what came is not the package that was meant".into()));
            }
            runnable(&bytes).map_err(said)?;
            match had {
                true => Ok(()),
                false => me.store.put(&sha, &bytes).map_err(refused),
            }
        })
        .await
    }

    /// A filter that notes go through now, by its place in [`Now::run`].
    fn filter(&self, shared: &Shared, sha: &str, name: &str) -> Option<Vec<u8>> {
        let runs = format!("{sha}/{name}");
        if !self.now(shared).run.contains(&runs) {
            return None;
        }
        let filters = runnable(&self.store.get(&Sha::parse(sha)?)?).ok()?;
        filters
            .into_iter()
            .find(|f| f.name == name)
            .map(|f| f.bytes)
    }
}

/// The packages that `manifest` names itself, in its order: the others are
/// there for them.
fn wanted(manifest: &Manifest, lock: &Lock) -> Vec<Locked> {
    let all = lock.packages();
    manifest
        .wants
        .iter()
        .filter_map(|(name, _)| all.iter().find(|p| p.name == *name).cloned())
        .collect()
}

fn write(shared: &Shared, name: &str, text: &str) -> Result<(), Refusal> {
    write_own(
        shared.library.root(),
        name,
        text,
        shared.library.coordinated(),
    )
    .map_err(|e| (ErrorCode::Io, format!(".panda/{name}: {e}")))
}

/// `GET /plugin/SHA256/NAME`: the filter `NAME` of the library's plugin of
/// that digest, when notes go through it now, to the page itself.
pub async fn filter(
    State(state): State<Arc<AppState>>,
    UrlPath((sha, name)): UrlPath<(String, String)>,
    headers: HeaderMap,
) -> Response {
    if headers
        .get("sec-fetch-site")
        .is_some_and(|v| v.as_bytes() != b"same-origin")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let made = tokio::task::spawn_blocking(move || {
        let shared = state.docs.shared();
        shared.plugins.get()?.filter(shared, &sha, &name)
    });
    let Some(bytes) = made.await.ok().flatten() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut res = axum::body::Body::from(bytes).into_response();
    let h = res.headers_mut();
    for (name, value) in [
        (header::CONTENT_TYPE, "application/octet-stream"),
        (header::CONTENT_SECURITY_POLICY, crate::LIBRARY_CSP),
        // (its address names its bytes)
        (
            header::CACHE_CONTROL,
            "private, max-age=31536000, immutable",
        ),
    ] {
        h.insert(name, HeaderValue::from_static(value));
    }
    res
}
