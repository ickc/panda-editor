//! One command run on another computer over Panda's own SSH (DESIGN, "A
//! library over SSH", "With Panda's own SSH"): what the system's `ssh` does
//! for a library over SSH, where a sandbox lets no program be started. The
//! key, the known hosts and the algorithms are `own.rs`'s.
//!
//! - **Jump hosts** are gone through one inside the other: each only passes
//!   on an encrypted connection to the next (`direct-tcpip`), and is signed
//!   in to and its key checked as the last one is.
//! - **Signing in**: Panda's key first, then what the host still asks for
//!   (keyboard-interactive, or a password), for which the person is asked.
//!   With nobody to ask, the key alone.
//! - **A host's key** that is new is asked about, with its fingerprint; one
//!   that is not the key Panda knows is refused, whatever the person says.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client::{self, AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::PrivateKeyWithHashAlg;
use russh::{Channel, ChannelMsg, MethodKind, MethodSet};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};
use tokio::sync::{mpsc, oneshot};

use super::hosts;
use super::own::{Client, Opening, Own, Seen, opening_failure, preferred};
use super::ssh::{Address, Failure, clean};

/// How long a host is waited for, the person's own time not counted.
const CONNECT_WITHIN: Duration = Duration::from_secs(20);

/// Wrong passwords and codes taken for one host, as `ssh` does.
const TRIES: usize = 3;

/// A host may ask for this many things before it is given up.
const ROUNDS: usize = 20;

/// What is held of either direction before the other side waits.
const HELD: usize = 256 << 10;

/// What the person is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub text: String,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Not shown as it is typed.
    Secret,
    Text,
    /// `yes` is yes, anything else no.
    YesNo,
}

pub type Answer = Pin<Box<dyn Future<Output = Option<String>> + Send>>;

/// Asks the person; `None`: no answer will come.
pub type Asks = Arc<dyn Fn(Question) -> Answer + Send + Sync>;

/// The person, asked while the time a host is given stands still.
#[derive(Clone)]
pub(super) struct Person {
    asks: Asks,
    waiting: Arc<AtomicUsize>,
}

/// Counts one question while it waits, however that ends.
struct Waits(Arc<AtomicUsize>);

impl Drop for Waits {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Person {
    async fn ask(&self, text: String, kind: Kind) -> Option<String> {
        self.waiting.fetch_add(1, Ordering::Relaxed);
        let _over = Waits(self.waiting.clone());
        (self.asks)(Question { text, kind }).await
    }

    /// Whether the new host at `host` is the one the person means.
    pub(super) async fn trusts(&self, host: &str, port: u16, key: &russh::keys::PublicKey) -> bool {
        let text = format!(
            "Panda has not connected to {} before.\nIts {} key is {}\nIs it the computer you mean? (yes/no)",
            hosts::name(host, port),
            key.algorithm().as_str(),
            hosts::fingerprint(key),
        );
        self.ask(text, Kind::YesNo).await.as_deref() == Some("yes")
    }
}

/// Why there is no command running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub why: String,
    /// Trying again by itself is of no use, or does harm.
    pub person: bool,
    /// The host whose key is not the one known, by its name in the known
    /// hosts ([`hosts::KnownHosts::forget`]).
    pub changed: Option<String>,
}

impl Refusal {
    fn person(why: impl Into<String>) -> Refusal {
        Refusal {
            why: why.into(),
            person: true,
            changed: None,
        }
    }
}

/// A command that runs, until this is dropped.
pub struct Command {
    /// Its standard input (ended by a shutdown, or by dropping this) and
    /// output.
    pub stream: DuplexStream,
    /// The lines of its standard error, cut where they are long; to be read
    /// for as long as it runs.
    pub said: mpsc::Receiver<String>,
    pub running: Running,
}

/// The command, and the connections it runs over.
pub struct Running {
    ended: oneshot::Receiver<Option<u32>>,
    task: tokio::task::JoinHandle<()>,
}

impl Running {
    /// Its exit status, once it ends; `None` when the connection ended first.
    pub async fn status(&mut self) -> Option<u32> {
        (&mut self.ended).await.ok().flatten()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // (the connections go with it)
        self.task.abort();
    }
}

