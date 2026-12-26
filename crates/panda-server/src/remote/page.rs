//! What of a page is this computer's, though its library is another's
//! (DESIGN, "A library over SSH", "Whose settings"): the person's settings
//! and keymap, what the page remembers on this device, and what the
//! application does for it (the library switcher, the menus' state, the
//! settings file, the manual).
//!
//! The page has one WebSocket and speaks as to any server. Here its messages
//! are read: those that are this computer's are answered here and never go
//! over, so that the other computer learns no name of a library here and can
//! ask nothing of the application; the rest go over as they are. Of what
//! comes back, `hello`'s answer is given this computer's values, and the
//! other one's settings are left out.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::extract::ws::{Message as Said, WebSocket};
use futures_util::{SinkExt, StreamExt};
use hyper_util::rt::TokioIo;
use panda_core::keymap::KeyBlock;
use panda_core::memory::{self, Memory, Scope};
use panda_core::protocol::{self, Answer, ErrorCode, Message, Request};
use panda_core::user::GitPerson;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Message as Over, Utf8Bytes};

use super::lock;
use crate::docs::Refusal;
use crate::host::{Host, NO_HOST, Switcher, is_the_applications};
use crate::user::{self, UserFile};

/// The largest message taken from the other computer: a notebook's text
/// (`library::NOTEBOOK_MAX`), escaped, with its rendering, and room.
const OVER_MAX: usize = 512 << 20;

/// The messages on their way to the page before the connection is read no
/// further: one, since each may be as large as that.
const WAITING: usize = 1;

/// This computer's part of the pages of one near end.
pub(crate) struct Own {
    user: Arc<UserFile>,
    memory: Mutex<Memory>,
    switcher: Option<Switcher>,
    /// What a lost connection asks is shown in the page
    /// ([`super::Setup::one_window`]).
    pub(crate) asks_here: bool,
    pages: Arc<Pages>,
    _watcher: Option<user::Watcher>,
}

/// The pages open, each by what it is told by.
#[derive(Default)]
struct Pages(Mutex<Vec<mpsc::UnboundedSender<String>>>);

impl Pages {
    fn tell_all(&self, m: &Message) {
        if let Ok(text) = serde_json::to_string(m) {
            lock(&self.0).retain(|p| p.send(text.clone()).is_ok());
        }
    }

    fn page(&self) -> mpsc::UnboundedReceiver<String> {
        let (tx, rx) = mpsc::unbounded_channel();
        lock(&self.0).push(tx);
        rx
    }
}

/// What tells a message's kind; the rest of it is not read.
#[derive(Deserialize)]
struct Head {
    #[serde(default)]
    t: String,
    #[serde(default)]
    id: Option<u64>,
}

fn head(text: &str) -> Option<Head> {
    serde_json::from_str(text).ok()
}

/// The page's requests that went over, by their ids, and which of them is
/// `hello`.
#[derive(Default)]
struct Sent {
    ids: HashSet<u64>,
    hello: Option<u64>,
}

/// The requests that may be this computer's to answer.
const OURS: &[&str] = &[
    "look",
    "remember",
    "libraries",
    "switch",
    "open-folder",
    "forget",
    "settings-file",
    "manual",
    "menus",
];

/// Whether what is remembered under `key` is of this device's page: not the
/// library's (its tabs), nor the address of a Jupyter server, which the
/// other computer connects to.
fn of_this_device(key: &str) -> bool {
    memory::scope(key) == Some(Scope::Device) && key != "jupyter"
}

impl Own {
    /// `settings`: the person's settings file here; `data`: this computer's
    /// data folder, for what the page remembers. In a runtime, where the
    /// settings are watched.
    pub(crate) fn new(
        settings: Option<PathBuf>,
        data: Option<&Path>,
        shell_keys: Vec<KeyBlock>,
        host: Option<Arc<dyn Host>>,
    ) -> Own {
        let user = Arc::new(UserFile::new(settings, shell_keys));
        let pages = Arc::new(Pages::default());
        let told = pages.clone();
        let watcher = user.path().is_some().then(|| {
            user::watch(user.clone(), move |m| told.tell_all(m), || ())
                .inspect_err(|e| eprintln!("{}", user::unwatched(e)))
                .ok()
        });
        Own {
            user,
            memory: Mutex::new(Memory::open(data, None)),
            switcher: host.map(Switcher::new),
            asks_here: false,
            pages,
            _watcher: watcher.flatten(),
        }
    }

