//! Panda's own SSH, under libgit2 (DESIGN, "Git in Panda", decision 3 and
//! "Panda's own SSH"): the transport of the Mac application and the
//! phone, where there is no system `ssh` to start. `russh` (its
//! cryptography by `ring`), one connection kept for a whole sync, a channel
//! for each operation running `git-upload-pack 'PATH'` or
//! `git-receive-pack 'PATH'`; nothing else is asked of the host: no agent,
//! no forwarding, no pty, no shell, no environment. Channels the host opens
//! towards Panda are refused.
//!
//! The same address rule, refusals of a repository's settings, bounds and
//! stop as the system's `ssh` (`ssh.rs`, `sync.rs`): each wait on the
//! connection is bounded by the same [`super::ssh::Limits`] (nothing moving
//! for `idle`, too slow after `grace`, the person's stop), the connection's
//! opening (the name looked up, TCP, the SSH handshake, the key's
//! signature) by `connect` as a whole, and every byte the host sends, its
//! banner, its handshake and its messages of no use included, counts
//! towards `bytes`, at the socket, before russh reads it.
//!
//! **Only modern algorithms** ([`preferred`]): key exchange by ML-KEM's
//! hybrid with X25519, or X25519 alone; the host's key Ed25519, or RSA
//! signed with SHA-2 (never SHA-1's `ssh-rsa`); AES-GCM or
//! ChaCha20-Poly1305 (authenticated ciphers, so no MAC is used); no
//! compression; OpenSSH's strict key exchange.
//!
//! **The host's key** is checked against Panda's known hosts
//! (`hosts.rs`): known, the sync goes on; new, the sync stops and the
//! person is asked, with its fingerprint; another than known, refused.

use std::borrow::Cow;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use git2::transport::SmartSubtransportStream;
use russh::client::{self, ChannelOpenHandle, Handle, Msg};
pub use russh::keys::PublicKey;
use russh::keys::{Algorithm, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{Channel, ChannelMsg, cipher, compression, kex, mac};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use super::hosts::{self, KnownHosts, Verdict};

use super::key::{Key, KeyStore};
use super::run::Person;
use super::ssh::{Address, Ended, Failure, Session, clean};

/// Panda's own SSH: its key and its known hosts, for the process.
pub struct Own {
    key: Key,
    hosts: KnownHosts,
    /// The user when the address names none (as `ssh` uses the local
    /// user's name).
    user: String,
}

/// The folder of Panda's data folder that holds the known hosts and, with
/// the file store, the key.
pub const FOLDER: &str = "ssh";

impl std::fmt::Debug for Own {
    // (the key's place and the known hosts' file; never the key)
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Own")
            .field("key", &self.key.place())
            .field("hosts", &self.hosts.file())
            .field("user", &self.user)
            .finish()
    }
}

impl Own {
    /// Panda's own SSH with the key in `store`, the known hosts in
    /// `folder/known_hosts`, and `user` when an address names none.
    pub fn new(store: Arc<dyn KeyStore>, folder: &std::path::Path, user: String) -> Own {
        Own {
            key: Key::new(store),
            hosts: KnownHosts::new(folder.join("known_hosts")),
            user,
        }
    }

    pub fn key(&self) -> &Key {
        &self.key
    }

    pub fn hosts(&self) -> &KnownHosts {
        &self.hosts
    }

    /// The user when an address names none; empty: not known.
    pub fn user(&self) -> &str {
        &self.user
    }

    /// The user of a repository's address: `git`, as the hosts of
    /// repositories have it, where neither it nor the system names one.
    fn repository_user(&self, named: Option<&str>) -> String {
        let user = named.unwrap_or(&self.user);
        if user.is_empty() { "git" } else { user }.to_string()
    }
}

/// The local user's name, as `ssh` takes it when an address names none;
/// empty where the system does not say.
pub fn local_user() -> String {
    ["USER", "LOGNAME"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|u| !u.is_empty())
        .unwrap_or_default()
}

