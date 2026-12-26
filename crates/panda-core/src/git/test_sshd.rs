//! The tests' own SSH server: in process, on the loopback
//! only, serving local bare repositories by running git's own
//! `git-upload-pack` and `git-receive-pack` on them. Never the real
//! network, never anyone's keys, agent or `~/.ssh`: its host keys are made
//! for each server, and the one client key it takes is the test's.
//!
//! It also plays the hostile peers of Panda's own SSH ([`Serve`], [`Algos`],
//! [`raw`]). Used by panda-core's tests (included by `#[path]`), by the
//! server's example `test_sshd` (the browser tests and the launch check), so
//! it uses nothing of Panda's but `test_system`, which the program that
//! includes it names.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::test_system as system;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::{Algorithm, HashAlg, PrivateKey, PublicKey};
use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId, MethodKind, MethodSet, cipher, kex, mac};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// What the server does when asked to run a command.
#[derive(Clone, Debug)]
pub enum Serve {
    /// Runs the command on the local repository (`git-upload-pack
    /// '/path'`, `git-receive-pack '/path'`; nothing else).
    Git,
    /// Runs `bash -c SCRIPT`, the command in `$last` (the stand-in
    /// `ssh`'s bodies of the sync's tests).
    Script(String),
    /// Refuses every key.
    RefuseAuth,
    /// Takes the command and never answers it.
    NoExecReply,
    /// Refuses to run the command.
    RefuseExec,
    /// Runs git, and drops the connection after this many bytes of its
    /// answer.
    CloseAfter(usize),
    /// Runs git, then says this exit status (whatever git said), or with
    /// `cut`, ends git's answer after that many bytes and says 0.
    ExitStatus { status: u32, cut: Option<usize> },
    /// Opens channels of every kind towards the client before answering;
    /// what the client said to each is kept ([`Sshd::opened`]).
    OpenChannels,
    /// Sends a megabyte of standard error, then runs git.
    LoudStderr,
}

/// The algorithms the server offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algos {
    /// russh's defaults: what a modern OpenSSH offers.
    Modern,
    /// Only what Panda refuses: Diffie-Hellman group 14 with SHA-1,
    /// AES-CTR with HMAC-SHA1.
    WeakKex,
    /// A host key of RSA signed with SHA-1 (`ssh-rsa`) only.
    ShaOneRsa,
}

struct Shared {
    root: PathBuf,
    allowed: Mutex<Vec<PublicKey>>,
    keys: Mutex<Vec<PrivateKey>>,
    serve: Mutex<Serve>,
    algos: Mutex<Algos>,
    log: PathBuf,
    opened: Mutex<Vec<String>>,
    /// A file of OpenSSH public key lines also taken, read at each
    /// signing in (the launch check: the key added as a person adds it).
    allow_file: Mutex<Option<PathBuf>>,
    /// A password also taken, and a code asked for after it.
    password: Mutex<Option<(String, Option<String>)>>,
}

/// A server, on `127.0.0.1:port`, ended when dropped.
pub struct Sshd {
    pub port: u16,
    shared: Arc<Shared>,
    rt: Option<tokio::runtime::Runtime>,
}

/// An Ed25519 key from the system's random source.
pub fn ed25519() -> PrivateKey {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).expect("random");
    PrivateKey::from(Ed25519Keypair::from_seed(&seed))
}

