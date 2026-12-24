//! Restricted mode (DESIGN, "Trusting a library"), from the hostile side:
//! a library is restricted until the person trusts it, once, on this
//! device; the decision is kept in the data folder by the library's place
//! (its canonical path and its folder's identity), never in the library.
//! A copy, a moved library, a folder carrying its identifier and a folder
//! put where it was are restricted; a link to it is it; a list damaged or
//! missing trusts nothing; another site's page cannot ask; Drafts is a
//! library as any other, a file opened alone is never trusted.
//! Power mode's side (a connection refused before anything is sent, a
//! connection ended when trust is taken back) is in `kernel.rs`.

mod common;

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use panda_server::{AppState, Config, Lone, shell};
use serde_json::json;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// A server's state for the library at `library` with the data folder
/// `data` (nothing served: what the gate says is asked directly). Dropped,
/// it lets go of the library.
fn library(library: &Path, data: &Path) -> Arc<AppState> {
    let config = || Config {
        library: library.to_path_buf(),
        data: data.to_path_buf(),
        ui: "/nonexistent".into(),
        allow_login: None,
        tailnet_name: None,
        secret: None,
        debounce: Duration::from_millis(50),
        watch: false,
        settings: None,
        memory: true,
        shell_keys: Vec::new(),
        lone: None,
        own: None,
        trusted: false,
        host: None,
        coordination: None,
        read_only: false,
        git: false,
        application: false,
        sync: None,
    };
    // (the lock of a state just dropped can be held a moment longer by a
    // program another test is starting: its copy of the file lasts until
    // that program runs)
    for _ in 0..100 {
        match AppState::new(config()) {
            Err(e) if e.to_string().contains("another panda serves") => {
                std::thread::sleep(Duration::from_millis(50));
            }
            state => return state.unwrap(),
        }
    }
    AppState::new(config()).unwrap()
}

fn trusted(state: &AppState) -> bool {
    state.docs.shared().trust_now().0.trusted
}