/// The algorithms Panda accepts, the host's key types it already knows for
/// this host first (as OpenSSH orders them), so that a host with several
/// keys proves itself with the one known.
pub fn preferred(known: &[PublicKey]) -> russh::Preferred {
    let all = [
        Algorithm::Ed25519,
        Algorithm::Rsa {
            hash: Some(HashAlg::Sha512),
        },
        Algorithm::Rsa {
            hash: Some(HashAlg::Sha256),
        },
    ];
    let is_known = |a: &Algorithm| {
        known
            .iter()
            .any(|k| k.algorithm() == *a || (a.clone().is_rsa() && k.algorithm().is_rsa()))
    };
    let mut keys: Vec<Algorithm> = all.iter().filter(|a| is_known(a)).cloned().collect();
    keys.extend(all.iter().filter(|a| !is_known(a)).cloned());
    russh::Preferred {
        kex: Cow::Borrowed(&[
            kex::MLKEM768X25519_SHA256,
            kex::CURVE25519,
            kex::CURVE25519_PRE_RFC_8731,
            kex::EXTENSION_SUPPORT_AS_CLIENT,
            kex::EXTENSION_OPENSSH_STRICT_KEX_AS_CLIENT,
        ]),
        key: Cow::Owned(keys),
        host_key_certificates: Cow::Borrowed(&[]),
        cipher: Cow::Borrowed(&[
            cipher::CHACHA20_POLY1305,
            cipher::AES_256_GCM,
            cipher::AES_128_GCM,
        ]),
        // (named only because the protocol asks for a list: the ciphers
        // above authenticate on their own, and no MAC is used)
        mac: Cow::Borrowed(&[mac::HMAC_SHA512_ETM, mac::HMAC_SHA256_ETM]),
        compression: Cow::Borrowed(&[compression::NONE]),
    }
}

/// The most of a host's offer named in Panda's words.
pub const OFFER_NAMES: usize = 10;

/// A host's offer of algorithms, as Panda's sentence names it: only what
/// reads as an algorithm's name (`[A-Za-z0-9@._+-]`, at most 64 bytes),
/// at most [`OFFER_NAMES`] of them; anything else the host put there is
/// left out, so that its text cannot pass for Panda's.
pub fn offered(theirs: &[String]) -> String {
    let names: Vec<&str> = theirs
        .iter()
        .map(|n| n.as_str())
        .filter(|n| {
            !n.is_empty()
                && n.len() <= 64
                && n.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"@._+-".contains(&b))
        })
        .take(OFFER_NAMES)
        .collect();
    if names.is_empty() {
        "nothing Panda can name".to_string()
    } else {
        names.join(", ")
    }
}

/// What a sync's session keeps of Panda's own SSH: the runtime its
/// connection runs on, the connection, and the socket's count.
pub struct State {
    link: Mutex<Option<Link>>,
    meter: Arc<Meter>,
}

impl State {
    pub(super) fn new(cap: u64) -> State {
        State {
            link: Mutex::new(None),
            meter: Arc::new(Meter {
                received: AtomicU64::new(0),
                base: AtomicU64::new(0),
                cap,
                over: AtomicBool::new(false),
            }),
        }
    }
}

/// The connection, on a runtime of its own (one thread), both ended with
/// the sync's session: no task or thread is left after a sync.
struct Link {
    rt: Option<tokio::runtime::Runtime>,
    handle: Option<Handle<Client>>,
}

impl Link {
    fn closed(&self) -> bool {
        self.handle.as_ref().is_none_or(|h| h.is_closed())
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Some(rt) = self.rt.take() {
            {
                // (russh's handle sends its last message as it goes)
                let _in = rt.enter();
                self.handle.take();
            }
            // (a lookup of the host's name may still be under way in the
            // runtime's blocking thread: not waited for, it ends with the
            // system's call)
            rt.shutdown_background();
        }
    }
}

/// Bytes the host sent, counted at the socket.
pub(super) struct Meter {
    received: AtomicU64,
    /// The count when the operation under way began.
    base: AtomicU64,
    cap: u64,
    over: AtomicBool,
}

impl Meter {
    fn begin(&self) {
        self.base
            .store(self.received.load(Ordering::Relaxed), Ordering::Relaxed);
        self.over.store(false, Ordering::Relaxed);
    }