impl Sshd {
    /// A server for the repositories under `root`, taking `allowed`, its
    /// commands written in `log` (one line each: `connect`, `auth USER`,
    /// the command).
    pub fn start(root: &Path, allowed: Vec<PublicKey>, log: &Path) -> Sshd {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("test-sshd")
            .enable_all()
            .build()
            .expect("runtime");
        let listener = listen(&rt);
        let port = listener.local_addr().expect("addr").port();
        let shared = Arc::new(Shared {
            root: root.to_path_buf(),
            allowed: Mutex::new(allowed),
            keys: Mutex::new(vec![ed25519()]),
            serve: Mutex::new(Serve::Git),
            algos: Mutex::new(Algos::Modern),
            log: log.to_path_buf(),
            opened: Mutex::new(Vec::new()),
            allow_file: Mutex::new(None),
            password: Mutex::new(None),
        });
        let s = shared.clone();
        rt.spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    continue;
                };
                // (as russh's own listener does with `nodelay`: without
                // it, each answer waits on the delayed ACK, 40 ms)
                let _ = socket.set_nodelay(true);
                let s = s.clone();
                tokio::spawn(async move {
                    s.log("connect");
                    let config = Arc::new(s.config());
                    let h = Handler {
                        shared: s.clone(),
                        stdin: Default::default(),
                    };
                    if let Ok(running) = server::run_stream(config, socket, h).await {
                        let _ = running.await;
                    }
                });
            }
        });
        Sshd {
            port,
            shared,
            rt: Some(rt),
        }
    }

    pub fn serve(&self, s: Serve) {
        *self.shared.serve.lock().unwrap() = s;
    }

    pub fn algos(&self, a: Algos) {
        if a == Algos::ShaOneRsa {
            *self.shared.keys.lock().unwrap() = vec![rsa_key()];
        }
        *self.shared.algos.lock().unwrap() = a;
    }

    /// The host's key replaced by a new one (as a server reinstalled, or
    /// someone in between).
    pub fn new_host_key(&self) {
        *self.shared.keys.lock().unwrap() = vec![ed25519()];
    }

    pub fn host_key(&self) -> PublicKey {
        self.shared.keys.lock().unwrap()[0].public_key().clone()
    }

    pub fn allow(&self, k: PublicKey) {
        self.shared.allowed.lock().unwrap().push(k);
    }

    /// Keys also taken from `file` (OpenSSH's lines), read at each
    /// signing in.
    pub fn allow_file(&self, file: &Path) {
        *self.shared.allow_file.lock().unwrap() = Some(file.to_path_buf());
    }

    /// `password` taken too, and `code` asked for after it, if there is one.
    pub fn password(&self, password: &str, code: Option<&str>) {
        let both = (password.to_string(), code.map(str::to_string));
        *self.shared.password.lock().unwrap() = Some(both);
    }

    /// Every connection dropped, and none taken.
    pub fn stop(&mut self) {
        if let Some(rt) = self.rt.take() {
            end(rt);
        }
    }

    /// What the client answered to each channel the server opened.
    pub fn opened(&self) -> Vec<String> {
        self.shared.opened.lock().unwrap().clone()
    }
}

/// A runtime ended: waited for, unless inside another runtime (an async
/// test), where it may not block.
fn end(rt: tokio::runtime::Runtime) {
    if tokio::runtime::Handle::try_current().is_ok() {
        rt.shutdown_background();
    } else {
        rt.shutdown_timeout(Duration::from_secs(2));
    }
}

impl Drop for Sshd {
    fn drop(&mut self) {
        if let Some(rt) = self.rt.take() {
            end(rt);
        }
    }
}

/// An RSA key, by the system's `ssh-keygen` into a folder of its own (only
/// the hostile `ssh-rsa` test needs one; made, not kept).
fn rsa_key() -> PrivateKey {
    let d = std::env::temp_dir().join(format!(
        "panda-test-rsa-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("k");
    let ok = std::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "rsa", "-b", "2048", "-N", "", "-f"])
        .arg(&f)
        .env_clear()
        .envs(system::environment())
        .status()
        .expect("ssh-keygen")
        .success();
    assert!(ok);
    let k = russh::keys::load_secret_key(&f, None).expect("rsa key");
    let _ = std::fs::remove_dir_all(&d);
    k
}

