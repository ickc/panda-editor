//! One WebSocket connection speaking protocol 0 (DESIGN.md). Requests are
//! handled one at a time, in order; whatever a client sends, the answer is
//! a message, never a panic.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::ws::{Message as WsMessage, WebSocket};
use futures_util::{SinkExt, StreamExt};
use panda_core::protocol::{self, Answer, ErrorCode, Message, PROTOCOL, Request};
use panda_core::{memory, style};

use crate::AppState;
use crate::docs::{ConnId, Doc, Outbox, Refusal};
#[cfg(feature = "site-view")]
use crate::site::Link;

/// What a build without the Site view answers its requests with.
#[cfg(not(feature = "site-view"))]
const NO_SITE: &str = "This build of Panda has no Site view.";

struct Conn {
    id: ConnId,
    state: Arc<AppState>,
    tx: Outbox,
    greeted: bool,
    /// The documents this connection follows (each knows the name it is
    /// followed by, which a rename changes).
    open: Vec<Arc<Doc>>,
    /// Its Site view, if one is on (DESIGN, "The Site view"): dropped, it
    /// ends, its capability with it.
    #[cfg(feature = "site-view")]
    site: Option<crate::site::ViewHandle>,
}

pub async fn serve(socket: WebSocket, state: Arc<AppState>) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = Outbox::new();
    let sent = tx.clone();
    let writer = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            sent.sent(&m);
            if sink.send(WsMessage::Text(m.into())).await.is_err() {
                break;
            }
        }
    });
    let mut conn = Conn {
        id: NEXT.fetch_add(1, Ordering::Relaxed),
        state,
        tx,
        greeted: false,
        open: Vec::new(),
        #[cfg(feature = "site-view")]
        site: None,
    };
    let overflow = conn.tx.clone();
    loop {
        let m = tokio::select! {
            m = stream.next() => m,
            // too much waiting to be sent: the page is closed, and
            // catches up when it reconnects
            () = overflow.overflowed() => break,
        };
        let Some(Ok(m)) = m else { break };
        match m {
            WsMessage::Text(text) => conn.handle(text.as_str()).await,
            WsMessage::Binary(_) => conn.refuse(None, ErrorCode::BadRequest, "messages are text"),
            WsMessage::Close(_) => break,
            // (pings are answered by the WebSocket layer)
            _ => {}
        }
    }
    conn.state.docs.unregister(conn.id);
    for doc in &conn.open {
        doc.unfollow(conn.id);
    }
    writer.abort();
}

/// Runs `f` on the runtime's blocking threads (it reads, writes or waits
/// for the disk); a panic there becomes an `io` error.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    tokio::task::spawn_blocking(f)
        .await
        .unwrap_or_else(|_| Err((ErrorCode::Io, "the request stopped".to_string())))
}

impl Conn {
    fn send(&self, m: Message) {
        self.tx.send(&m);
    }

    fn refuse(&self, id: Option<u64>, code: ErrorCode, message: &str) {
        self.send(Message::error(id, code, message));
    }

    fn answer<T>(&self, id: u64, result: Result<T, Refusal>, ok: impl FnOnce(T) -> Answer) {
        match result {
            Ok(t) => self.send(Message::ok(id, ok(t))),
            Err((code, message)) => self.refuse(Some(id), code, &message),
        }
    }

    /// The document this connection follows by the name `path`.
    fn find(&self, path: &str) -> Option<usize> {
        self.open
            .iter()
            .position(|d| d.followed_as(self.id).as_deref() == Some(path))
    }

    fn followed(&self, id: u64, path: &str) -> Option<Arc<Doc>> {
        let doc = self.find(path).map(|i| self.open[i].clone());
        if doc.is_none() {
            self.refuse(Some(id), ErrorCode::NotOpen, "open the document first");
        }
        doc
    }

    /// Hands a git request to the library's git thread, and answers it
    /// when that is done, off this connection's path (`git.rs`).
    fn git(&self, id: u64, work: crate::git::Work) {
        let Some(g) = self.state.docs.shared().git.get() else {
            return self.refuse(Some(id), ErrorCode::Git, "Git is not read here.");
        };
        let rx = g.ask(work);
        self.answer_later(id, rx);
    }

