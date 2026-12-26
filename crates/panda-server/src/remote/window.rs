//! "Open Remote…" of the desktop applications (DESIGN, "A library over SSH",
//! "In the applications"): the near end with a page of its own in the
//! terminal's place, `connect.html`, shown in a small window: where to
//! connect, what `ssh` asks (a password, a code, a new host's key), why not.
//!
//! The page asks [`Window::answer`] for the state ([`Shown`]) and says what
//! the person chose. `ssh` asks through its `SSH_ASKPASS`: the application's
//! own program started again ([`askpass`]), which hands the question to this
//! server, under a secret of its own, and prints the answer. An answer is
//! kept nowhere.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use panda_core::{save, settings, user};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};

use crate::host::Host;

use super::{Ask, Link, Near, NoLink, Remote, Target, clean, host_of, lock};

/// The variable that makes [`askpass`] of a start of the application: where
/// it asks, `PORT/SECRET`.
const ASKPASS: &str = "PANDA_ASKPASS";

/// The computers connected to, in the data folder: what the page offers.
const FILE: &str = "remote.json";
const KEPT: usize = 10;

/// The largest answer or question read.
const BODY_MAX: usize = 64 << 10;

/// How many of `ssh`'s lines are shown.
const LINES: usize = 50;

/// The page's question for a new state is answered after this long without
/// one.
const STATE_WITHIN: Duration = Duration::from_secs(20);

/// What the application does for the near end. Called from its threads.
pub trait Events: Send + Sync {
    /// Whether the library of `key` ([`key_of`]) is open already; its window
    /// comes to the front, and this one is done with.
    fn is_open(&self, key: &str) -> bool;
    /// The library is open: its window, on `note`.
    fn opened(&self, key: &str, note: Option<String>);
    /// The person is asked something: the page is to be seen.
    fn asks(&self);
    /// Connected: the page has nothing to say.
    fn settled(&self);
    /// The person goes back to where they were ([`Setup::one_window`]).
    fn left(&self) {}
}

/// What [`crate::shell::start_remote`] is given.
pub struct Setup {
    pub ui: PathBuf,
    pub data: PathBuf,
    pub settings: Option<PathBuf>,
    /// The `PATH` that `ssh`, and what its configuration starts, are found
    /// on, when it is not this process's.
    pub path: Box<dyn Fn() -> Option<OsString> + Send + Sync>,
    /// The program that is [`askpass`] when it is started so.
    pub askpass: PathBuf,
    /// What connects where no `ssh` can be started.
    pub own_ssh: Option<super::OwnSsh>,
    /// What the application does for the library's page.
    pub host: Option<Arc<dyn Host>>,
    /// The key ([`kept`]) of the library to connect to at once.
    pub connect: Option<String>,
    /// The application has one window (a phone's): the page of "Open
    /// Remote…" has a way back, and what a lost connection asks is shown in
    /// the library's page, over what is typed there.
    pub one_window: bool,
    pub events: Arc<dyn Events>,
}

/// What the person chose in the page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Choice {
    host: String,
    path: String,
    jump: String,
}

enum Act {
    Connect(Choice),
    Cancel,
}

/// What the page shows.
#[derive(Clone, Default)]
struct Shown {
    version: u64,
    /// `form`, `connecting`, `open` or `lost`.
    phase: &'static str,
    host: String,
    /// Where the person connects, for the form.
    to: Choice,
    why: Option<String>,
    said: Vec<String>,
    /// What `ssh` asks, the oldest first: one at a time is shown.
    asked: Vec<Question>,
    /// The computer whose key is not the one Panda's own SSH knows.
    changed: Option<String>,
}

#[derive(Clone)]
struct Question {
    id: u64,
    text: String,
    /// `secret`, `text` (shown as it is typed), `yes` (yes or no) or `note`
    /// (nothing to answer: a key to touch).
    kind: &'static str,
}

pub(crate) struct Window {
    setup: Setup,
    port: u16,
    /// The askpass's way in: not the page's, so that what `ssh` is told
    /// opens nothing else.
    secret: String,
    shown: watch::Sender<Shown>,
    acts: mpsc::Sender<Act>,
    answers: Mutex<HashMap<u64, oneshot::Sender<String>>>,
    next: AtomicU64,
    /// The public half of the key Panda's own SSH signs in with, or why there
    /// is none; made when the page first asks.
    key: tokio::sync::OnceCell<Option<Result<String, String>>>,
}