impl Shared {
    fn log(&self, line: &str) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log)
        {
            let _ = writeln!(f, "{line}");
        }
    }

    fn config(&self) -> server::Config {
        let algos = *self.algos.lock().unwrap();
        let mut preferred = russh::Preferred::default();
        match algos {
            Algos::Modern => {}
            Algos::WeakKex => {
                // (by name: compiled in only where the build asks for
                // them, as panda-core's tests do)
                let weak = (
                    kex::Name::try_from("diffie-hellman-group14-sha1"),
                    cipher::Name::try_from("aes128-ctr"),
                    mac::Name::try_from("hmac-sha1"),
                );
                let (Ok(k), Ok(c), Ok(m)) = weak else {
                    panic!("the weak algorithms are not in this build");
                };
                preferred.kex = std::borrow::Cow::Owned(vec![k]);
                preferred.cipher = std::borrow::Cow::Owned(vec![c]);
                preferred.mac = std::borrow::Cow::Owned(vec![m]);
            }
            Algos::ShaOneRsa => {
                preferred.key = std::borrow::Cow::Owned(vec![Algorithm::Rsa { hash: None }]);
            }
        }
        let _ = HashAlg::Sha256;
        server::Config {
            keys: self.keys.lock().unwrap().clone(),
            preferred,
            methods: match *self.password.lock().unwrap() {
                None => MethodSet::from(&[MethodKind::PublicKey][..]),
                Some(_) => MethodSet::from(&[MethodKind::PublicKey, MethodKind::Password][..]),
            },
            auth_rejection_time: Duration::from_millis(10),
            auth_rejection_time_initial: Some(Duration::ZERO),
            inactivity_timeout: Some(Duration::from_secs(120)),
            nodelay: true,
            ..server::Config::default()
        }
    }
}

/// Each channel's way to its command's standard input (`None`: its end).
type Stdins = Arc<
    Mutex<
        std::collections::HashMap<ChannelId, tokio::sync::mpsc::UnboundedSender<Option<Vec<u8>>>>,
    >,
>;

struct Handler {
    shared: Arc<Shared>,
    stdin: Stdins,
}