    /// The library's git, when Panda may write to its repository (decision
    /// 5: `--git` at launch, or an application's server); otherwise the
    /// request is refused, and `None`.
    /// Who commits where git names no one, and how this build says what to
    /// do: the person's settings file as the server read it, and the
    /// shell's word; nothing of the page's request.
    fn who(&self) -> panda_core::git::Fallback {
        let application = self.state.application;
        panda_core::git::Fallback {
            person: self.state.user.git_person(),
            // (on Windows and Linux the application reads git's global
            // configuration as git does)
            application: application && !cfg!(any(windows, target_os = "linux")),
            // (the desktop application's menu item; a phone's has none, and
            // the page's own menu names the file everywhere)
            settings_menu: match std::env::consts::OS {
                "macos" => Some("Panda > Settings…"),
                "windows" | "linux" => Some("File > Settings…"),
                _ => None,
            }
            .filter(|_| application)
            .map(str::to_string),
        }
    }

    fn writing(&self, id: u64) -> Option<Arc<crate::git::Git>> {
        match self.state.docs.shared().git.get() {
            Some(g) if g.writes() && !self.state.docs.library().is_read_only() => Some(g.clone()),
            _ => {
                self.refuse(Some(id), ErrorCode::Git, crate::git::NO_WRITES);
                None
            }
        }
    }

    /// Panda's own SSH, when this server syncs with it (the
    /// applications) and the library is trusted now (its list read
    /// again, as `git-sync`'s work reads it); otherwise the request is
    /// refused, and `None`.
    #[cfg(feature = "own-ssh")]
    async fn own_ssh(&self, id: u64) -> Option<Arc<panda_core::git::own::Own>> {
        let state = self.state.clone();
        let trusted = blocking(move || Ok(state.docs.shared().trust_now().0.trusted))
            .await
            .unwrap_or(false);
        if !trusted {
            self.refuse(Some(id), ErrorCode::Restricted, crate::git::RESTRICTED);
            return None;
        }
        let own = self.state.docs.shared().git.get().and_then(|g| g.own());
        if own.is_none() {
            self.refuse(Some(id), ErrorCode::Git, crate::git::NO_OWN_KEY);
        }
        own
    }