    /// Bytes received since the operation began.
    pub(super) fn since(&self) -> u64 {
        self.received.load(Ordering::Relaxed) - self.base.load(Ordering::Relaxed)
    }
}

/// The socket, counted: past the bound, reading fails and russh ends the
/// connection; nothing of what came is believed.
struct Metered<S> {
    inner: S,
    meter: Arc<Meter>,
}

impl<S: AsyncRead + Unpin> AsyncRead for Metered<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.meter.over.load(Ordering::Relaxed) {
            return Poll::Ready(Err(io::Error::other("ended by Panda (TooLarge)")));
        }
        let before = buf.filled().len();
        let r = Pin::new(&mut self.inner).poll_read(cx, buf);
        if let Poll::Ready(Ok(())) = r {
            let n = (buf.filled().len() - before) as u64;
            let m = &self.meter;
            m.received.fetch_add(n, Ordering::Relaxed);
            if m.since() > m.cap {
                m.over.store(true, Ordering::Relaxed);
                return Poll::Ready(Err(io::Error::other("ended by Panda (TooLarge)")));
            }
        }
        r
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Metered<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// What the host's key was found to be, by the handshake.
pub(super) type Seen = Arc<Mutex<Option<(Verdict, PublicKey)>>>;

/// russh's client: the host's key checked; every channel the host opens
/// towards Panda refused (a dropped reply is a refusal).
pub(super) struct Client {
    host: String,
    port: u16,
    own: Arc<Own>,
    seen: Seen,
    /// Asked about a new host's key, if anyone is.
    person: Option<Person>,
}

impl Client {
    pub(super) fn new(
        host: &str,
        port: u16,
        own: Arc<Own>,
        seen: Seen,
        person: Option<Person>,
    ) -> Client {
        Client {
            host: host.to_string(),
            port,
            own,
            seen,
            person,
        }
    }
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // (no certificate is asked for: one is refused)
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            return Ok(false);
        };
        let v = self.own.hosts.verdict(&self.host, self.port, key);
        let ok = match (&v, &self.person) {
            (Verdict::Known, _) => true,
            (Verdict::New, Some(person)) => {
                person.trusts(&self.host, self.port, key).await
                    && self.own.hosts.add(&self.host, self.port, key).is_ok()
            }
            _ => false,
        };
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some((v, key.clone()));
        Ok(ok)
    }

    async fn server_channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        drop(reply);
        Ok(())
    }

    async fn server_channel_open_agent_forward(
        &mut self,
        _channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        drop(reply);
        Ok(())
    }

    async fn server_channel_open_x11(
        &mut self,
        _channel: Channel<Msg>,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        drop(reply);
        Ok(())
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        _channel: Channel<Msg>,
        _connected_address: &str,
        _connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        drop(reply);
        Ok(())
    }

    async fn server_channel_open_forwarded_streamlocal(
        &mut self,
        _channel: Channel<Msg>,
        _socket_path: &str,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        drop(reply);
        Ok(())
    }

    async fn server_channel_open_direct_tcpip(
        &mut self,
        _channel: Channel<Msg>,
        _host_to_connect: &str,
        _port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        drop(reply);
        Ok(())
    }

    async fn server_channel_open_direct_streamlocal(
        &mut self,
        _channel: Channel<Msg>,
        _socket_path: &str,
        reply: ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        drop(reply);
        Ok(())
    }
}

