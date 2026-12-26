//! Power mode against a small fake Jupyter server of the test's own
//! (DESIGN, "Power mode: a Jupyter server"): the paths a real kernel does
//! not give on demand. A wrong token, a redirect to another host, TLS
//! refused, a connection lost while a cell runs, a dead kernel, messages
//! malformed or larger than allowed, a flood of output; and the token sent
//! in the `Authorization` header only, and found nowhere the server wrote.

#![cfg(feature = "jupyter")]

mod common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use futures_util::{SinkExt, StreamExt};
use panda_core::notebook::Notebook;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message as WsMessage;

const TOKEN: &str = "fake-t0ken-4f9a2c";

/// What the fake kernel does when asked to run a cell.
#[derive(Clone, Copy, PartialEq)]
enum Script {
    /// prints, replies, goes idle
    Normal,
    /// as `Normal`, but goes on after its first line only when told
    /// ([`Fake::go_on`]): the page is sent the newest state, not every one,
    /// so a run over sooner than its styling is made is never shown running
    Held,
    /// prints, then closes the connection, and refuses it from then on
    CloseMidRun,
    /// prints, then says it is dead
    Dead,
    /// garbage of every kind, then as `Normal`
    Malformed,
    /// one message larger than the bound
    Oversized,
    /// 12 MB of output in pieces, then as `Normal`
    Flood,
    /// the kernel started is given an id that is a path of the server's
    BadId,
    /// as `Normal`, but after a restart the connection does not hear the
    /// kernel's IOPub for [`DEAF`] (its subscription to the new process not
    /// yet in place): what the kernel publishes meanwhile is lost, as
    /// ZeroMQ's PUB drops it
    SlowJoin,
    /// prints, then the server's restarter says `restarting` (the kernel
    /// died and was started again), the connection deaf for [`DEAF`] after;
    /// the runs after that as `Normal`
    AutoRestart,
}

/// How long the connection does not hear the kernel's IOPub after it was
/// started again (`SlowJoin`, `AutoRestart`).
const DEAF: Duration = Duration::from_millis(800);

struct Fake {
    addr: std::net::SocketAddr,
    /// Every request's head as received.
    heads: Arc<Mutex<Vec<String>>>,
    /// Lets a run of [`Script::Held`] go on.
    go_on: Arc<tokio::sync::Notify>,
}

/// Reads an HTTP request's head off the stream (byte by byte: what follows
/// it is the body or the WebSocket's frames).
async fn head(s: &mut TcpStream) -> String {
    let mut h = Vec::new();
    let mut b = [0u8; 1];
    while !h.ends_with(b"\r\n\r\n") && h.len() < 65536 {
        if s.read(&mut b).await.unwrap_or(0) == 0 {
            break;
        }
        h.push(b[0]);
    }
    String::from_utf8_lossy(&h).into_owned()
}

async fn answer(s: &mut TcpStream, status: &str, extra: &str, body: &str) {
    let r = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = s.write_all(r.as_bytes()).await;
}

fn reply(parent: &str, channel: &str, msg_type: &str, content: Value) -> WsMessage {
    WsMessage::Text(
        json!({
            "channel": channel,
            "header": {"msg_id": "k-1", "msg_type": msg_type},
            "parent_header": {"msg_id": parent},
            "metadata": {},
            "content": content,
        })
        .to_string()
        .into(),
    )
}

fn status(parent: &str, state: &str) -> WsMessage {
    reply(parent, "iopub", "status", json!({"execution_state": state}))
}