/// A question that is over, however it ends: answered, `ssh` gone, or the
/// application closing.
struct Asked<'a>(&'a Window, u64);

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        lock(&self.0.answers).remove(&self.1);
        self.0.show(|s| s.asked.retain(|q| q.id != self.1));
    }
}

impl Window {
    pub(crate) fn new(setup: Setup, port: u16) -> io::Result<(Window, Acts)> {
        let (acts, taken) = mpsc::channel(4);
        let first = setup.connect.as_ref().and_then(|key| {
            let mut all = choices(&setup.data).into_iter();
            all.find(|c| c.key().as_ref() == Some(key))
        });
        let shown = Shown {
            phase: if first.is_some() {
                "connecting"
            } else {
                "form"
            },
            to: first.clone().unwrap_or_default(),
            ..Shown::default()
        };
        if let Some(first) = first {
            let _ = acts.try_send(Act::Connect(first));
        }
        let window = Window {
            setup,
            port,
            secret: settings::random_id()?,
            shown: watch::Sender::new(shown),
            acts,
            answers: Mutex::default(),
            next: AtomicU64::new(1),
            key: tokio::sync::OnceCell::new(),
        };
        Ok((window, Acts(taken)))
    }

    fn show(&self, change: impl FnOnce(&mut Shown)) {
        self.shown.send_modify(|s| {
            change(s);
            s.version += 1;
        });
    }

    fn phase(&self, phase: &'static str, why: Option<String>) {
        self.show(|s| {
            s.phase = phase;
            s.why = why;
        });
    }

    /// A line of `ssh`'s, or of the other computer's.
    pub(super) fn said(&self, line: &str) {
        let line = clean(line, 300);
        if !line.trim().is_empty() {
            self.show(|s| {
                if s.said.len() < LINES {
                    s.said.push(line);
                }
            });
        }
    }

    /// What makes `ssh` ask here.
    pub(super) fn environment(&self) -> Vec<(&'static str, OsString)> {
        let mut v = vec![
            ("SSH_ASKPASS", self.setup.askpass.clone().into_os_string()),
            // (OpenSSH 8.4 and later: with or without a terminal)
            ("SSH_ASKPASS_REQUIRE", "force".into()),
            (ASKPASS, format!("{}/{}", self.port, self.secret).into()),
        ];
        // (before 8.4 it asks so only where there seems to be a screen)
        if std::env::var_os("DISPLAY").is_none() {
            v.push(("DISPLAY", "panda".into()));
        }
        v
    }

    // ---- the page and the askpass ----

    /// A request under the page's secret path, `None` when it is not this
    /// page's.
    pub(super) async fn answer(&self, req: &mut Request) -> Option<Response> {
        let path = req.uri().path().strip_prefix("/connect/")?.to_string();
        // (never for what the other computer had the page show)
        if req.method() == Method::POST && !crate::same_origin(req.headers()) {
            return Some(StatusCode::FORBIDDEN.into_response());
        }
        let res = match (req.method(), path.as_str()) {
            (&Method::GET, "state") => {
                let seen = req.uri().query().and_then(|q| q.parse().ok());
                self.state(seen).await
            }
            (&Method::POST, "open") => match body(req).await {
                Some(v) => {
                    let text = |k: &str| v[k].as_str().unwrap_or_default().trim().to_string();
                    self.act(Act::Connect(Choice {
                        host: text("host"),
                        path: text("path"),
                        jump: text("jump"),
                    }))
                }
                None => StatusCode::BAD_REQUEST.into_response(),
            },
            (&Method::GET, "healthz") => "ok\n".into_response(),
            (&Method::POST, "cancel") => self.act(Act::Cancel),
            (&Method::POST, "leave") if self.setup.one_window => {
                self.setup.events.left();
                StatusCode::NO_CONTENT.into_response()
            }
            (&Method::POST, "forget") => self.forget_host(),
            (&Method::POST, "answer") => match body(req).await {
                Some(v) => {
                    let to = v["id"]
                        .as_u64()
                        .and_then(|id| lock(&self.answers).remove(&id));
                    if let (Some(to), Some(text)) = (to, v["text"].as_str()) {
                        let _ = to.send(text.lines().next().unwrap_or_default().to_string());
                    }
                    StatusCode::NO_CONTENT.into_response()
                }
                None => StatusCode::BAD_REQUEST.into_response(),
            },
            _ => StatusCode::NOT_FOUND.into_response(),
        };
        Some(unkept(res))
    }

