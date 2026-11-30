//! A notebook's kernel session (DESIGN, "Power mode: a Jupyter server"):
//! connecting (`connect`), then one task per connected notebook that
//! sends its cells to the kernel one at a time, reads the kernel's
//! messages, and puts each running cell's outputs into the notebook (at
//! most every [`FLUSH`], and when the cell ends), asking for a save when a
//! cell ends and every [`SAVE_EVERY`] while one keeps writing.
//!
//! The session holds the token (in its `Server`) for as long as the
//! notebook is connected, in memory only; when it ends the token is
//! dropped and its bytes overwritten. A page that goes away changes
//! nothing: the core is the client, the run goes on, its outputs are
//! saved.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use hyper::Method;
use panda_core::protocol::{Answer, ErrorCode, KernelInfo, KernelSpec, KernelState, Secret};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Message as WsMessage;

use super::Link;
use super::client::{ANSWER_TIME, Channels, START_TIME, Server};
use super::outputs::{Applied, CellOutputs, cut_note};
use super::runs::Job;
use crate::docs::{Doc, Put, Refusal};

/// How often a running cell's outputs are put into the notebook (and
/// shown) at most.
pub const FLUSH: Duration = Duration::from_millis(250);

/// How often a save is asked for while one cell keeps writing.
pub const SAVE_EVERY: Duration = Duration::from_secs(10);

/// A cell whose reply came is ended this long after the kernel's last
/// word, when its `idle` never comes.
const IDLE_WAIT: Duration = Duration::from_secs(5);

/// How many times, and after how long each, a lost connection to the
/// kernel is made again (with the same session, so that the server replays
/// what the kernel said meanwhile).
const RECONNECT: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

/// How often a kernel just (re)started is asked for its `kernel_info`
/// until the connection hears its IOPub ([`Session::ready`]).
const NUDGE_EVERY: Duration = Duration::from_millis(500);

/// The most kernels a server's list gives the person to choose from.
const KERNELS_MAX: usize = 200;

type Reply = oneshot::Sender<Result<(), String>>;

/// What a page asks of the session.
pub enum Ask {
    Interrupt,
    Restart,
    Disconnect,
    Shutdown,
}

enum Cmd {
    Run(Vec<(Job, String)>),
    Ask(Ask, Reply),
    /// The notebook was removed: end, telling no one.
    LetGo,
}

/// The session's commands, kept with the document.
#[derive(Clone)]
pub struct Handle {
    tx: mpsc::UnboundedSender<Cmd>,
}

impl Handle {
    /// Queues `jobs` (each a cell's job and source); `false` when the
    /// session has ended.
    pub fn run(&self, jobs: Vec<(Job, String)>) -> bool {
        self.tx.send(Cmd::Run(jobs)).is_ok()
    }

    pub async fn ask(&self, what: Ask) -> Result<(), String> {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(Cmd::Ask(what, tx)).is_err() {
            return Err("The kernel is no longer connected.".into());
        }
        rx.await
            .unwrap_or_else(|_| Err("The kernel is no longer connected.".into()))
    }

    pub fn let_go(&self) {
        let _ = self.tx.send(Cmd::LetGo);
    }
}

fn kernel_error(e: String) -> Refusal {
    (ErrorCode::Kernel, e)
}

/// Random hexadecimal digits (a session's and a message's names).
fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    if getrandom::fill(&mut b).is_err() {
        // (names only: unique enough from the clock)
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        return format!("{t:032x}");
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Now, as Jupyter's headers write a date (ISO 8601, UTC).
fn now_iso() -> String {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = d.as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // days to a civil date (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:06}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        d.subsec_micros()
    )
}

/// A string of an untrusted answer, bounded.
fn short(v: &Value) -> String {
    v.as_str().unwrap_or_default().chars().take(200).collect()
}

