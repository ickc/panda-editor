//! What the server's tests share: a server in this process or as a child
//! process, a WebSocket client of protocol 0, plain HTTP.

#![allow(dead_code)]

#[path = "../../../panda-core/src/test_system.rs"]
pub mod test_system;

use std::collections::VecDeque;
use std::io::BufRead;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use panda_core::Message;
use panda_server::{AppState, Config};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// How long a test waits for what should come. Not a measure of anything:
/// it only ends a test that would hang, so it is far longer than a busy
/// CI runner takes (20 s were not enough once, on Windows on ARM). How
/// fast something has to be is asserted where it matters, by its own bound.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// A server in this process, on a runtime of its own (as the
/// application's, `shell::Running`). Dropped, it stops as the application's
/// does: its runtime first (connections, saves, watchers), then what is not
/// on disk yet is saved; only then do its folders go. (On the test's own
/// runtime, a save that came after the folders went made the library's
/// folder again, and every such test left one behind in the temporary
/// folder.)
pub struct Server {
    pub addr: SocketAddr,
    pub library: tempfile::TempDir,
    pub data: tempfile::TempDir,
    pub state: std::sync::Arc<AppState>,
    _ui: tempfile::TempDir,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            // (a runtime cannot be shut down from a test's async code: on a
            // thread of its own; a save under way in a blocking task goes
            // on, the flush below waits for its lock)
            let _ = std::thread::spawn(move || runtime.shutdown_timeout(Duration::from_secs(10)))
                .join();
        }
        self.state.end();
    }
}

impl Server {
    pub fn file(&self, rel: &str) -> PathBuf {
        self.library.path().join(rel)
    }
}

pub async fn start_with(debounce: Duration, allow_login: Option<&str>) -> Server {
    start_full(debounce, allow_login, None, true).await
}

/// A server whose library has `settings` as its `.panda/library.toml`, and
/// that watches the library or not.
pub async fn start_full(
    debounce: Duration,
    allow_login: Option<&str>,
    settings: Option<&str>,
    watch: bool,
) -> Server {
    start_inner(debounce, allow_login, None, settings, watch, None, None).await
}

/// A server with an application around it, `host` (the library
/// switcher's: DESIGN, "The library switcher").
pub async fn start_hosted(host: std::sync::Arc<dyn panda_server::host::Host>) -> Server {
    start_inner(
        Duration::from_millis(50),
        None,
        None,
        None,
        true,
        None,
        Some(host),
    )
    .await
}

/// A server that reads the person's settings file `user`.
pub async fn start_with_user_settings(user: PathBuf) -> Server {
    start_inner(
        Duration::from_millis(50),
        None,
        None,
        None,
        true,
        Some(user),
        None,
    )
    .await
}

/// A server behind a proxy that adds a login and a secret path (`panda
/// open --tailnet`).
pub async fn start_with_secret(allow_login: &str, secret: &str) -> Server {
    start_inner(
        Duration::from_millis(50),
        Some(allow_login),
        Some(secret),
        None,
        true,
        None,
        None,
    )
    .await
}

/// A server whose library's reads and writes go through `coordination`
/// (DESIGN, "Coordinated reads and saves"; the tests' recording
/// coordinator), watching the library or not.
pub async fn start_coordinated(coordination: panda_server::Coordination, watch: bool) -> Server {
    start_any(
        Duration::from_millis(50),
        None,
        None,
        None,
        watch,
        None,
        None,
        Some(coordination),
        false,
        None,
        false,
    )
    .await
}

/// A server that may write to the library's repository (for
/// Commit…: an application's, or `panda serve --git`).
pub async fn start_git() -> Server {
    start_any(
        Duration::from_millis(50),
        None,
        None,
        None,
        true,
        None,
        None,
        None,
        true,
        None,
        false,
    )
    .await
}

