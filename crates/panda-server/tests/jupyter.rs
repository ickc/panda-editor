//! Power mode against a real Jupyter server (DESIGN, "Power mode: a
//! Jupyter server"), started through pixi (`pixi.toml`'s `jupyter`
//! environment) on loopback, in folders of its own, and stopped after;
//! skipped, saying so, when it cannot start. A cell that prints, one that
//! returns a value, one that raises, one that shows an image, state kept
//! between cells, run all stopped by an error, a long loop interrupted, a
//! restart; the file after each (only the cells run changed); a kill of
//! the server mid-run; a notebook opened connects nowhere; the token
//! nowhere on disk or in the server's log.

#![cfg(feature = "jupyter")]

mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::*;
use panda_core::notebook::Notebook;
use serde_json::{Value, json};

const TOKEN: &str = "real-jupyter-t0ken-8d1e";

/// A Jupyter server of the test's own.
struct Jupyter {
    child: Child,
    addr: SocketAddr,
    _dirs: tempfile::TempDir,
}

/// A blocking HTTP request to Jupyter with the token; status and body.
fn http(addr: SocketAddr, method: &str, path: &str) -> Option<(u16, String)> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(10))).ok()?;
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: token {TOKEN}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    s.write_all(req.as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    let status = out.split(' ').nth(1)?.parse().ok()?;
    let body = out.split_once("\r\n\r\n").map(|x| x.1.to_string())?;
    Some((status, body))
}