/// Runs `command` at `at`, reached through the hosts `through`, in turn.
/// `asks`: `None` when nobody is there to answer.
pub async fn run(
    own: &Arc<Own>,
    at: &Address,
    through: &[Address],
    command: &str,
    asks: Option<Asks>,
) -> Result<Command, Refusal> {
    let person = asks.map(|asks| Person {
        asks,
        waiting: Arc::default(),
    });
    let mut signed_in: Vec<Handle<Client>> = Vec::new();
    for hop in through.iter().chain([at]) {
        let port = hop.port.unwrap_or(22);
        let next = async {
            match signed_in.last() {
                None => sign_in(own, hop, tcp(&hop.host, port).await?, &person).await,
                Some(before) => {
                    let channel = before
                        .channel_open_direct_tcpip(&hop.host, port.into(), "127.0.0.1", 0)
                        .await
                        .map_err(|e| {
                            Opening::NotAnswering(format!(
                                "the computer before it does not reach it: {e}"
                            ))
                        })
                        .map_err(|o| refusal(o, hop, &Seen::default(), own))?;
                    sign_in(own, hop, channel.into_stream(), &person).await
                }
            }
        };
        let handle = match within(&person, next).await {
            Some(r) => r?,
            None => {
                let why = format!("no answer within {} s", CONNECT_WITHIN.as_secs());
                return Err(refusal(
                    Opening::NotAnswering(why),
                    hop,
                    &Seen::default(),
                    own,
                ));
            }
        };
        signed_in.push(handle);
    }
    let started = async {
        let last = signed_in.last()?;
        let channel = last.channel_open_session().await.ok()?;
        channel.exec(true, command).await.ok()?;
        Some(channel)
    };
    let Some(Some(channel)) = within(&None, started).await else {
        return Err(Refusal::person(format!(
            "{} runs no command for Panda.",
            at.host
        )));
    };
    let (stream, theirs) = tokio::io::duplex(HELD);
    let (lines, said) = mpsc::channel(16);
    let (end, ended) = oneshot::channel();
    let task = tokio::spawn(async move {
        let code = pump(channel, theirs, lines).await;
        let _ = end.send(code);
        drop(signed_in);
    });
    Ok(Command {
        stream,
        said,
        running: Running { ended, task },
    })
}

/// `f`, unless it takes longer than [`CONNECT_WITHIN`] without the time the
/// person is asked in.
async fn within<T>(person: &Option<Person>, f: impl Future<Output = T>) -> Option<T> {
    const TICK: Duration = Duration::from_millis(100);
    let mut left = CONNECT_WITHIN;
    tokio::pin!(f);
    let mut tick = tokio::time::interval(TICK);
    loop {
        tokio::select! {
            r = &mut f => return Some(r),
            _ = tick.tick() => {
                let asking = person.as_ref().is_some_and(|p| p.waiting.load(Ordering::Relaxed) > 0);
                if !asking {
                    left = left.checked_sub(TICK)?;
                }
            }
        }
    }
}