/// A server that may write to the repository and syncs (`panda
/// serve --git`) through `sync`'s `ssh`; `git` false: one started
/// without `--git` but given a way to sync all the same (the gate's test).
/// [`start_sync`] with no data folder (it cannot be made), the library
/// trusted by the shell (the data folder's list of trusted libraries is
/// gone with it).
pub async fn start_sync_without_data(sync: panda_server::git::SyncBy) -> Server {
    start_any(
        Duration::from_millis(50),
        None,
        None,
        None,
        true,
        None,
        None,
        None,
        true,
        Some(sync),
        true,
    )
    .await
}

pub async fn start_sync(git: bool, sync: panda_server::git::SyncBy) -> Server {
    start_any(
        Duration::from_millis(50),
        None,
        None,
        None,
        true,
        None,
        None,
        None,
        git,
        Some(sync),
        false,
    )
    .await
}

async fn start_inner(
    debounce: Duration,
    allow_login: Option<&str>,
    secret: Option<&str>,
    settings: Option<&str>,
    watch: bool,
    user: Option<PathBuf>,
    host: Option<std::sync::Arc<dyn panda_server::host::Host>>,
) -> Server {
    start_any(
        debounce,
        allow_login,
        secret,
        settings,
        watch,
        user,
        host,
        None,
        false,
        None,
        false,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn start_any(
    debounce: Duration,
    allow_login: Option<&str>,
    secret: Option<&str>,
    settings: Option<&str>,
    watch: bool,
    user: Option<PathBuf>,
    host: Option<std::sync::Arc<dyn panda_server::host::Host>>,
    coordination: Option<panda_server::Coordination>,
    git: bool,
    sync: Option<panda_server::git::SyncBy>,
    no_data: bool,
) -> Server {
    let library = tempfile::tempdir().unwrap();
    if let Some(text) = settings {
        std::fs::create_dir(library.path().join(".panda")).unwrap();
        std::fs::write(library.path().join(".panda/library.toml"), text).unwrap();
    }
    std::fs::write(library.path().join("a.md"), "# Title\n\nSome text.\n").unwrap();
    std::fs::write(library.path().join("crlf.md"), "one\r\ntwo\r\n").unwrap();
    std::fs::write(library.path().join("latin1.md"), b"caf\xe9\n").unwrap();
    std::fs::create_dir(library.path().join("sub")).unwrap();
    std::fs::write(library.path().join("sub/b.md"), "b\n").unwrap();
    std::fs::write(
        library.path().join("img.svg"),
        "<svg xmlns='http://www.w3.org/2000/svg'/>",
    )
    .unwrap();
    let ui = tempfile::tempdir().unwrap();
    std::fs::write(
        ui.path().join("index.html"),
        "<!doctype html><title>t</title>",
    )
    .unwrap();
    std::fs::write(
        ui.path().join("preview.html"),
        "<!doctype html><title>p</title>",
    )
    .unwrap();
    // a built file, named by its content as Vite names them
    std::fs::create_dir(ui.path().join("assets")).unwrap();
    std::fs::write(
        ui.path().join("assets/app-0123abcd.js"),
        "console.log('a line of the page');\n".repeat(100),
    )
    .unwrap();
    // the sealed frame that draws plotly figures, as the build names it
    std::fs::write(
        ui.path().join("assets/figure-frame-0123456789ab.html"),
        "<!doctype html><title>f</title>",
    )
    .unwrap();
    // the live frame (DESIGN, "Live outputs")
    std::fs::write(
        ui.path().join("assets/live-frame-0123456789ab.html"),
        "<!doctype html><title>l</title>",
    )
    .unwrap();
    // the filters' frame (DESIGN, "Filters in a sealed frame")
    std::fs::write(
        ui.path().join("assets/runner-frame-0123456789ab.html"),
        "<!doctype html><title>r</title>",
    )
    .unwrap();
    std::fs::write(
        ui.path().join("assets/other-0123456789ab.html"),
        "<!doctype html><title>o</title>",
    )
    .unwrap();
    let data = tempfile::tempdir().unwrap();
    // (`no_data`: a data folder that cannot be made, below a file: the
    // server runs without one, as when the person's cannot be used)
    let data_at = if no_data {
        std::fs::write(data.path().join("a-file"), "").unwrap();
        data.path().join("a-file/data")
    } else {
        data.path().to_path_buf()
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .thread_name("panda-server-test")
        .build()
        .unwrap();
    let entered = runtime.enter();
    let state = AppState::new(Config {
        library: library.path().to_path_buf(),
        data: data_at,
        ui: ui.path().to_path_buf(),
        allow_login: allow_login.map(str::to_string),
        // (the name Tailscale's requests carry, in the tests)
        tailnet_name: allow_login.map(|_| "box.tailnet.ts.net".to_string()),
        secret: secret.map(str::to_string),
        debounce,
        watch,
        settings: user,
        memory: true,
        shell_keys: Vec::new(),
        lone: None,
        own: None,
        // (without a data folder, the shell's trust: its list is there)
        trusted: no_data,
        host,
        coordination,
        read_only: false,
        git,
        application: false,
        sync,
    })
    .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    let addr = listener.local_addr().unwrap();
    drop(entered);
    runtime.spawn(panda_server::serve(listener, state.clone()));
    Server {
        addr,
        library,
        data,
        state,
        _ui: ui,
        runtime: Some(runtime),
    }
}

pub async fn start() -> Server {
    start_with(Duration::from_millis(50), None).await
}

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Client {
    pub ws: Ws,
    pub next: u64,
    /// Messages read while waiting for another.
    pub pending: VecDeque<Value>,
}

pub async fn try_connect(addr: SocketAddr, origin: Option<&str>) -> Result<Ws, tungstenite::Error> {
    let mut req = format!("ws://{addr}/ws").into_client_request().unwrap();
    if let Some(o) = origin {
        req.headers_mut().insert("Origin", o.parse().unwrap());
    }
    tokio_tungstenite::connect_async(req)
        .await
        .map(|(ws, _)| ws)
}

impl Client {
    pub async fn connect(s: &Server) -> Client {
        Client::connect_to(s.addr).await
    }

    /// A client of the server at `addr`, greeted.
    pub async fn connect_to(addr: SocketAddr) -> Client {
        let ws = try_connect(addr, Some(&format!("http://{addr}")))
            .await
            .unwrap();
        Client::greeted(ws).await
    }

    /// A client of a server under a secret path.
    pub async fn connect_under(addr: SocketAddr, secret: &str) -> Client {
        let mut req = format!("ws://{addr}/{secret}/ws")
            .into_client_request()
            .unwrap();
        let origin = format!("http://{addr}").parse().unwrap();
        req.headers_mut().insert("Origin", origin);
        let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        Client::greeted(ws).await
    }

    async fn greeted(ws: Ws) -> Client {
        let mut c = Client {
            ws,
            next: 1,
            pending: VecDeque::new(),
        };
        let hello = c
            .request(json!({"t": "hello", "protocol": 0, "client": "test"}))
            .await;
        assert_eq!(hello["t"], "ok");
        c
    }

    pub async fn send_text(&mut self, text: &str) {
        self.ws
            .send(tungstenite::Message::Text(text.into()))
            .await
            .unwrap();
    }

    pub async fn read(&mut self) -> Value {
        loop {
            let m = tokio::time::timeout(PATIENCE, self.ws.next())
                .await
                .unwrap_or_else(|_| panic!("no message within {PATIENCE:?}"))
                .expect("the connection closed")
                .unwrap();
            if let tungstenite::Message::Text(t) = m {
                // every message the server sends is one of protocol 0
                serde_json::from_str::<Message>(t.as_str()).unwrap();
                return serde_json::from_str(t.as_str()).unwrap();
            }
        }
    }

    /// The next message for which `want` holds; others are kept.
    pub async fn wait(&mut self, want: impl Fn(&Value) -> bool) -> Value {
        if let Some(i) = self.pending.iter().position(&want) {
            return self.pending.remove(i).unwrap();
        }
        loop {
            let m = self.read().await;
            if want(&m) {
                return m;
            }
            self.pending.push_back(m);
        }
    }

    /// Sends a request with a new id, returns its answer.
    pub async fn request(&mut self, mut r: Value) -> Value {
        let id = self.next;
        self.next += 1;
        r["id"] = json!(id);
        self.send_text(&r.to_string()).await;
        self.wait(|m| m["id"] == json!(id)).await
    }

    /// The whole listing, as `list` answers it when its folders are read in
    /// time; on a busy machine the answer may be `arriving`, and the rest
    /// comes after it (`Docs::list`): put together here, sorted by path.
    pub async fn list(&mut self) -> Value {
        let mut l = self.request(json!({"t": "list"})).await;
        if l["arriving"] != true {
            return l;
        }
        let mut files = l["files"].as_array().cloned().unwrap_or_default();
        let mut folders = l["folders"].as_array().cloned().unwrap_or_default();
        loop {
            let more = self.event("listing").await;
            files.extend(more["files"].as_array().cloned().unwrap_or_default());
            folders.extend(more["folders"].as_array().cloned().unwrap_or_default());
            if more["whole"] == true {
                break;
            }
        }
        files.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
        folders.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        l["files"] = files.into();
        l["folders"] = folders.into();
        l.as_object_mut().unwrap().remove("arriving");
        l
    }

    /// Trusts the library (DESIGN, "Trusting a library"), as the page's
    /// "Trust this library" does: power mode needs it.
    pub async fn trust(&mut self) {
        let a = self.request(json!({"t": "trust", "trusted": true})).await;
        assert_eq!(a["t"], "ok", "{a}");
        let e = self.event("trust").await;
        assert_eq!(e["trusted"], true, "{e}");
    }

    pub async fn event(&mut self, t: &str) -> Value {
        self.wait(|m| m["t"] == t && m.get("id").is_none()).await
    }

    /// The `saved` of a version after `version` (an `open` is followed by
    /// a `saved` of what is on disk already, when nothing is unsaved).
    pub async fn saved_after(&mut self, version: u64) -> Value {
        self.wait(|m| {
            m["t"] == "saved"
                && m.get("id").is_none()
                && m["version"].as_u64().unwrap_or(0) > version
        })
        .await
    }
}

/// Writes `bytes` over `file` as another program's atomic save does: a
/// temporary beside it renamed over it. (`std::fs::write` empties the file
/// first, and a slow machine's watcher may tell of it empty.)
pub fn replace_from_outside(file: &Path, bytes: &str) {
    let tmp = file.with_file_name("outside.tmp");
    std::fs::write(&tmp, bytes).unwrap();
    std::fs::rename(&tmp, file).unwrap();
}

pub fn insert(len: usize, at: usize, text: &str) -> Value {
    json!([at, [0, text], len - at])
}

/// A plain HTTP/1.1 request; the status and the whole answer.
pub async fn http_get(addr: SocketAddr, path: &str, headers: &[(&str, &str)]) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let mut req = format!("GET {path} HTTP/1.1\r\nConnection: close\r\n");
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        req.push_str(&format!("Host: {addr}\r\n"));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    stream.read_to_end(&mut out).await.unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    let status = text.split(' ').nth(1).unwrap().parse().unwrap();
    (status, text)
}

/// A child server, killed when dropped (so that a failing test leaves no
/// server running).
pub struct Running(pub Child);

impl Running {
    /// Asks it to stop and lets it save, as a person does: SIGTERM, or
    /// Ctrl-Break in its console (`CREATE_NEW_PROCESS_GROUP`, so that it
    /// alone gets it).
    pub fn ask_to_stop(&self) {
        #[cfg(unix)]
        {
            let sent = Command::new("kill")
                .args(["-TERM", &self.0.id().to_string()])
                .status()
                .unwrap();
            assert!(sent.success());
        }
        #[cfg(windows)]
        panda_windows::interrupt(self.0.id()).unwrap();
    }

    /// [`Running::ask_to_stop`], and wait: it ended well.
    pub fn stop(mut self) {
        self.ask_to_stop();
        let status = self.0.wait().unwrap();
        assert!(status.success(), "{status:?}");
    }

    /// SIGKILL (Windows: `TerminateProcess`), and wait.
    pub fn kill(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// `cmd`, to be asked to stop by [`Running::ask_to_stop`].
pub fn stoppable(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        std::os::windows::process::CommandExt::creation_flags(cmd, CREATE_NEW_PROCESS_GROUP);
    }
    cmd
}

impl Drop for Running {
    fn drop(&mut self) {
        self.kill();
    }
}

/// A `panda serve` of its own (the command), on `port` (0: a free one).
/// Returns it and its address, once it listens.
pub fn spawn_server(library: &Path, data: &Path, port: u16) -> (Running, SocketAddr) {
    spawn_server_with(library, data, port, &[])
}

/// As [`spawn_server`], with more of the command's arguments.
pub fn spawn_server_with(
    library: &Path,
    data: &Path,
    port: u16,
    more: &[&str],
) -> (Running, SocketAddr) {
    spawn_server_env(library, data, port, more, &[])
}

/// `spawn_server_with`, with more of the environment (`PANDA_GIT_BUDGET_MS`).
pub fn spawn_server_env(
    library: &Path,
    data: &Path,
    port: u16,
    more: &[&str],
    env: &[(&str, &str)],
) -> (Running, SocketAddr) {
    let mut child = stoppable(&mut Command::new(env!("CARGO_BIN_EXE_panda")))
        .envs(env.iter().copied())
        .args([
            "serve",
            library.to_str().unwrap(),
            "--data",
            data.to_str().unwrap(),
        ])
        .args(["--port", &port.to_string(), "--ui", "/nonexistent"])
        // (never the person's own settings file, unless the test gives one)
        .args(if more.contains(&"--settings") {
            &[][..]
        } else {
            &["--settings", "/nonexistent/settings.json"][..]
        })
        .args(more)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let addr: SocketAddr = line
        .rsplit("http://")
        .next()
        .unwrap()
        .trim()
        .trim_end_matches('/')
        .parse()
        .unwrap_or_else(|_| panic!("not an address: {line:?}"));
    // (the rest of its output is not read; a thread drains it so that the
    // server never blocks on a full pipe)
    std::thread::spawn(move || std::io::copy(&mut out, &mut std::io::sink()));
    let mut err = child.stderr.take().unwrap();
    std::thread::spawn(move || std::io::copy(&mut err, &mut std::io::sink()));
    (Running(child), addr)
}

/// A port free now, for a server that must come back on the same one.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// The files under `dir`, recursively, relative, sorted.
pub fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_dir() {
                todo.push(e.path());
            } else {
                out.push(e.path().strip_prefix(dir).unwrap().to_path_buf());
            }
        }
    }
    out.sort();
    out
}