/// A fake Jupyter server: its kernel answers each `execute_request` as
/// `script` says.
async fn fake(script: Script, auth: &'static str) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let heads = Arc::new(Mutex::new(Vec::new()));
    let seen = heads.clone();
    let go_on = Arc::new(tokio::sync::Notify::new());
    let told = go_on.clone();
    let channels_made = Arc::new(Mutex::new(0usize));
    // until when the kernel's IOPub does not reach the connection
    let deaf_until: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                return;
            };
            let seen = seen.clone();
            let told = told.clone();
            let made = channels_made.clone();
            let deaf_until = deaf_until.clone();
            tokio::spawn(async move {
                let h = head(&mut s).await;
                // (its body read too: Windows takes back an answer sent by
                // one that closes with something unread)
                let body = h.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().ok())?
                });
                let _ = s.read_exact(&mut vec![0; body.unwrap_or(0)]).await;
                seen.lock().unwrap().push(h.clone());
                let first = h.lines().next().unwrap_or_default().to_string();
                if !h.contains(&format!("authorization: token {auth}"))
                    && !h.contains(&format!("Authorization: token {auth}"))
                {
                    return answer(&mut s, "403 Forbidden", "", "{}").await;
                }
                if first.starts_with("GET /api/kernelspecs ") {
                    let specs = json!({"default": "python3", "kernelspecs": {
                        "python3": {"name": "python3", "spec": {"display_name": "Python 3", "language": "python"}},
                        "fake": {"name": "fake", "spec": {"display_name": "Fake", "language": "x"}}}});
                    return answer(&mut s, "200 OK", "", &specs.to_string()).await;
                }
                if first.starts_with("POST /api/kernels ") {
                    let id = match script {
                        Script::BadId => "../../api/shutdown?x=",
                        _ => "k1",
                    };
                    let k = json!({"id": id, "name": "python3", "execution_state": "idle"});
                    return answer(&mut s, "201 Created", "", &k.to_string()).await;
                }
                if first.starts_with("POST /api/kernels/k1/restart") {
                    // (the server answers when the new process answered on a
                    // channel of the server's own)
                    if script == Script::SlowJoin {
                        *deaf_until.lock().unwrap() = Some(Instant::now() + DEAF);
                    }
                    let k = json!({"id": "k1", "name": "python3", "execution_state": "idle"});
                    return answer(&mut s, "200 OK", "", &k.to_string()).await;
                }
                if first.starts_with("POST /api/kernels/k1/interrupt")
                    || first.starts_with("DELETE /api/kernels/k1 ")
                {
                    return answer(&mut s, "204 No Content", "", "").await;
                }
                if first.starts_with("GET /api/kernels/k1/channels?session_id=") {
                    let n = {
                        let mut n = made.lock().unwrap();
                        *n += 1;
                        *n
                    };
                    if script == Script::CloseMidRun && n > 1 {
                        return answer(&mut s, "404 Not Found", "", "{}").await;
                    }
                    let key = h
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("sec-websocket-key")
                                .then(|| v.trim().to_string())
                        })
                        .unwrap_or_default();
                    let accept = tokio_tungstenite::tungstenite::handshake::derive_accept_key(
                        key.as_bytes(),
                    );
                    let r = format!(
                        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
                    );
                    s.write_all(r.as_bytes()).await.unwrap();
                    let mut ws = tokio_tungstenite::WebSocketStream::from_raw_socket(
                        s,
                        tokio_tungstenite::tungstenite::protocol::Role::Server,
                        Some(
                            tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
                                .max_message_size(Some(64 << 20))
                                .max_frame_size(Some(64 << 20)),
                        ),
                    )
                    .await;
                    let mut runs = 0;
                    while let Some(Ok(m)) = ws.next().await {
                        let WsMessage::Text(t) = m else { continue };
                        let v: Value = serde_json::from_str(t.as_str()).unwrap();
                        assert_eq!(v["channel"], "shell");
                        let p = v["header"]["msg_id"].as_str().unwrap().to_string();
                        let p = p.as_str();
                        let deaf = deaf_until
                            .lock()
                            .unwrap()
                            .is_some_and(|t| Instant::now() < t);
                        if v["header"]["msg_type"] == "kernel_info_request" {
                            if !deaf {
                                let _ = ws.send(status(p, "busy")).await;
                                let _ = ws.send(status(p, "idle")).await;
                            }
                            let _ = ws
                                .send(reply(
                                    p,
                                    "shell",
                                    "kernel_info_reply",
                                    json!({"status": "ok", "protocol_version": "5.3"}),
                                ))
                                .await;
                            continue;
                        }
                        assert_eq!(v["header"]["msg_type"], "execute_request");
                        assert_eq!(v["content"]["allow_stdin"], false);
                        runs += 1;
                        if deaf {
                            // the run's IOPub lost: only its reply (shell)
                            // comes
                            let _ = ws
                                .send(reply(
                                    p,
                                    "shell",
                                    "execute_reply",
                                    json!({"status": "ok", "execution_count": 1}),
                                ))
                                .await;
                            continue;
                        }
                        let out = |text: &str| {
                            reply(
                                p,
                                "iopub",
                                "stream",
                                json!({"name": "stdout", "text": text}),
                            )
                        };
                        let _ = ws.send(status(p, "busy")).await;
                        let _ = ws.send(out("first\n")).await;
                        match script {
                            Script::Held => told.notified().await,
                            Script::CloseMidRun => {
                                tokio::time::sleep(Duration::from_millis(600)).await;
                                return;
                            }
                            Script::Dead => {
                                tokio::time::sleep(Duration::from_millis(300)).await;
                                let _ = ws.send(status("", "dead")).await;
                                continue;
                            }
                            Script::Malformed => {
                                for bad in [
                                    "not json".to_string(),
                                    "[1,2]".into(),
                                    json!({"channel": 5}).to_string(),
                                    json!({"channel": "iopub", "parent_header": {"msg_id": p}, "header": {"msg_type": "stream"}, "content": {"name": ["x"], "text": 7}}).to_string(),
                                    json!({"channel": "iopub", "parent_header": {"msg_id": p}, "header": {"msg_type": "display_data"}, "content": {"data": "x"}}).to_string(),
                                    json!({"channel": "shell", "parent_header": {"msg_id": "someone-else"}, "header": {"msg_type": "execute_reply"}, "content": {"execution_count": 99}}).to_string(),
                                ] {
                                    let _ = ws.send(WsMessage::Text(bad.into())).await;
                                }
                                let _ = ws.send(WsMessage::Binary(vec![0u8; 10].into())).await;
                            }
                            Script::Oversized => {
                                let _ = ws.send(out(&"x".repeat(17 << 20))).await;
                                tokio::time::sleep(Duration::from_secs(1)).await;
                                return;
                            }
                            Script::Flood => {
                                let piece = "y".repeat(1 << 20);
                                for _ in 0..12 {
                                    let _ = ws.send(out(&piece)).await;
                                }
                            }
                            Script::AutoRestart if runs == 1 => {
                                tokio::time::sleep(Duration::from_millis(300)).await;
                                *deaf_until.lock().unwrap() = Some(Instant::now() + DEAF);
                                let _ = ws.send(status("", "restarting")).await;
                                continue;
                            }
                            Script::Normal
                            | Script::BadId
                            | Script::SlowJoin
                            | Script::AutoRestart => {}
                        }
                        let _ = ws.send(out("last\n")).await;
                        let _ = ws
                            .send(reply(
                                p,
                                "shell",
                                "execute_reply",
                                json!({"status": "ok", "execution_count": 7}),
                            ))
                            .await;
                        let _ = ws.send(status(p, "idle")).await;
                    }
                    return;
                }
                answer(&mut s, "404 Not Found", "", "{}").await;
            });
        }
    });
    Fake { addr, heads, go_on }
}