/// An operation's stream: a channel running git's command on the
/// connection kept for the sync.
pub(super) fn start(
    session: &Arc<Session>,
    own: &Arc<Own>,
    service: &str,
) -> io::Result<Box<dyn SmartSubtransportStream>> {
    session.begin();
    session.own.meter.begin();
    if session.stopped() {
        session.bounds();
        return Err(io::Error::other("stopped by the person"));
    }
    let rt = {
        let mut link = session.own.link.lock().unwrap_or_else(|e| e.into_inner());
        if link.as_ref().is_none_or(Link::closed) {
            // (an earlier connection, ended: its runtime ended with it)
            *link = None;
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("panda-ssh")
                .enable_all()
                .build()?;
            *link = Some(Link {
                rt: Some(rt),
                handle: None,
            });
        }
        link.as_ref()
            .and_then(|l| l.rt.as_ref())
            .map(|r| r.handle().clone())
            .ok_or_else(|| io::Error::other("no runtime"))?
    };
    let need_connection = session
        .own
        .link
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_none_or(|l| l.handle.is_none());
    if need_connection {
        let handle = connect(session, own, &rt)?;
        if let Some(l) = session
            .own
            .link
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            l.handle = Some(handle);
        }
    }
    let command = format!("{service} '{}'", session.address().path);
    // (the connection taken out while a channel is opened on it, put back
    // after: no lock is held while the runtime works)
    let handle = session
        .own
        .link
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .and_then(|l| l.handle.take());
    let Some(handle) = handle else {
        return Err(io::Error::other("no connection"));
    };
    let channel = bounded(session, &rt, async {
        handle
            .channel_open_session()
            .await
            .map_err(io::Error::other)
    });
    match session
        .own
        .link
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
    {
        Some(l) => l.handle = Some(handle),
        None => {
            let _in = rt.enter();
            drop(handle);
        }
    }
    let channel = channel.map_err(|e| failed(session, e, "the host refused a channel"))?;
    let mut stream = OwnPipe {
        session: session.clone(),
        rt,
        channel: Some(channel),
        pending: Vec::new(),
        at: 0,
        eof: false,
    };
    stream.exec(&command)?;
    Ok(Box::new(stream))
}

/// A failure of the protocol after the connection was made, kept for the
/// words (a bound's ending is said by the bound).
fn failed(session: &Session, e: io::Error, what: &str) -> io::Error {
    if session.ended_already().is_none() {
        session.failed(Failure::Protocol(format!(
            "{what} ({})",
            clean(&e.to_string(), 200)
        )));
    }
    e
}

/// Waits on `f` within the bounds: nothing moving for `idle`, too slow
/// after `grace`, the person's stop, the socket's count past `bytes`. The
/// libgit2 thread blocks here; the connection's own work goes on on the
/// runtime's thread.
fn bounded<T>(
    session: &Session,
    rt: &tokio::runtime::Handle,
    f: impl Future<Output = io::Result<T>>,
) -> io::Result<T> {
    if let Some(e) = session.ended_already() {
        return Err(io::Error::other(format!("ended by Panda ({e:?})")));
    }
    session.wait();
    let r = rt.block_on(async {
        tokio::pin!(f);
        let mut tick = tokio::time::interval(Duration::from_millis(100));
        loop {
            tokio::select! {
                r = &mut f => break r,
                _ = tick.tick() => {
                    if session.own.meter.over.load(Ordering::Relaxed) {
                        session.ended(Ended::TooLarge);
                    }
                    if let Some(e) = session.bounds() {
                        break Err(io::Error::other(format!("ended by Panda ({e:?})")));
                    }
                }
            }
        }
    });
    session.waited();
    if session.own.meter.over.load(Ordering::Relaxed) {
        session.ended(Ended::TooLarge);
    }
    if r.is_err()
        && let Some(e) = session.ended_already()
    {
        // (the connection ended by Panda is not used again)
        drop_link(session);
        return Err(io::Error::other(format!("ended by Panda ({e:?})")));
    }
    r
}

/// The connection let go (its runtime with it).
fn drop_link(session: &Session) {
    let l = session
        .own
        .link
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    drop(l);
}