/// `kernel-connect`: the server's kernels read, one chosen, started, and
/// its WebSocket opened; then the session runs on its own task. Answers
/// the choice instead when the person must make it.
pub async fn connect(
    doc: Arc<Doc>,
    address: String,
    token: Secret,
    kernel: Option<String>,
) -> Result<Answer, Refusal> {
    doc.link_begin()?;
    let made = connect_link(&doc, &address, token, kernel).await;
    if !matches!(made, Ok(Answer::Kernel { .. })) {
        doc.link_set(None);
    }
    made
}

async fn connect_link(
    doc: &Arc<Doc>,
    address: &str,
    token: Secret,
    kernel: Option<String>,
) -> Result<Answer, Refusal> {
    // (the library restricted again while this connects: nothing started,
    // or what was started stopped; DESIGN, "Trusting a library")
    let trusted = doc.trust_watch();
    let restricted = || (ErrorCode::Restricted, crate::trust::RESTRICTED.to_string());
    if !*trusted.borrow() {
        return Err(restricted());
    }
    let server = Server::new(address, token).map_err(kernel_error)?;
    let specs = server
        .request(Method::GET, "api/kernelspecs", None, ANSWER_TIME)
        .await
        .map_err(kernel_error)?
        .unwrap_or_default();
    let default = specs["default"].as_str().map(str::to_string);
    let mut kernels: Vec<KernelSpec> = specs["kernelspecs"]
        .as_object()
        .map(|m| {
            m.iter()
                .take(KERNELS_MAX)
                .map(|(name, k)| KernelSpec {
                    name: name.chars().take(200).collect(),
                    display: short(&k["spec"]["display_name"]),
                    language: short(&k["spec"]["language"]),
                })
                .collect()
        })
        .unwrap_or_default();
    kernels.sort_by(|a, b| a.display.cmp(&b.display));
    if specs.get("kernelspecs").is_none() {
        return Err(kernel_error(format!(
            "{} answered, but not as a Jupyter server does (no kernels listed).",
            server.address.typed
        )));
    }
    let has = |n: &str| kernels.iter().any(|k| k.name == n);
    let wanted = doc.kernel_wanted();
    let chosen = match (&kernel, &wanted, &default) {
        (Some(k), _, _) if has(k) => k.clone(),
        (Some(k), _, _) => {
            return Err(kernel_error(format!(
                "The Jupyter server has no kernel named “{k}”."
            )));
        }
        (None, Some(w), _) if has(w) => w.clone(),
        (None, None, Some(d)) if has(d) => d.clone(),
        _ => {
            return Ok(Answer::Kernels {
                kernels,
                default,
                wanted,
            });
        }
    };
    let display = kernels
        .iter()
        .find(|k| k.name == chosen)
        .map(|k| k.display.clone())
        .unwrap_or_default();
    let mut info = KernelInfo {
        state: KernelState::Connecting,
        name: chosen.clone(),
        display,
        address: server.address.typed.clone(),
        running: 0,
        queued: 0,
    };
    if !*trusted.borrow() {
        return Err(restricted());
    }
    doc.tell_kernel(info.clone(), None);
    let failed = |doc: &Doc, info: &KernelInfo, e: String| {
        let mut gone = info.clone();
        gone.state = KernelState::Disconnected;
        doc.tell_kernel(gone, None);
        kernel_error(e)
    };
    let created = match server
        .request(
            Method::POST,
            "api/kernels",
            Some(json!({ "name": chosen })),
            START_TIME,
        )
        .await
    {
        Ok(v) => v.unwrap_or_default(),
        Err(e) => return Err(failed(doc, &info, e)),
    };
    let id = created["id"].as_str().unwrap_or_default().to_string();
    // (before its first use, the DELETE below included: it goes into
    // addresses, and comes from the server)
    if let Err(e) = super::client::check_kernel_id(&id) {
        return Err(failed(doc, &info, e));
    }
    let session = random_hex(16);
    let ws = match server.channels(&id, &session).await {
        Ok(ws) if *trusted.borrow() => ws,
        Ok(_) => {
            let _ = server
                .request(
                    Method::DELETE,
                    &format!("api/kernels/{id}"),
                    None,
                    ANSWER_TIME,
                )
                .await;
            let mut gone = info.clone();
            gone.state = KernelState::Disconnected;
            doc.tell_kernel(gone, None);
            return Err(restricted());
        }
        Err(e) => {
            // (the kernel just started is stopped, not left running)
            let _ = server
                .request(
                    Method::DELETE,
                    &format!("api/kernels/{id}"),
                    None,
                    ANSWER_TIME,
                )
                .await;
            return Err(failed(doc, &info, e));
        }
    };
    info.state = match created["execution_state"].as_str() {
        Some("idle") => KernelState::Idle,
        Some("busy") => KernelState::Busy,
        _ => KernelState::Starting,
    };
    let (tx, rx) = mpsc::unbounded_channel();
    doc.link_set(Some(Link::Connected(Handle { tx })));
    doc.tell_kernel(info.clone(), None);
    let s = Session {
        doc: doc.clone(),
        server,
        kernel: id,
        session,
        ws,
        rx,
        told: info.clone(),
        info: info.clone(),
        queue: VecDeque::new(),
        current: None,
        seq: 0,
        unproven: false,
        trusted,
    };
    tokio::spawn(s.run());
    Ok(Answer::Kernel { kernel: info })
}