/// A notebook of two code cells and a Markdown one, no outputs.
fn notebook() -> String {
    let cell = |id: &str, kind: &str, src: &str| {
        let extra = match kind {
            "code" => r#", "execution_count": null, "outputs": []"#,
            _ => "",
        };
        format!(
            r#"{{"cell_type": "{kind}", "id": "{id}", "metadata": {{}}, "source": ["{src}"]{extra}}}"#
        )
    };
    format!(
        "{{\n \"cells\": [\n  {},\n  {},\n  {}\n ],\n \"metadata\": {{\"kernelspec\": {{\"name\": \"python3\", \"display_name\": \"Python 3\", \"language\": \"python\"}}}},\n \"nbformat\": 4,\n \"nbformat_minor\": 5\n}}\n",
        cell("c1", "code", "print(1)"),
        cell("m1", "markdown", "# A heading"),
        cell("c2", "code", "print(2)"),
    )
}

/// A server with `n.ipynb`, a client that opened it, and its text.
async fn opened() -> (Server, Client, String, u64) {
    let s = start().await;
    std::fs::write(s.file("n.ipynb"), notebook()).unwrap();
    let mut c = Client::connect(&s).await;
    // (power mode needs a trusted library)
    c.trust().await;
    let o = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    assert_eq!(o["t"], "ok", "{o}");
    let text = o["text"].as_str().unwrap().to_string();
    let version = o["version"].as_u64().unwrap();
    (s, c, text, version)
}