    fn act(&self, act: Act) -> Response {
        match self.acts.try_send(act) {
            Ok(()) => StatusCode::NO_CONTENT.into_response(),
            Err(_) => StatusCode::CONFLICT.into_response(),
        }
    }

    /// The state, once it is another than the one `seen`.
    async fn state(&self, seen: Option<u64>) -> Response {
        let mut shown = self.shown.subscribe();
        let new = shown.wait_for(|s| Some(s.version) != seen);
        let s = match tokio::time::timeout(STATE_WITHIN, new).await {
            Ok(Ok(s)) => s.clone(),
            _ => self.shown.borrow().clone(),
        };
        let asked = s
            .asked
            .first()
            .map(|q| json!({ "id": q.id, "text": q.text, "kind": q.kind }));
        let key = self.key.get_or_init(|| self.key()).await;
        let state = json!({
            "version": s.version,
            "phase": s.phase,
            "host": s.host,
            "to": written(&s.to),
            "why": s.why,
            "said": s.said,
            "asked": asked,
            "changed": s.changed,
            "own": self.setup.own_ssh.is_some(),
            "one-window": self.setup.one_window,
            "key": key.as_ref().and_then(|k| k.as_ref().ok()),
            "no-key": key.as_ref().and_then(|k| k.as_ref().err()),
            "kept": choices(&self.setup.data).iter().map(written).collect::<Vec<_>>(),
        });
        let json = [(header::CONTENT_TYPE, "application/json")];
        (json, state.to_string()).into_response()
    }

    /// The askpass's request (`/SECRET/ask`): answered once the person has.
    pub(super) async fn askpass(&self, req: &mut Request) -> Option<Response> {
        let uri = crate::under(&self.secret, req.uri())?;
        if uri.path() != "/ask" || req.method() != Method::POST {
            return Some(StatusCode::NOT_FOUND.into_response());
        }
        let Some(v) = body(req).await else {
            return Some(StatusCode::BAD_REQUEST.into_response());
        };
        if self.shown.borrow().phase != "connecting" {
            return Some(StatusCode::GONE.into_response());
        }
        let text = asked_text(v["text"].as_str().unwrap_or_default());
        let kind = match v["hint"].as_str() {
            Some("none") => "note",
            Some("confirm") => "yes",
            _ if text.contains("(yes/no") => "yes",
            _ => "secret",
        };
        Some(unkept(match self.ask(text, kind).await {
            Some(answer) => answer.into_response(),
            None => StatusCode::GONE.into_response(),
        }))
    }

    /// Asks the person; `None`: the question is over with no answer.
    async fn ask(&self, text: String, kind: &'static str) -> Option<String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (to, answered) = oneshot::channel();
        lock(&self.answers).insert(id, to);
        let _over = Asked(self, id);
        self.show(|s| s.asked.push(Question { id, text, kind }));
        self.setup.events.asks();
        answered.await.ok()
    }

    // ---- Panda's own SSH ----

    /// What asks here for Panda's own SSH.
    #[cfg(feature = "own-ssh")]
    pub(super) fn asks(self: &Arc<Self>) -> panda_core::git::run::Asks {
        use panda_core::git::run::Kind;
        let window = Arc::downgrade(self);
        Arc::new(move |q| {
            let window = window.clone();
            Box::pin(async move {
                let kind = match q.kind {
                    Kind::Secret => "secret",
                    Kind::Text => "text",
                    Kind::YesNo => "yes",
                };
                window.upgrade()?.ask(asked_text(&q.text), kind).await
            })
        })
    }

    #[cfg(feature = "own-ssh")]
    async fn key(&self) -> Option<Result<String, String>> {
        use panda_core::git::key::openssh;
        let own = self.setup.own_ssh.clone()?;
        // (the Keychain may take its time)
        let key = tokio::task::spawn_blocking(move || own.key().public().map(|k| openssh(&k)));
        Some(key.await.unwrap_or_else(|e| Err(e.to_string())))
    }