/// The connection made: the host's name looked up, TCP, the handshake
/// (the host's key checked), Panda's key's signature; all within
/// `connect`, the person's stop and the socket's count.
fn connect(
    session: &Arc<Session>,
    own: &Arc<Own>,
    rt: &tokio::runtime::Handle,
) -> io::Result<Handle<Client>> {
    let a: Address = session.address().clone();
    let port = a.port.unwrap_or(22);
    let user = own.repository_user(a.user.as_deref());
    let key = match own.key.private() {
        Ok(k) => k,
        Err(why) => {
            session.failed(Failure::Key(why.clone()));
            return Err(io::Error::other(why));
        }
    };
    let seen: Seen = Arc::new(Mutex::new(None));
    let (known, _) = own.hosts.keys(&a.host, port);
    let config = Arc::new(client::Config {
        preferred: preferred(&known),
        inactivity_timeout: None,
        keepalive_interval: None,
        nodelay: true,
        ..client::Config::default()
    });
    let handler = Client::new(&a.host, port, own.clone(), seen.clone(), None);
    let meter = session.own.meter.clone();
    let limit = session.limits().connect;
    let host = a.host.clone();
    let opened = bounded(session, rt, async move {
        let go = async {
            let addrs = match tokio::net::lookup_host((host.as_str(), port)).await {
                Ok(a) => a.collect::<Vec<_>>(),
                Err(e) => return Err(Opening::Offline(e.to_string())),
            };
            if addrs.is_empty() {
                return Err(Opening::Offline("the name has no address".to_string()));
            }
            let mut last = None;
            let mut tcp = None;
            for addr in addrs {
                match tokio::net::TcpStream::connect(addr).await {
                    Ok(t) => {
                        tcp = Some(t);
                        break;
                    }
                    Err(e) => last = Some(e),
                }
            }
            let Some(tcp) = tcp else {
                let e = last.unwrap_or_else(|| io::Error::other("no address answered"));
                return Err(match e.kind() {
                    io::ErrorKind::NetworkUnreachable | io::ErrorKind::HostUnreachable => {
                        Opening::Offline(e.to_string())
                    }
                    _ => Opening::NotAnswering(e.to_string()),
                });
            };
            let _ = tcp.set_nodelay(true);
            let stream = Metered { inner: tcp, meter };
            let mut h = client::connect_stream(config, stream, handler)
                .await
                .map_err(Opening::Ssh)?;
            let auth = h
                .authenticate_publickey(user.clone(), PrivateKeyWithHashAlg::new(key, None))
                .await
                .map_err(Opening::Ssh)?;
            if !auth.success() {
                return Err(Opening::AuthRefused);
            }
            Ok(h)
        };
        match tokio::time::timeout(limit, go).await {
            Ok(r) => Ok(r),
            Err(_) => Ok(Err(Opening::NotAnswering(format!(
                "no answer within {} s",
                limit.as_secs()
            )))),
        }
    });
    // (a bound or the person's stop: said by the bound)
    let opened = opened?;
    match opened {
        Ok(h) => Ok(h),
        Err(o) => {
            let user = own.repository_user(a.user.as_deref());
            session.failed(opening_failure(o, &a.host, port, &seen, &user));
            drop_link(session);
            Err(io::Error::other("the connection could not be made"))
        }
    }
}

/// How opening the connection failed.
pub(super) enum Opening {
    Offline(String),
    NotAnswering(String),
    Ssh(russh::Error),
    AuthRefused,
}

pub(super) fn opening_failure(
    o: Opening,
    host: &str,
    port: u16,
    seen: &Seen,
    user: &str,
) -> Failure {
    match o {
        Opening::Offline(e) => Failure::Offline(clean(&e, 200)),
        Opening::NotAnswering(e) => Failure::NotAnswering(clean(&e, 200)),
        Opening::AuthRefused => Failure::AuthRefused {
            user: user.to_string(),
        },
        Opening::Ssh(e) => {
            let seen = seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
            match (e, seen) {
                (russh::Error::UnknownKey, Some((Verdict::New, key))) => {
                    Failure::NewHost(hosts::host_key(host, port, &key))
                }
                (russh::Error::UnknownKey, Some((Verdict::Changed { known, built_in }, key))) => {
                    Failure::Changed {
                        seen: hosts::host_key(host, port, &key),
                        known,
                        built_in,
                    }
                }
                (russh::Error::NoCommonAlgo { kind, theirs, .. }, _) => Failure::Weak {
                    what: match kind {
                        russh::AlgorithmKind::Kex => "key exchange",
                        russh::AlgorithmKind::Key => "host key",
                        russh::AlgorithmKind::Cipher => "cipher",
                        russh::AlgorithmKind::Compression => "compression",
                        russh::AlgorithmKind::Mac => "integrity check",
                    }
                    .to_string(),
                    theirs: offered(&theirs),
                },
                (
                    russh::Error::Disconnect
                    | russh::Error::HUP
                    | russh::Error::ConnectionTimeout
                    | russh::Error::IO(_),
                    _,
                ) => Failure::NotAnswering("the connection was closed".to_string()),
                (e, _) => Failure::Protocol(clean(&e.to_string(), 200)),
            }
        }
    }
}

