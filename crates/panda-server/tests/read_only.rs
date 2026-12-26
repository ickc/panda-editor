//! A read-only library (DESIGN, "The manual"): the manual the macOS
//! application carries, laid out in a folder of its own and served so
//! that nothing can write into it. Every write the page can ask for is
//! refused by the server (`read-only`), whatever the page does: an edit, a
//! note or a folder made, a rename, a move, a removal, an undo of a
//! rename, a restore, a removed note made again, a merge, an image, a
//! kernel's run; no `.panda` is made, and the folder is byte for byte
//! what it was. Reading still works: the list, a note, its preview (with
//! its title block), the history's list.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use panda_server::{AppState, Config, manual};
use serde_json::{Value, json};

/// Every file under `dir` with its bytes, sorted.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut all: Vec<(PathBuf, Vec<u8>)> = files_under(dir)
        .into_iter()
        .map(|f| {
            let bytes = std::fs::read(&f).unwrap_or_default();
            (f, bytes)
        })
        .collect();
    all.sort();
    all
}

struct ReadOnly {
    _top: tempfile::TempDir,
    folder: PathBuf,
    addr: std::net::SocketAddr,
    _state: Arc<AppState>,
}

/// The manual laid out in a folder and served read only.
async fn serve_manual() -> ReadOnly {
    let top = tempfile::tempdir().unwrap();
    let folder = top.path().join("Panda Manual");
    manual::lay_out(&folder).unwrap();
    let state = AppState::new(Config {
        library: folder.clone(),
        data: top.path().join("data"),
        ui: "/nonexistent".into(),
        allow_login: None,
        tailnet_name: None,
        secret: None,
        debounce: Duration::from_millis(20),
        watch: true,
        settings: None,
        memory: true,
        shell_keys: Vec::new(),
        lone: None,
        own: None,
        trusted: false,
        host: None,
        coordination: None,
        read_only: true,
        git: false,
        application: false,
        sync: None,
    })
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(panda_server::serve(listener, state.clone()));
    ReadOnly {
        _top: top,
        folder,
        addr,
        _state: state,
    }
}

fn refused(a: &Value) {
    assert_eq!(a["t"], "error", "{a}");
    assert_eq!(a["code"], "read-only", "{a}");
    assert!(a["message"].as_str().unwrap().contains("read only"), "{a}");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_write_is_refused_and_nothing_is_made() {
    let s = serve_manual().await;
    let before = snapshot(&s.folder);
    let mut c = Client::connect_to(s.addr).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "t"}))
        .await;
    assert_eq!(hello["read-only"], true, "{hello}");
    // (no notes about a settings file that could not be made)
    assert!(hello.get("notes").is_none(), "{hello}");
    // reading: the list (what opens as text: no pictures), a note, its
    // rendering
    let list = c.request(json!({"t": "list"})).await;
    let mut names: Vec<&str> = list["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    names.sort();
    let mut want: Vec<&str> = manual::FILES
        .iter()
        .map(|(n, _)| *n)
        .filter(|n| !n.ends_with(".svg") && !n.ends_with(".png"))
        .collect();
    want.sort();
    assert_eq!(names, want);
    let opened = c.request(json!({"t": "open", "path": manual::FIRST})).await;
    assert_eq!(opened["t"], "ok", "{opened}");
    let len = opened["text"].as_str().unwrap().encode_utf16().count();
    let r = c.wait(|m| m["t"] == "rendered").await;
    assert!(
        r["html"]
            .as_str()
            .unwrap()
            .starts_with("<header id=\"title-block-header\">\n<h1 class=\"title\">"),
        "{r}"
    );
    // each write the page can ask for
    let push = c
        .request(json!({"t": "push", "path": manual::FIRST, "version": 0,
            "updates": [{"client": "c1", "changes": insert(len, 0, "typed ")}]}))
        .await;
    refused(&push);
    for request in [
        json!({"t": "create", "path": "new.md", "text": "x"}),
        json!({"t": "create-folder", "path": "box"}),
        json!({"t": "duplicate", "path": "words.md"}),
        json!({"t": "rename", "from": "words.md", "to": "renamed.md"}),
        json!({"t": "rename", "from": "words.md", "to": "box/words.md"}),
        json!({"t": "remove", "path": "words.md"}),
        json!({"t": "undo-rename", "n": 1}),
        json!({"t": "restore", "path": manual::FIRST, "n": 1}),
        json!({"t": "restore", "path": "gone.md", "n": 1}),
        json!({"t": "merge", "path": manual::FIRST, "base": "", "text": "x"}),
        json!({"t": "kernel-connect", "path": manual::FIRST, "address": "http://127.0.0.1:1/", "token": "t"}),
    ] {
        let a = c.request(request.clone()).await;
        if request["t"] == "kernel-connect" && a["code"] == "bad-request" {
            // (a build without power mode does not know the request)
            continue;
        }
        refused(&a);
    }
    // an image, by its own route
    let origin = format!("http://{}", s.addr);
    let (status, text) = http_post(
        s.addr,
        "/attach?note=index.md&name=a.png",
        &[("Origin", &origin)],
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR",
        false,
    )
    .await;
    assert_eq!(status, 403, "{text}");
    assert!(text.contains("read-only"), "{text}");
    // the text is as it was, for this page and on disk; nothing made
    let pulled = c
        .request(json!({"t": "pull", "path": manual::FIRST, "version": 0}))
        .await;
    assert!(
        pulled["updates"].as_array().is_none_or(Vec::is_empty),
        "{pulled}"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(snapshot(&s.folder), before);
    assert!(!s.folder.join(".panda").exists());
}

/// A note changed on disk by another program is read again (the folder is
/// watched), and laid out again it is the program's once more.
#[tokio::test(flavor = "multi_thread")]
async fn laid_out_again_while_served() {
    let s = serve_manual().await;
    let mut c = Client::connect_to(s.addr).await;
    c.request(json!({"t": "hello", "protocol": 0, "client": "t"}))
        .await;
    let opened = c.request(json!({"t": "open", "path": "words.md"})).await;
    assert_eq!(opened["t"], "ok", "{opened}");
    std::fs::write(s.folder.join("words.md"), "altered\n").unwrap();
    c.wait(|m| m["t"] == "updates" && m["path"] == "words.md")
        .await;
    manual::lay_out(&s.folder).unwrap();
    let again = c
        .wait(|m| m["t"] == "updates" && m["path"] == "words.md")
        .await;
    assert!(again["updates"].is_array(), "{again}");
    let text = manual::FILES
        .iter()
        .find(|(n, _)| *n == "words.md")
        .unwrap()
        .1;
    assert_eq!(std::fs::read(s.folder.join("words.md")).unwrap(), text);
    assert!(!s.folder.join(".panda").exists());
}

/// A read-only library is never a file opened alone, one with the
/// person's own files or a coordinated one.
#[test]
fn not_with_lone_or_own() {
    let top = tempfile::tempdir().unwrap();
    let folder = top.path().join("m");
    std::fs::create_dir(&folder).unwrap();
    let lib = panda_core::Library::open(&folder).unwrap();
    let settings = top.path().join("settings.json");
    std::fs::write(&settings, "{}").unwrap();
    assert!(lib.with_own(&[settings]).unwrap().read_only().is_err());
}
