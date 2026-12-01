//! The server as the macOS application runs it (`panda_server::shell`;
//! DESIGN, "The macOS application"): inside the process, under a secret
//! path, and stopped (the window closed, the application quit, another
//! folder opened) with what was typed on the disk.

mod common;

use std::collections::VecDeque;

use common::*;
use panda_server::shell;
use serde_json::json;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

#[test]
fn what_was_typed_is_on_disk_when_the_application_stops_the_server() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("a.md"), "one\n").unwrap();
    let running = shell::start(
        library.path(),
        data.path().to_path_buf(),
        "/nonexistent".into(),
        None,
    )
    .unwrap();
    let base = running.base().to_string();
    let client = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let c = client.block_on(async {
        // the page's WebSocket, at its address under the secret path
        let origin = base.trim_end_matches('/').rsplit_once('/').unwrap().0;
        let ws = format!("ws{}ws", base.strip_prefix("http").unwrap());
        let mut req = ws.as_str().into_client_request().unwrap();
        req.headers_mut().insert("Origin", origin.parse().unwrap());
        let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        let mut c = Client {
            ws,
            next: 1,
            pending: VecDeque::new(),
        };
        let hello = c
            .request(json!({"t": "hello", "protocol": 0, "client": "test"}))
            .await;
        assert_eq!(hello["t"], "ok");
        // Cmd-S is the application's menu's: bound to nothing in the page
        let keymap = &hello["settings"]["keymap"];
        assert_eq!(
            keymap[0]["bindings"]["secondary-s"],
            serde_json::Value::Null,
            "{keymap}"
        );
        assert!(
            keymap[0]["bindings"]
                .as_object()
                .unwrap()
                .contains_key("secondary-s")
        );
        let opened = c.request(json!({"t": "open", "path": "a.md"})).await;
        let version = opened["version"].as_u64().unwrap();
        let pushed = c
            .request(json!({"t": "push", "path": "a.md", "version": version,
                "updates": [{"client": "c", "changes": insert(4, 3, " two")}]}))
            .await;
        assert_eq!(pushed["accepted"], true);
        c
    });
    // before the save's time has come, the client still connected
    running.stop();
    drop(c);
    assert_eq!(
        std::fs::read_to_string(library.path().join("a.md")).unwrap(),
        "one two\n"
    );
}

/// The iOS application's flush when it leaves the screen (DESIGN, "The
/// iOS application"): what was typed is on disk at once, before the save's
/// time has come, and the server goes on serving the same connection.
#[test]
fn a_flush_puts_what_was_typed_on_disk_and_the_server_goes_on() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("a.md"), "one\n").unwrap();
    let running = shell::start(
        library.path(),
        data.path().to_path_buf(),
        "/nonexistent".into(),
        None,
    )
    .unwrap();
    let base = running.base().to_string();
    let client = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let file = library.path().join("a.md");
    client.block_on(async {
        let origin = base.trim_end_matches('/').rsplit_once('/').unwrap().0;
        let ws = format!("ws{}ws", base.strip_prefix("http").unwrap());
        let mut req = ws.as_str().into_client_request().unwrap();
        req.headers_mut().insert("Origin", origin.parse().unwrap());
        let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        let mut c = Client {
            ws,
            next: 1,
            pending: VecDeque::new(),
        };
        c.request(json!({"t": "hello", "protocol": 0, "client": "test"}))
            .await;
        let opened = c.request(json!({"t": "open", "path": "a.md"})).await;
        let version = opened["version"].as_u64().unwrap();
        let pushed = c
            .request(json!({"t": "push", "path": "a.md", "version": version,
                "updates": [{"client": "c", "changes": insert(4, 3, " two")}]}))
            .await;
        assert_eq!(pushed["accepted"], true);
        // before the save's time has come (300 ms)
        running.flush();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one two\n");
        // the same connection goes on, and so do the saves
        let pushed = c
            .request(json!({"t": "push", "path": "a.md", "version": version + 1,
                "updates": [{"client": "c", "changes": insert(8, 7, " three")}]}))
            .await;
        assert_eq!(pushed["accepted"], true, "{pushed}");
        running.flush();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one two three\n");
    });
    running.stop();
}

