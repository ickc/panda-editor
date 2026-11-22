//! One WebSocket connection speaking protocol 0 (DESIGN.md). Requests are
//! handled one at a time, in order; whatever a client sends, the answer is
//! a message, never a panic.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::ws::{Message as WsMessage, WebSocket};
use futures_util::{SinkExt, StreamExt};
use panda_core::protocol::{self, Answer, ErrorCode, Message, PROTOCOL, Request};

use crate::AppState;
use crate::docs::{ConnId, Doc, Outbox, Refusal};

struct Conn {
    id: ConnId,
    state: Arc<AppState>,
    tx: Outbox,
    greeted: bool,
    /// The documents this connection follows, by the name it opened them by.
    open: HashMap<String, Arc<Doc>>,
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
        open: HashMap::new(),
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
    for doc in conn.open.values() {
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

    fn followed(&self, id: u64, path: &str) -> Option<Arc<Doc>> {
        let doc = self.open.get(path).cloned();
        if doc.is_none() {
            self.refuse(Some(id), ErrorCode::NotOpen, "open the document first");
        }
        doc
    }

    async fn handle(&mut self, text: &str) {
        let request = match protocol::parse_request(text) {
            Ok(r) => r,
            Err(m) => return self.send(m),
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
                let answer = Answer::Hello {
                    protocol: PROTOCOL,
                    vault: self.state.docs.vault().name(),
                    instance: self.state.instance.clone(),
                    notes: self.state.notes.clone(),
                };
                self.send(Message::ok(id, answer));
            }
            Request::List { id } => {
                let state = self.state.clone();
                let listed = blocking(move || {
                    state
                        .docs
                        .vault()
                        .list()
                        .map_err(|e| (ErrorCode::Io, e.to_string()))
                })
                .await;
                self.answer(id, listed, |files| Answer::List { files });
            }
            Request::Open { id, path } => {
                let (state, tx, conn) = (self.state.clone(), self.tx.clone(), self.id);
                let p = path.clone();
                let opened = blocking(move || state.docs.open(conn, id, &p, &tx)).await;
                match opened {
                    Ok(doc) => {
                        self.open.insert(path, doc);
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
            Request::Pull { id, path, version } => {
                if let Some(doc) = self.followed(id, &path) {
                    doc.pull(id, version, &self.tx);
                }
            }
            Request::Close { id, path } => {
                if let Some(doc) = self.open.remove(&path) {
                    doc.unfollow(self.id);
                }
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
                if let Some(doc) = self.followed(id, &path) {
                    let restored = blocking(move || doc.restore(n)).await;
                    self.answer(id, restored, |()| Answer::Done {});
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
                    self.answer(id, merged, |(clean, copy)| Answer::Merge { clean, copy });
                }
            }
        }
    }
}
