//! The server as the macOS application runs it (`panda_server::shell`;
//! DESIGN, "The macOS application"): inside the process, under a secret
//! path, and stopped (the window closed, the application quit, another
//! folder opened) with what was typed on the disk.

mod common;

use std::collections::VecDeque;
use std::time::Duration;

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
fn a_new_note_is_untitled_and_saved_as_elsewhere() {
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
        None,
    )
    .unwrap();
    // (`untitled.md` takes `Untitled.md` too: the rules for names)
    let first = running.new_note().unwrap();
    assert_eq!(first, "Untitled 2.md");
    let second = running.new_note().unwrap();
    assert_eq!(second, "Untitled 3.md");
    assert_eq!(std::fs::read(library.path().join(&first)).unwrap(), b"");
    // typed in, not yet saved when the server stops: kept, on disk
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
    drop(c);
    // Save As: the bytes once saved, then the draft removed (the trash)
    assert_eq!(running.saved_bytes(&first).unwrap(), b"a word");
    assert!(running.saved_bytes("../x.md").is_err());
    running.remove_note(&first).unwrap();
    assert!(!library.path().join(&first).exists());
    assert!(running.remove_note(&first).is_err());
    // (a library that is not Drafts lets nothing go: its empty note, never
    // opened, stays at the stop)
    running.stop();
    assert_eq!(std::fs::read(library.path().join(&second)).unwrap(), b"");
}

/// A WebSocket of the page's to the server at `base`, greeted.
async fn page(base: &str) -> Client {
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
    c
}

/// Drafts' rule (DESIGN, "Windows, tabs and drafts"; `shell::start_drafts`):
/// a draft a page let go of (its tab closed, its connection gone) and no
/// page followed again for the idle time goes to the trash when it is
/// empty once saved; a draft with any text, one a page follows, one
/// followed again in time, one no page ever opened, stay. At the stop,
/// every draft a page had open and left empty goes too. A library that is
/// not Drafts lets nothing go.
#[test]
fn drafts_left_empty_are_let_go_and_nothing_else() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let drafts = folder.path();
    std::fs::write(drafts.join("never opened.md"), "").unwrap();
    std::fs::create_dir(drafts.join("sub")).unwrap();
    std::fs::write(drafts.join("sub/left.md"), "").unwrap();
    let idle = Duration::from_millis(600);
    let running = shell::start_drafts(
        drafts,
        data.path().to_path_buf(),
        "/nonexistent".into(),
        None,
        idle,
        None,
    )
    .unwrap();
    let base = running.base().to_string();
    let names: Vec<String> = (0..6).map(|_| running.new_note().unwrap()).collect();
    let [left, typed, followed, again, dropped, at_stop] = names.as_slice() else {
        unreachable!()
    };
    let gone = |name: &str| !drafts.join(name).exists();
    let client = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    client.block_on(async {
        let mut c = page(&base).await;
        let mut d = page(&base).await;
        for name in [left, followed, again, "sub/left.md"] {
            c.request(json!({"t": "open", "path": name})).await;
        }
        d.request(json!({"t": "open", "path": dropped})).await;
        // a word typed, then its tab closed before the save's time
        let opened = c.request(json!({"t": "open", "path": typed})).await;
        let version = opened["version"].as_u64().unwrap();
        let pushed = c
            .request(json!({"t": "push", "path": typed, "version": version,
                "updates": [{"client": "c", "changes": insert(0, 0, "a word")}]}))
            .await;
        assert_eq!(pushed["accepted"], true);
        for name in [left, typed, again, "sub/left.md"] {
            c.request(json!({"t": "close", "path": name})).await;
        }
        // followed again within the idle time (a page loaded again)
        tokio::time::sleep(idle / 3).await;
        c.request(json!({"t": "open", "path": again})).await;
        // a page's connection gone: its drafts are let go of too
        drop(d);
        // not before the idle time
        assert!(!gone(left));
        tokio::time::sleep(idle * 2 + Duration::from_secs(1)).await;
        assert!(gone(left), "{left}");
        assert!(gone("sub/left.md"));
        assert!(gone(dropped), "{dropped}");
        assert_eq!(
            std::fs::read_to_string(drafts.join(typed)).unwrap(),
            "a word"
        );
        assert!(!gone(followed));
        assert!(!gone(again));
        assert!(!gone("never opened.md"));
        // into the trash, as a removal goes
        let trashed = files_under(&drafts.join(".panda/trash"));
        for name in [left, dropped, "left.md"] {
            assert!(
                trashed.iter().any(|p| p.ends_with(name)),
                "{name}: {trashed:?}"
            );
        }
        // open when the server stops
        c.request(json!({"t": "open", "path": at_stop})).await;
        drop(c);
    });
    // at the stop: what pages had open and left empty goes too, the
    // followed ones included (no page follows any more); a draft no page
    // opened stays
    running.stop();
    assert!(gone(followed));
    assert!(gone(again));
    assert!(gone(at_stop));
    assert_eq!(
        std::fs::read_to_string(drafts.join(typed)).unwrap(),
        "a word"
    );
    assert!(!gone("never opened.md"));
}