async fn connect(c: &mut Client, addr: &str, token: &str) -> Value {
    c.request(json!({"t": "kernel-connect", "path": "n.ipynb", "address": addr, "token": token}))
        .await
}

/// Runs the cell at `at` and returns the answer.
async fn run(c: &mut Client, version: u64, at: usize) -> Value {
    c.request(json!({"t": "kernel-run", "path": "n.ipynb", "version": version, "at": at}))
        .await
}

/// The cell `i`'s outputs and count in the file, once a save wrote some.
async fn outputs_on_disk(s: &Server, i: usize, want: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..200 {
        if let Ok(b) = std::fs::read(s.file("n.ipynb")) {
            let v: Value = serde_json::from_slice(&b).unwrap();
            if want(&v["cells"][i]) {
                return v["cells"][i].clone();
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let v: Value = serde_json::from_slice(&std::fs::read(s.file("n.ipynb")).unwrap()).unwrap();
    panic!("the cell never got there: {}", v["cells"][i]);
}

/// The text of the outputs of a cell, joined.
fn text_of(cell: &Value) -> String {
    cell["outputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| {
            o["text"]
                .as_array()
                .map(|l| l.iter().map(|x| x.as_str().unwrap()).collect::<String>())
                .unwrap_or_default()
        })
        .collect()
}

/// The token is nowhere in what the server wrote (the library, the data
/// folder: the history, the journal, the memory).
fn token_nowhere(s: &Server) {
    for dir in [s.library.path(), s.data.path()] {
        for f in files_under(dir) {
            let bytes = std::fs::read(dir.join(&f)).unwrap_or_default();
            assert!(
                !bytes.windows(TOKEN.len()).any(|w| w == TOKEN.as_bytes()),
                "the token is in {}",
                f.display()
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cell_runs_and_its_outputs_are_shown_and_saved() {
    let f = fake(Script::Held, TOKEN).await;
    let (s, mut c, text, version) = opened().await;
    let before = std::fs::read(s.file("n.ipynb")).unwrap();
    let addr = format!("http://{}", f.addr);
    let k = connect(&mut c, &addr, TOKEN).await;
    assert_eq!(k["t"], "ok", "{k}");
    assert_eq!(k["kernel"]["name"], "python3");
    assert_eq!(k["kernel"]["address"], addr);
    // the notebook's own kernel (kernelspec), not asked for
    let at = text.find("print(1)").unwrap();
    let r = run(&mut c, version, at).await;
    assert_eq!(r, json!({"t": "ok", "id": r["id"], "queued": 1}));
    // shown at once: running, then the outputs, then the count
    c.wait(|m| m["t"] == "styled" && m["cells"].to_string().contains("running"))
        .await;
    let shown = c.event("outputs").await;
    assert!(shown.to_string().contains("first"), "{shown}");
    f.go_on.notify_one();
    let cell = outputs_on_disk(&s, 0, |c| c["execution_count"] == 7).await;
    assert_eq!(text_of(&cell), "first\nlast\n");
    // nothing else of the file changed
    let after = std::fs::read(s.file("n.ipynb")).unwrap();
    let nb = Notebook::read(after).unwrap();
    assert_eq!(nb.with_outputs(0, "[]", None).unwrap().bytes(), &before[..]);
    // the token went in the header only
    let heads = f.heads.lock().unwrap().clone();
    assert!(heads.len() >= 3, "{heads:?}");
    for h in &heads {
        let first = h.lines().next().unwrap();
        assert!(!first.contains(TOKEN), "{first}");
        assert!(h.contains(&format!("token {TOKEN}")), "{h}");
    }
    // disconnect: the pages are told, the token forgotten
    let d = c
        .request(json!({"t": "kernel-disconnect", "path": "n.ipynb"}))
        .await;
    assert_eq!(d["t"], "ok", "{d}");
    let e = c
        .wait(|m| m["t"] == "kernel" && m["state"] == "disconnected")
        .await;
    assert!(e.get("token").is_none());
    let r = run(&mut c, version, at).await;
    assert_eq!(r["code"], "kernel", "{r}");
    token_nowhere(&s);
}

#[tokio::test(flavor = "multi_thread")]
async fn refusals_in_words_never_with_the_token() {
    let f = fake(Script::Normal, TOKEN).await;
    let (s, mut c, _, _) = opened().await;
    let addr = format!("http://{}", f.addr);
    // a wrong token: 403, in words
    let e = connect(&mut c, &addr, "wrong-token-123").await;
    assert_eq!(e["code"], "kernel", "{e}");
    let m = e["message"].as_str().unwrap();
    assert!(m.contains("refused the token") && m.contains("403"), "{m}");
    assert!(!m.contains("wrong-token-123"));
    // an address with the token in it is refused before anything is sent
    let n = f.heads.lock().unwrap().len();
    let e = connect(&mut c, &format!("{addr}/lab?token={TOKEN}"), TOKEN).await;
    assert_eq!(e["code"], "kernel");
    assert!(!e["message"].as_str().unwrap().contains(TOKEN), "{e}");
    assert_eq!(f.heads.lock().unwrap().len(), n);
    // nothing there
    let port = free_port();
    let e = connect(&mut c, &format!("http://127.0.0.1:{port}"), TOKEN).await;
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("could not be reached"),
        "{e}"
    );
    // TLS to something that does not speak it: refused, never sent plain
    let n = f.heads.lock().unwrap().len();
    let e = connect(&mut c, &format!("https://{}", f.addr), TOKEN).await;
    assert_eq!(e["code"], "kernel", "{e}");
    assert!(
        e["message"].as_str().unwrap().contains("secure connection"),
        "{e}"
    );
    assert!(f.heads.lock().unwrap().len() <= n + 1);
    for h in f.heads.lock().unwrap().iter() {
        assert!(!h.contains("GET /api") || h.contains("token"), "{h}");
    }
    // a kernel the server does not have, asked for
    let e = c
        .request(json!({"t": "kernel-connect", "path": "n.ipynb", "address": addr, "token": TOKEN, "kernel": "julia"}))
        .await;
    assert!(e["message"].as_str().unwrap().contains("julia"), "{e}");
    // a note runs nothing
    let o = c.request(json!({"t": "open", "path": "a.md"})).await;
    assert_eq!(o["t"], "ok");
    let e = c
        .request(json!({"t": "kernel-connect", "path": "a.md", "address": addr, "token": TOKEN}))
        .await;
    assert_eq!(e["code"], "kernel", "{e}");
    token_nowhere(&s);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_is_never_followed() {
    // the other host: whatever reaches it is recorded
    let other = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let other_addr = other.local_addr().unwrap();
    let reached = Arc::new(Mutex::new(0));
    let r2 = reached.clone();
    tokio::spawn(async move {
        while let Ok((_s, _)) = other.accept().await {
            *r2.lock().unwrap() += 1;
        }
    });
    let redirecting = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = redirecting.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = redirecting.accept().await {
            let _ = head(&mut s).await;
            let to = format!("Location: http://{other_addr}/api/kernelspecs?token=leak\r\n");
            answer(&mut s, "302 Found", &to, "").await;
        }
    });
    let (s, mut c, _, _) = opened().await;
    let e = connect(&mut c, &format!("http://{addr}"), TOKEN).await;
    assert_eq!(e["code"], "kernel", "{e}");
    let m = e["message"].as_str().unwrap();
    assert!(
        m.contains("redirect") && m.contains(&other_addr.to_string()),
        "{m}"
    );
    assert!(!m.contains("leak"), "{m}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(*reached.lock().unwrap(), 0);
    token_nowhere(&s);
}

#[tokio::test(flavor = "multi_thread")]
async fn kernel_choice_when_the_notebook_names_one_the_server_lacks() {
    let f = fake(Script::Normal, TOKEN).await;
    let s = start().await;
    let nb = notebook().replace(r#""name": "python3""#, r#""name": "ir""#);
    std::fs::write(s.file("n.ipynb"), nb).unwrap();
    let mut c = Client::connect(&s).await;
    c.trust().await;
    c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let a = connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    assert_eq!(a["wanted"], "ir", "{a}");
    assert_eq!(a["default"], "python3");
    assert_eq!(a["kernels"].as_array().unwrap().len(), 2);
    // nothing started: the person chooses
    assert!(
        !f.heads
            .lock()
            .unwrap()
            .iter()
            .any(|h| h.starts_with("POST"))
    );
    let a = c
        .request(json!({"t": "kernel-connect", "path": "n.ipynb", "address": format!("http://{}", f.addr), "token": TOKEN, "kernel": "fake"}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    assert_eq!(a["kernel"]["name"], "fake");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_lost_mid_run_keeps_what_came_and_says_so() {
    let f = fake(Script::CloseMidRun, TOKEN).await;
    let (s, mut c, text, version) = opened().await;
    connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    run(&mut c, version, text.find("print(1)").unwrap()).await;
    let e = tokio::time::timeout(
        PATIENCE,
        c.wait(|m| m["t"] == "kernel" && m["state"] == "disconnected"),
    )
    .await
    .unwrap();
    let m = e["message"].as_str().unwrap();
    assert!(m.contains("lost") && m.contains("running cell"), "{m}");
    let cell = outputs_on_disk(&s, 0, |c| text_of(c).contains("first")).await;
    assert_eq!(cell["execution_count"], Value::Null);
    // the notebook has no kernel now: a new connection may be made
    let r = run(&mut c, version, 0).await;
    assert_eq!(r["code"], "kernel");
    token_nowhere(&s);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dead_kernel_is_said_and_its_cell_ends() {
    let f = fake(Script::Dead, TOKEN).await;
    let (s, mut c, text, version) = opened().await;
    connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    // both code cells queued; the kernel dies in the first
    let r = c
        .request(json!({"t": "kernel-run", "path": "n.ipynb", "version": version, "all": true}))
        .await;
    assert_eq!(r["queued"], 2, "{r}");
    let e = c.wait(|m| m["t"] == "kernel" && m["state"] == "dead").await;
    assert!(e["message"].as_str().unwrap().contains("died"), "{e}");
    // its cell ended, the other not run
    assert!(
        e.get("running").is_none() && e.get("queued").is_none(),
        "{e}"
    );
    let cell = outputs_on_disk(&s, 0, |c| text_of(c).contains("first")).await;
    assert_eq!(cell["execution_count"], Value::Null);
    let _ = text;
    // shut down: the kernel stopped, the pages told
    let d = c
        .request(json!({"t": "kernel-shutdown", "path": "n.ipynb"}))
        .await;
    assert_eq!(d["t"], "ok", "{d}");
    c.wait(|m| m["t"] == "kernel" && m["state"] == "disconnected")
        .await;
    assert!(
        f.heads
            .lock()
            .unwrap()
            .iter()
            .any(|h| h.starts_with("DELETE /api/kernels/k1 "))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_after_a_restart_keeps_its_outputs() {
    let f = fake(Script::SlowJoin, TOKEN).await;
    let (s, mut c, text, version) = opened().await;
    connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    // the restart answered: the connection is proven to hear the new
    // kernel before a cell is sent, so its outputs are not published into
    // nothing
    let r = c
        .request(json!({"t": "kernel-restart", "path": "n.ipynb"}))
        .await;
    assert_eq!(r["t"], "ok", "{r}");
    run(&mut c, version, text.find("print(1)").unwrap()).await;
    let cell = outputs_on_disk(&s, 0, |c| c["execution_count"].is_i64()).await;
    assert_eq!(cell["execution_count"], 7, "{cell}");
    assert_eq!(text_of(&cell), "first\nlast\n");
    // a run asked while a restart is in flight waits for it
    c.send_text(&json!({"t": "kernel-restart", "path": "n.ipynb", "id": 900}).to_string())
        .await;
    let r = run(&mut c, version, text.find("print(2)").unwrap()).await;
    assert_eq!(r["queued"], 1, "{r}");
    let r = c.wait(|m| m["id"] == 900).await;
    assert_eq!(r["t"], "ok", "{r}");
    let cell = outputs_on_disk(&s, 2, |c| c["execution_count"].is_i64()).await;
    assert_eq!(cell["execution_count"], 7, "{cell}");
    assert_eq!(text_of(&cell), "first\nlast\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kernel_restarted_by_the_server_ends_its_runs_and_the_next_keeps_its_outputs() {
    let f = fake(Script::AutoRestart, TOKEN).await;
    let (s, mut c, _, version) = opened().await;
    connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    // both code cells queued; the kernel dies in the first and the server
    // starts it again
    let r = c
        .request(json!({"t": "kernel-run", "path": "n.ipynb", "version": version, "all": true}))
        .await;
    assert_eq!(r["queued"], 2, "{r}");
    let e = c
        .wait(|m| m["t"] == "kernel" && m.get("message").is_some())
        .await;
    assert!(
        e["message"].as_str().unwrap().contains("started again"),
        "{e}"
    );
    assert!(
        e.get("running").is_none() && e.get("queued").is_none(),
        "{e}"
    );
    let cell = outputs_on_disk(&s, 0, |c| text_of(c).contains("first")).await;
    assert_eq!(cell["execution_count"], Value::Null);
    // the next run waits until the connection hears the new kernel
    let r = c
        .request(json!({"t": "kernel-run", "path": "n.ipynb", "version": version, "all": true}))
        .await;
    assert_eq!(r["queued"], 2, "{r}");
    let cell = outputs_on_disk(&s, 2, |c| c["execution_count"].is_i64()).await;
    assert_eq!(cell["execution_count"], 7, "{cell}");
    assert_eq!(text_of(&cell), "first\nlast\n");
    let cell = outputs_on_disk(&s, 0, |c| c["execution_count"].is_i64()).await;
    assert_eq!(text_of(&cell), "first\nlast\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_messages_are_left_out() {
    let f = fake(Script::Malformed, TOKEN).await;
    let (s, mut c, text, version) = opened().await;
    connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    run(&mut c, version, text.find("print(2)").unwrap()).await;
    let cell = outputs_on_disk(&s, 2, |c| c["execution_count"] == 7).await;
    assert_eq!(text_of(&cell), "first\nlast\n");
    assert_eq!(cell["outputs"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_oversized_message_ends_the_connection_in_words() {
    let f = fake(Script::Oversized, TOKEN).await;
    let (s, mut c, text, version) = opened().await;
    connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    run(&mut c, version, text.find("print(1)").unwrap()).await;
    // (the connection is made again: a real server replays what came
    // meanwhile; this one says nothing more)
    let e = c
        .wait(|m| m["t"] == "kernel" && m.get("message").is_some())
        .await;
    assert!(
        e["message"].as_str().unwrap().contains("larger than 16 MB"),
        "{e}"
    );
    // let go of while the cell runs: what came is saved
    c.request(json!({"t": "kernel-disconnect", "path": "n.ipynb"}))
        .await;
    let cell = outputs_on_disk(&s, 0, |c| text_of(c).contains("first")).await;
    assert!(!text_of(&cell).contains("xxxx"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flood_is_cut_at_the_cells_bound() {
    let f = fake(Script::Flood, TOKEN).await;
    let (s, mut c, text, version) = opened().await;
    connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    run(&mut c, version, text.find("print(1)").unwrap()).await;
    let e = c
        .wait(|m| m["t"] == "kernel" && m.get("message").is_some())
        .await;
    assert!(e["message"].as_str().unwrap().contains("cut"), "{e}");
    let cell = outputs_on_disk(&s, 0, |c| c["execution_count"] == 7).await;
    let t = text_of(&cell);
    assert!(t.len() <= (8 << 20) + 4096, "{}", t.len());
    assert!(t.contains("was cut here"));
    assert!(!t.contains("last"));
}

/// The id the server gives the kernel it started is checked before it is
/// used at all: one that is not letters, digits and `-` is refused in
/// words, and never put in an address
/// (it was put in a `DELETE` first).
#[tokio::test(flavor = "multi_thread")]
async fn a_kernels_id_is_checked_before_it_is_used() {
    let f = fake(Script::BadId, TOKEN).await;
    let (s, mut c, _, _) = opened().await;
    let e = connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    assert_eq!(e["code"], "kernel", "{e}");
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("named a kernel Panda cannot use"),
        "{e}"
    );
    let heads = f.heads.lock().unwrap().clone();
    assert!(heads.iter().any(|h| h.starts_with("POST /api/kernels ")));
    for h in &heads {
        let first = h.lines().next().unwrap_or_default();
        assert!(
            !first.contains("shutdown") && !first.starts_with("DELETE"),
            "{first}"
        );
    }
    token_nowhere(&s);
}

/// A listener that only counts the connections made to it.
async fn counting() -> (std::net::SocketAddr, Arc<Mutex<usize>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let n = Arc::new(Mutex::new(0usize));
    let seen = n.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = listener.accept().await {
            *seen.lock().unwrap() += 1;
            drop(s);
        }
    });
    (addr, n)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restricted_library_connects_nowhere() {
    // (DESIGN, "Trusting a library": the refusal is the core's)
    let (nowhere, made) = counting().await;
    let f = fake(Script::Normal, TOKEN).await;
    let s = start().await;
    std::fs::write(s.file("n.ipynb"), notebook()).unwrap();
    let mut c = Client::connect(&s).await;
    let o = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let (text, version) = (
        o["text"].as_str().unwrap().to_string(),
        o["version"].as_u64().unwrap(),
    );
    for addr in [format!("http://{nowhere}"), format!("http://{}", f.addr)] {
        let e = connect(&mut c, &addr, TOKEN).await;
        assert_eq!(e["code"], "restricted", "{e}");
        let words = e["message"].as_str().unwrap();
        assert!(
            words.contains("restricted") && words.contains("Trust this library"),
            "{e}"
        );
        assert!(!words.contains(TOKEN));
    }
    let r = run(&mut c, version, text.find("print(1)").unwrap()).await;
    assert_eq!(r["code"], "restricted", "{r}");
    // nothing reached either server, not even a connection
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(*made.lock().unwrap(), 0);
    assert!(f.heads.lock().unwrap().is_empty());
    // no kernel was told of
    assert!(
        c.pending.iter().all(|m| m["t"] != "kernel"),
        "{:?}",
        c.pending
    );
    // trusted: the same request connects
    c.trust().await;
    let k = connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    assert_eq!(k["t"], "ok", "{k}");
    let r = run(&mut c, version, text.find("print(1)").unwrap()).await;
    assert_eq!(r["queued"], 1, "{r}");
    outputs_on_disk(&s, 0, |c| c["execution_count"] == 7).await;
    token_nowhere(&s);
}

#[tokio::test(flavor = "multi_thread")]
async fn restricting_the_library_ends_the_connection() {
    let f = fake(Script::Normal, TOKEN).await;
    let (s, mut c, text, version) = opened().await;
    let mut other = Client::connect(&s).await;
    other.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let k = connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    assert_eq!(k["t"], "ok", "{k}");
    let at = text.find("print(1)").unwrap();
    run(&mut c, version, at).await;
    outputs_on_disk(&s, 0, |c| c["execution_count"] == 7).await;
    // the other page restricts the library
    let r = other.request(json!({"t": "trust", "trusted": false})).await;
    assert_eq!(r["t"], "ok", "{r}");
    for page in [&mut c, &mut other] {
        // (told that it was trusted, it may be again, first)
        page.wait(|m| m["t"] == "trust" && m["trusted"] == false && m.get("id").is_none())
            .await;
        let e = page
            .wait(|m| m["t"] == "kernel" && m["state"] == "disconnected")
            .await;
        assert!(
            e["message"].as_str().unwrap().contains("was restricted"),
            "{e}"
        );
    }
    let heads = f.heads.lock().unwrap().len();
    // nothing runs from now on, in words
    let r = run(&mut c, version, at).await;
    assert_eq!(r["code"], "restricted", "{r}");
    let e = connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    assert_eq!(e["code"], "restricted", "{e}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(f.heads.lock().unwrap().len(), heads);
    token_nowhere(&s);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_made_untrusting_on_disk_ends_the_connection_when_next_asked() {
    // (a hand or another program took the library out of the list: the
    // next run sees it, refuses, and the session ends)
    let f = fake(Script::Normal, TOKEN).await;
    let (s, mut c, text, version) = opened().await;
    let k = connect(&mut c, &format!("http://{}", f.addr), TOKEN).await;
    assert_eq!(k["t"], "ok", "{k}");
    std::fs::write(s.data.path().join("trusted.json"), "{\"libraries\": []}").unwrap();
    let r = run(&mut c, version, text.find("print(1)").unwrap()).await;
    assert_eq!(r["code"], "restricted", "{r}");
    // (that it was trusted may have been said twice before)
    c.wait(|m| m["t"] == "trust" && m["trusted"] == false).await;
    c.wait(|m| m["t"] == "kernel" && m["state"] == "disconnected")
        .await;
}
