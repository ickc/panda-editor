//! Integrity rule 3: an edit acknowledged to a client is not lost by a
//! crash. A server (the command, as a child process) under a stream of
//! pushes from several clients is killed (SIGKILL) at varied moments, many
//! times; after each restart every acknowledged update is in the document,
//! the file on disk is one the history recorded (old or new, never a mix),
//! and no temporary file is left. And a restart is, for a client, a
//! dropped connection: its versions still mean the same.

mod common;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use panda_core::{Document, Update};
use serde_json::json;

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// A small deterministic random sequence (no dependency for it).
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

/// One client: pushes a unique token at the start or the end of a.md
/// against the version it knows, catching up when refused, until the
/// connection drops. Every token acknowledged goes into `acked`.
async fn typist(addr: std::net::SocketAddr, me: String, seed: u64, acked: Arc<Mutex<Vec<String>>>) {
    let mut c = Client::connect_to(addr).await;
    let mut rng = Rng(seed);
    let open = c.request(json!({"t": "open", "path": "a.md"})).await;
    let Some(text) = open["text"].as_str() else {
        return;
    };
    let mut doc = Document::at(text.as_bytes(), open["version"].as_u64().unwrap()).unwrap();
    for i in 0.. {
        c.pending.clear();
        let token = format!("[{me}.{i}]");
        let len = utf16_len(&doc.text());
        let at = if rng.below(2) == 0 { 0 } else { len };
        let update = json!({"client": me, "changes": insert(len, at, &token)});
        let version = doc.version();
        let Some(a) = try_request(
            &mut c,
            json!({"t": "push", "path": "a.md",
            "version": version, "updates": [update.clone()]}),
        )
        .await
        else {
            return;
        };
        if a["accepted"] == true {
            acked.lock().unwrap().push(token);
            let u: Update = serde_json::from_value(update).unwrap();
            doc.push(version, vec![u]).unwrap();
        } else {
            let Some(p) = try_request(
                &mut c,
                json!({"t": "pull", "path": "a.md", "version": version}),
            )
            .await
            else {
                return;
            };
            let ups: Vec<Update> = serde_json::from_value(p["updates"].clone()).unwrap();
            doc.push(version, ups).unwrap();
        }
        // mostly quick, sometimes a pause long enough for a save
        let pause = if rng.below(12) == 0 {
            350
        } else {
            rng.below(15)
        };
        tokio::time::sleep(Duration::from_millis(pause)).await;
    }
}