/// The iOS application's check on return and its file presenter's reports
/// (DESIGN, "The iOS application"; `tests/recheck.rs` tests them on a
/// server that does not watch): through the running server, a reported
/// path named by another name of the library.
#[cfg(unix)]
#[test]
fn a_check_on_return_and_a_reported_change_through_the_running_server() {
    let top = tempfile::tempdir().unwrap();
    let library = top.path().join("library");
    std::fs::create_dir(&library).unwrap();
    std::os::unix::fs::symlink(&library, top.path().join("link")).unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(library.join("a.md"), "one\n").unwrap();
    let running = shell::start(
        &library,
        data.path().to_path_buf(),
        "/nonexistent".into(),
        None,
    )
    .unwrap();
    let base = running.base().to_string();
    let client = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    client.block_on(async {
        let origin = base.trim_end_matches('/').rsplit_once('/').unwrap().0;
        let ws = format!("ws{}ws", base.strip_prefix("http").unwrap());
        let mut req = ws.as_str().into_client_request().unwrap();
        req.headers_mut().insert("Origin", origin.parse().unwrap());
        let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        let mut c = Client {
            ws,
            next: 1,
            pending: VecDeque::new(),
        };
        c.request(json!({"t": "hello", "protocol": 0, "client": "test"}))
            .await;
        c.request(json!({"t": "list"})).await;
        c.request(json!({"t": "open", "path": "a.md"})).await;
        std::fs::write(library.join("b.md"), "two\n").unwrap();
        let r = running.recheck().unwrap();
        assert_eq!((r.open, r.files), (1, 2), "{r:?}");
        // (whether the check or the system's watcher told first)
        c.wait(|m| m["t"] == "files" && m["present"].to_string().contains("b.md"))
            .await;
        std::fs::write(library.join("a.md"), "changed\n").unwrap();
        running.changed(&[top.path().join("link/a.md"), "/elsewhere/a.md".into()]);
        c.wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
            .await;
    });
    running.stop();
}

#[test]
fn a_new_note_is_untitled_and_an_empty_one_is_let_go() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(
        library.path().join("untitled.md"),
        "taken in another case\n",
    )
    .unwrap();
    let running = shell::start(
        library.path(),
        data.path().to_path_buf(),
        "/nonexistent".into(),
        None,
    )
    .unwrap();
    // (`untitled.md` takes `Untitled.md` too: the rules for names)
    let first = running.new_note().unwrap();
    assert_eq!(first, "Untitled 2.md");
    let second = running.new_note().unwrap();
    assert_eq!(second, "Untitled 3.md");
    assert_eq!(std::fs::read(library.path().join(&first)).unwrap(), b"");
    // typed in, not yet saved when the window closes: kept, on disk
    let base = running.base().to_string();
    let client = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let c = client.block_on(async {
        let origin = base.trim_end_matches('/').rsplit_once('/').unwrap().0;
        let ws = format!("ws{}ws", base.strip_prefix("http").unwrap());
        let mut req = ws.as_str().into_client_request().unwrap();
        req.headers_mut().insert("Origin", origin.parse().unwrap());
        let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        let mut c = Client {
            ws,
            next: 1,
            pending: VecDeque::new(),
        };
        c.request(json!({"t": "hello", "protocol": 0, "client": "test"}))
            .await;
        let opened = c.request(json!({"t": "open", "path": first})).await;
        let version = opened["version"].as_u64().unwrap();
        let pushed = c
            .request(json!({"t": "push", "path": first, "version": version,
                "updates": [{"client": "c", "changes": insert(0, 0, "a word")}]}))
            .await;
        assert_eq!(pushed["accepted"], true);
        c
    });
    assert!(!running.discard_if_empty(&first));
    assert_eq!(
        std::fs::read_to_string(library.path().join(&first)).unwrap(),
        "a word"
    );
    drop(c);
    // empty: removed, into the trash (its versions in the history)
    assert!(running.discard_if_empty(&second));
    assert!(!library.path().join(&second).exists());
    assert!(library.path().join(".panda/trash").is_dir());
    // what is not there, or not a note, is left alone
    assert!(!running.discard_if_empty("nowhere.md"));
    assert!(!running.discard_if_empty("../x.md"));
    // Save As: the bytes once saved, then the draft removed (the trash)
    assert_eq!(running.saved_bytes(&first).unwrap(), b"a word");
    assert!(running.saved_bytes("../x.md").is_err());
    running.remove_note(&first).unwrap();
    assert!(!library.path().join(&first).exists());
    assert!(running.remove_note(&first).is_err());
    running.stop();
}