/// The cell running.
struct Current {
    job: Job,
    msg_id: String,
    out: CellOutputs,
    replied: bool,
    idle: bool,
    /// Outputs not yet put into the notebook.
    dirty: bool,
    /// Its cell is gone, or the notebook would grow too large: what comes
    /// is not kept.
    stopped: bool,
    error: bool,
    heard: Instant,
    saved: Instant,
}

struct Session {
    doc: Arc<Doc>,
    server: Server,
    kernel: String,
    session: String,
    ws: Channels,
    rx: mpsc::UnboundedReceiver<Cmd>,
    info: KernelInfo,
    told: KernelInfo,
    queue: VecDeque<(Job, String)>,
    current: Option<Current>,
    seq: u64,
    /// A kernel was started again (a restart, asked or automatic) since
    /// this connection last heard the kernel's IOPub: its subscription to
    /// the new process is not proven, and what the kernel publishes
    /// before it is in place is lost (ZeroMQ's PUB drops it). No cell is
    /// sent until [`Session::ready`] proves it.
    unproven: bool,
    /// Whether the library is trusted: the session ends when it is not.
    trusted: watch::Receiver<bool>,
}

/// Why the session ends.
enum End {
    /// Asked (disconnect, shutdown): the pages are told.
    Asked,
    /// The notebook was removed: no one to tell.
    Quiet,
    /// The connection could not be made again: the pages are told why.
    Lost(String),
}

impl Session {
    async fn run(mut self) {
        let mut tick = tokio::time::interval(FLUSH);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let end = loop {
            if !*self.trusted.borrow_and_update() {
                break End::Lost(crate::trust::ENDED.to_string());
            }
            if let Some(end) = self.start_next().await {
                break end;
            }
            tokio::select! {
                // the library restricted again: checked at the loop's top
                changed = self.trusted.changed() => if changed.is_err() {
                    break End::Quiet;
                },
                m = self.ws.next() => match m {
                    Some(Ok(WsMessage::Text(t))) => self.heard(t.as_str()).await,
                    Some(Ok(WsMessage::Close(_))) | None => {
                        if let Some(end) = self.reconnect("it was closed".into()).await {
                            break end;
                        }
                    }
                    Some(Err(e)) => {
                        let why = match e {
                            tokio_tungstenite::tungstenite::Error::Capacity(_) => format!(
                                "the kernel sent a message larger than {} MB, which is not kept",
                                super::client::MESSAGE_MAX >> 20
                            ),
                            e => self.server.words(e.to_string()),
                        };
                        if let Some(end) = self.reconnect(why).await {
                            break end;
                        }
                    }
                    // (binary messages carry widgets' buffers: not used)
                    Some(Ok(_)) => {}
                },
                c = self.rx.recv() => match c {
                    None | Some(Cmd::LetGo) => break End::Quiet,
                    Some(Cmd::Run(jobs)) => {
                        self.queue.extend(jobs);
                        self.tell(None);
                    }
                    Some(Cmd::Ask(what, reply)) => {
                        if let Some(end) = self.ask(what, reply).await {
                            break end;
                        }
                    }
                },
                _ = tick.tick() => self.tick().await,
            }
        };
        self.end(end).await;
    }