    #[cfg(not(feature = "own-ssh"))]
    async fn key(&self) -> Option<Result<String, String>> {
        None
    }

    /// The computer whose key has changed is as one never seen: the next
    /// connection shows its new key and asks.
    fn forget_host(&self) -> Response {
        let changed = self.shown.borrow().changed.clone();
        #[cfg(feature = "own-ssh")]
        if let (Some(own), Some(host)) = (&self.setup.own_ssh, &changed) {
            if let Err(why) = own.hosts().forget(host) {
                self.show(|s| s.why = Some(why));
                return StatusCode::CONFLICT.into_response();
            }
            self.show(|s| (s.changed, s.why) = (None, None));
            return StatusCode::NO_CONTENT.into_response();
        }
        let _ = changed;
        StatusCode::CONFLICT.into_response()
    }

    // ---- the connection ----

    fn remote(&self, choice: &Choice) -> Result<Remote, String> {
        let target = choice.target()?;
        #[cfg(feature = "own-ssh")]
        if let Some(own) = &self.setup.own_ssh
            && own.user().is_empty()
            && std::iter::once(choice.host.as_str())
                .chain(choice.jump.split(',').filter(|j| !j.is_empty()))
                .any(|at| !at.contains('@'))
        {
            return Err("Write who you are there too: USER@HOST.".into());
        }
        let jump = match choice.jump.as_str() {
            "" => None,
            j => Some(super::jump(j).map_err(|_| {
                "The computer to go through is written HOST, USER@HOST or USER@HOST:PORT; several with commas."
            })?),
        };
        let read = |file: &PathBuf| user::read(file, &user::UserSettings::default()).settings;
        let settings = self.setup.settings.as_ref().map(read).unwrap_or_default();
        Ok(Remote {
            target,
            jump,
            program: None,
            install: settings.remote.install,
            git: true,
            application: true,
            own_ssh: self.setup.own_ssh.clone(),
        })
    }

    /// A connection the person asked for, who may cancel it (`None`).
    async fn connect(
        self: &Arc<Self>,
        remote: &Remote,
        path: &Option<OsString>,
        acts: &mut Acts,
        near: &Near,
    ) -> Option<Result<Link, NoLink>> {
        self.show(|s| {
            s.phase = "connecting";
            s.host = remote.host().to_string();
            s.why = None;
            s.changed = None;
            s.said.clear();
        });
        let done = tokio::select! {
            done = remote.link(path.as_deref(), Ask::Page(self), &near.own) => Some(done),
            () = acts.cancelled() => None,
        };
        // (`ssh` is gone: whatever it still asks is answered by nothing)
        lock(&self.answers).clear();
        self.show(|s| {
            s.asked.clear();
            if let Some(Err(no)) = &done {
                s.changed = no.changed.clone();
            }
        });
        done
    }

    /// Connects where the page says, then keeps the connection.
    pub(crate) async fn run(self: &Arc<Self>, near: &Near, mut acts: Acts) {
        let mut path = None;
        let (remote, mut link) = loop {
            let Some(choice) = acts.connect().await else {
                return;
            };
            self.show(|s| s.to = choice.clone());
            let remote = match self.remote(&choice) {
                Ok(remote) => remote,
                Err(why) => {
                    self.phase("form", Some(why));
                    continue;
                }
            };
            if self.setup.events.is_open(&key_of(&remote.target)) {
                self.phase("form", None);
                continue;
            }
            if path.is_none() {
                self.phase("connecting", None);
                let this = self.clone();
                let asked = tokio::task::spawn_blocking(move || (this.setup.path)()).await;
                path = asked.ok().flatten().or_else(|| std::env::var_os("PATH"));
            }
            match self.connect(&remote, &path, &mut acts, near).await {
                Some(Ok(link)) => {
                    keep(&self.setup.data, choice);
                    break (remote, link);
                }
                Some(Err(no)) => self.phase("form", Some(no.why)),
                None => self.phase("form", None),
            }
        };
        let events = &self.setup.events;
        *lock(&near.send) = Some(link.pipe.send.clone());
        events.opened(&key_of(&remote.target), link.pipe.note.clone());
        loop {
            *lock(&near.send) = Some(link.pipe.send.clone());
            self.phase("open", None);
            events.settled();
            tokio::select! {
                _ = &mut link.pipe.ended => {}
                () = near.unanswered() => {}
            }
            *lock(&near.send) = None;
            // (`ssh` ended with it)
            drop(link);
            self.phase("lost", None);
            // by itself, begun again when the application comes back on the
            // screen; or at once, asking, when the person says so
            let by_itself = loop {
                tokio::select! {
                    done = remote.by_itself(path.as_deref(), &near.own) => break Some(done),
                    () = near.back.notified() => {}
                    asked = acts.connect() => match asked {
                        Some(_) => break None,
                        None => return,
                    },
                }
            };
            link = match by_itself {
                Some(Ok(link)) => link,
                other => {
                    let mut asked = other.is_none();
                    if let Some(Err(why)) = other {
                        self.phase("lost", Some(why));
                        events.asks();
                    }
                    loop {
                        if !std::mem::take(&mut asked) && acts.connect().await.is_none() {
                            return;
                        }
                        match self.connect(&remote, &path, &mut acts, near).await {
                            Some(Ok(link)) => break link,
                            Some(Err(no)) => self.phase("lost", Some(no.why)),
                            None => self.phase("lost", None),
                        }
                    }
                }
            };
        }
    }
}