    /// Who commits where git names no one, by the settings here.
    pub(super) fn git_person(&self) -> Option<GitPerson> {
        self.user.git_person()
    }

    /// The page's message, when it is answered here: its request, or why it
    /// is none.
    fn mine(&self, text: &str) -> Option<Result<Request, Box<Message>>> {
        let t = head(text)?.t;
        if !OURS.contains(&t.as_str()) {
            return None;
        }
        match protocol::parse_request(text) {
            Ok(Request::Remember { key, .. }) if !of_this_device(&key) => None,
            read => Some(read),
        }
    }

    /// Answers a request that is this computer's. (It may wait for the disk
    /// or for the application.)
    fn answer(&self, request: Request) -> Message {
        let id = request.id();
        match self.done(request) {
            Ok(answer) => Message::ok(id, answer),
            Err((code, why)) => Message::error(Some(id), code, &why),
        }
    }

    fn done(&self, request: Request) -> Result<Answer, Refusal> {
        let io = |why: String| (ErrorCode::Io, why);
        match request {
            Request::Look { look, .. } => {
                if let Some(m) = self.user.choose(look).map_err(io)? {
                    self.pages.tell_all(&m);
                }
                Ok(Answer::Done {})
            }
            Request::Remember { key, value, .. } => {
                let kept = lock(&self.memory).remember(&key, &value);
                kept.map_err(|e| match e.kind() {
                    std::io::ErrorKind::InvalidInput => (ErrorCode::BadRequest, e.to_string()),
                    _ => io(format!("not remembered: {e}")),
                })?;
                Ok(Answer::Done {})
            }
            request if is_the_applications(&request) => match &self.switcher {
                Some(s) => s.answer(request),
                None => Err((ErrorCode::NoLibraries, NO_HOST.to_string())),
            },
            _ => Err((ErrorCode::BadRequest, "not this computer’s".to_string())),
        }
    }

    /// What the page is given of the other computer's message, which may be
    /// made to be read otherwise here than there: nothing of one whose kind
    /// and id are not plain (a name twice, a number that is no id), nor of an
    /// answer to what never went over.
    fn given(&self, text: &str, sent: &mut Sent) -> Option<String> {
        let Head { t, id } = head(text)?;
        if t == "settings" {
            return None;
        }
        if let Some(id) = id {
            if !sent.ids.remove(&id) {
                return None;
            }
            if sent.hello == Some(id) {
                sent.hello = None;
                if t == "ok" {
                    return self.hello(text);
                }
            }
        }
        Some(text.to_string())
    }

    /// `hello`'s answer with what is this computer's in the other one's
    /// place.
    fn hello(&self, text: &str) -> Option<String> {
        let mut v: Value = serde_json::from_str(text).ok()?;
        let hello = v.as_object_mut()?;
        let (settings, notes) = self.user.current();
        hello.insert("settings".into(), serde_json::to_value(settings).ok()?);
        hello.insert("settings-notes".into(), json!(notes));
        let there = hello.remove("memory");
        let mut remembered = lock(&self.memory).values();
        remembered.retain(|k, _| of_this_device(k));
        for (k, v) in there.iter().filter_map(Value::as_object).flatten() {
            if let (false, Some(v)) = (of_this_device(k), v.as_str()) {
                remembered.insert(k.clone(), v.to_string());
            }
        }
        hello.insert("memory".into(), json!(remembered));
        let s = self.switcher.as_ref();
        for (name, has) in [
            ("libraries", s.is_some()),
            ("remote", s.is_some_and(Switcher::has_remote)),
            ("manual", s.is_some_and(Switcher::has_manual)),
            ("settings-file", s.is_some_and(Switcher::has_settings)),
            ("menus", s.is_some_and(Switcher::wants_menus)),
            ("asks-here", self.asks_here),
        ] {
            hello.insert(name.into(), json!(has));
        }
        Some(v.to_string())
    }
}