    /// The kernel's state as the pages see it, told when it changed (and
    /// with `message`, always).
    fn tell(&mut self, message: Option<String>) {
        let (running, queued) = self.doc.run_counts();
        self.info.running = running;
        self.info.queued = queued;
        if self.info != self.told || message.is_some() {
            self.told = self.info.clone();
            self.doc.tell_kernel(self.info.clone(), message);
        }
    }

    /// With no cell running, the next queued one starts.
    async fn start_next(&mut self) -> Option<End> {
        while self.current.is_none() {
            if self.queue.is_empty() {
                return None;
            }
            if self.unproven
                && let Err(why) = self.ready().await
            {
                // (a connection lost: the loop makes it again; the queue
                // waits, still unproven)
                if self.unproven && !why.is_empty() {
                    let n = self.queue.len();
                    self.queue.clear();
                    self.doc.clear_runs(false);
                    self.tell(Some(format!(
                        "{why} The {n} cell{} queued {} not run.",
                        if n == 1 { "" } else { "s" },
                        if n == 1 { "was" } else { "were" }
                    )));
                }
                return None;
            }
            let (job, code) = self.queue.pop_front()?;
            let doc = self.doc.clone();
            let started = tokio::task::spawn_blocking(move || doc.run_started(job))
                .await
                .unwrap_or(false);
            if !started {
                // its cell was removed while it waited
                self.doc.run_ended(job);
                continue;
            }
            self.seq += 1;
            let msg_id = format!("{}_{}", self.session, self.seq);
            let request = json!({
                "header": {
                    "msg_id": msg_id,
                    "username": "panda",
                    "session": self.session,
                    "date": now_iso(),
                    "msg_type": "execute_request",
                    "version": "5.3",
                },
                "parent_header": {},
                "metadata": {},
                "content": {
                    "code": code,
                    "silent": false,
                    "store_history": true,
                    "user_expressions": {},
                    "allow_stdin": false,
                    "stop_on_error": true,
                },
                "buffers": [],
                "channel": "shell",
            });
            let now = Instant::now();
            self.current = Some(Current {
                job,
                msg_id,
                out: CellOutputs::new(),
                replied: false,
                idle: false,
                dirty: false,
                stopped: false,
                error: false,
                heard: now,
                saved: now,
            });
            self.tell(None);
            let sent = tokio::time::timeout(
                ANSWER_TIME,
                self.ws.send(WsMessage::Text(request.to_string().into())),
            )
            .await;
            if !matches!(sent, Ok(Ok(()))) {
                return self
                    .reconnect("the cell could not be sent to the kernel".into())
                    .await;
            }
        }
        None
    }