/// What the page asked for, in turn.
pub(crate) struct Acts(mpsc::Receiver<Act>);

impl Acts {
    async fn connect(&mut self) -> Option<Choice> {
        loop {
            if let Act::Connect(choice) = self.0.recv().await? {
                return Some(choice);
            }
        }
    }

    async fn cancelled(&mut self) {
        while let Some(act) = self.0.recv().await {
            if matches!(act, Act::Cancel) {
                return;
            }
        }
        std::future::pending().await
    }
}

/// The library's name for the application: the address `panda open` takes.
fn key_of(target: &Target) -> String {
    let at = &target.at;
    let user = at.user.as_ref().map(|u| format!("{u}@"));
    let port = at.port.map(|p| format!(":{p}"));
    format!(
        "ssh://{}{}{}/{}",
        user.unwrap_or_default(),
        at.host,
        port.unwrap_or_default(),
        target.path.trim_start_matches('/').trim_end_matches('/')
    )
}

/// A question as it is shown: `ssh`'s words and the other computer's, the
/// lines kept but the empty ones, which would push who asks out of sight.
fn asked_text(text: &str) -> String {
    let lines = text.lines().map(|l| clean(l, 300).trim_end().to_string());
    let lines: Vec<String> = lines.filter(|l| !l.is_empty()).take(LINES).collect();
    lines.join("\n").trim().to_string()
}

