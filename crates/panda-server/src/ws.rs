//! One WebSocket connection speaking protocol 0 (DESIGN.md). Requests are
//! handled one at a time, in order; whatever a client sends, the answer is
//! a message, never a panic.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::ws::{Message as WsMessage, WebSocket};
use futures_util::{SinkExt, StreamExt};
use panda_core::protocol::{self, Answer, ErrorCode, Message, PROTOCOL, Request};
use tokio::sync::mpsc;

use crate::AppState;
use crate::docs::{ConnId, Doc, Sender};

struct Conn {
    id: ConnId,
    state: Arc<AppState>,
    tx: Sender,
    greeted: bool,
    /// The documents this connection follows, by the name it opened them by.
    open: HashMap<String, Arc<Doc>>,
}

pub async fn serve(socket: WebSocket, state: Arc<AppState>) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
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
    while let Some(Ok(m)) = stream.next().await {
        match m {
            WsMessage::Text(text) => conn.handle(text.as_str()).await,
            WsMessage::Binary(_) => conn.refuse(None, ErrorCode::BadRequest, "messages are text"),
            WsMessage::Close(_) => break,
            // (pings are answered by the WebSocket layer)
            _ => {}
        }
    }
    for doc in conn.open.values() {
        doc.unfollow(conn.id);
    }
    writer.abort();
}

impl Conn {
    fn send(&self, m: Message) {
        let _ = self.tx.send(m.to_json());
    }

    fn refuse(&self, id: Option<u64>, code: ErrorCode, message: &str) {
        self.send(Message::error(id, code, message));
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
                let answer = Answer::Hello {
                    protocol: PROTOCOL,
                    vault: self.state.docs.vault().name(),
                    instance: self.state.instance.clone(),
                };
                self.send(Message::ok(id, answer));
            }
            Request::List { id } => {
                let state = self.state.clone();
                let listed = tokio::task::spawn_blocking(move || state.docs.vault().list()).await;
                match listed {
                    Ok(Ok(files)) => self.send(Message::ok(id, Answer::List { files })),
                    Ok(Err(e)) => self.refuse(Some(id), ErrorCode::Io, &e.to_string()),
                    Err(_) => self.refuse(Some(id), ErrorCode::Io, "listing stopped"),
                }
            }
            Request::Open { id, path } => {
                let (state, tx, conn) = (self.state.clone(), self.tx.clone(), self.id);
                let p = path.clone();
                let opened =
                    tokio::task::spawn_blocking(move || state.docs.open(conn, id, &p, &tx))
                        .await
                        .unwrap_or_else(|_| Err((ErrorCode::Io, "opening stopped".to_string())));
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
                    doc.push(id, version, updates, &self.tx);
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
        }
    }
}