    /// One message from the kernel's WebSocket. Anything not of Jupyter's
    /// shape is left out.
    async fn heard(&mut self, text: &str) {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return;
        };
        let channel = v["channel"].as_str().unwrap_or_default();
        let msg_type = v["header"]["msg_type"]
            .as_str()
            .or_else(|| v["msg_type"].as_str())
            .unwrap_or_default();
        let parent = v["parent_header"]["msg_id"].as_str().unwrap_or_default();
        let content = &v["content"];
        let ours = matches!(&self.current, Some(c) if !parent.is_empty() && c.msg_id == parent);
        if channel == "iopub" && msg_type == "status" {
            let state = match content["execution_state"].as_str() {
                Some("starting") => Some(KernelState::Starting),
                Some("idle") => Some(KernelState::Idle),
                Some("busy") => Some(KernelState::Busy),
                Some("restarting" | "autorestarting") => Some(KernelState::Restarting),
                Some("dead") => Some(KernelState::Dead),
                _ => None,
            };
            if let Some(state) = state {
                self.info.state = state;
            }
            if state == Some(KernelState::Restarting) && !self.unproven {
                // (only the server's own restarter says so: the kernel died
                // and was started again; a restart asked is `ask`'s)
                self.unproven = true;
                self.stop_all(Some(
                    "The kernel died and was started again: what it held is lost.".into(),
                ))
                .await;
                return;
            }
            if state == Some(KernelState::Dead) {
                self.stop_all(Some(
                    "The kernel died: what it held is lost. Restart it, or shut it down.".into(),
                ))
                .await;
                return;
            }
            if ours
                && state == Some(KernelState::Idle)
                && let Some(c) = &mut self.current
            {
                c.idle = true;
            }
        } else if ours {
            let Some(c) = &mut self.current else { return };
            c.heard = Instant::now();
            if channel == "shell" && msg_type == "execute_reply" {
                c.replied = true;
                c.out.count = content["execution_count"].as_i64();
                c.error = content["status"].as_str() == Some("error");
                c.dirty = true;
            } else if channel == "iopub" && !c.stopped {
                match c.out.apply(msg_type, content) {
                    Applied::Nothing => {}
                    Applied::Changed => c.dirty = true,
                    Applied::CutNow => {
                        c.dirty = true;
                        let note = cut_note();
                        self.tell(Some(format!(
                            "A cell's output was cut: {}",
                            note.trim_start_matches("[Panda: ").trim_end_matches("]\n")
                        )));
                    }
                }
            }
        }
        if matches!(&self.current, Some(c) if c.replied && c.idle) {
            self.finish().await;
        }
        self.tell(None);
    }

    /// The clock: a running cell's outputs put into the notebook, a save
    /// asked for now and then, and a cell whose `idle` never came ended.
    async fn tick(&mut self) {
        self.put(false).await;
        if matches!(&self.current, Some(c) if c.replied && c.heard.elapsed() > IDLE_WAIT) {
            self.finish().await;
            self.tell(None);
        }
    }

    /// Puts the running cell's outputs into the notebook, if they changed
    /// (`last`: the cell ended).
    async fn put(&mut self, last: bool) {
        let Some(c) = &mut self.current else { return };
        if c.stopped || !c.dirty {
            return;
        }
        c.dirty = false;
        let (doc, job, json, count) = (self.doc.clone(), c.job, c.out.to_json(), c.out.count);
        let put = tokio::task::spawn_blocking(move || doc.put_outputs(job, &json, count))
            .await
            .unwrap_or_else(|_| Put::Failed("it stopped".into()));
        let message = match put {
            Put::Done => {
                if !last && c.saved.elapsed() >= SAVE_EVERY {
                    c.saved = Instant::now();
                    self.doc.ask_save();
                }
                return;
            }
            Put::Gone => "The cell that was running was removed: what it shows from now on is \
                          not kept (it runs on in the kernel)."
                .to_string(),
            Put::TooLarge => format!(
                "With a cell's outputs the notebook would be larger than {} MB, which Panda \
                 could not open again: what the cell shows from now on is not kept.",
                panda_core::library::NOTEBOOK_MAX >> 20
            ),
            Put::Failed(e) => {
                eprintln!("panda: a cell's outputs could not be put into the notebook: {e}");
                format!("A cell's outputs could not be put into the notebook ({e}).")
            }
        };
        c.stopped = true;
        self.tell(Some(message));
    }

    /// The running cell ended: its outputs and count put into the notebook,
    /// which is saved; after an error, the cells queued are not run.
    async fn finish(&mut self) {
        self.put(true).await;
        let Some(c) = self.current.take() else { return };
        self.doc.run_ended(c.job);
        if c.error && !self.queue.is_empty() {
            let n = self.queue.len();
            self.queue.clear();
            self.doc.clear_runs(false);
            self.tell(Some(format!(
                "A cell raised an error: the {n} cell{} queued after it {} not run.",
                if n == 1 { "" } else { "s" },
                if n == 1 { "was" } else { "were" }
            )));
        }
    }

    /// Ends the running cell where it is and empties the queue (an
    /// interrupt, a restart, a dead kernel, the end).
    async fn stop_all(&mut self, message: Option<String>) {
        self.queue.clear();
        self.doc.clear_runs(false);
        if self.current.is_some() {
            self.finish().await;
        }
        self.tell(message);
    }

    async fn ask(&mut self, what: Ask, reply: Reply) -> Option<End> {
        let kernel = self.kernel.clone();
        let path = |p: &str| format!("api/kernels/{kernel}{p}");
        let (result, end) = match what {
            Ask::Interrupt => {
                // the queue is not run (as Jupyter does); the running cell
                // ends with the kernel's error
                self.queue.clear();
                self.doc.clear_runs(false);
                let r = self
                    .server
                    .request(Method::POST, &path("/interrupt"), None, ANSWER_TIME)
                    .await;
                (r.map(|_| ()), None)
            }
            Ask::Restart => {
                self.info.state = KernelState::Restarting;
                self.stop_all(None).await;
                let r = self
                    .server
                    .request(Method::POST, &path("/restart"), None, START_TIME)
                    .await;
                let r = match r {
                    // (the server answers when the new process replied on a
                    // channel of its own: this connection's IOPub may not
                    // reach it yet; DESIGN, "Power mode: a Jupyter server", restarts)
                    Ok(_) => {
                        self.unproven = true;
                        self.ready().await.map_err(|e| match e.is_empty() {
                            true => "The kernel was started again, but the connection to it was \
                                     lost or it died meanwhile."
                                .to_string(),
                            false => e,
                        })
                    }
                    Err(e) => Err(e),
                };
                if r.is_ok() && self.info.state == KernelState::Restarting {
                    self.info.state = KernelState::Idle;
                }
                (r, None)
            }
            Ask::Disconnect => (Ok(()), Some(End::Asked)),
            Ask::Shutdown => {
                let r = self
                    .server
                    .request(Method::DELETE, &path(""), None, ANSWER_TIME)
                    .await;
                let end = r.is_ok().then_some(End::Asked);
                (r.map(|_| ()), end)
            }
        };
        self.tell(None);
        let _ = reply.send(result);
        end
    }

    /// Proves that this connection hears the kernel's IOPub after the
    /// kernel was started again: a `kernel_info_request` sent every
    /// [`NUDGE_EVERY`] until an IOPub message answering one of them (its
    /// `status`) or an `iopub_welcome` comes, as Jupyter's messaging
    /// documentation says a subscription is known to be in place, and as
    /// Jupyter's server does for a new connection (its "nudge"). Other
    /// messages are heard as usual meanwhile. An error in words (empty
    /// when the connection was lost, or the kernel died, which say so
    /// themselves).
    async fn ready(&mut self) -> Result<(), String> {
        let until = Instant::now() + ANSWER_TIME;
        let mut asked: Vec<String> = Vec::new();
        let mut next = Instant::now();
        while self.unproven {
            let now = Instant::now();
            if now >= until {
                return Err(format!(
                    "The kernel was started again but its outputs did not reach Panda within {} s.",
                    ANSWER_TIME.as_secs()
                ));
            }
            if now >= next {
                self.seq += 1;
                let msg_id = format!("{}_{}", self.session, self.seq);
                let request = json!({
                    "header": {
                        "msg_id": msg_id,
                        "username": "panda",
                        "session": self.session,
                        "date": now_iso(),
                        "msg_type": "kernel_info_request",
                        "version": "5.3",
                    },
                    "parent_header": {},
                    "metadata": {},
                    "content": {},
                    "buffers": [],
                    "channel": "shell",
                });
                let sent = tokio::time::timeout(
                    ANSWER_TIME,
                    self.ws.send(WsMessage::Text(request.to_string().into())),
                )
                .await;
                if !matches!(sent, Ok(Ok(()))) {
                    return Err(String::new());
                }
                asked.push(msg_id);
                next = now + NUDGE_EVERY;
            }
            let m = match tokio::time::timeout_at(next.into(), self.ws.next()).await {
                Err(_) => continue,
                Ok(m) => m,
            };
            let t = match m {
                Some(Ok(WsMessage::Text(t))) => t,
                // (binary messages carry widgets' buffers: not used)
                Some(Ok(WsMessage::Binary(_) | WsMessage::Ping(_) | WsMessage::Pong(_))) => {
                    continue;
                }
                // (lost: the loop's next read finds it so and makes it again)
                _ => return Err(String::new()),
            };
            let proof = serde_json::from_str::<Value>(t.as_str()).is_ok_and(|v| {
                let msg_type = v["header"]["msg_type"].as_str().unwrap_or_default();
                let parent = v["parent_header"]["msg_id"].as_str().unwrap_or_default();
                v["channel"] == "iopub"
                    && (msg_type == "iopub_welcome" || asked.iter().any(|a| a == parent))
            });
            if proof {
                self.unproven = false;
            } else {
                self.heard(t.as_str()).await;
                if self.info.state == KernelState::Dead {
                    return Err(String::new());
                }
            }
        }
        Ok(())
    }

    /// The kernel's connection was lost (`why`): made again, with the same
    /// session, a few times; else the session ends.
    async fn reconnect(&mut self, why: String) -> Option<End> {
        for wait in RECONNECT {
            tokio::time::sleep(wait).await;
            if let Ok(ws) = self.server.channels(&self.kernel, &self.session).await {
                self.ws = ws;
                if self.current.is_some() {
                    self.tell(Some(format!(
                        "The connection to the kernel was lost ({why}) and made again: what the \
                         running cell showed meanwhile may be missing."
                    )));
                }
                if let Some(c) = &self.current
                    && c.replied
                {
                    // (its end may have been lost: ended now)
                    self.finish().await;
                }
                return None;
            }
        }
        let running = self.current.is_some();
        Some(End::Lost(format!(
            "The connection to the kernel was lost ({why}) and could not be made again{}. The \
             kernel may still be running on the server: connect again to go on (with a new \
             kernel).",
            if running {
                "; what the running cell showed after that is not here"
            } else {
                ""
            }
        )))
    }

    async fn end(mut self, end: End) {
        self.queue.clear();
        if self.current.is_some() {
            self.put(true).await;
            if let Some(c) = self.current.take() {
                self.doc.run_ended(c.job);
            }
        }
        self.doc.clear_runs(true);
        self.doc.link_set(None);
        let message = match end {
            End::Quiet => None,
            End::Asked => Some(None),
            End::Lost(why) => Some(Some(why)),
        };
        if let Some(message) = message {
            let mut info = self.info.clone();
            info.state = KernelState::Disconnected;
            info.running = 0;
            info.queued = 0;
            self.doc.tell_kernel(info, message);
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), self.ws.close(None)).await;
        // (the server, and its token, dropped here: the token's bytes
        // overwritten)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_as_jupyter_writes_them() {
        let d = now_iso();
        assert_eq!(d.len(), 27, "{d}");
        assert!(
            d.starts_with("20") && d.ends_with('Z') && &d[10..11] == "T",
            "{d}"
        );
    }
}