/// A request, or `None` when the connection is gone.
async fn try_request(c: &mut Client, mut r: serde_json::Value) -> Option<serde_json::Value> {
    use futures_util::{SinkExt, StreamExt};
    let id = c.next;
    c.next += 1;
    r["id"] = json!(id);
    c.ws.send(tokio_tungstenite::tungstenite::Message::Text(
        r.to_string().into(),
    ))
    .await
    .ok()?;
    loop {
        let m = tokio::time::timeout(Duration::from_secs(10), c.ws.next())
            .await
            .ok()??
            .ok()?;
        if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
            let v: serde_json::Value = serde_json::from_str(t.as_str()).ok()?;
            if v["id"] == json!(id) {
                return Some(v);
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn kills_lose_nothing_acknowledged() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("a.md"), "start\n").unwrap();
    let port = free_port();
    let acked = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut rng = Rng(7);
    let rounds = 40;
    let mut on_disk_after_kill = Vec::new();
    // (more rounds where a machine is too slow for the updates asked for
    // below)
    for round in 0..rounds * 3 {
        if round >= rounds && acked.lock().unwrap().len() > rounds as usize * 10 {
            break;
        }
        let (mut child, addr) = spawn_server(library.path(), data.path(), port);
        let mut check = Client::connect_to(addr).await;
        // what the previous round left
        let open = check.request(json!({"t": "open", "path": "a.md"})).await;
        let text = open["text"].as_str().unwrap().to_string();
        for t in acked.lock().unwrap().iter() {
            assert!(
                text.contains(t.as_str()),
                "round {round}: {t} was acknowledged and is lost"
            );
        }
        if let Some(bytes) = on_disk_after_kill.last() {
            // the file the kill left is one the history recorded: whole
            let v = check
                .request(json!({"t": "versions", "path": "a.md"}))
                .await;
            // (a file the server did not write would have been recorded
            // as a change from outside)
            assert!(
                !v.to_string().contains("\"disk\""),
                "round {round}: the file changed under the server: {v}"
            );
            let mut kept = HashSet::new();
            for info in v["versions"].as_array().unwrap() {
                let f = check
                    .request(json!({"t": "fetch", "path": "a.md", "n": info["n"]}))
                    .await;
                kept.insert(f["text"].as_str().unwrap().as_bytes().to_vec());
            }
            assert!(
                kept.contains(bytes),
                "round {round}: the file is no recorded version"
            );
        }
        // the restart removed what the kill left of a save
        let left: Vec<_> = files_under(library.path())
            .into_iter()
            .filter(|f| f.to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(left.is_empty(), "round {round}: {left:?}");
        drop(check);
        // three clients type; the server is killed at a varied moment
        let typists: Vec<_> = (0..3)
            .map(|k| {
                tokio::spawn(typist(
                    addr,
                    format!("c{k}r{round}"),
                    round * 10 + k,
                    acked.clone(),
                ))
            })
            .collect();
        tokio::time::sleep(Duration::from_millis(30 + rng.below(400))).await;
        child.kill();
        for t in typists {
            let _ = t.await;
        }
        let bytes = std::fs::read(library.path().join("a.md")).unwrap();
        assert!(
            std::str::from_utf8(&bytes).is_ok(),
            "round {round}: not whole"
        );
        on_disk_after_kill.push(bytes);
    }
    let total = acked.lock().unwrap().len();
    assert!(
        total > rounds as usize * 10,
        "only {total} updates acknowledged"
    );
    // the last round's, checked once more, and the database's size
    let (mut child, addr) = spawn_server(library.path(), data.path(), port);
    let mut c = Client::connect_to(addr).await;
    let open = c.request(json!({"t": "open", "path": "a.md"})).await;
    let text = open["text"].as_str().unwrap();
    for t in acked.lock().unwrap().iter() {
        assert!(
            text.contains(t.as_str()),
            "{t} was acknowledged and is lost"
        );
    }
    let v = c.request(json!({"t": "versions", "path": "a.md"})).await;
    let sizes: Vec<String> = files_under(data.path())
        .iter()
        .map(|f| {
            let size = std::fs::metadata(data.path().join(f)).map_or(0, |m| m.len());
            format!("{} {size}", f.display())
        })
        .collect();
    println!(
        "{total} updates acknowledged over {rounds} kills; {} versions kept; the document is {} \
         bytes; the data folder: {sizes:?}",
        v["versions"].as_array().unwrap().len(),
        text.len()
    );
    child.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_is_a_dropped_connection() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("a.md"), "ab\n").unwrap();
    let (mut child, addr) = spawn_server(library.path(), data.path(), 0);
    let mut a = Client::connect_to(addr).await;
    let hello = a
        .request(json!({"t": "hello", "protocol": 0, "client": "a"}))
        .await;
    a.request(json!({"t": "open", "path": "a.md"})).await;
    for v in 0..3u64 {
        let r = a
            .request(json!({"t": "push", "path": "a.md", "version": v,
                "updates": [{"client": "a", "changes": insert(3 + v as usize, 0, "x")}]}))
            .await;
        assert_eq!(r["accepted"], true);
    }
    // killed before the save (300 ms after the last edit)
    child.kill();
    assert_eq!(
        std::fs::read_to_string(library.path().join("a.md")).unwrap(),
        "ab\n"
    );
    let (mut child, addr) = spawn_server(library.path(), data.path(), 0);
    let mut b = Client::connect_to(addr).await;
    let again = b
        .request(json!({"t": "hello", "protocol": 0, "client": "b"}))
        .await;
    assert_eq!(again["instance"], hello["instance"]);
    assert_eq!(again["library-id"], hello["library-id"]);
    let open = b.request(json!({"t": "open", "path": "a.md"})).await;
    assert_eq!(open["version"], 3);
    assert_eq!(open["text"], "xxxab\n");
    // a page at version 1 pulls what it missed, and pushes against it
    let pull = b
        .request(json!({"t": "pull", "path": "a.md", "version": 1}))
        .await;
    assert_eq!(pull["updates"].as_array().unwrap().len(), 2);
    let r = b
        .request(json!({"t": "push", "path": "a.md", "version": 3,
            "updates": [{"client": "b", "changes": insert(6, 6, "y")}]}))
        .await;
    assert_eq!(r["accepted"], true);
    // the journal's updates reach the file without any edit
    b.wait(|m| m["t"] == "saved" && m["version"] == 4).await;
    assert_eq!(
        std::fs::read_to_string(library.path().join("a.md")).unwrap(),
        "xxxab\ny"
    );
    child.kill();
}