impl Jupyter {
    /// Starts one, or says why not (the test is then skipped).
    fn start() -> Result<Jupyter, String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let found = Command::new("pixi")
            .args([
                "run",
                "-e",
                "jupyter",
                "python",
                "-c",
                "import sys; print(sys.prefix)",
            ])
            .current_dir(&root)
            .output()
            .map_err(|e| format!("pixi could not be run ({e})"))?;
        if !found.status.success() {
            return Err(format!(
                "pixi's jupyter environment is not there: {}",
                String::from_utf8_lossy(&found.stderr)
            ));
        }
        let prefix = PathBuf::from(String::from_utf8_lossy(&found.stdout).trim());
        let dirs = tempfile::tempdir().unwrap();
        for d in ["root", "data", "config", "runtime", "ipython"] {
            std::fs::create_dir(dirs.path().join(d)).unwrap();
        }
        let port = free_port();
        let mut server = Command::new(match cfg!(windows) {
            true => prefix.join("Scripts/jupyter-server.exe"),
            false => prefix.join("bin/jupyter-server"),
        });
        if cfg!(windows) {
            // (its libraries are found on `PATH`, as the environment's
            // activation has it)
            let own = ["", "Library/bin", "Scripts"].map(|d| prefix.join(d));
            let path = std::env::var_os("PATH").unwrap_or_default();
            let all = own.into_iter().chain(std::env::split_paths(&path));
            server.env("PATH", std::env::join_paths(all).unwrap());
        }
        let child = server
            .args([
                "--no-browser",
                &format!("--ServerApp.token={TOKEN}"),
                "--ServerApp.ip=127.0.0.1",
                &format!("--ServerApp.port={port}"),
                "--ServerApp.port_retries=0",
            ])
            .arg(format!(
                "--ServerApp.root_dir={}",
                dirs.path().join("root").display()
            ))
            // (never the person's own kernels, settings or profiles)
            .env("JUPYTER_DATA_DIR", dirs.path().join("data"))
            .env("JUPYTER_CONFIG_DIR", dirs.path().join("config"))
            .env("JUPYTER_RUNTIME_DIR", dirs.path().join("runtime"))
            .env("IPYTHONDIR", dirs.path().join("ipython"))
            .env("JUPYTER_PLATFORM_DIRS", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("jupyter-server could not be started ({e})"))?;
        let j = Jupyter {
            child,
            addr: SocketAddr::from(([127, 0, 0, 1], port)),
            _dirs: dirs,
        };
        let until = Instant::now() + Duration::from_secs(60);
        while Instant::now() < until {
            if let Some((200, _)) = http(j.addr, "GET", "/api/kernelspecs") {
                return Ok(j);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err("the Jupyter server did not answer within 60 s".into())
    }

    fn address(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// The kernels running on it.
    fn kernels(&self) -> Vec<Value> {
        let (_, body) = http(self.addr, "GET", "/api/kernels").unwrap();
        serde_json::from_str::<Value>(&body)
            .unwrap()
            .as_array()
            .unwrap()
            .clone()
    }
}

impl Drop for Jupyter {
    fn drop(&mut self) {
        // its own shutdown stops its kernels; then its process, by its id
        let _ = http(self.addr, "POST", "/api/shutdown");
        for _ in 0..50 {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A 1×1 PNG, as base64.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// The test's notebook: each code cell's source, between Markdown ones.
fn notebook(cells: &[&str]) -> String {
    let mut out = Vec::new();
    for (i, src) in cells.iter().enumerate() {
        let lines: Vec<Value> = src
            .split_inclusive('\n')
            .map(|l| Value::String(l.into()))
            .collect();
        out.push(format!(
            "  {{\n   \"cell_type\": \"markdown\",\n   \"id\": \"m{i}\",\n   \"metadata\": {{}},\n   \"source\": [\n    \"Cell {i}.\"\n   ]\n  }}"
        ));
        out.push(format!(
            "  {{\n   \"cell_type\": \"code\",\n   \"execution_count\": null,\n   \"id\": \"c{i}\",\n   \"metadata\": {{}},\n   \"outputs\": [],\n   \"source\": {}\n  }}",
            serde_json::to_string(&lines).unwrap()
        ));
    }
    format!(
        "{{\n \"cells\": [\n{}\n ],\n \"metadata\": {{\n  \"kernelspec\": {{\n   \"display_name\": \"Python 3 (ipykernel)\",\n   \"language\": \"python\",\n   \"name\": \"python3\"\n  }}\n }},\n \"nbformat\": 4,\n \"nbformat_minor\": 5\n}}\n",
        out.join(",\n")
    )
}

/// The file's code cell `k` (the `k`-th code cell) as JSON.
fn code_cell(file: &Path, k: usize) -> Value {
    let v: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    v["cells"][2 * k + 1].clone()
}

fn joined(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(|x| x.as_str().unwrap_or_default()).collect(),
        _ => String::new(),
    }
}

/// Every output's text, joined (streams, plain text, error names).
fn shown(cell: &Value) -> String {
    let mut s = String::new();
    for o in cell["outputs"].as_array().unwrap() {
        s.push_str(&joined(&o["text"]));
        s.push_str(&joined(&o["data"]["text/plain"]));
        s.push_str(o["ename"].as_str().unwrap_or_default());
        if o["data"].get("image/png").is_some() {
            s.push_str("<png>");
        }
    }
    s
}

/// Waits until code cell `k` on disk satisfies `want`.
async fn on_disk(file: &Path, k: usize, want: impl Fn(&Value) -> bool) -> Value {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        let c = code_cell(file, k);
        if want(&c) {
            return c;
        }
        assert!(Instant::now() < until, "code cell {k} never got there: {c}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// The bytes of the file but for code cells `ran`' outputs and counts are
/// those of `before`.
fn only_these_changed(before: &[u8], after: &[u8], ran: &[usize]) {
    let mut nb = Notebook::read(after.to_vec()).unwrap();
    for k in ran {
        nb = nb.with_outputs(2 * k + 1, "[]", None).unwrap();
    }
    assert!(nb.bytes() == before, "more than the cells run changed");
}

/// Where code cell `k`'s source is in the text, for `kernel-run`'s `at`
/// (UTF-16).
fn at_cell(text: &str, src: &str) -> usize {
    text[..text.find(src).unwrap()].encode_utf16().count()
}

fn token_nowhere(dirs: &[&Path]) {
    for dir in dirs {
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

async fn idle(c: &mut Client) {
    c.wait(|m| {
        m["t"] == "kernel"
            && m["state"] == "idle"
            && m.get("running").is_none()
            && m.get("queued").is_none()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cells_run_on_a_real_jupyter_server() {
    let j = match Jupyter::start() {
        Ok(j) => j,
        Err(why) => {
            // (CI names this: there the server must be)
            assert!(std::env::var_os("PANDA_REQUIRE_JUPYTER").is_none(), "{why}");
            eprintln!("SKIPPED: no Jupyter server for power mode's tests: {why}");
            return;
        }
    };
    let s = start().await;
    let png = PNG;
    let cells = [
        "print('hello')\n",
        "x = 41\nx + 1",
        "1/0",
        &format!(
            "import base64\nfrom IPython.display import Image, display\ndisplay(Image(data=base64.b64decode('{png}')))"
        ),
        "x",
        "import time\nfor i in range(600):\n    time.sleep(0.05)",
    ];
    let file = s.file("run.ipynb");
    std::fs::write(&file, notebook(&cells)).unwrap();
    // another notebook, with metadata of every kind: opened, it connects
    // nowhere
    std::fs::write(
        s.file("meta.ipynb"),
        notebook(&["print(1)"]).replace(
            "\"kernelspec\"",
            "\"jupytext\": {\"formats\": \"ipynb,md\"},\n  \"panda\": {\"address\": \"http://127.0.0.1:1\", \"run\": true},\n  \"kernelspec\"",
        ),
    )
    .unwrap();
    let mut c = Client::connect(&s).await;
    // (power mode needs a trusted library; opening runs nothing even then)
    c.trust().await;
    let o = c.request(json!({"t": "open", "path": "meta.ipynb"})).await;
    assert_eq!(o["t"], "ok", "{o}");
    let o = c.request(json!({"t": "open", "path": "run.ipynb"})).await;
    let text = o["text"].as_str().unwrap().to_string();
    let version = o["version"].as_u64().unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(j.kernels().is_empty(), "a notebook opened started a kernel");

    // a wrong token, then the right one: the notebook's own kernel
    let bad = c
        .request(json!({"t": "kernel-connect", "path": "run.ipynb", "address": j.address(), "token": "nope-nope"}))
        .await;
    assert_eq!(bad["code"], "kernel", "{bad}");
    assert!(bad["message"].as_str().unwrap().contains("403"), "{bad}");
    let k = c
        .request(json!({"t": "kernel-connect", "path": "run.ipynb", "address": j.address(), "token": TOKEN}))
        .await;
    assert_eq!(k["t"], "ok", "{k}");
    assert_eq!(k["kernel"]["name"], "python3");
    assert_eq!(j.kernels().len(), 1);
    let mut before = std::fs::read(&file).unwrap();
    let run =
        |at: usize| json!({"t": "kernel-run", "path": "run.ipynb", "version": version, "at": at});

    // a cell that prints
    let r = c.request(run(at_cell(&text, "print('hello')"))).await;
    assert_eq!(r["queued"], 1, "{r}");
    let cell = on_disk(&file, 0, |c| c["execution_count"] == 1).await;
    assert_eq!(shown(&cell), "hello\n");
    let after = std::fs::read(&file).unwrap();
    only_these_changed(&before, &after, &[0]);
    before = after;
    // a value
    c.request(run(at_cell(&text, "x = 41"))).await;
    let cell = on_disk(&file, 1, |c| c["execution_count"] == 2).await;
    assert_eq!(shown(&cell), "42");
    assert_eq!(cell["outputs"][0]["output_type"], "execute_result");
    let after = std::fs::read(&file).unwrap();
    only_these_changed(&before, &after, &[1]);
    before = after;
    // an error
    c.request(run(at_cell(&text, "1/0"))).await;
    let cell = on_disk(&file, 2, |c| c["execution_count"] == 3).await;
    assert_eq!(cell["outputs"][0]["ename"], "ZeroDivisionError");
    // an image
    c.request(run(at_cell(&text, "import base64"))).await;
    let cell = on_disk(&file, 3, |c| c["execution_count"] == 4).await;
    assert_eq!(shown(&cell), "<IPython.core.display.Image object><png>");
    // state kept between cells
    c.request(run(at_cell(&text, "x\n```"))).await;
    let cell = on_disk(&file, 4, |c| c["execution_count"] == 5).await;
    assert_eq!(shown(&cell), "41");
    let after = std::fs::read(&file).unwrap();
    only_these_changed(&before, &after, &[2, 3, 4]);
    idle(&mut c).await;

    // run all: the error stops the rest (the image, `x` and the loop)
    let r = c
        .request(json!({"t": "kernel-run", "path": "run.ipynb", "version": version, "all": true}))
        .await;
    assert_eq!(r["queued"], 6, "{r}");
    let e = c
        .wait(|m| m["t"] == "kernel" && m.get("message").is_some())
        .await;
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("3 cells queued after it were not run"),
        "{e}"
    );
    let cell = on_disk(&file, 2, |c| c["execution_count"] == 8).await;
    assert_eq!(cell["outputs"][0]["ename"], "ZeroDivisionError");
    assert_eq!(code_cell(&file, 3)["execution_count"], 4);
    idle(&mut c).await;

    // a long loop, interrupted; typing above it meanwhile: its outputs land
    // in it still
    c.request(run(at_cell(&text, "import time"))).await;
    c.wait(|m| m["t"] == "kernel" && m["state"] == "busy" && m["running"] == 1)
        .await;
    let typed = "A new line.\n\n";
    let p = c
        .request(json!({"t": "push", "path": "run.ipynb", "version": version, "updates": [{"client": "test", "changes": [at_cell(&text, "Cell 0."), [0, "A new line.", "", ""], text.encode_utf16().count() - at_cell(&text, "Cell 0.")]}]}))
        .await;
    assert_eq!(p["accepted"], true, "{p}");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let i = c
        .request(json!({"t": "kernel-interrupt", "path": "run.ipynb"}))
        .await;
    assert_eq!(i["t"], "ok", "{i}");
    let cell = on_disk(&file, 5, |c| c["execution_count"].is_i64()).await;
    assert_eq!(cell["outputs"][0]["ename"], "KeyboardInterrupt", "{cell}");
    assert!(joined(&code_cell(&file, 0)["source"]).contains("print('hello')"));
    let all = std::fs::read_to_string(&file).unwrap();
    assert!(all.contains("A new line."));
    idle(&mut c).await;

    // a restart: the state is lost
    let r = c
        .request(json!({"t": "kernel-restart", "path": "run.ipynb"}))
        .await;
    assert_eq!(r["t"], "ok", "{r}");
    let v = c
        .request(json!({"t": "pull", "path": "run.ipynb", "version": version}))
        .await;
    let version = version + v["updates"].as_array().unwrap().len() as u64;
    let text = format!(
        "{}{typed}{}",
        &text[..text.find("Cell 0.").unwrap()],
        &text[text.find("Cell 0.").unwrap()..]
    );
    let r = c
        .request(json!({"t": "kernel-run", "path": "run.ipynb", "version": version, "at": at_cell(&text, "x\n```")}))
        .await;
    assert_eq!(r["queued"], 1, "{r}");
    // (its count is on disk as soon as the kernel says the cell runs, its
    // error a moment later: a save may fall between the two, so the wait is
    // for both; waiting for the count alone failed now and then)
    let cell = on_disk(&file, 4, |c| {
        c["execution_count"] == 1 && c["outputs"].as_array().is_some_and(|o| !o.is_empty())
    })
    .await;
    assert_eq!(cell["outputs"][0]["ename"], "NameError", "{cell}");

    // a second page sees the kernel when it opens the notebook
    let mut c2 = Client::connect(&s).await;
    c2.request(json!({"t": "open", "path": "run.ipynb"})).await;
    let k = c2.event("kernel").await;
    assert_eq!(k["name"], "python3");
    assert!(k.get("message").is_none());

    // disconnect: the kernel runs on; shut down from a new connection
    c.request(json!({"t": "kernel-disconnect", "path": "run.ipynb"}))
        .await;
    c2.wait(|m| m["t"] == "kernel" && m["state"] == "disconnected")
        .await;
    assert_eq!(j.kernels().len(), 1);
    let k = c
        .request(json!({"t": "kernel-connect", "path": "run.ipynb", "address": j.address(), "token": TOKEN}))
        .await;
    assert_eq!(k["t"], "ok", "{k}");
    assert_eq!(j.kernels().len(), 2);
    let d = c
        .request(json!({"t": "kernel-shutdown", "path": "run.ipynb"}))
        .await;
    assert_eq!(d["t"], "ok", "{d}");
    assert_eq!(j.kernels().len(), 1);
    token_nowhere(&[s.library.path(), s.data.path()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kill_mid_run_loses_only_outputs_not_yet_saved() {
    let j = match Jupyter::start() {
        Ok(j) => j,
        Err(why) => {
            // (CI names this: there the server must be)
            assert!(std::env::var_os("PANDA_REQUIRE_JUPYTER").is_none(), "{why}");
            eprintln!("SKIPPED: no Jupyter server for power mode's tests: {why}");
            return;
        }
    };
    let dir = tempfile::tempdir().unwrap();
    let (library, data) = (dir.path().join("library"), dir.path().join("data"));
    std::fs::create_dir_all(&library).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let file = library.join("k.ipynb");
    let cells = [
        "print('first')",
        "import time\nprint('second', flush=True)\ntime.sleep(60)",
    ];
    std::fs::write(&file, notebook(&cells)).unwrap();
    // the server as a process of its own, its log kept
    let log = dir.path().join("server.log");
    let port = free_port();
    let mut server = Running(
        Command::new(env!("CARGO_BIN_EXE_panda"))
            .args([
                "serve",
                library.to_str().unwrap(),
                "--data",
                data.to_str().unwrap(),
            ])
            .args(["--port", &port.to_string(), "--ui", "/nonexistent"])
            .args(["--settings", "/nonexistent/settings.json"])
            .stdout(std::fs::File::create(dir.path().join("out.log")).unwrap())
            .stderr(std::fs::File::create(&log).unwrap())
            .spawn()
            .unwrap(),
    );
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    for _ in 0..100 {
        if std::net::TcpStream::connect(addr).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut c = Client::connect_to(addr).await;
    c.trust().await;
    let o = c.request(json!({"t": "open", "path": "k.ipynb"})).await;
    let text = o["text"].as_str().unwrap().to_string();
    let version = o["version"].as_u64().unwrap();
    let k = c
        .request(json!({"t": "kernel-connect", "path": "k.ipynb", "address": j.address(), "token": TOKEN}))
        .await;
    assert_eq!(k["t"], "ok", "{k}");
    c.request(json!({"t": "kernel-run", "path": "k.ipynb", "version": version, "at": at_cell(&text, "print('first')")}))
        .await;
    on_disk(&file, 0, |c| c["execution_count"] == 1).await;
    c.request(json!({"t": "kernel-run", "path": "k.ipynb", "version": version, "at": at_cell(&text, "import time")}))
        .await;
    c.wait(|m| m["t"] == "outputs" && m.to_string().contains("second"))
        .await;
    server.kill();
    // the text and the earlier outputs are there; the file is a notebook
    let bytes = std::fs::read(&file).unwrap();
    let nb = Notebook::read(bytes).unwrap();
    assert_eq!(nb.text(), text);
    assert_eq!(shown(&code_cell(&file, 0)), "first\n");
    // started again (trusted still): nothing runs, nothing connects
    let kernels = j.kernels().len();
    let (_again, addr) = spawn_server(&library, &data, 0);
    let mut c = Client::connect_to(addr).await;
    let o = c.request(json!({"t": "open", "path": "k.ipynb"})).await;
    assert_eq!(o["text"], text);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        c.pending.iter().all(|m| m["t"] != "kernel"),
        "{:?}",
        c.pending
    );
    assert_eq!(j.kernels().len(), kernels);
    token_nowhere(&[&library, &data, dir.path()]);
}