/// A library with a note and a settings file of its own (its identifier).
fn make_library(dir: &Path) {
    std::fs::create_dir_all(dir.join(".panda")).unwrap();
    std::fs::write(dir.join(".panda/library.toml"), "id = \"5eed0123abcd\"\n").unwrap();
    std::fs::write(dir.join("n.md"), "# A note\n").unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_library_is_restricted_and_trusted_it_stays_so_across_a_restart() {
    let top = tempfile::tempdir().unwrap();
    let (library, data) = (top.path().join("lib"), top.path().join("data"));
    make_library(&library);
    let port = free_port();
    {
        let (_server, addr) = spawn_server(&library, &data, port);
        let mut c = Client::connect_to(addr).await;
        let hello = c
            .request(json!({"t": "hello", "protocol": 0, "client": "t"}))
            .await;
        assert_eq!(hello["trust"], json!({"trusted": false}), "{hello}");
        let a = c.request(json!({"t": "trust", "trusted": true})).await;
        assert_eq!(a["t"], "ok", "{a}");
        let e = c.event("trust").await;
        assert_eq!(e["trusted"], true, "{e}");
    }
    // nothing in the library says so: its files are what they were
    let mut files = files_under(&library);
    files.retain(|f| !f.starts_with(".panda/trash"));
    assert_eq!(
        files,
        vec![
            Path::new(".panda/library.toml").to_path_buf(),
            Path::new("n.md").to_path_buf()
        ]
    );
    assert!(data.join("trusted.json").is_file());
    // started again: trusted
    let (_server, addr) = spawn_server(&library, &data, port);
    let mut c = Client::connect_to(addr).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "t"}))
        .await;
    assert_eq!(hello["trust"], json!({"trusted": true}), "{hello}");
    // restricted again, and so after another start
    let a = c.request(json!({"t": "trust", "trusted": false})).await;
    assert_eq!(a["t"], "ok", "{a}");
    drop(_server);
    let (_server, addr) = spawn_server(&library, &data, port);
    let mut c = Client::connect_to(addr).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "t"}))
        .await;
    assert_eq!(hello["trust"], json!({"trusted": false}), "{hello}");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_library_itself_is_trusted() {
    let top = tempfile::tempdir().unwrap();
    let data = top.path().join("data");
    let lib = top.path().join("lib");
    make_library(&lib);
    let state = library(&lib, &data);
    assert!(!trusted(&state));
    state.docs.shared().set_trust(true).unwrap();
    assert!(trusted(&state));
    drop(state);

    // a copy, with the same identifier in its settings file (the history
    // takes it for a copy; trust is nothing to it)
    let copy = top.path().join("copy");
    make_library(&copy);
    let state = library(&copy, &data);
    assert!(!trusted(&state), "a copy");
    drop(state);

    // a link to the library is the library
    {
        let link = top.path().join("link");
        test_system::symlink(&lib, &link);
        let state = library(&link, &data);
        assert!(trusted(&state), "a link to it");
        drop(state);
    }

    // moved: restricted where it is now
    let moved = top.path().join("moved");
    std::fs::rename(&lib, &moved).unwrap();
    let state = library(&moved, &data);
    assert!(!trusted(&state), "moved");
    drop(state);

    // a folder put at its old path, with its identifier: restricted
    make_library(&lib);
    let state = library(&lib, &data);
    assert!(!trusted(&state), "a folder in its place");
    drop(state);

    // and the library moved back: itself again
    std::fs::remove_dir_all(&lib).unwrap();
    std::fs::rename(&moved, &lib).unwrap();
    let state = library(&lib, &data);
    assert!(trusted(&state), "moved back");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_swapped_in_while_the_server_runs_is_restricted_at_once() {
    let top = tempfile::tempdir().unwrap();
    let data = top.path().join("data");
    let lib = top.path().join("lib");
    make_library(&lib);
    let state = library(&lib, &data);
    state.docs.shared().set_trust(true).unwrap();
    assert!(trusted(&state));
    // the library's path made a link to another folder under the running
    // server: what is there now is not trusted
    let other = top.path().join("other");
    make_library(&other);
    std::fs::rename(&lib, top.path().join("away")).unwrap();
    test_system::symlink(&other, &lib);
    assert!(state.docs.shared().check_trust().is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_or_missing_list_trusts_nothing_and_says_so() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "trust", "trusted": true})).await;
    assert_eq!(a["t"], "ok", "{a}");
    c.event("trust").await;
    let list = s.data.path().join("trusted.json");
    let good = std::fs::read(&list).unwrap();
    assert!(s.state.docs.shared().check_trust().is_ok());
    let mut second = Client::connect(&s).await;

    // damaged: restricted, the pages told why, and every hello says it
    std::fs::write(&list, &good[..good.len() / 2]).unwrap();
    let (code, why) = s.state.docs.shared().check_trust().unwrap_err();
    assert_eq!(code, panda_core::ErrorCode::Restricted);
    assert!(why.contains("is not used"), "{why}");
    let e = second.event("trust").await;
    assert_eq!(e["trusted"], false);
    assert!(
        e["message"].as_str().unwrap().contains("trusted.json"),
        "{e}"
    );
    let hello = second
        .request(json!({"t": "hello", "protocol": 0, "client": "t"}))
        .await;
    assert_eq!(hello["trust"]["trusted"], false);
    assert!(
        hello["notes"].as_array().unwrap().iter().any(|n| n
            .as_str()
            .unwrap()
            .contains("restricted until it is trusted again")),
        "{hello}"
    );
    // garbage of other kinds: never trusted
    for bad in [
        &b""[..],
        b"null",
        b"{\"libraries\": [{\"path\": 1}]}",
        b"{\"libraries\": \"all\"}",
    ] {
        std::fs::write(&list, bad).unwrap();
        assert!(s.state.docs.shared().check_trust().is_err());
    }
    // missing: restricted, and nothing to say
    std::fs::remove_file(&list).unwrap();
    let (trust, note) = s.state.docs.shared().trust_now();
    assert!(!trust.trusted);
    assert_eq!(note, None);
    // trusting again writes a good list
    let a = c.request(json!({"t": "trust", "trusted": true})).await;
    assert_eq!(a["t"], "ok", "{a}");
    assert!(s.state.docs.shared().check_trust().is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn every_page_of_the_library_learns_of_a_change() {
    let s = start().await;
    let mut a = Client::connect(&s).await;
    let mut b = Client::connect(&s).await;
    let r = a.request(json!({"t": "trust", "trusted": true})).await;
    assert_eq!(r["t"], "ok");
    assert_eq!(a.event("trust").await["trusted"], true);
    assert_eq!(b.event("trust").await["trusted"], true);
    let r = b.request(json!({"t": "trust", "trusted": false})).await;
    assert_eq!(r["t"], "ok");
    // (a page may be told the same twice: by the change, and by what read
    // the list in the same moment)
    for c in [&mut a, &mut b] {
        c.wait(|m| m["t"] == "trust" && m.get("id").is_none() && m["trusted"] == false)
            .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn another_sites_page_cannot_ask_to_trust() {
    let s = start().await;
    for origin in [
        Some("http://evil.example"),
        Some("null"),
        Some(&format!("http://{}.evil.example", s.addr.ip())[..]),
        None,
    ] {
        assert!(
            try_connect(s.addr, origin).await.is_err(),
            "a WebSocket from {origin:?}"
        );
    }
    // (and a page that did not say hello is not heard)
    let ws = try_connect(s.addr, Some(&format!("http://{}", s.addr)))
        .await
        .unwrap();
    let mut c = Client {
        ws,
        next: 1,
        pending: VecDeque::new(),
    };
    let r = c.request(json!({"t": "trust", "trusted": true})).await;
    assert_eq!(r["code"], "protocol", "{r}");
    assert!(!s.data.path().join("trusted.json").exists());
    assert!(!s.state.docs.shared().trust_now().0.trusted);
}

/// A page's client of a server the shell started (under its secret path).
async fn shell_client(base: &str) -> Client {
    let origin = base.trim_end_matches('/').rsplit_once('/').unwrap().0;
    let ws = format!("ws{}ws", base.strip_prefix("http").unwrap());
    let mut req = ws.as_str().into_client_request().unwrap();
    req.headers_mut().insert("Origin", origin.parse().unwrap());
    let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    Client {
        ws,
        next: 1,
        pending: VecDeque::new(),
    }
}

#[test]
fn drafts_are_a_library_as_any_other_and_a_file_alone_is_never_trusted() {
    let top = tempfile::tempdir().unwrap();
    let data = top.path().join("data");
    let drafts = top.path().join("Drafts");
    std::fs::create_dir(&drafts).unwrap();
    let folder = top.path().join("docs");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("note.md"), "# Alone\n").unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    // the application's Drafts, started as any folder is (one
    // library, one decision, restricted until trusted, so
    // that what was pasted from elsewhere runs nothing by itself)
    let running = shell::start(&drafts, data.clone(), "/nonexistent".into(), None, None).unwrap();
    let base = running.base().to_string();
    rt.block_on(async {
        let mut c = shell_client(&base).await;
        let hello = c
            .request(json!({"t": "hello", "protocol": 0, "client": "t"}))
            .await;
        assert_eq!(hello["trust"]["trusted"], false, "{hello}");
        // (the person's to change: nothing fixes it)
        assert_eq!(
            hello["trust"]["fixed"].as_str().unwrap_or(""),
            "",
            "{hello}"
        );
        let r = c.request(json!({"t": "trust", "trusted": true})).await;
        assert_ne!(r["t"], "error", "{r}");
        let hello = c
            .request(json!({"t": "hello", "protocol": 0, "client": "t"}))
            .await;
        assert_eq!(hello["trust"]["trusted"], true, "{hello}");
        // and it can be restricted again, before something is pasted
        let r = c.request(json!({"t": "trust", "trusted": false})).await;
        assert_ne!(r["t"], "error", "{r}");
        let hello = c
            .request(json!({"t": "hello", "protocol": 0, "client": "t"}))
            .await;
        assert_eq!(hello["trust"]["trusted"], false, "{hello}");
    });
    running.stop();
    // (its decision is in the list, as any library's)
    assert!(data.join("trusted.json").exists());
    let list = std::fs::read(data.join("trusted.json")).unwrap();

    let running = shell::start_lone(
        &folder.join("note.md"),
        data.clone(),
        "/nonexistent".into(),
        None,
        Lone {
            temporary: top.path().join("app/tmp"),
            copies: drafts.clone(),
            copies_name: None,
        },
        None,
    )
    .unwrap();
    let base = running.base().to_string();
    rt.block_on(async {
        let mut c = shell_client(&base).await;
        let hello = c
            .request(json!({"t": "hello", "protocol": 0, "client": "t"}))
            .await;
        assert_eq!(hello["trust"]["trusted"], false, "{hello}");
        assert!(
            hello["trust"]["fixed"]
                .as_str()
                .unwrap()
                .contains("open its folder")
        );
        let r = c.request(json!({"t": "trust", "trusted": true})).await;
        assert_eq!(r["code"], "restricted", "{r}");
        let r = c.request(json!({"t": "open", "path": "note.md"})).await;
        assert_eq!(r["t"], "ok");
    });
    running.stop();
    // (the file alone changed nothing in the list)
    assert_eq!(std::fs::read(data.join("trusted.json")).unwrap(), list);
    // the file's folder trusted as a library does not make the file
    // alone trusted
    let state = library(&folder, &data);
    state.docs.shared().set_trust(true).unwrap();
    drop(state);
    let running = shell::start_lone(
        &folder.join("note.md"),
        data.clone(),
        "/nonexistent".into(),
        None,
        Lone {
            temporary: top.path().join("app/tmp"),
            copies: drafts,
            copies_name: None,
        },
        None,
    )
    .unwrap();
    let base = running.base().to_string();
    rt.block_on(async {
        let mut c = shell_client(&base).await;
        let hello = c
            .request(json!({"t": "hello", "protocol": 0, "client": "t"}))
            .await;
        assert_eq!(hello["trust"]["trusted"], false, "{hello}");
    });
    running.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn panda_serve_trusted_is_the_persons_word_for_one_run() {
    let top = tempfile::tempdir().unwrap();
    let (library, data) = (top.path().join("lib"), top.path().join("data"));
    make_library(&library);
    let port = free_port();
    {
        let (_server, addr) = spawn_server_with(&library, &data, port, &["--trusted"]);
        let mut c = Client::connect_to(addr).await;
        let hello = c
            .request(json!({"t": "hello", "protocol": 0, "client": "t"}))
            .await;
        assert_eq!(hello["trust"]["trusted"], true, "{hello}");
    }
    // nothing kept: without it, restricted
    assert!(!data.join("trusted.json").exists());
    let (_server, addr) = spawn_server(&library, &data, port);
    let mut c = Client::connect_to(addr).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "t"}))
        .await;
    assert_eq!(hello["trust"]["trusted"], false, "{hello}");
}