async fn body(req: &mut Request) -> Option<Value> {
    let body = std::mem::replace(req.body_mut(), Body::empty());
    let bytes = axum::body::to_bytes(body, BODY_MAX).await.ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn unkept(mut res: Response) -> Response {
    let no_store = header::HeaderValue::from_static("no-store");
    res.headers_mut().insert(header::CACHE_CONTROL, no_store);
    res
}

// ---- the computers connected to ----

impl Choice {
    fn target(&self) -> Result<Target, String> {
        let host = self.host.strip_prefix("ssh://").unwrap_or(&self.host);
        let at =
            host_of(host).ok_or("The computer is written HOST, USER@HOST or USER@HOST:PORT.")?;
        // (a path that begins nowhere begins in the home folder, where `ssh`
        // begins)
        let path = match self.path.as_str() {
            p if p.starts_with('/') || p == "~" || p.starts_with("~/") => p.to_string(),
            "" => return Err("Which folder there? ~ is your home folder.".into()),
            p => format!("~/{p}"),
        };
        if path == "/" || path.chars().any(char::is_control) {
            return Err("That is not a folder Panda opens.".into());
        }
        Ok(Target { at, path })
    }

    fn key(&self) -> Option<String> {
        self.target().ok().map(|t| key_of(&t))
    }
}

/// The libraries of other computers connected to, the latest first, each by
/// its key: the address `panda open` takes.
pub fn kept(data: &Path) -> Vec<String> {
    choices(data).iter().filter_map(Choice::key).collect()
}

/// Takes the library of `key` off that list.
pub fn forget(data: &Path, key: &str) -> io::Result<()> {
    let mut all = choices(data);
    all.retain(|c| c.key().as_deref() != Some(key));
    write(data, &all)
}

fn written(c: &Choice) -> Value {
    json!({ "host": c.host, "path": c.path, "jump": c.jump })
}

/// The last ones, the latest first; none when they cannot be read.
fn choices(data: &Path) -> Vec<Choice> {
    let text = std::fs::read_to_string(data.join(FILE)).unwrap_or_default();
    let v: Value = serde_json::from_str(&text).unwrap_or_default();
    let read = |c: &Value| {
        Some(Choice {
            host: c["host"].as_str()?.to_string(),
            path: c["path"].as_str()?.to_string(),
            jump: c["jump"].as_str().unwrap_or_default().to_string(),
        })
    };
    let all = v["computers"].as_array().cloned().unwrap_or_default();
    all.iter().filter_map(read).take(KEPT).collect()
}

fn keep(data: &Path, choice: Choice) {
    let mut all = choices(data);
    let key = choice.key();
    all.retain(|c| c.key() != key);
    all.insert(0, choice);
    all.truncate(KEPT);
    if let Err(e) = write(data, &all) {
        eprintln!("panda: {}: {e}", data.join(FILE).display());
    }
}

fn write(data: &Path, all: &[Choice]) -> io::Result<()> {
    let v = json!({ "computers": all.iter().map(written).collect::<Vec<_>>() });
    let file = data.join(FILE);
    std::fs::create_dir_all(data)?;
    save::write_atomic_via(&file, format!("{v:#}\n").as_bytes(), data)
}

// ---- the program `ssh` asks through ----

/// When this process was started by `ssh` to ask something ([`ASKPASS`]):
/// asks the application, prints the answer, and says how to end. An
/// application's `main` calls it before anything else.
pub fn askpass() -> Option<i32> {
    let at = std::env::var(ASKPASS).ok()?;
    let text = std::env::args().nth(1).unwrap_or_default();
    let hint = std::env::var("SSH_ASKPASS_PROMPT").unwrap_or_default();
    Some(match ask(&at, &text, &hint) {
        Some(answer) => {
            println!("{answer}");
            // (`confirm`: the status is the answer)
            i32::from(hint == "confirm" && answer != "yes")
        }
        None => 1,
    })
}

fn ask(at: &str, text: &str, hint: &str) -> Option<String> {
    use std::io::{Read, Write};
    let (port, secret) = at.split_once('/')?;
    let to = (std::net::Ipv4Addr::LOCALHOST, port.parse().ok()?);
    let mut tcp = std::net::TcpStream::connect(to).ok()?;
    let body = json!({ "text": text, "hint": hint }).to_string();
    write!(
        tcp,
        "POST /{secret}/ask HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .ok()?;
    // (for as long as the person takes)
    let mut answer = String::new();
    tcp.read_to_string(&mut answer).ok()?;
    let (head, body) = answer.split_once("\r\n\r\n")?;
    head.starts_with("HTTP/1.1 200 ").then(|| body.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_does_not_hide_who_asks_it() {
        let asked = format!(
            "(me@box) {}Enter passphrase:\n1. Push\n",
            "\n \n".repeat(45)
        );
        assert_eq!(asked_text(&asked), "(me@box)\nEnter passphrase:\n1. Push");
    }

    #[test]
    fn the_computers_connected_to_are_kept_the_latest_first() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        assert!(choices(&data).is_empty());
        let c = |n: usize| Choice {
            host: format!("me@box{n}"),
            path: "~/notes".into(),
            jump: String::new(),
        };
        for n in [1, 2, 1] {
            keep(&data, c(n));
        }
        assert_eq!(choices(&data), [c(1), c(2)]);
        // (one library, however it is written)
        let same = Choice {
            path: "notes/".into(),
            jump: "gate".into(),
            ..c(2)
        };
        keep(&data, same.clone());
        assert_eq!(choices(&data), [same, c(1)]);
        let keys = ["ssh://me@box2/~/notes", "ssh://me@box1/~/notes"];
        assert_eq!(kept(&data), keys);
        forget(&data, keys[0]).unwrap();
        assert_eq!(choices(&data), [c(1)]);
        for n in 0..20 {
            keep(&data, c(n));
        }
        assert_eq!(choices(&data).len(), KEPT);
        std::fs::write(data.join(FILE), "{").unwrap();
        assert!(choices(&data).is_empty());
    }
}