/// The path that [`system::posix`] wrote so.
fn of_posix(p: &str) -> PathBuf {
    match p.strip_prefix('/').and_then(|r| r.split_once('/')) {
        Some((drive, rest)) if cfg!(windows) => {
            Path::new(&format!(r"{}:\", drive.to_uppercase())).join(rest.replace('/', "\\"))
        }
        _ => p.into(),
    }
}

/// The repository path of `git-upload-pack '/path'`, and the command.
fn parse(command: &str) -> Option<(&'static str, PathBuf)> {
    for c in ["git-upload-pack", "git-receive-pack"] {
        if let Some(rest) = command.strip_prefix(c).and_then(|r| r.strip_prefix(' ')) {
            let p = rest.strip_prefix('\'')?.strip_suffix('\'')?;
            if p.contains('\'') {
                return None;
            }
            return Some((c, of_posix(p)));
        }
    }
    None
}

impl server::Handler for Handler {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: russh::server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        if matches!(*self.shared.serve.lock().unwrap(), Serve::RefuseAuth) {
            self.shared.log(&format!("refused {user}"));
            return Ok(Auth::reject());
        }
        let from_file: Vec<PublicKey> = self
            .shared
            .allow_file
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .unwrap_or_default()
            .lines()
            .filter_map(|l| PublicKey::from_openssh(l.trim()).ok())
            .collect();
        let ok = self
            .shared
            .allowed
            .lock()
            .unwrap()
            .iter()
            .chain(from_file.iter())
            .any(|k| k.key_data() == key.public_key.key_data());
        self.shared
            .log(&format!("{} {user}", if ok { "auth" } else { "refused" }));
        Ok(if ok { Auth::Accept } else { Auth::reject() })
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        let taken = self.shared.password.lock().unwrap().clone();
        let right = taken.as_ref().is_some_and(|(p, _)| p == password);
        let said = if right { "right" } else { "wrong" };
        self.shared.log(&format!("password {user} {said}"));
        Ok(match taken {
            Some((_, None)) if right => Auth::Accept,
            Some((_, Some(_))) if right => Auth::Reject {
                proceed_with_methods: Some(MethodSet::from(&[MethodKind::KeyboardInteractive][..])),
                partial_success: true,
            },
            // (russh would not take a second one, as every server does)
            _ => Auth::Reject {
                proceed_with_methods: Some(MethodSet::from(
                    &[MethodKind::PublicKey, MethodKind::Password][..],
                )),
                partial_success: false,
            },
        })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _submethods: &str,
        response: Option<server::Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let Some(mut response) = response else {
            return Ok(Auth::Partial {
                name: "".into(),
                instructions: "The code of your device.".into(),
                prompts: vec![("Code: ".into(), true)].into(),
            });
        };
        let taken = self.shared.password.lock().unwrap().clone();
        let code = taken.and_then(|(_, code)| code);
        let right = response.next().map(|b| b.to_vec()) == code.map(String::into_bytes);
        let said = if right { "right" } else { "wrong" };
        self.shared.log(&format!("code {user} {said}"));
        Ok(if right { Auth::Accept } else { Auth::reject() })
    }

    /// The way to another computer (a jump host's).
    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.shared.log(&format!("to {host}:{port}"));
        let there = tokio::net::TcpStream::connect((host, port as u16)).await;
        // (dropped: refused)
        if let Ok(mut there) = there {
            reply.accept().await;
            tokio::spawn(async move {
                let mut here = channel.into_stream();
                let _ = tokio::io::copy_bidirectional(&mut here, &mut there).await;
            });
        }
        Ok(())
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        // (the channel's own messages read, so that none waits: what
        // matters comes to the handler's methods)
        let mut channel = channel;
        tokio::spawn(async move { while channel.wait().await.is_some() {} });
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let command = String::from_utf8_lossy(data).into_owned();
        self.shared.log(&command);
        let serve = self.shared.serve.lock().unwrap().clone();
        let handle = session.handle();
        match serve {
            Serve::NoExecReply => return Ok(()),
            Serve::RefuseExec => {
                session.channel_failure(channel)?;
                return Ok(());
            }
            Serve::OpenChannels => {
                let h = handle.clone();
                let opened = self.shared.clone();
                // (after this method returns: the session's loop answers)
                tokio::spawn(async move {
                    let mut said = Vec::new();
                    said.push(format!(
                        "session {}",
                        h.channel_open_session().await.is_ok()
                    ));
                    said.push(format!("agent {}", h.channel_open_agent().await.is_ok()));
                    said.push(format!(
                        "x11 {}",
                        h.channel_open_x11("127.0.0.1", 6000).await.is_ok()
                    ));
                    said.push(format!(
                        "forwarded-tcpip {}",
                        h.channel_open_forwarded_tcpip("127.0.0.1", 22, "127.0.0.1", 9)
                            .await
                            .is_ok()
                    ));
                    said.push(format!(
                        "direct-tcpip {}",
                        h.channel_open_direct_tcpip("127.0.0.1", 22, "127.0.0.1", 9)
                            .await
                            .is_ok()
                    ));
                    said.push(format!(
                        "forwarded-streamlocal {}",
                        h.channel_open_forwarded_streamlocal("/tmp/x").await.is_ok()
                    ));
                    said.push(format!(
                        "direct-streamlocal {}",
                        h.channel_open_direct_streamlocal("/tmp/x").await.is_ok()
                    ));
                    *opened.opened.lock().unwrap() = said;
                });
            }
            _ => {}
        }
        let mut cmd = match (&serve, parse(&command)) {
            (Serve::Script(body), _) => {
                let mut c = tokio::process::Command::new(system::bash());
                c.arg("-c").arg(body);
                c
            }
            (_, Some((c, path))) if path.starts_with(&self.shared.root) => {
                let mut g = tokio::process::Command::new("git");
                g.arg(c.trim_start_matches("git-")).arg(path);
                g
            }
            _ => {
                session.channel_failure(channel)?;
                return Ok(());
            }
        };
        cmd.env_clear()
            .envs(system::environment())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("last", &command)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let Ok(mut child) = cmd.spawn() else {
            session.channel_failure(channel)?;
            return Ok(());
        };
        session.channel_success(channel)?;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Option<Vec<u8>>>();
        self.stdin.lock().unwrap().insert(channel, tx);
        let mut stdin = child.stdin.take();
        tokio::spawn(async move {
            while let Some(m) = rx.recv().await {
                match (m, stdin.as_mut()) {
                    (Some(b), Some(i)) => {
                        if i.write_all(&b).await.is_err() {
                            stdin = None;
                        }
                    }
                    (None, _) => stdin = None,
                    _ => {}
                }
            }
        });
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let h = handle.clone();
        if matches!(serve, Serve::LoudStderr) {
            let line = vec![b'!'; 1 << 20];
            let _ = h.extended_data(channel, 1, line).await;
        }
        let h2 = h.clone();
        tokio::spawn(async move {
            let mut buf = vec![0u8; 8192];
            while let Ok(n) = stderr.read(&mut buf).await {
                if n == 0
                    || h2
                        .extended_data(channel, 1, buf[..n].to_vec())
                        .await
                        .is_err()
                {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            let mut buf = vec![0u8; 32768];
            let mut sent = 0usize;
            let cut = match serve {
                Serve::CloseAfter(n) => Some(n),
                Serve::ExitStatus { cut, .. } => cut,
                _ => None,
            };
            loop {
                let n = match stdout.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                let n = match cut {
                    Some(c) if sent + n >= c => {
                        let _ = h.data(channel, buf[..c - sent].to_vec()).await;
                        if let Serve::CloseAfter(_) = serve {
                            // (the whole connection dropped, mid-pack)
                            let _ = h
                                .disconnect(
                                    russh::Disconnect::ByApplication,
                                    "bye".into(),
                                    "".into(),
                                )
                                .await;
                            return;
                        }
                        break;
                    }
                    _ => n,
                };
                if h.data(channel, buf[..n].to_vec()).await.is_err() {
                    return;
                }
                sent += n;
            }
            let status = match serve {
                Serve::ExitStatus { status, .. } => {
                    let _ = child.kill().await;
                    status
                }
                _ => child
                    .wait()
                    .await
                    .ok()
                    .and_then(|s| s.code())
                    .unwrap_or(255) as u32,
            };
            let _ = h.exit_status_request(channel, status).await;
            let _ = h.eof(channel).await;
            let _ = h.close(channel).await;
        });
        Ok(())
    }

    async fn data(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(tx) = self.stdin.lock().unwrap().get(&channel) {
            let _ = tx.send(Some(data.to_vec()));
        }
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(tx) = self.stdin.lock().unwrap().remove(&channel) {
            let _ = tx.send(None);
        }
        Ok(())
    }
}

/// A listener on a free port of the loopback, for `rt` (made by the
/// standard library: callable inside another runtime too).
fn listen(rt: &tokio::runtime::Runtime) -> tokio::net::TcpListener {
    let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    l.set_nonblocking(true).expect("nonblocking");
    let _in = rt.enter();
    tokio::net::TcpListener::from_std(l).expect("listener")
}

/// A peer that is not an SSH server: it sends `first` and then nothing,
/// holding the connection open (a handshake that never finishes, a
/// megabyte banner).
pub struct Raw {
    pub port: u16,
    rt: Option<tokio::runtime::Runtime>,
}

impl Drop for Raw {
    fn drop(&mut self) {
        if let Some(rt) = self.rt.take() {
            end(rt);
        }
    }
}

pub fn raw(first: Vec<u8>) -> Raw {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("test-raw")
        .enable_all()
        .build()
        .expect("runtime");
    let listener = listen(&rt);
    let port = listener.local_addr().expect("addr").port();
    let first = Arc::new(first);
    rt.spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                continue;
            };
            let first = first.clone();
            tokio::spawn(async move {
                let _ = socket.write_all(&first).await;
                // (read what comes, answer nothing)
                let mut sink = vec![0u8; 4096];
                while let Ok(n) = socket.read(&mut sink).await {
                    if n == 0 {
                        break;
                    }
                }
            });
        }
    });
    Raw { port, rt: Some(rt) }
}