/// The page's WebSocket and the other computer's, until either ends.
/// `far`: the stream the other one's is on.
pub(super) async fn carry(own: Arc<Own>, page: WebSocket, far: hyper::upgrade::Upgraded) {
    let limits = WebSocketConfig::default()
        .max_message_size(Some(OVER_MAX))
        .max_frame_size(Some(OVER_MAX));
    let far = WebSocketStream::from_raw_socket(TokioIo::new(far), Role::Client, Some(limits)).await;
    let (mut to_far, mut from_far) = far.split();
    let (mut to_page, mut from_page) = page.split();
    let (tx, mut rx) = mpsc::channel::<String>(WAITING);
    let mut told = own.pages.page();
    let sent = Mutex::new(Sent::default());
    let answers = async {
        loop {
            let text = tokio::select! {
                Some(text) = rx.recv() => text,
                Some(text) = told.recv() => text,
                else => break,
            };
            if to_page.send(Said::Text(text.into())).await.is_err() {
                break;
            }
        }
    };
    let comes = async {
        while let Some(Ok(m)) = from_far.next().await {
            let text = match m {
                Over::Text(text) => text,
                Over::Close(_) => break,
                _ => continue,
            };
            let Some(text) = own.given(&text, &mut lock(&sent)) else {
                continue;
            };
            if tx.send(text).await.is_err() {
                break;
            }
        }
    };
    let goes = async {
        while let Some(Ok(m)) = from_page.next().await {
            let text = match m {
                Said::Text(text) => text,
                Said::Close(_) => break,
                // (the server says that messages are text)
                Said::Binary(bytes) => {
                    if to_far.send(Over::Binary(bytes)).await.is_err() {
                        break;
                    }
                    continue;
                }
                _ => continue,
            };
            let answer = match own.mine(&text) {
                None => {
                    if let Some(Head { t, id: Some(id) }) = head(&text) {
                        let mut sent = lock(&sent);
                        sent.ids.insert(id);
                        if t == "hello" {
                            sent.hello = Some(id);
                        }
                    }
                    let over = Utf8Bytes::from(text.as_str());
                    if to_far.send(Over::Text(over)).await.is_err() {
                        break;
                    }
                    continue;
                }
                Some(Err(no)) => *no,
                Some(Ok(request)) => {
                    let (own, id) = (own.clone(), request.id());
                    let done = tokio::task::spawn_blocking(move || own.answer(request));
                    done.await.unwrap_or_else(|_| {
                        Message::error(Some(id), ErrorCode::Io, "the request stopped")
                    })
                }
            };
            let Ok(text) = serde_json::to_string(&answer) else {
                break;
            };
            if tx.send(text).await.is_err() {
                break;
            }
        }
    };
    tokio::select! {
        () = answers => {}
        () = comes => {}
        () = goes => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_computer_gives_no_settings_and_no_answer_unasked() {
        let own = Own::new(None, None, Vec::new(), None);
        let asked = || Sent {
            ids: [1, 2].into(),
            hello: Some(1),
        };
        let page = |text: &str| own.given(text, &mut asked());
        for text in [
            r#"{"t":"settings","settings":{"write":{"size":31}}}"#,
            // (read otherwise by the page: the last name counts there)
            r#"{"t":"x","t":"settings","settings":{"write":{"size":31}}}"#,
            r#"{"t":"x","\u0074":"settings"}"#,
            r#"{"t":"error","t":"ok","id":1,"settings":{}}"#,
            r#"{"t":"ok","id":7,"id":1,"settings":{}}"#,
            r#"{"t":"ok","id":1.0,"settings":{}}"#,
            r#"{"t":"ok","id":1e0,"settings":{}}"#,
            r#"{"t":"ok","id":"1"}"#,
            r#"{"t":"ok","id":3,"libraries":[]}"#,
            "[]x",
            "",
        ] {
            assert_eq!(page(text), None, "{text}");
        }
        let deep = format!(
            r#"{{"t":"ok","id":1,"x":{}{}}}"#,
            "[".repeat(200),
            "]".repeat(200)
        );
        assert_eq!(page(&deep), None);
        for text in [
            r#"{"t":"ok","id":2,"text":"one"}"#,
            r#"{"t":"error","id":1,"code":"io","message":"no"}"#,
            r#"{"t":"saved","path":"a.md","version":3}"#,
        ] {
            assert_eq!(page(text).as_deref(), Some(text));
        }
        // an answer is given once, and `hello`'s with this computer's values
        let mut sent = asked();
        let hello = r#"{"t":"ok","id":1,"settings":{"write":{"size":31}},"libraries":true}"#;
        let v: Value = serde_json::from_str(&own.given(hello, &mut sent).unwrap()).unwrap();
        assert_eq!(v["libraries"], false);
        assert_ne!(v["settings"]["write"]["size"], 31);
        assert_eq!(own.given(hello, &mut sent), None);
    }
}