async fn tcp(host: &str, port: u16) -> Result<tokio::net::TcpStream, Refusal> {
    let no = |why: String| Refusal {
        why: format!("no connection to {host}: {}", clean(&why, 200)),
        person: false,
        changed: None,
    };
    let stream = tokio::net::TcpStream::connect((host, port))
        .await
        .map_err(|e| no(e.to_string()))?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// The words for why `hop` is not connected to.
fn refusal(o: Opening, hop: &Address, seen: &Seen, own: &Own) -> Refusal {
    let host = &hop.host;
    let user = hop.user.as_deref().unwrap_or(own.user());
    let passing = |why: String| Refusal {
        why,
        person: false,
        changed: None,
    };
    match opening_failure(o, host, hop.port.unwrap_or(22), seen, user) {
        Failure::Offline(e) | Failure::NotAnswering(e) => {
            passing(format!("no connection to {host}: {e}"))
        }
        Failure::Protocol(e) => passing(format!("the connection to {host} failed: {e}")),
        Failure::NewHost(key) => Refusal::person(format!(
            "{host} is new to Panda, and its key was not accepted ({}).",
            key.fingerprint
        )),
        Failure::Changed { seen, known, .. } => Refusal {
            why: format!(
                "{host} is not the computer Panda knows by that name, or its key was changed: it \
                 shows {}, and Panda knows {}. Someone may be reading along: ask whoever looks \
                 after it before you go on.",
                seen.fingerprint,
                known.join(", ")
            ),
            person: true,
            changed: Some(hosts::name(host, hop.port.unwrap_or(22))),
        },
        Failure::Weak { what, theirs } => Refusal::person(format!(
            "{host} offers no {what} that Panda takes, only {theirs}."
        )),
        Failure::AuthRefused { user } => Refusal::person(format!("{host} refused {user}.")),
        Failure::Key(why) => Refusal::person(why),
        Failure::ExecRefused => Refusal::person(format!("{host} runs no command for Panda.")),
    }
}

/// SSH over `stream` to `hop`: its key checked, the person signed in.
async fn sign_in(
    own: &Arc<Own>,
    hop: &Address,
    stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    person: &Option<Person>,
) -> Result<Handle<Client>, Refusal> {
    let port = hop.port.unwrap_or(22);
    let user = hop.user.as_deref().unwrap_or(own.user()).to_string();
    let (known, _) = own.hosts().keys(&hop.host, port);
    let config = Arc::new(client::Config {
        preferred: preferred(&known),
        nodelay: true,
        ..client::Config::default()
    });
    let seen: Seen = Arc::new(Mutex::new(None));
    let handler = Client::new(&hop.host, port, own.clone(), seen.clone(), person.clone());
    let no = |e: russh::Error| refusal(Opening::Ssh(e), hop, &seen, own);
    let mut h = client::connect_stream(config, stream, handler)
        .await
        .map_err(no)?;
    // (a key that cannot be had is no reason not to ask for a password)
    let mut last = match own.key().private() {
        Ok(key) => {
            let key = PrivateKeyWithHashAlg::new(key, None);
            h.authenticate_publickey(user.clone(), key).await
        }
        Err(_) => h.authenticate_none(user.clone()).await,
    }
    .map_err(no)?;
    let mut tries = 0;
    let mut asked = false;
    let who = format!("{user}@{}", hop.host);
    for _ in 0..ROUNDS {
        let (left, partial) = match last {
            AuthResult::Success => return Ok(h),
            AuthResult::Failure {
                remaining_methods,
                partial_success,
            } => (remaining_methods, partial_success),
        };
        // (one thing accepted, another asked for: no wrong answer)
        tries = if partial { 0 } else { tries };
        let Some(person) = person else {
            return Err(Refusal::person(format!(
                "{} asks for more than Panda’s key: connect again.",
                hop.host
            )));
        };
        if tries == TRIES {
            break;
        }
        tries += 1;
        let before = std::mem::replace(&mut asked, true);
        last = if left.contains(&MethodKind::KeyboardInteractive) {
            match interactive(&mut h, &user, &who, person).await {
                Some(r) => r.map_err(no)?,
                None => break,
            }
        } else if left.contains(&MethodKind::Password) {
            let text = format!("{who}’s password:");
            let Some(password) = person.ask(text, Kind::Secret).await else {
                break;
            };
            h.authenticate_password(user.clone(), password)
                .await
                .map_err(no)?
        } else if before {
            break;
        } else {
            return Err(Refusal::person(format!(
                "{} takes a key only: add Panda’s to ~/.ssh/authorized_keys there, as {user}.",
                hop.host
            )));
        };
    }
    Err(refusal(Opening::AuthRefused, hop, &seen, own))
}

/// The host's own questions, put to the person; `None`: not answered.
async fn interactive(
    h: &mut Handle<Client>,
    user: &str,
    who: &str,
    person: &Person,
) -> Option<Result<AuthResult, russh::Error>> {
    let mut next = h
        .authenticate_keyboard_interactive_start(user, None::<String>)
        .await;
    for _ in 0..ROUNDS {
        let (instructions, prompts) = match next {
            Err(e) => return Some(Err(e)),
            Ok(KeyboardInteractiveAuthResponse::Success) => return Some(Ok(AuthResult::Success)),
            Ok(KeyboardInteractiveAuthResponse::Failure {
                remaining_methods,
                partial_success,
            }) => {
                return Some(Ok(AuthResult::Failure {
                    remaining_methods,
                    partial_success,
                }));
            }
            Ok(KeyboardInteractiveAuthResponse::InfoRequest {
                instructions,
                prompts,
                ..
            }) => (instructions, prompts),
        };
        let mut answers = Vec::new();
        for p in prompts.iter().take(ROUNDS) {
            let kind = if p.echo { Kind::Text } else { Kind::Secret };
            let text = format!("({who}) {instructions}\n{}", p.prompt);
            answers.push(person.ask(text, kind).await?);
        }
        next = h.authenticate_keyboard_interactive_respond(answers).await;
    }
    Some(Ok(AuthResult::Failure {
        remaining_methods: MethodSet::empty(),
        partial_success: false,
    }))
}

/// The command's channel and `near`, each given what the other says; its exit
/// status.
async fn pump(
    channel: Channel<client::Msg>,
    near: DuplexStream,
    lines: mpsc::Sender<String>,
) -> Option<u32> {
    let (mut theirs, ours) = channel.split();
    let (mut typed, mut shown) = tokio::io::split(near);
    let up = async {
        let mut buf = vec![0; 32 << 10];
        loop {
            match typed.read(&mut buf).await {
                Ok(n) if n > 0 => {
                    if ours.data(&buf[..n]).await.is_err() {
                        break;
                    }
                }
                _ => {
                    let _ = ours.eof().await;
                    break;
                }
            }
        }
        // (what it still says is heard to its end)
        std::future::pending::<()>().await;
    };
    let down = async {
        let mut code = None;
        let mut line = Vec::new();
        while let Some(m) = theirs.wait().await {
            match m {
                ChannelMsg::Data { data } => {
                    // (nobody reads it: it is only left to end)
                    let _: io::Result<()> = shown.write_all(&data).await;
                }
                ChannelMsg::ExtendedData { data, ext: 1 } => {
                    for b in data.iter() {
                        match b {
                            b'\n' => {
                                let text = String::from_utf8_lossy(&line).into_owned();
                                line.clear();
                                let _ = lines.send(text).await;
                            }
                            b if line.len() < 4096 => line.push(*b),
                            _ => {}
                        }
                    }
                }
                ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                ChannelMsg::Failure => break,
                _ => {}
            }
        }
        if !line.is_empty() {
            let text = String::from_utf8_lossy(&line).into_owned();
            let _ = lines.send(text).await;
        }
        let _ = shown.shutdown().await;
        code
    };
    tokio::select! {
        code = down => code,
        () = up => None,
    }
}
