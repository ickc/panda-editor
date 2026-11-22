//! The documents open on this server: for each, the core's `Document`, the
//! connections that follow it, and two tasks: one saves it a moment after
//! the last change, one renders its newest version.
//!
//! Every message to a connection goes through that connection's channel,
//! and the messages about a document are sent while its lock is held, so
//! each follower sees answers and events in the order the core made them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use panda_core::protocol::{Answer, ErrorCode, Message, Update};
use panda_core::{Document, Vault, render, save};
use tokio::sync::{Notify, mpsc};

/// A connection's outgoing messages, as JSON.
pub type Sender = mpsc::UnboundedSender<String>;

/// A connection, as the documents know it.
pub type ConnId = u64;

pub struct Docs {
    vault: Vault,
    debounce: Duration,
    /// By canonical path: two names for one file (a symbolic link inside
    /// the vault) are one document.
    open: Mutex<HashMap<PathBuf, Arc<Doc>>>,
}

pub struct Doc {
    file: PathBuf,
    state: Mutex<State>,
    /// Wakes the saver: a change, or `flush`.
    save: Notify,
    /// Save now, without waiting for a pause (the last follower left).
    flush: AtomicBool,
    /// One save at a time: the saver's and the one at shutdown.
    saving: tokio::sync::Mutex<()>,
    /// Wakes the renderer.
    render: Notify,
}

struct State {
    doc: Document,
    followers: HashMap<ConnId, Follower>,
    /// The newest preview made, and its version.
    rendered: Option<(u64, String)>,
}

struct Follower {
    /// The name this connection opened the document by; its messages use it.
    path: String,
    tx: Sender,
}

/// An error to answer a request with.
pub type Refusal = (ErrorCode, String);

fn send(tx: &Sender, m: &Message) {
    // (a connection that has gone has no one to tell)
    let _ = tx.send(m.to_json());
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic while the lock was held cannot leave a document half
    // changed (changes are applied to a copy, then swapped in), so the
    // state is still good.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    fn broadcast(&self, make: impl Fn(&str) -> Message) {
        for f in self.followers.values() {
            send(&f.tx, &make(&f.path));
        }
    }
}

impl Docs {
    pub fn new(vault: Vault, debounce: Duration) -> Docs {
        Docs {
            vault,
            debounce,
            open: Mutex::new(HashMap::new()),
        }
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    /// `open`: loads the document if it is not loaded (reading the file:
    /// call it off the async threads), makes `conn` a follower, and sends
    /// the answer, then the newest preview.
    pub fn open(
        &self,
        conn: ConnId,
        id: u64,
        path: &str,
        tx: &Sender,
    ) -> Result<Arc<Doc>, Refusal> {
        let file = self
            .vault
            .resolve_markdown(path)
            .map_err(|e| (e.code(), e.to_string()))?;
        let existing = lock(&self.open).get(&file).cloned();
        let doc = match existing {
            Some(doc) => doc,
            None => {
                let bytes = std::fs::read(&file).map_err(|e| (ErrorCode::Io, e.to_string()))?;
                let loaded = Document::load(&bytes).map_err(|_| {
                    (
                        ErrorCode::NotUtf8,
                        "the file is not UTF-8: it is not opened for editing".to_string(),
                    )
                })?;
                let mut open = lock(&self.open);
                // another connection may have loaded it meanwhile: theirs
                // wins, so that there is one document
                open.entry(file.clone())
                    .or_insert_with(|| Doc::start(file, loaded, self.debounce))
                    .clone()
            }
        };
        {
            let mut s = lock(&doc.state);
            let answer = Answer::Open {
                path: path.to_string(),
                version: s.doc.version(),
                text: s.doc.text(),
            };
            send(tx, &Message::ok(id, answer));
            if let Some((version, html)) = &s.rendered {
                send(
                    tx,
                    &Message::Rendered {
                        path: path.to_string(),
                        version: *version,
                        html: html.clone(),
                    },
                );
            }
            if s.rendered.as_ref().map(|r| r.0) != Some(s.doc.version()) {
                doc.render.notify_one();
            }
            s.followers.insert(
                conn,
                Follower {
                    path: path.to_string(),
                    tx: tx.clone(),
                },
            );
        }
        Ok(doc)
    }

    /// Saves every document with unsaved changes (at shutdown).
    pub async fn flush_all(&self) {
        let docs: Vec<Arc<Doc>> = lock(&self.open).values().cloned().collect();
        for doc in docs {
            doc.save_now().await;
        }
    }
}

impl Doc {
    /// A loaded document and its two tasks. (Must be called within the
    /// runtime: `open` runs on its blocking threads.)
    fn start(file: PathBuf, doc: Document, debounce: Duration) -> Arc<Doc> {
        let doc = Arc::new(Doc {
            file,
            state: Mutex::new(State {
                doc,
                followers: HashMap::new(),
                rendered: None,
            }),
            save: Notify::new(),
            flush: AtomicBool::new(false),
            saving: tokio::sync::Mutex::new(()),
            render: Notify::new(),
        });
        tokio::spawn(doc.clone().saver(debounce));
        tokio::spawn(doc.clone().renderer());
        doc
    }