/// libgit2's stream: a channel running git's command.
struct OwnPipe {
    session: Arc<Session>,
    rt: tokio::runtime::Handle,
    channel: Option<Channel<Msg>>,
    /// Data received and not yet given to libgit2.
    pending: Vec<u8>,
    at: usize,
    eof: bool,
}

impl OwnPipe {
    /// git's command run on the channel, and the host's answer awaited: a
    /// refusal is said; data before the answer is kept.
    fn exec(&mut self, command: &str) -> io::Result<()> {
        let session = self.session.clone();
        let Some(ch) = self.channel.as_mut() else {
            return Err(io::Error::other("no channel"));
        };
        let command = command.to_string();
        let mut early: Vec<u8> = Vec::new();
        let r = bounded(&session, &self.rt, async {
            ch.exec(true, command).await.map_err(io::Error::other)?;
            loop {
                match ch.wait().await {
                    Some(ChannelMsg::Success) => return Ok(true),
                    Some(ChannelMsg::Failure) => return Ok(false),
                    Some(ChannelMsg::Data { data }) => {
                        // (an answer of data first: the command runs)
                        early.extend_from_slice(&data);
                        return Ok(true);
                    }
                    Some(ChannelMsg::ExtendedData { data, ext: 1 }) => session.said(&data),
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        session.exited(exit_status as i32)
                    }
                    Some(ChannelMsg::Eof | ChannelMsg::Close) | None => return Ok(false),
                    Some(_) => {}
                }
            }
        });
        match r {
            Ok(true) => {
                self.session.received(early.len())?;
                self.pending = early;
                self.at = 0;
                Ok(())
            }
            Ok(false) => {
                self.session.failed(Failure::ExecRefused);
                Err(io::Error::other("the host refused to run git"))
            }
            Err(e) => Err(failed(&self.session, e, "the host did not run git")),
        }
    }
}

impl io::Read for OwnPipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(e) = self.session.ended_already() {
            return Err(io::Error::other(format!("ended by Panda ({e:?})")));
        }
        loop {
            if self.at < self.pending.len() {
                let n = buf.len().min(self.pending.len() - self.at);
                buf[..n].copy_from_slice(&self.pending[self.at..self.at + n]);
                self.at += n;
                return Ok(n);
            }
            if self.eof {
                return Ok(0);
            }
            let session = self.session.clone();
            let Some(ch) = self.channel.as_mut() else {
                return Ok(0);
            };
            let msg = bounded(&session, &self.rt, async { Ok(ch.wait().await) })?;
            match msg {
                Some(ChannelMsg::Data { data }) => {
                    self.session.received(data.len())?;
                    self.pending.clear();
                    self.pending.extend_from_slice(&data);
                    self.at = 0;
                }
                Some(ChannelMsg::ExtendedData { data, ext: 1 }) => self.session.said(&data),
                Some(ChannelMsg::ExitStatus { exit_status }) => {
                    self.session.exited(exit_status as i32)
                }
                Some(ChannelMsg::Eof | ChannelMsg::Close) | None => self.eof = true,
                Some(_) => {}
            }
        }
    }
}

impl io::Write for OwnPipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let session = self.session.clone();
        let Some(ch) = self.channel.as_mut() else {
            return Err(io::Error::other("the connection is closed"));
        };
        bounded(&session, &self.rt, async {
            ch.data(buf).await.map_err(io::Error::other)
        })?;
        self.session.sent_bytes(buf.len());
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for OwnPipe {
    fn drop(&mut self) {
        // (the channel closed on the runtime: russh's channel sends its
        // close as it goes)
        let _in = self.rt.enter();
        self.channel.take();
    }
}
