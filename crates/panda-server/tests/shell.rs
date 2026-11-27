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
    let vault = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(vault.path().join("a.md"), "one\n").unwrap();
    let running = shell::start(
        vault.path(),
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
        std::fs::read_to_string(vault.path().join("a.md")).unwrap(),
        "one two\n"
    );
}