    /// `push`: applies the updates if they are made against the current
    /// version, answers, and sends them to every follower.
    pub fn push(&self, id: u64, version: u64, updates: Vec<Update>, tx: &Sender) {
        let mut s = lock(&self.state);
        let sent = updates.clone();
        match s.doc.push(version, updates) {
            Ok(true) => {
                send(tx, &Message::ok(id, Answer::Push { accepted: true }));
                s.broadcast(|path| Message::Updates {
                    path: path.to_string(),
                    version,
                    updates: sent.clone(),
                });
                self.save.notify_one();
                self.render.notify_one();
            }
            Ok(false) => send(tx, &Message::ok(id, Answer::Push { accepted: false })),
            Err(e) => send(
                tx,
                &Message::error(Some(id), ErrorCode::BadChanges, e.to_string()),
            ),
        }
    }

    /// `pull`: the updates after `version`.
    pub fn pull(&self, id: u64, version: u64, tx: &Sender) {
        let s = lock(&self.state);
        let m = match s.doc.updates_since(version) {
            Some(updates) => Message::ok(
                id,
                Answer::Pull {
                    version,
                    updates: updates.to_vec(),
                },
            ),
            None => Message::error(
                Some(id),
                ErrorCode::BadVersion,
                format!("the document is at version {}", s.doc.version()),
            ),
        };
        send(tx, &m);
    }

    /// `conn` no longer follows; with no follower left, save now.
    pub fn unfollow(&self, conn: ConnId) {
        let mut s = lock(&self.state);
        s.followers.remove(&conn);
        if s.followers.is_empty() && s.doc.unsaved() {
            self.flush.store(true, Ordering::SeqCst);
            self.save.notify_one();
        }
    }

    async fn saver(self: Arc<Self>, debounce: Duration) {
        loop {
            self.save.notified().await;
            // wait for a pause in the changes, unless asked to flush
            while !self.flush.swap(false, Ordering::SeqCst) {
                if tokio::time::timeout(debounce, self.save.notified())
                    .await
                    .is_err()
                {
                    break;
                }
            }
            self.save_now().await;
        }
    }

    /// Writes the current version if it is not on disk, and tells the
    /// followers.
    async fn save_now(self: &Arc<Self>) {
        let _one = self.saving.lock().await;
        let snapshot = {
            let s = lock(&self.state);
            if !s.doc.unsaved() {
                return;
            }
            s.doc.snapshot()
        };
        let file = self.file.clone();
        let written = tokio::task::spawn_blocking(move || {
            save::write_atomic(&file, &snapshot.bytes).map(|()| snapshot)
        })
        .await;
        let mut s = lock(&self.state);
        match written {
            Ok(Ok(snapshot)) => {
                s.doc.saved(&snapshot);
                s.broadcast(|path| Message::Saved {
                    path: path.to_string(),
                    version: snapshot.version,
                    endings: snapshot.normalized,
                });
            }
            failed => {
                let why = match failed {
                    Ok(Err(e)) => e.to_string(),
                    _ => "the save stopped".to_string(),
                };
                eprintln!("panda: saving {} failed: {why}", self.file.display());
                s.broadcast(|path| {
                    Message::error(None, ErrorCode::Io, format!("{path} was not saved: {why}"))
                });
                // try again in a while, changes or not
                let again = self.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    again.save.notify_one();
                });
            }
        }
    }

    async fn renderer(self: Arc<Self>) {
        loop {
            self.render.notified().await;
            let (version, text) = {
                let s = lock(&self.state);
                if s.rendered.as_ref().map(|r| r.0) == Some(s.doc.version()) {
                    continue;
                }
                (s.doc.version(), s.doc.text())
            };
            // Changes that come meanwhile leave a wake-up behind, so the
            // loop renders again, from the newest text: versions between
            // are never rendered.
            let Ok(html) = tokio::task::spawn_blocking(move || render::render(&text)).await else {
                eprintln!("panda: rendering {} failed", self.file.display());
                continue;
            };
            let mut s = lock(&self.state);
            s.broadcast(|path| Message::Rendered {
                path: path.to_string(),
                version,
                html: html.clone(),
            });
            s.rendered = Some((version, html));
        }
    }
}