    /// Answers request `id` when the git thread's answer comes.
    fn answer_later(
        &self,
        id: u64,
        rx: tokio::sync::oneshot::Receiver<Result<Answer, crate::docs::Refusal>>,
    ) {
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let m = match rx.await {
                Ok(Ok(answer)) => Message::ok(id, answer),
                Ok(Err((code, message))) => Message::error(Some(id), code, &message),
                Err(_) => Message::error(Some(id), ErrorCode::Git, crate::git::STUCK),
            };
            tx.send(&m);
        });
    }

    /// Answers a request that runs `f` off the async threads with `ok`.
    async fn run<T: Send + 'static>(
        &self,
        id: u64,
        f: impl FnOnce(&AppState) -> Result<T, Refusal> + Send + 'static,
        ok: impl FnOnce(T) -> Answer,
    ) {
        let state = self.state.clone();
        let result = blocking(move || f(&state)).await;
        self.answer(id, result, ok);
    }

    /// `site`: this connection's Site view of `path` started (the one
    /// before ended), or ended.
    #[cfg(feature = "site-view")]
    async fn site(&mut self, id: u64, path: String, on: bool) {
        self.site = None;
        if !on {
            return self.send(Message::ok(id, Answer::Done {}));
        }
        let Some(doc) = self.followed(id, &path) else {
            return;
        };
        let (state, tx, conn) = (self.state.clone(), self.tx.clone(), self.id);
        let started = blocking(move || state.sites.start(conn, &tx, doc)).await;
        match started {
            Ok((view, site)) => {
                self.site = Some(view);
                self.send(Message::ok(id, Answer::Site { site }));
            }
            Err((code, message)) => self.refuse(Some(id), code, &message),
        }
    }

    #[cfg(not(feature = "site-view"))]
    async fn site(&mut self, id: u64, _path: String, _on: bool) {
        self.refuse(Some(id), ErrorCode::Site, NO_SITE);
    }

    /// `site-link`: the note a link of the Site view's page leads to.
    #[cfg(feature = "site-view")]
    async fn site_link(&mut self, id: u64, url: String) {
        let Some(view) = &self.site else {
            return self.refuse(Some(id), ErrorCode::Site, "No Site view is on.");
        };
        let view = view.view();
        let link = blocking(move || Ok(view.link(&url))).await;
        self.answer(id, link, |link| {
            let (page, building) = (link == Link::Page, link == Link::Building);
            let note = match link {
                Link::Note(n) => n,
                _ => String::new(),
            };
            Answer::SiteLink {
                note,
                page,
                building,
            }
        });
    }

    #[cfg(not(feature = "site-view"))]
    async fn site_link(&mut self, id: u64, _url: String) {
        self.refuse(Some(id), ErrorCode::Site, NO_SITE);
    }

    async fn handle(&mut self, text: &str) {
        let request = match protocol::parse_request(text) {
            Ok(r) => r,
            Err(m) => return self.send(*m),
        };
        if !self.greeted && !matches!(request, Request::Hello { .. }) {
            return self.refuse(Some(request.id()), ErrorCode::Protocol, "say hello first");
        }
        match request {
            Request::Hello { id, protocol, .. } => {
                if protocol != PROTOCOL {
                    return self.refuse(
                        Some(id),
                        ErrorCode::Protocol,
                        "this server speaks protocol 0",
                    );
                }
                self.greeted = true;
                self.state.docs.register(self.id, &self.tx);
                let (settings, about) = self.state.user.current();
                // (the device's file is read again: another library's server
                // may have written it)
                let state = self.state.clone();
                let (memory, (trust, trust_note)) = blocking(move || {
                    Ok((
                        state
                            .memory
                            .as_ref()
                            .map(|m| m.lock().unwrap_or_else(|e| e.into_inner()).values()),
                        // (the list read again: changed or damaged since)
                        state.docs.shared().trust_now(),
                    ))
                })
                .await
                .unwrap_or_default();
                let mut notes = self.state.notes.clone();
                notes.extend(trust_note);
                let answer = Answer::Hello {
                    protocol: PROTOCOL,
                    library: self.state.docs.library().name(),
                    library_id: self.state.library_id.clone(),
                    instance: self.state.instance.clone(),
                    notes,
                    settings_notes: about,
                    styles: style::STYLES.to_vec(),
                    settings: Some(Box::new(settings)),
                    memory,
                    kinds: panda_core::kind::all_names(),
                    power: crate::kernel::POWER,
                    trust: Some(trust),
                    #[cfg(feature = "plugins")]
                    plugins: self.state.docs.shared().plugins.get().is_some(),
                    #[cfg(not(feature = "plugins"))]
                    plugins: false,
                    libraries: self.state.switcher.is_some(),
                    remote: self.state.switcher.as_ref().is_some_and(|s| s.has_remote()),
                    manual: self.state.switcher.as_ref().is_some_and(|s| s.has_manual()),
                    settings_file: self
                        .state
                        .switcher
                        .as_ref()
                        .is_some_and(|s| s.has_settings()),
                    places: crate::host::places(self.state.switcher.as_ref()),
                    menus: self
                        .state
                        .switcher
                        .as_ref()
                        .is_some_and(|s| s.wants_menus()),
                    read_only: self.state.docs.library().is_read_only(),
                    #[cfg(feature = "site-view")]
                    site: self.state.sites.available(),
                    #[cfg(not(feature = "site-view"))]
                    site: false,
                    format_on_save: self
                        .state
                        .docs
                        .shared()
                        .formatting
                        .get()
                        .and_then(|f| f.format_on_save),
                };
                self.send(Message::ok(id, answer));
                // what git is to the library, when it is anything (a page
                // forgets it at each `hello`; the first reading tells every
                // page, if it is read after this)
                if let Some(view) = self.state.docs.shared().git.get().and_then(|g| g.view())
                    && view.state != panda_core::git::State::None
                {
                    self.send(Message::Git { view });
                }
            }
            // (answered by the listing's own thread, at once or in parts:
            // the connection's next requests do not wait for it)
            Request::List { id } => self.state.docs.list(id, &self.tx),
            Request::Open { id, path } => {
                let (state, tx, conn) = (self.state.clone(), self.tx.clone(), self.id);
                let p = path.clone();
                let opened = blocking(move || state.docs.open(conn, id, &p, &tx)).await;
                match opened {
                    Ok(doc) => {
                        if !self.open.iter().any(|d| Arc::ptr_eq(d, &doc)) {
                            self.open.push(doc);
                        }
                    }
                    Err((code, message)) => self.refuse(Some(id), code, &message),
                }
            }
            Request::Push {
                id,
                path,
                version,
                updates,
            } => {
                if let Some(doc) = self.followed(id, &path) {
                    // (it waits for the journal's commit: rule 3)
                    let tx = self.tx.clone();
                    let _ = blocking(move || {
                        doc.push(id, version, updates, &tx);
                        Ok(())
                    })
                    .await;
                }
            }
            Request::Table {
                id,
                path,
                version,
                request,
            } => {
                if let Some(doc) = self.followed(id, &path) {
                    let done = blocking(move || doc.table(version, &request)).await;
                    self.answer(id, done, |answer| Answer::Table { answer });
                }
            }
            Request::TaskPaper {
                id,
                path,
                version,
                request,
            } => {
                if let Some(doc) = self.followed(id, &path) {
                    let done = blocking(move || doc.taskpaper(version, &request)).await;
                    self.answer(id, done, |answer| Answer::TaskPaper { answer });
                }
            }
            Request::Format { id, path, version } => {
                if let Some(doc) = self.followed(id, &path) {
                    let done = blocking(move || doc.format(version)).await;
                    self.answer(id, done, |answer| Answer::Format { answer });
                }
            }
            Request::TaskPaperQuery {
                id,
                path,
                version,
                query,
                now,
                keep,
            } => {
                if let Some(doc) = self.followed(id, &path) {
                    let done =
                        blocking(move || doc.taskpaper_query(version, &query, &now, &keep)).await;
                    self.answer(id, done, |shown| Answer::TaskPaperQuery { shown });
                }
            }
            Request::Pull { id, path, version } => {
                if let Some(doc) = self.followed(id, &path) {
                    doc.pull(id, version, &self.tx);
                }
            }
            Request::Render { id, path, fresh } => {
                if let Some(doc) = self.followed(id, &path) {
                    if !fresh {
                        return doc.render_whole(id, &path, &self.tx);
                    }
                    // (it waits for a rendering under way)
                    let tx = self.tx.clone();
                    let _ = blocking(move || {
                        doc.refresh(id, &tx);
                        Ok(())
                    })
                    .await;
                }
            }
            Request::Style { id, path } => {
                if let Some(doc) = self.followed(id, &path) {
                    doc.style_whole(id, &path, &self.tx);
                }
            }
            Request::Close { id, path } => {
                if let Some(i) = self.find(&path) {
                    let doc = self.open.swap_remove(i);
                    #[cfg(feature = "site-view")]
                    if self.site.as_ref().is_some_and(|v| v.shows(&doc)) {
                        self.site = None;
                    }
                    doc.unfollow(self.id);
                }
                // (and those a removal closed)
                let me = self.id;
                self.open.retain(|d| d.followed_as(me).is_some());
                self.send(Message::ok(id, Answer::Done {}));
            }
            Request::Versions { id, path } => {
                let state = self.state.clone();
                let versions = blocking(move || state.docs.versions(&path)).await;
                self.answer(id, versions, |versions| Answer::Versions { versions });
            }
            Request::Fetch { id, path, n } => {
                let state = self.state.clone();
                let text = blocking(move || state.docs.fetch(&path, n)).await;
                self.answer(id, text, |text| Answer::Fetch { n, text });
            }
            Request::Restore { id, path, n } => {
                if let Some(i) = self.find(&path) {
                    let doc = self.open[i].clone();
                    let restored = blocking(move || doc.restore(n)).await;
                    self.answer(id, restored, |()| Answer::Done {});
                } else {
                    // a note that is not there (removed): made again
                    self.run(id, move |s| s.docs.revive(&path, n), |()| Answer::Done {})
                        .await;
                }
            }
            Request::Merge {
                id,
                path,
                base,
                text,
            } => {
                if let Some(doc) = self.followed(id, &path) {
                    let merged = blocking(move || doc.merge(&base, &text)).await;
                    self.answer(id, merged, |(clean, kept)| {
                        let (copy, folder) =
                            kept.map_or((None, None), |k| (Some(k.copy), k.folder));
                        Answer::Merge {
                            clean,
                            copy,
                            folder,
                        }
                    });
                }
            }
            Request::Create { id, path, text } => {
                self.run(
                    id,
                    move |s| s.docs.create(&path, &text),
                    |path| Answer::Made {
                        path,
                        links: None,
                        changed: None,
                    },
                )
                .await;
            }
            Request::CreateFolder { id, path } => {
                self.run(
                    id,
                    move |s| s.docs.create_folder(&path),
                    |path| Answer::Made {
                        path,
                        links: None,
                        changed: None,
                    },
                )
                .await;
            }
            Request::Duplicate { id, path } => {
                self.run(
                    id,
                    move |s| s.docs.duplicate(&path),
                    |path| Answer::Made {
                        path,
                        links: None,
                        changed: None,
                    },
                )
                .await;
            }
            Request::Rename {
                id,
                from,
                to,
                links,
            } => {
                self.run(
                    id,
                    move |s| s.docs.rename(&from, &to, links),
                    |r| r.answer(),
                )
                .await;
            }
            Request::Renames { id } => {
                self.run(
                    id,
                    |s| s.docs.renames(),
                    |renames| Answer::Renames { renames },
                )
                .await;
            }
            Request::UndoRename { id, n } => {
                self.run(id, move |s| s.docs.undo_rename(n), |r| r.answer())
                    .await;
            }
            Request::Remove { id, path } => {
                self.run(
                    id,
                    move |s| s.docs.remove(&path),
                    |trash| Answer::Trashed { trash },
                )
                .await;
            }
            // the Site view (DESIGN, "The Site view"): its pages come as
            // `site-page` events, made off this connection's path
            Request::Site { id, path, on } => self.site(id, path, on).await,
            Request::SiteLink { id, url } => self.site_link(id, url).await,
            // git (DESIGN, "Git in Panda", "What a hostile repository can
            // do"): handed to the library's git thread, answered when it is
            // done; this connection goes on at once
            Request::GitBase { id, path } => self.git(id, crate::git::base(path)),
            Request::GitLog { id, path, from } => self.git(id, crate::git::log(path, from)),
            Request::GitShow { id, path, commit } => {
                self.git(id, crate::git::show(path, commit));
            }
            // (DESIGN, "Git in Panda", "Commit and discard"): what
            // Commit… shows; a commit and a discard only where Panda may
            // write to the repository (`--git`, or an application's)
            Request::GitChanges { id } => {
                // (what the pages show is listed: typing not saved yet is
                // saved first, as for a commit)
                let docs = self.state.docs.clone();
                let _ = blocking(move || {
                    docs.flush_all();
                    Ok(())
                })
                .await;
                self.git(id, crate::git::changes(self.who()));
            }
            Request::GitCommit { id, message, paths } => {
                let Some(g) = self.writing(id) else { return };
                // what the pages show is on disk first: a commit takes the
                // files as they are
                let docs = self.state.docs.clone();
                let _ = blocking(move || {
                    docs.flush_all();
                    Ok(())
                })
                .await;
                // (the budget a request has, until the commit knows what it
                // takes: `git::commit`)
                let rx = g.ask(crate::git::commit(paths, message, self.who()));
                self.answer_later(id, rx);
            }
            Request::GitDiscard { id, path } => {
                let Some(g) = self.writing(id) else { return };
                let (plan, ran) = g.plan_discard(path.clone());
                let (state, tx) = (self.state.clone(), self.tx.clone());
                tokio::spawn(async move {
                    let result = match ran.await {
                        Ok(Ok(_)) => match plan.await {
                            Ok(Ok(plan)) => blocking(move || state.docs.discard(&path, plan)).await,
                            Ok(Err(r)) => Err(r),
                            Err(_) => Err((ErrorCode::Git, crate::git::STUCK.to_string())),
                        },
                        Ok(Err(r)) => Err(r),
                        Err(_) => Err((ErrorCode::Git, crate::git::STUCK.to_string())),
                    };
                    let m = match result {
                        Ok(()) => Message::ok(id, Answer::Done {}),
                        Err((code, message)) => Message::error(Some(id), code, &message),
                    };
                    tx.send(&m);
                });
            }
            // (DESIGN, "Git in Panda", "Sync"): Sync
            // now, only where Panda may write and this server syncs
            Request::GitSync { id } => {
                let Some(g) = self.writing(id) else { return };
                if !g.syncs() {
                    return self.refuse(Some(id), ErrorCode::Git, crate::git::NO_SYNC);
                }
                // every page's typing saved first (in the history and on
                // disk): what is brought in then meets the notes as saved
                let docs = self.state.docs.clone();
                let _ = blocking(move || {
                    docs.flush_all();
                    Ok(())
                })
                .await;
                let work = crate::git::sync(self.who(), g.sync_stop());
                let rx = g.ask_within(work, crate::git::SYNC_START);
                self.answer_later(id, rx);
            }
            // the person's stop: every sync asked and not ended (each
            // one's answer says it was stopped)
            Request::GitSyncStop { id } => {
                let Some(g) = self.writing(id) else { return };
                if !g.syncs() {
                    return self.refuse(Some(id), ErrorCode::Git, crate::git::NO_SYNC);
                }
                g.stop_syncs();
                self.send(Message::ok(id, Answer::Done {}));
            }
            Request::GitSyncDismiss { id, path } => {
                let Some(g) = self.writing(id) else { return };
                if !g.syncs() {
                    return self.refuse(Some(id), ErrorCode::Git, crate::git::NO_SYNC);
                }
                g.dismiss(&path);
                self.send(Message::ok(id, Answer::Done {}));
            }
            // (DESIGN, "Panda's own SSH"): Panda's own SSH
            // key's place and a new host's question, only where this
            // server syncs with Panda's own SSH (the applications)
            #[cfg(feature = "own-ssh")]
            Request::GitKey { id } => {
                let Some(own) = self.own_ssh(id).await else {
                    return;
                };
                self.run(
                    id,
                    move |_| crate::git::key_view(&own).map_err(|m| (ErrorCode::Git, m)),
                    |key| Answer::GitKey { key },
                )
                .await;
            }
            #[cfg(feature = "own-ssh")]
            Request::GitHost { id } => {
                if self.own_ssh(id).await.is_none() {
                    return;
                }
                let Some(g) = self.writing(id) else { return };
                let host = g.new_host();
                self.send(Message::ok(
                    id,
                    Answer::GitHost {
                        waiting: panda_core::git::sync::HostWaiting { host },
                    },
                ));
            }
            #[cfg(feature = "own-ssh")]
            Request::GitHostTrust {
                id,
                host,
                port,
                fingerprint,
            } => {
                if self.own_ssh(id).await.is_none() {
                    return;
                }
                let Some(g) = self.writing(id) else { return };
                self.run(
                    id,
                    move |_| {
                        g.trust_new_host(&host, port, &fingerprint)
                            .map_err(|m| (ErrorCode::Git, m))
                    },
                    |()| Answer::Done {},
                )
                .await;
            }
            #[cfg(feature = "own-ssh")]
            Request::GitHostForget { id, name } => {
                let Some(own) = self.own_ssh(id).await else {
                    return;
                };
                self.run(
                    id,
                    move |_| match own.hosts().forget(&name) {
                        Ok(true) => Ok(()),
                        Ok(false) => Err((
                            ErrorCode::Git,
                            format!("Panda does not know {name}, or it is built in."),
                        )),
                        Err(m) => Err((ErrorCode::Git, m)),
                    },
                    |()| Answer::Done {},
                )
                .await;
            }
            #[cfg(not(feature = "own-ssh"))]
            Request::GitKey { id }
            | Request::GitHost { id }
            | Request::GitHostTrust { id, .. }
            | Request::GitHostForget { id, .. } => {
                self.refuse(Some(id), ErrorCode::Git, crate::git::NO_OWN_KEY);
            }
            Request::Search { id, query, fetch } => {
                // (on the blocking threads: another page's typing does not
                // wait for the scan)
                self.run(
                    id,
                    move |s| s.docs.search(&query, fetch),
                    |f| Answer::Search {
                        hits: f.hits,
                        more: f.more,
                        skipped: f.skipped,
                        remote: f.remote,
                    },
                )
                .await;
            }
            Request::Remember { id, key, value } => {
                self.run(
                    id,
                    move |state| {
                        let refused = |e: std::io::Error| match e.kind() {
                            std::io::ErrorKind::InvalidInput => {
                                (ErrorCode::BadRequest, e.to_string())
                            }
                            _ => (ErrorCode::Io, format!("not remembered: {e}")),
                        };
                        match &state.memory {
                            Some(m) => m
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .remember(&key, &value)
                                .map_err(refused),
                            // (kept by the browser: checked all the same)
                            None => memory::check(&key, &value)
                                .map(|_| ())
                                .map_err(|m| (ErrorCode::BadRequest, m)),
                        }
                    },
                    |()| Answer::Done {},
                )
                .await;
            }
            Request::Look { id, look } => {
                self.run(
                    id,
                    move |s| {
                        let told = s.user.choose(look).map_err(|why| (ErrorCode::Io, why))?;
                        if let Some(m) = told {
                            s.docs.shared().tell_all(&m);
                        }
                        Ok(())
                    },
                    |()| Answer::Done {},
                )
                .await;
            }
            Request::Trust { id, trusted } => {
                self.run(
                    id,
                    move |s| s.docs.shared().set_trust(trusted),
                    |()| Answer::Done {},
                )
                .await;
            }
            Request::Plugins { id }
            | Request::PluginsOffered { id }
            | Request::PluginAdd { id, .. }
            | Request::PluginRemove { id, .. }
            | Request::PluginsUpdate { id }
            | Request::PluginAllow { id, .. } => {
                #[cfg(feature = "plugins")]
                if let Some(p) = self.state.docs.shared().plugins.get() {
                    // (off this connection's path: it may wait for a channel)
                    let (p, docs, tx) = (p.clone(), self.state.docs.clone(), self.tx.clone());
                    tokio::spawn(async move {
                        tx.send(&match p.answer(&docs, request).await {
                            Ok(answer) => Message::ok(id, answer),
                            Err((code, message)) => Message::error(Some(id), code, &message),
                        });
                    });
                    return;
                }
                self.refuse(Some(id), ErrorCode::Plugin, "There are no plugins here.");
            }
            Request::KernelConnect { .. }
            | Request::KernelRun { .. }
            | Request::KernelInterrupt { .. }
            | Request::KernelRestart { .. }
            | Request::KernelDisconnect { .. }
            | Request::KernelShutdown { .. } => {
                // (a kernel's outputs are written into the notebook: none in
                // a read-only library)
                if self.state.docs.library().is_read_only()
                    && matches!(
                        request,
                        Request::KernelConnect { .. } | Request::KernelRun { .. }
                    )
                {
                    return self.refuse(
                        Some(request.id()),
                        ErrorCode::ReadOnly,
                        panda_core::library::READ_ONLY,
                    );
                }
                self.kernel(request).await
            }
            Request::Removals { id } => {
                self.run(
                    id,
                    |s| s.docs.removals(),
                    |removals| Answer::Removals { removals },
                )
                .await;
            }
            // the library switcher (DESIGN, "The library switcher"): asked
            // of the application around the server, by tokens only
            // (`host.rs`); refused when there is none
            // a file's place on the computer (DESIGN, "A file's place on
            // the computer"): the path checked by the library, then the
            // application's to show or copy
            Request::Reveal { id, path } => {
                let docs = self.state.docs.clone();
                self.hosted(
                    id,
                    move |s| s.reveal(docs.library(), &path),
                    |()| Answer::Done {},
                )
                .await;
            }
            Request::CopyPath { id, path, relative } => {
                let docs = self.state.docs.clone();
                self.hosted(
                    id,
                    move |s| s.copy_path(docs.library(), &path, relative),
                    |()| Answer::Done {},
                )
                .await;
            }
            // (the application's: the switcher, the settings file, the
            // manual, the menus)
            Request::Libraries { id }
            | Request::Switch { id, .. }
            | Request::OpenFolder { id, .. }
            | Request::Forget { id, .. }
            | Request::SettingsFile { id }
            | Request::Manual { id }
            | Request::Menus { id, .. } => {
                self.hosted(id, move |s| s.answer(request), |a| a).await;
            }
        }
    }

    /// A request of the library switcher: asked of the application around
    /// the server off the async threads (it may wait for its own), or
    /// refused when there is none.
    async fn hosted<T: Send + 'static>(
        &self,
        id: u64,
        f: impl FnOnce(&crate::host::Switcher) -> Result<T, Refusal> + Send + 'static,
        ok: impl FnOnce(T) -> Answer,
    ) {
        if self.state.switcher.is_none() {
            return self.refuse(Some(id), ErrorCode::NoLibraries, crate::host::NO_HOST);
        }
        self.run(
            id,
            move |state| match &state.switcher {
                Some(s) => f(s),
                None => Err((ErrorCode::NoLibraries, crate::host::NO_HOST.to_string())),
            },
            ok,
        )
        .await;
    }

    /// Power mode's requests (DESIGN, "Power mode: a Jupyter server"):
    /// each answered when done, without holding up this connection's other
    /// requests (a kernel may take seconds to start).
    #[cfg(feature = "jupyter")]
    async fn kernel(&mut self, request: Request) {
        use crate::kernel::session::{self, Ask};
        let id = request.id();
        let path = match &request {
            Request::KernelConnect { path, .. }
            | Request::KernelRun { path, .. }
            | Request::KernelInterrupt { path, .. }
            | Request::KernelRestart { path, .. }
            | Request::KernelDisconnect { path, .. }
            | Request::KernelShutdown { path, .. } => path.clone(),
            _ => return,
        };
        let Some(doc) = self.followed(id, &path) else {
            return;
        };
        let tx = self.tx.clone();
        let no_kernel = || {
            Message::error(
                Some(id),
                ErrorCode::Kernel,
                "No kernel is connected to this notebook.",
            )
        };
        // what runs code asks the gate first (DESIGN, "Trusting a
        // library"): in a restricted library nothing is sent anywhere
        if matches!(
            request,
            Request::KernelConnect { .. } | Request::KernelRun { .. }
        ) {
            let d = doc.clone();
            if let Err((code, message)) = blocking(move || d.check_trust()).await {
                return tx.send(&Message::error(Some(id), code, message));
            }
        }
        match request {
            Request::KernelConnect {
                address,
                token,
                kernel,
                ..
            } => {
                tokio::spawn(async move {
                    let m = match session::connect(doc, address, token, kernel).await {
                        Ok(answer) => Message::ok(id, answer),
                        Err((code, message)) => Message::error(Some(id), code, message),
                    };
                    tx.send(&m);
                });
            }
            Request::KernelRun {
                version,
                at,
                all,
                from,
                ..
            } => {
                let Some(handle) = doc.session() else {
                    return tx.send(&no_kernel());
                };
                let d = doc.clone();
                let queued = blocking(move || d.queue_cells(version, at, all, from)).await;
                match queued {
                    Ok(jobs) => {
                        let n = jobs.len() as u32;
                        if handle.run(jobs) {
                            tx.send(&Message::ok(id, Answer::Queued { queued: n }));
                        } else {
                            doc.clear_runs(false);
                            tx.send(&no_kernel());
                        }
                    }
                    Err((code, message)) => tx.send(&Message::error(Some(id), code, message)),
                }
            }
            other => {
                let what = match other {
                    Request::KernelInterrupt { .. } => Ask::Interrupt,
                    Request::KernelRestart { .. } => Ask::Restart,
                    Request::KernelDisconnect { .. } => Ask::Disconnect,
                    _ => Ask::Shutdown,
                };
                let Some(handle) = doc.session() else {
                    return tx.send(&no_kernel());
                };
                tokio::spawn(async move {
                    let m = match handle.ask(what).await {
                        Ok(()) => Message::ok(id, Answer::Done {}),
                        Err(e) => Message::error(Some(id), ErrorCode::Kernel, e),
                    };
                    tx.send(&m);
                });
            }
        }
    }

    /// The restricted build: no network client; every kernel request is
    /// answered in words.
    #[cfg(not(feature = "jupyter"))]
    async fn kernel(&mut self, request: Request) {
        self.refuse(
            Some(request.id()),
            ErrorCode::Kernel,
            crate::kernel::RESTRICTED,
        );
    }
}