/// A plain HTTP/1.1 `POST` of `body` (with its length, unless `chunked`:
/// then in pieces, with no length said); the status and the whole answer.
pub async fn http_post(
    addr: SocketAddr,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    chunked: bool,
) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let mut req = format!("POST {path} HTTP/1.1\r\nConnection: close\r\nHost: {addr}\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if chunked {
        req.push_str("Transfer-Encoding: chunked\r\n\r\n");
    } else {
        req.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    }
    let mut req = req.into_bytes();
    // (a server that answers before the whole body is sent may close the
    // connection: what it said is still read below. A short body goes with the
    // head: bytes that come once it is refused unread reset the connection on
    // Windows, and the answer is lost)
    if !chunked {
        req.extend_from_slice(body);
    }
    let _ = stream.write_all(&req).await;
    if chunked {
        for piece in body.chunks(1 << 20) {
            let head = format!("{:x}\r\n", piece.len());
            if stream.write_all(head.as_bytes()).await.is_err()
                || stream.write_all(piece).await.is_err()
                || stream.write_all(b"\r\n").await.is_err()
            {
                break;
            }
        }
        let _ = stream.write_all(b"0\r\n\r\n").await;
    }
    let mut out = Vec::new();
    let _ = stream.read_to_end(&mut out).await;
    let text = String::from_utf8_lossy(&out).into_owned();
    let status = text.split(' ').nth(1).unwrap_or("0").parse().unwrap_or(0);
    (status, text)
}
