//! The server over a real socket: every message of protocol 0, two clients
//! converging, a stale push refused and recovered by `pull`, saves, bad
//! input, and the security rules (`Origin`, `Host`, `--allow-login`).

mod common;

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use panda_core::{ChangeSet, Document, Update};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite;

#[tokio::test(flavor = "multi_thread")]
async fn each_message_of_protocol_0() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    // hello (again, to see the answer)
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "c1"}))
        .await;
    assert_eq!(hello["protocol"], 0);
    assert_eq!(
        hello["library"],
        s.library.path().file_name().unwrap().to_str().unwrap()
    );
    assert!(hello["instance"].as_str().is_some_and(|i| !i.is_empty()));
    // (the library's own, from its settings file: a page knows by it that
    // its address serves another folder)
    assert!(hello["library-id"].as_str().is_some_and(|i| !i.is_empty()));
    // list
    let list = c.request(json!({"t": "list"})).await;
    let paths: Vec<&str> = list["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["a.md", "crlf.md", "latin1.md", "sub/b.md"]);
    assert_eq!(list["files"][0]["size"], 20);
    assert!(list["files"][0]["modified"].as_u64().unwrap() > 1_600_000_000);
    // open, then its preview
    let open = c.request(json!({"t": "open", "path": "a.md"})).await;
    assert_eq!(open["version"], 0);
    assert_eq!(open["text"], "# Title\n\nSome text.\n");
    let r = c.event("rendered").await;
    assert_eq!(r["version"], 0);
    assert!(
        r["html"]
            .as_str()
            .unwrap()
            .contains(r#"<h1 id="title">Title</h1>"#)
    );
    // push: answered, sent back as an event, rendered, saved
    let changes = insert(20, 9, "More. ");
    let push = c
        .request(json!({"t": "push", "path": "a.md", "version": 0,
            "updates": [{"client": "c1", "changes": changes}]}))
        .await;
    assert_eq!(push["accepted"], true);
    let u = c.event("updates").await;
    assert_eq!(u["path"], "a.md");
    assert_eq!(u["version"], 0);
    assert_eq!(u["updates"][0]["client"], "c1");
    assert_eq!(u["updates"][0]["changes"], changes);
    let r = c.wait(|m| m["t"] == "rendered" && m["version"] == 1).await;
    assert!(r["html"].as_str().unwrap().contains("More. Some text."));
    let saved = c.saved_after(0).await;
    assert_eq!(saved["version"], 1);
    assert!(saved.get("endings").is_none());
    assert_eq!(
        std::fs::read_to_string(s.file("a.md")).unwrap(),
        "# Title\n\nMore. Some text.\n"
    );
    // pull
    let pull = c
        .request(json!({"t": "pull", "path": "a.md", "version": 0}))
        .await;
    assert_eq!(pull["version"], 0);
    assert_eq!(pull["updates"].as_array().unwrap().len(), 1);
    let pull = c
        .request(json!({"t": "pull", "path": "a.md", "version": 1}))
        .await;
    assert_eq!(pull["updates"], json!([]));
    // a stale push
    let push = c
        .request(json!({"t": "push", "path": "a.md", "version": 0,
            "updates": [{"client": "c1", "changes": [26]}]}))
        .await;
    assert_eq!(push["accepted"], false);
    // close
    let close = c.request(json!({"t": "close", "path": "a.md"})).await;
    assert_eq!(close, json!({"t": "ok", "id": close["id"]}));
    let pull = c
        .request(json!({"t": "pull", "path": "a.md", "version": 1}))
        .await;
    assert_eq!(pull["code"], "not-open");
}

#[tokio::test(flavor = "multi_thread")]
async fn crlf_file_keeps_its_endings_on_disk() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let open = c.request(json!({"t": "open", "path": "crlf.md"})).await;
    assert_eq!(open["text"], "one\ntwo\n");
    // the preview's blocks are in the text's lines (the editor's), not
    // the file's bytes
    let r = c.event("rendered").await;
    assert_eq!(r["blocks"], json!([14, 1, 1, 1, 0, 0]));
    c.request(json!({"t": "push", "path": "crlf.md", "version": 0,
        "updates": [{"client": "c", "changes": [8, [0, "thrée 😀", ""]]}]}))
        .await;
    let r = c.wait(|m| m["t"] == "rendered" && m["version"] == 1).await;
    let blocks: Vec<u64> = serde_json::from_value(r["blocks"].clone()).unwrap();
    assert_eq!(blocks[1..3], [1, 2]);
    // the lengths are UTF-16 code units: the emoji is two
    let units = r["html"].as_str().unwrap().encode_utf16().count() as u64;
    assert_eq!(blocks.iter().step_by(3).sum::<u64>(), units);
    c.saved_after(0).await;
    assert_eq!(
        std::fs::read(s.file("crlf.md")).unwrap(),
        "one\r\ntwo\r\nthrée 😀\r\n".as_bytes()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_push_refused_then_pull_recovers() {
    let s = start().await;
    let mut a = Client::connect(&s).await;
    let mut b = Client::connect(&s).await;
    a.request(json!({"t": "open", "path": "sub/b.md"})).await;
    b.request(json!({"t": "open", "path": "sub/b.md"})).await;
    // both edit version 0 of "b\n"; a is first
    let pa = a
        .request(json!({"t": "push", "path": "sub/b.md", "version": 0,
            "updates": [{"client": "a", "changes": insert(2, 0, "A")}]}))
        .await;
    assert_eq!(pa["accepted"], true);
    let pb = b
        .request(json!({"t": "push", "path": "sub/b.md", "version": 0,
            "updates": [{"client": "b", "changes": insert(2, 2, "B")}]}))
        .await;
    assert_eq!(pb["accepted"], false);
    // b catches up, then pushes its change rebased on a's
    let pull = b
        .request(json!({"t": "pull", "path": "sub/b.md", "version": 0}))
        .await;
    assert_eq!(pull["updates"][0]["client"], "a");
    let pb = b
        .request(json!({"t": "push", "path": "sub/b.md", "version": 1,
            "updates": [{"client": "b", "changes": insert(3, 3, "B")}]}))
        .await;
    assert_eq!(pb["accepted"], true);
    // both see both updates, in the same order
    for c in [&mut a, &mut b] {
        let u = c.wait(|m| m["t"] == "updates" && m["version"] == 1).await;
        assert_eq!(u["updates"][0]["client"], "b");
    }
    a.wait(|m| m["t"] == "saved" && m["version"] == 2).await;
    assert_eq!(
        std::fs::read_to_string(s.file("sub/b.md")).unwrap(),
        "Ab\nB"
    );
}

/// A client's copy of a document, kept by the `updates` events.
struct Copy {
    doc: Document,
    /// The server's version when this copy was at its version 0.
    base: u64,
}

impl Copy {
    fn version(&self) -> u64 {
        self.base + self.doc.version()
    }

    fn apply(&mut self, event: &Value) {
        let from = event["version"].as_u64().unwrap();
        let updates: Vec<Update> = serde_json::from_value(event["updates"].clone()).unwrap();
        // events come in order and without gaps
        assert_eq!(from, self.version());
        let v = self.doc.version();
        assert_eq!(self.doc.push(v, updates), Ok(true));
    }
}

/// One client: `n` insertions, each pushed against the version it knows;
/// when refused, it waits for the events that bring it up to date, and
/// tries again there.
async fn typist(c: &mut Client, me: &str, n: usize) -> Copy {
    let open = c.request(json!({"t": "open", "path": "a.md"})).await;
    let mut copy = Copy {
        doc: Document::load(open["text"].as_str().unwrap().as_bytes()).unwrap(),
        base: open["version"].as_u64().unwrap(),
    };
    let mut seed = me.len() as u64 * 7919;
    for i in 0..n {
        loop {
            // events that came meanwhile
            while let Some(i) = c.pending.iter().position(|m| m["t"] == "updates") {
                let e = c.pending.remove(i).unwrap();
                copy.apply(&e);
            }
            let text = copy.doc.text();
            let len = text.encode_utf16().count();
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            // a position at a character boundary
            let chars: Vec<usize> = std::iter::once(0)
                .chain(text.chars().scan(0, |at, ch| {
                    *at += ch.len_utf16();
                    Some(*at)
                }))
                .collect();
            let at = chars[(seed >> 33) as usize % chars.len()];
            let word = format!("{me}{i}é😀");
            let answer = c
                .request(
                    json!({"t": "push", "path": "a.md", "version": copy.version(),
                    "updates": [{"client": me, "changes": insert(len, at, &word)}]}),
                )
                .await;
            if answer["accepted"] == true {
                // our own update comes back as an event; take it like any
                let v = copy.version();
                let e = c.wait(|m| m["t"] == "updates" && m["version"] == v).await;
                copy.apply(&e);
                break;
            }
            // refused: someone was first; their events are on the way
            let v = copy.version();
            let e = c.wait(|m| m["t"] == "updates" && m["version"] == v).await;
            copy.apply(&e);
        }
    }
    copy
}

#[tokio::test(flavor = "multi_thread")]
async fn two_clients_pushing_at_once_converge() {
    let s = start().await;
    let mut a = Client::connect(&s).await;
    let mut b = Client::connect(&s).await;
    let n = 40;
    let (mut ca, mut cb) = tokio::join!(typist(&mut a, "a", n), typist(&mut b, "b", n));
    // each catches up with the other's last updates
    let total = 2 * n as u64;
    for (c, copy) in [(&mut a, &mut ca), (&mut b, &mut cb)] {
        while copy.version() < total {
            let v = copy.version();
            let e = c.wait(|m| m["t"] == "updates" && m["version"] == v).await;
            copy.apply(&e);
        }
    }
    assert_eq!(ca.doc.text(), cb.doc.text());
    let saved = a.wait(|m| m["t"] == "saved" && m["version"] == total).await;
    assert_eq!(saved["path"], "a.md");
    assert_eq!(
        std::fs::read_to_string(s.file("a.md")).unwrap(),
        ca.doc.text()
    );
    // every insertion is in (later ones may land inside earlier ones, so
    // count what they are made of)
    assert_eq!(ca.doc.text().matches('😀').count(), 2 * n);
    assert_eq!(ca.doc.text().matches('é').count(), 2 * n);
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_when_the_last_follower_leaves() {
    // a pause of a minute: only leaving can save in time
    let s = start_with(Duration::from_secs(60), None).await;
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "sub/b.md"})).await;
    c.request(json!({"t": "push", "path": "sub/b.md", "version": 0,
        "updates": [{"client": "c", "changes": insert(2, 0, "x")}]}))
        .await;
    // the connection drops without a word
    drop(c);
    for _ in 0..100 {
        if std::fs::read_to_string(s.file("sub/b.md")).unwrap() == "xb\n" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("not saved after the connection dropped");
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_requests_are_answered_and_the_connection_lives() {
    let s = start().await;
    let ws = try_connect(s.addr, Some(&format!("http://{}", s.addr)))
        .await
        .unwrap();
    let mut c = Client {
        ws,
        next: 100,
        pending: VecDeque::new(),
    };
    // nothing before hello
    let e = c.request(json!({"t": "list"})).await;
    assert_eq!(e["code"], "protocol");
    let e = c
        .request(json!({"t": "hello", "protocol": 1, "client": "x"}))
        .await;
    assert_eq!(e["code"], "protocol");
    c.request(json!({"t": "hello", "protocol": 0, "client": "x"}))
        .await;
    for bad in [
        "",
        "not json",
        "[]",
        "null",
        "{}",
        r#"{"t":"nope","id":1}"#,
        r#"{"t":"open"}"#,
        r#"{"t":"open","id":-1,"path":"a.md"}"#,
        r#"{"t":"open","id":1.5,"path":"a.md"}"#,
        r#"{"t":"open","id":1,"path":7}"#,
        r#"{"t":"push","id":1,"path":"a.md","version":0,"updates":[{"client":"c","changes":[[0,"\ud800"]]}]}"#,
        r#"{"t":"push","id":1,"path":"a.md","version":0,"updates":[{"client":"c","changes":[-5]}]}"#,
        r#"{"t":"push","id":1,"path":"a.md","version":0,"updates":[{"client":"c","changes":"x"}]}"#,
        r#"{"t":"pull","id":1,"path":"a.md","version":18446744073709551616}"#,
        "{\"t\":\"list\",\"id\":1",
    ] {
        c.send_text(bad).await;
        let m = c.read().await;
        assert_eq!(m["t"], "error", "{bad}");
        assert_eq!(m["code"], "bad-request", "{bad}");
    }
    c.ws.send(tungstenite::Message::Binary(vec![1, 2, 3].into()))
        .await
        .unwrap();
    assert_eq!(c.read().await["code"], "bad-request");
    // paths
    for (path, code) in [
        ("../a.md", "outside-library"),
        ("/etc/passwd", "outside-library"),
        ("sub/../a.md", "outside-library"),
        ("missing.md", "not-found"),
        ("img.svg", "not-markdown"),
        ("latin1.md", "not-utf8"),
        // hidden: what the list hides is not opened either
        (".hidden.md", "outside-library"),
        (".panda/trash/t/a.md", "outside-library"),
    ] {
        let e = c.request(json!({"t": "open", "path": path})).await;
        assert_eq!(e["code"], code, "{path}");
    }
    // requests about a document not opened
    let e = c
        .request(json!({"t": "push", "path": "a.md", "version": 0, "updates": []}))
        .await;
    assert_eq!(e["code"], "not-open");
    // changes that do not fit
    c.request(json!({"t": "open", "path": "a.md"})).await;
    for changes in [json!([5]), json!([500]), json!([1, [0, "x"]])] {
        let e = c
            .request(json!({"t": "push", "path": "a.md", "version": 0,
                "updates": [{"client": "c", "changes": changes}]}))
            .await;
        assert_eq!(e["code"], "bad-changes", "{changes}");
    }
    let e = c
        .request(json!({"t": "pull", "path": "a.md", "version": 9}))
        .await;
    assert_eq!(e["code"], "bad-version");
    // after all that, the document is untouched and the connection works
    let open = c.request(json!({"t": "open", "path": "a.md"})).await;
    assert_eq!(open["version"], 0);
    assert_eq!(open["text"], "# Title\n\nSome text.\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn http_routes_and_headers() {
    let s = start().await;
    let (status, body) = http_get(s.addr, "/healthz", &[]).await;
    assert_eq!(status, 200);
    assert!(body.ends_with("ok\n"));
    let (status, page) = http_get(s.addr, "/", &[]).await;
    assert_eq!(status, 200);
    assert!(page.contains("content-security-policy: default-src 'self'; script-src 'self'"));
    assert!(page.contains("x-content-type-options: nosniff"));
    let (_, preview) = http_get(s.addr, "/preview.html", &[]).await;
    assert!(preview.contains("content-security-policy: default-src 'none'; img-src 'self' blob:"));
    // the sealed frame of plotly figures: scripts with no origin, nothing
    // in or out; another page of the build gets no such policy
    let (status, frame) = http_get(s.addr, "/assets/figure-frame-0123456789ab.html", &[]).await;
    assert_eq!(status, 200);
    assert!(
        frame.contains("content-security-policy: sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline';"),
        "{frame}"
    );
    assert!(frame.contains("img-src data: blob:; base-uri 'none'; form-action 'none'"));
    let (_, other) = http_get(s.addr, "/assets/other-0123456789ab.html", &[]).await;
    assert!(!other.contains("allow-scripts"), "{other}");
    // the filters' frame: WebAssembly and its own Worker, nothing else
    let (status, runner) = http_get(s.addr, "/assets/runner-frame-0123456789ab.html", &[]).await;
    assert_eq!(status, 200);
    assert!(
        runner.contains(
            "content-security-policy: sandbox allow-scripts; default-src 'none'; \
             script-src 'unsafe-inline' 'wasm-unsafe-eval'; worker-src blob:; base-uri 'none'; \
             form-action 'none'; frame-ancestors 'self'\r\n"
        ),
        "{runner}"
    );
    // the live frame (DESIGN, "Live outputs"): no origin, inline scripts,
    // the library hosts only, nothing of this server, no connection; and
    // no feature of the browser's
    let (status, live) = http_get(s.addr, "/assets/live-frame-0123456789ab.html", &[]).await;
    assert_eq!(status, 200);
    let policy = live
        .lines()
        .find_map(|l| l.strip_prefix("content-security-policy: "))
        .unwrap();
    assert!(
        policy.starts_with("sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' https://cdn.plot.ly "),
        "{policy}"
    );
    let fetching = policy.split("; frame-ancestors").next().unwrap();
    assert!(!fetching.contains("'self'"), "{policy}");
    for absent in [
        "connect-src",
        "allow-same-origin",
        "allow-popups",
        "allow-forms",
        "allow-top-navigation",
        "allow-downloads",
        "allow-modals",
        "http:",
        "*;",
        " * ",
    ] {
        assert!(!policy.contains(absent), "{absent} in {policy}");
    }
    assert!(
        policy.contains("img-src data: blob: https://cdn.plot.ly"),
        "{policy}"
    );
    assert!(
        policy.contains("https://tile.openstreetmap.org"),
        "{policy}"
    );
    assert!(
        policy.ends_with("base-uri 'none'; form-action 'none'; frame-ancestors 'self'"),
        "{policy}"
    );
    assert!(
        live.contains("permissions-policy: camera=(), microphone=()"),
        "{live}"
    );
    assert!(
        live.contains("referrer-policy: strict-origin\r\n"),
        "{live}"
    );
    assert!(
        frame.contains("referrer-policy: no-referrer\r\n"),
        "{frame}"
    );
    // a frame of no origin (a live output's) sending itself to a page of
    // this server: refused, whatever the route; the page's own frames, a
    // top-level page from another site's link, a browser that says
    // nothing: answered
    for (headers, status) in [
        (
            vec![
                ("Sec-Fetch-Dest", "iframe"),
                ("Sec-Fetch-Site", "cross-site"),
                ("Sec-Fetch-Mode", "navigate"),
            ],
            403,
        ),
        (
            vec![
                ("Sec-Fetch-Dest", "iframe"),
                ("Sec-Fetch-Site", "same-site"),
            ],
            403,
        ),
        (
            vec![
                ("Sec-Fetch-Dest", "object"),
                ("Sec-Fetch-Site", "cross-site"),
            ],
            403,
        ),
        (
            vec![
                ("Sec-Fetch-Dest", "iframe"),
                ("Sec-Fetch-Site", "same-origin"),
            ],
            200,
        ),
        (
            vec![
                ("Sec-Fetch-Dest", "document"),
                ("Sec-Fetch-Site", "cross-site"),
            ],
            200,
        ),
        (vec![], 200),
    ] {
        for path in ["/healthz", "/library/a.md", "/preview.html"] {
            let (got, _) = http_get(s.addr, path, &headers).await;
            if status == 403 || path == "/healthz" {
                assert_eq!(got, status, "{path} {headers:?}");
            } else {
                assert_ne!(got, 403, "{path} {headers:?}");
            }
        }
    }
    // the page is checked each time, cheaply; the built files are kept
    assert!(page.contains("cache-control: no-cache"));
    let etag = page
        .lines()
        .find_map(|l| l.strip_prefix("etag: "))
        .unwrap()
        .to_string();
    let (status, again) = http_get(s.addr, "/", &[("If-None-Match", &etag)]).await;
    assert_eq!(status, 304);
    assert!(again.contains("content-security-policy: default-src 'self'"));
    let (status, js) = http_get(
        s.addr,
        "/assets/app-0123abcd.js",
        &[("Accept-Encoding", "gzip, br")],
    )
    .await;
    assert_eq!(status, 200);
    assert!(js.contains("cache-control: public, max-age=31536000, immutable"));
    assert!(js.contains("content-encoding: gzip"));
    assert!(js.contains("vary: Accept-Encoding") || js.contains("vary: accept-encoding"));
    let length: usize = js
        .lines()
        .find_map(|l| l.strip_prefix("content-length: "))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(length < 400, "{length} bytes compressed");
    let (_, plain) = http_get(s.addr, "/assets/app-0123abcd.js", &[]).await;
    assert!(!plain.contains("content-encoding"));
    assert!(plain.ends_with("console.log('a line of the page');\n"));
    let (status, file) = http_get(s.addr, "/library/sub/b.md", &[]).await;
    assert_eq!(status, 200);
    assert!(file.contains("content-security-policy: sandbox"));
    assert!(file.contains("content-type: text/plain"));
    // no other site may embed any answer
    for answer in [&page, &js, &file] {
        assert!(answer.contains("cross-origin-resource-policy: same-origin"));
    }
    assert!(file.ends_with("\r\n\r\nb\n"));
    let (status, _) = http_get(s.addr, "/library/img.svg", &[]).await;
    assert_eq!(status, 200);
    for outside in [
        "/library/../a.md",
        "/library/%2e%2e/a.md",
        "/library/sub%2f..%2fa.md",
        "/library/%2fetc%2fpasswd",
    ] {
        let (status, _) = http_get(s.addr, outside, &[]).await;
        assert!(status == 403 || status == 404, "{outside}: {status}");
    }
    let (status, _) = http_get(s.addr, "/library/missing.md", &[]).await;
    assert_eq!(status, 404);
    // hidden files are not served: the settings, the trash, `.git`
    std::fs::create_dir_all(s.file(".panda/trash/t")).unwrap();
    std::fs::write(s.file(".panda/trash/t/x.md"), "x").unwrap();
    std::fs::write(s.file(".panda/library.toml"), "id = \"x\"").unwrap();
    for hidden in [
        "/library/.panda/library.toml",
        "/library/.panda/trash/t/x.md",
        "/library/sub/.b.md",
    ] {
        let (status, _) = http_get(s.addr, hidden, &[]).await;
        assert_eq!(status, 404, "{hidden}");
    }
    let (status, _) = http_get(s.addr, "/../Cargo.toml", &[]).await;
    assert!(status == 403 || status == 404);
}

/// What only Windows makes of a request's path: a stream, a device, a
/// drive, `\\` as a separator, a second spelling of a name. The library's
/// files and the page's are served by their own names alone.
#[cfg(windows)]
#[tokio::test]
async fn a_windows_path_serves_nothing_else() {
    let s = start().await;
    std::fs::write(s.file("a.md"), "a").unwrap();
    std::fs::create_dir_all(s.file("sub")).unwrap();
    std::fs::write(s.file("sub/b.md"), "b").unwrap();
    assert_eq!(http_get(s.addr, "/library/sub/b.md", &[]).await.0, 200);
    for name in [
        "A.md",
        "a.md.",
        "a.md%20",
        "a.md::$DATA",
        "a.md%3A%3A%24DATA",
        "sub%5Cb.md",
        "sub%2Fb.md%5C..%5C..%5Ca.md",
        "..%5Ca.md",
        "nul",
        "con.md",
        "C%3A%5CWindows%5Cwin.ini",
        "C:/Windows/win.ini",
        "%5C%5Clocalhost%5CC$%5CWindows%5Cwin.ini",
        "%5C%5C%3F%5CC%3A%5CWindows%5Cwin.ini",
    ] {
        let (status, _) = http_get(s.addr, &format!("/library/{name}"), &[]).await;
        assert!((400..500).contains(&status), "/library/{name}: {status}");
        let (status, body) = http_get(s.addr, &format!("/{name}"), &[]).await;
        assert!((400..500).contains(&status), "/{name}: {status} {body}");
        let (status, _) = http_get(s.addr, &format!("/assets/{name}"), &[]).await;
        assert!((400..500).contains(&status), "/assets/{name}: {status}");
    }
    for name in [
        "index.html::$DATA",
        "index.html.",
        "assets%5C..%5Cindex.html",
    ] {
        let (status, _) = http_get(s.addr, &format!("/{name}"), &[]).await;
        assert!((400..500).contains(&status), "/{name}: {status}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn websocket_only_from_this_servers_page() {
    let s = start().await;
    assert!(try_connect(s.addr, None).await.is_err());
    assert!(
        try_connect(s.addr, Some("http://evil.example"))
            .await
            .is_err()
    );
    assert!(
        try_connect(s.addr, Some("http://127.0.0.1:1"))
            .await
            .is_err()
    );
    assert!(
        try_connect(s.addr, Some(&format!("http://{}", s.addr)))
            .await
            .is_ok()
    );
    // another name for 127.0.0.1 (DNS rebinding): refused, page and socket
    let host = format!("evil.example:{}", s.addr.port());
    let (status, _) = http_get(s.addr, "/", &[("Host", &host)]).await;
    assert_eq!(status, 403);
    let (status, _) = http_get(
        s.addr,
        "/",
        &[("Host", &format!("localhost:{}", s.addr.port()))],
    )
    .await;
    assert_eq!(status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn allow_login_requires_tailscales_header() {
    let s = start_with(Duration::from_millis(50), Some("someone@example.com")).await;
    let (status, _) = http_get(s.addr, "/healthz", &[]).await;
    assert_eq!(status, 403);
    let (status, _) = http_get(
        s.addr,
        "/healthz",
        &[("Tailscale-User-Login", "other@example.com")],
    )
    .await;
    assert_eq!(status, 403);
    // with the header, the host is Tailscale's name
    let (status, _) = http_get(
        s.addr,
        "/healthz",
        &[
            ("Tailscale-User-Login", "someone@example.com"),
            ("Host", "box.tailnet.ts.net"),
        ],
    )
    .await;
    assert_eq!(status, 200);
    // and only it, with any port, or a loopback name
    // (another site's name pointed at 127.0.0.1, whose page
    // sends the header, is refused)
    for (host, want) in [
        ("BOX.tailnet.ts.net:8443", 200),
        ("127.0.0.1:7263", 200),
        ("evil.example", 403),
        ("box.tailnet.ts.net.evil.example", 403),
    ] {
        let (status, _) = http_get(
            s.addr,
            "/healthz",
            &[
                ("Tailscale-User-Login", "someone@example.com"),
                ("Host", host),
            ],
        )
        .await;
        assert_eq!(status, want, "{host}");
    }
    // the live frame (DESIGN, "Live outputs"): reached by the tailnet's
    // name, it names nothing to the hosts it asks (that name is private);
    // by a loopback name, its origin only
    for (host, policy) in [
        ("box.tailnet.ts.net:8443", "no-referrer"),
        ("127.0.0.1:7263", "strict-origin"),
        ("localhost:7263", "strict-origin"),
    ] {
        let (status, live) = http_get(
            s.addr,
            "/assets/live-frame-0123456789ab.html",
            &[
                ("Tailscale-User-Login", "someone@example.com"),
                ("Host", host),
            ],
        )
        .await;
        assert_eq!(status, 200, "{host}");
        assert!(
            live.contains(&format!("referrer-policy: {policy}\r\n")),
            "{host}: {live}"
        );
    }
}

/// A change set made by `insert` is one panda-core reads.
#[test]
fn insert_is_a_change_set() {
    let set: ChangeSet = serde_json::from_value(insert(3, 1, "x")).unwrap();
    assert_eq!(set.len(), 3);
}

/// The command itself: stopped (SIGTERM, as a service manager stops it;
/// Ctrl-Break on Windows) within the pause before a save, it saves before
/// it ends.
#[tokio::test(flavor = "multi_thread")]
async fn stopped_it_saves_first() {
    use std::io::BufRead;
    use std::process::{Command, Stdio};
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("a.md"), "a\n").unwrap();
    let mut child = stoppable(&mut Command::new(env!("CARGO_BIN_EXE_panda")))
        .args([
            "serve",
            library.path().to_str().unwrap(),
            "--data",
            data.path().to_str().unwrap(),
            "--port",
            "0",
            "--ui",
            "/nonexistent",
            "--settings",
            "/nonexistent/settings.json",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    out.read_line(&mut line).unwrap();
    // (the rest of its output is drained: a closed pipe would make the
    // server's next line fail, and the server stop)
    std::thread::spawn(move || std::io::copy(&mut out, &mut std::io::sink()));
    let addr: SocketAddr = line
        .rsplit("http://")
        .next()
        .unwrap()
        .trim()
        .trim_end_matches('/')
        .parse()
        .unwrap();
    let ws = try_connect(addr, Some(&format!("http://{addr}")))
        .await
        .unwrap();
    let mut c = Client {
        ws,
        next: 1,
        pending: VecDeque::new(),
    };
    c.request(json!({"t": "hello", "protocol": 0, "client": "c"}))
        .await;
    c.request(json!({"t": "open", "path": "a.md"})).await;
    c.request(json!({"t": "push", "path": "a.md", "version": 0,
        "updates": [{"client": "c", "changes": insert(2, 2, "b")}]}))
        .await;
    Running(child).stop();
    assert_eq!(
        std::fs::read_to_string(library.path().join("a.md")).unwrap(),
        "a\nb"
    );
}

/// After a document's first rendering, a change sends the pieces that
/// changed, as a patch of the rendering before; `render` asks for the
/// whole again; a page that opens later gets the whole.
#[tokio::test(flavor = "multi_thread")]
async fn a_rendering_is_patched() {
    let s = start().await;
    let text = "# One\n\nTwo\n\nThree\n\nFour\n";
    std::fs::write(s.file("p.md"), text).unwrap();
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "p.md"})).await;
    let first = c.wait(|m| m["t"] == "rendered").await;
    assert!(first.get("keep").is_none(), "{first}");
    assert!(first["html"].as_str().unwrap().contains("<p>Three</p>"));
    // a word in the third block: one piece between two and two
    let at = text.find("Three").unwrap() + 5;
    c.request(json!({"t": "push", "path": "p.md", "version": 0,
        "updates": [{"client": "c", "changes": insert(text.len(), at, " more")}]}))
        .await;
    let patch = c.wait(|m| m["t"] == "rendered" && m["version"] == 1).await;
    assert_eq!(patch["base"], first["version"], "{patch}");
    assert_eq!(patch["keep"], json!([2, 2]), "{patch}");
    assert_eq!(patch["html"], "\n<p>Three more</p>", "{patch}");
    assert_eq!(patch["blocks"].as_array().unwrap().len(), 3, "{patch}");
    // the whole again, for a page that could not use the patch
    c.request(json!({"t": "render", "path": "p.md"})).await;
    let whole = c
        .wait(|m| m["t"] == "rendered" && m.get("keep").is_none())
        .await;
    assert_eq!(whole["version"], 1);
    assert!(
        whole["html"]
            .as_str()
            .unwrap()
            .contains("<p>Three more</p>")
    );
    // a page that opens now gets the whole, and the next change's patch
    // is of that rendering, for both
    let mut d = Client::connect(&s).await;
    d.request(json!({"t": "open", "path": "p.md"})).await;
    let opened = d.wait(|m| m["t"] == "rendered").await;
    assert!(
        opened.get("keep").is_none() && opened["version"] == 1,
        "{opened}"
    );
    assert_eq!(opened["html"], whole["html"]);
    c.request(json!({"t": "push", "path": "p.md", "version": 1,
        "updates": [{"client": "c", "changes": insert(text.len() + 5, 0, "x")}]}))
        .await;
    for page in [&mut c, &mut d] {
        let next = page
            .wait(|m| m["t"] == "rendered" && m["version"] == 2)
            .await;
        assert_eq!(next["base"], 1, "{next}");
        assert_eq!(next["keep"], json!([0, 4]), "{next}");
    }
}

/// The text's styling: `hello` lists the styles; a document's tokens come
/// when it is opened, a change sends the tokens that changed, as a patch
/// of those before; `style` asks for all of them again; a page that opens
/// later gets all of them.
#[tokio::test(flavor = "multi_thread")]
async fn a_styling_is_patched() {
    let s = start().await;
    let text = "# One\n\n*two* and `three`\n\n> four\n";
    std::fs::write(s.file("p.md"), text).unwrap();
    let mut c = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "c"}))
        .await;
    let styles = hello["styles"].as_array().unwrap();
    assert_eq!(styles[0], json!({"name": "heading-1", "shape": "line"}));
    let number = |name: &str| styles.iter().position(|s| s["name"] == name).unwrap() + 1;
    assert_eq!(styles[number("emphasis-marker") - 1]["shape"], "marker");
    c.request(json!({"t": "open", "path": "p.md"})).await;
    let first = c.wait(|m| m["t"] == "styled").await;
    assert!(
        first.get("keep").is_none() && first["version"] == 0,
        "{first}"
    );
    let tokens = first["tokens"].as_array().unwrap();
    // the heading's line from the start, its marker, the marker's end, the
    // heading's end; then the emphasis, two characters on
    assert_eq!(
        tokens[..10],
        json!([
            0,
            number("heading-1"),
            0,
            number("heading-marker"),
            1,
            0,
            4,
            0,
            2,
            number("emphasis")
        ])
        .as_array()
        .unwrap()[..]
    );
    // a word typed after the emphasis: the code span is further from the
    // token before it, and nothing else changed
    let at = text.find(" and").unwrap();
    c.request(json!({"t": "push", "path": "p.md", "version": 0,
        "updates": [{"client": "c", "changes": insert(text.len(), at, " more")}]}))
        .await;
    let patch = c.wait(|m| m["t"] == "styled" && m["version"] == 1).await;
    assert_eq!(patch["base"], 0, "{patch}");
    assert_eq!(patch["tokens"], json!([10, number("code")]), "{patch}");
    let kept = patch["keep"][0].as_u64().unwrap() + patch["keep"][1].as_u64().unwrap();
    assert_eq!(kept as usize, tokens.len() / 2 - 1, "{patch}");
    // all of them again, for a page that could not use the patch
    c.request(json!({"t": "style", "path": "p.md"})).await;
    let whole = c
        .wait(|m| m["t"] == "styled" && m.get("keep").is_none())
        .await;
    assert_eq!(whole["version"], 1);
    assert_eq!(whole["tokens"].as_array().unwrap().len(), tokens.len());
    // a page that opens now gets all of them, before the preview
    let mut d = Client::connect(&s).await;
    d.request(json!({"t": "open", "path": "p.md"})).await;
    let opened = d.wait(|m| m["t"] == "styled" || m["t"] == "rendered").await;
    assert!(
        opened["t"] == "styled" && opened.get("keep").is_none(),
        "{opened}"
    );
    assert_eq!(opened["tokens"], whole["tokens"]);
    // typing where nothing is styled after it: a patch that keeps every
    // token, so that the page knows its tokens are this version's
    // (a blank line and a paragraph before the last line ending; inserted
    // text is given by its lines)
    let pushed = c
        .request(json!({"t": "push", "path": "p.md", "version": 1,
        "updates": [{"client": "c", "changes": [text.len() + 4, [0, "", "", "end"], 1]}]}))
        .await;
    assert_eq!(pushed["accepted"], true, "{pushed}");
    for page in [&mut c, &mut d] {
        let next = page.wait(|m| m["t"] == "styled" && m["version"] == 2).await;
        assert_eq!(next["base"], 1, "{next}");
        assert_eq!(next["tokens"], json!([]), "{next}");
        assert_eq!(next["keep"], json!([tokens.len() / 2, 0]), "{next}");
    }
}

/// A code block's language comes with the tokens, and in a patch only
/// when it changed (DESIGN, "Code coloured").
#[tokio::test(flavor = "multi_thread")]
async fn a_styling_names_the_code_blocks_languages() {
    let s = start().await;
    let text = "```py\nx = 1\n```\n\n    plain\n\nend\n";
    std::fs::write(s.file("c.md"), text).unwrap();
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "hello", "protocol": 0, "client": "c"}))
        .await;
    c.request(json!({"t": "open", "path": "c.md"})).await;
    let first = c.wait(|m| m["t"] == "styled").await;
    assert_eq!(first["languages"], json!(["py"]), "{first}");
    // typing in the code: the same language, not sent again
    let pushed = c
        .request(json!({"t": "push", "path": "c.md", "version": 0,
        "updates": [{"client": "c", "changes": insert(text.len(), 6, "y")}]}))
        .await;
    assert_eq!(pushed["accepted"], true, "{pushed}");
    let next = c.wait(|m| m["t"] == "styled" && m["version"] == 1).await;
    assert!(
        next.get("keep").is_some() && next.get("languages").is_none(),
        "{next}"
    );
    // the language changed: sent
    let pushed = c
        .request(json!({"t": "push", "path": "c.md", "version": 1,
        "updates": [{"client": "c", "changes": insert(text.len() + 1, 5, "thon")}]}))
        .await;
    assert_eq!(pushed["accepted"], true, "{pushed}");
    let next = c.wait(|m| m["t"] == "styled" && m["version"] == 2).await;
    assert_eq!(next["languages"], json!(["python"]), "{next}");
}

/// A page that does not read while its document changes is disconnected
/// once its outbox holds more than the bound, rather than holding the
/// server's memory (it reconnects and pulls).
#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_does_not_read_is_disconnected() {
    let s = start().await;
    // one long paragraph: a change in it sends the whole of it again (a
    // patch holds the pieces that changed, and it is one piece)
    let text = "A paragraph of some length, to make the preview large. ".repeat(6400) + "\n";
    std::fs::write(s.file("big.md"), &text).unwrap();
    let len = text.encode_utf16().count();
    let mut slow = Client::connect(&s).await;
    slow.send_text(r#"{"t":"open","id":99,"path":"big.md"}"#)
        .await;
    let mut fast = Client::connect(&s).await;
    fast.request(json!({"t": "open", "path": "big.md"})).await;
    // each version rendered, so that each preview goes to the slow page
    for v in 0..150u64 {
        fast.request(json!({"t": "push", "path": "big.md", "version": v,
            "updates": [{"client": "f", "changes": insert(len + v as usize, 0, "x")}]}))
            .await;
        fast.wait(|m| m["t"] == "rendered" && m["version"] == v + 1)
            .await;
        fast.pending.clear();
    }
    // the server ended the slow page's connection: reading what it sent
    // before finds the end, well before 150 previews
    let mut previews = 0;
    let reading = async {
        while let Some(Ok(m)) = slow.ws.next().await {
            if m.is_close() {
                break;
            }
            if m.to_text().is_ok_and(|t| t.contains("\"rendered\"")) {
                previews += 1;
            }
        }
    };
    let closed = tokio::time::timeout(Duration::from_secs(20), reading)
        .await
        .is_ok();
    assert!(previews < 150, "{previews} previews");
    assert!(closed, "the slow page was never disconnected");
}

/// The text's size and light or dark chosen in a page: written in the
/// person's file, those keys alone, and told to every page; the file made
/// when there is none, a link to it followed, one that is not JSON left as
/// it is; and nothing else of it can be asked for.
#[tokio::test(flavor = "multi_thread")]
async fn a_look_chosen_is_written_in_the_persons_settings() {
    let config = tempfile::tempdir().unwrap();
    let file = config.path().join("settings.json");
    let s = start_with_user_settings(file.clone()).await;
    let mut c = Client::connect(&s).await;
    let mut d = Client::connect(&s).await;
    for p in [&mut c, &mut d] {
        p.request(json!({"t": "hello", "protocol": 0, "client": "c"}))
            .await;
    }
    let a = c.request(json!({"t": "look", "look": "larger"})).await;
    assert_eq!(a["t"], "ok", "{a}");
    for p in [&mut c, &mut d] {
        let e = p.wait(|m| m["t"] == "settings").await;
        assert_eq!(e["settings"]["write"]["size"], 17, "{e}");
        assert_eq!(e["settings"]["read"]["size"], 18, "{e}");
    }
    let made = std::fs::read_to_string(&file).unwrap();
    assert!(made.contains(r#""indent": 4"#), "{made}");
    // the person's own file, kept elsewhere and linked to
    let own = config.path().join("own.json");
    std::fs::write(&own, "{ \"indent\":2,  \"read\": {\"size\": 20} }\n").unwrap();
    std::fs::remove_file(&file).unwrap();
    test_system::symlink(&own, &file);
    {
        let a = d
            .request(json!({"t": "look", "look": {"ground": "paper"}}))
            .await;
        assert_eq!(a["t"], "ok", "{a}");
        assert_eq!(
            std::fs::read_to_string(&own).unwrap(),
            "{ \"write\": { \"ground\": \"paper\" }, \"indent\":2,  \"read\": {\"ground\": \"paper\", \"size\": 20} }\n"
        );
        assert!(std::fs::symlink_metadata(&file).unwrap().is_symlink());
    }
    // not JSON: refused, the file as it was
    std::fs::write(&own, "{ \"read\": ").unwrap();
    let a = c.request(json!({"t": "look", "look": "smaller"})).await;
    assert_eq!(a["t"], "error", "{a}");
    assert!(a["message"].as_str().unwrap().contains("not JSON"), "{a}");
    assert_eq!(std::fs::read_to_string(&own).unwrap(), "{ \"read\": ");
    // (no other key, and no other ground)
    for look in [
        json!({"font": "x"}),
        json!({"ground": "red"}),
        json!({"git": {"name": "x"}}),
    ] {
        let a = c.request(json!({"t": "look", "look": look})).await;
        assert_eq!(a["code"], "bad-request", "{a}");
    }
    // no application here to open the file
    let a = c.request(json!({"t": "settings-file"})).await;
    assert_eq!(a["t"], "error", "{a}");
}

/// A first start, the folder of the settings not there: it is made, and a
/// file put in it later is read without a restart.
#[tokio::test(flavor = "multi_thread")]
async fn settings_made_after_a_first_start_are_read() {
    let config = tempfile::tempdir().unwrap();
    let file = config.path().join("config/panda/settings.json");
    let s = start_with_user_settings(file.clone()).await;
    let mut p = Client::connect(&s).await;
    p.request(json!({"t": "hello", "protocol": 0, "client": "c"}))
        .await;
    std::fs::write(&file, r#"{"write": {"size": 20}}"#).unwrap();
    let e = p.wait(|m| m["t"] == "settings").await;
    assert_eq!(e["settings"]["write"]["size"], 20, "{e}");
}

/// The person's settings file (`panda_core::user`): in `hello`, and a
/// `settings` event to every page when it changes; bad JSON says so and
/// keeps the values.
#[tokio::test(flavor = "multi_thread")]
async fn the_persons_settings_reach_every_page() {
    let config = tempfile::tempdir().unwrap();
    let file = config.path().join("settings.json");
    std::fs::write(&file, r#"{"read": {"ground": "ink"}}"#).unwrap();
    let s = start_with_user_settings(file.clone()).await;
    let mut c = Client::connect(&s).await;
    let mut d = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "c"}))
        .await;
    assert_eq!(hello["settings"]["file"], file.display().to_string());
    assert_eq!(hello["settings"]["read"]["ground"], "ink");
    assert_eq!(hello["settings"]["write"]["size"], 16);
    assert!(hello.get("notes").is_none());
    // written as an editor saves: another file renamed over it
    let tmp = config.path().join(".settings.json.tmp");
    std::fs::write(&tmp, r#"{"write": {"size": 20, "font": "Menlo"}}"#).unwrap();
    std::fs::rename(&tmp, &file).unwrap();
    for p in [&mut c, &mut d] {
        let e = p
            .wait(|m| m["t"] == "settings" && m["settings"]["write"]["size"] == 20)
            .await;
        assert_eq!(e["settings"]["write"]["font"], "Menlo");
        // (a key left out is its default again)
        assert_eq!(e["settings"]["read"]["ground"], "auto");
        assert!(e.get("notes").is_none());
    }
    // bad JSON: a sentence, and the values stay
    std::fs::write(&file, r#"{"write": {"size": 30,}}"#).unwrap();
    let e = c
        .wait(|m| m["t"] == "settings" && m.get("notes").is_some())
        .await;
    assert_eq!(e["settings"]["write"]["size"], 20);
    let note = e["notes"][0].as_str().unwrap();
    assert!(note.contains("not valid JSON"), "{note}");
    // put right, then wrong again as an editor saves: said once it has
    // stayed so (`user::HOLD`), not before
    std::fs::write(&tmp, r#"{"write": {"size": 22}}"#).unwrap();
    std::fs::rename(&tmp, &file).unwrap();
    let e = c
        .wait(|m| m["t"] == "settings" && m["settings"]["write"]["size"] == 22)
        .await;
    assert!(e.get("notes").is_none(), "{e}");
    let at = std::time::Instant::now();
    std::fs::write(&tmp, r#"{"write": {"size": 23,}}"#).unwrap();
    std::fs::rename(&tmp, &file).unwrap();
    let e = tokio::time::timeout(
        PATIENCE,
        c.wait(|m| m["t"] == "settings" && m.get("notes").is_some()),
    )
    .await
    .expect("no notes");
    assert!(
        at.elapsed() >= Duration::from_millis(1400),
        "{:?}",
        at.elapsed()
    );
    assert_eq!(e["settings"]["write"]["size"], 22);
    // a page that comes now is told too
    let mut late = Client::connect(&s).await;
    let hello = late
        .request(json!({"t": "hello", "protocol": 0, "client": "l"}))
        .await;
    assert_eq!(hello["settings"]["write"]["size"], 22);
    // (apart from the library's own notes, since 2026-11-28)
    assert!(hello.get("notes").is_none(), "{hello}");
    assert!(
        hello["settings-notes"][0]
            .as_str()
            .unwrap()
            .contains("not valid JSON")
    );
    // a value out of range: named, the last good one kept
    std::fs::write(&file, r#"{"write": {"size": 99, "font": "Menlo"}}"#).unwrap();
    let e = c
        .wait(|m| {
            m["t"] == "settings"
                && m["notes"]
                    .as_array()
                    .is_some_and(|n| n.iter().any(|n| n.as_str().unwrap().contains("write.size")))
        })
        .await;
    assert_eq!(e["settings"]["write"]["size"], 22);
    // removed: the defaults
    std::fs::remove_file(&file).unwrap();
    let e = c
        .wait(|m| m["t"] == "settings" && m["settings"]["write"]["size"] == 16)
        .await;
    assert_eq!(e["settings"]["write"]["font"], "");
}

/// The person's keymap (`panda_core::keymap`), beside their settings file:
/// its blocks in `hello`, and a `settings` event to every page when it
/// changes; bad JSON says so and keeps the keys; with no file, no keys.
#[tokio::test(flavor = "multi_thread")]
async fn the_persons_keymap_reaches_every_page() {
    let config = tempfile::tempdir().unwrap();
    let file = config.path().join("settings.json");
    let keys = config.path().join("keymap.json");
    std::fs::write(
        &keys,
        r#"[{"context": "editor", "bindings": {"alt-b": "cursor.word_left"}}]"#,
    )
    .unwrap();
    // (the settings file itself need not be there)
    let s = start_with_user_settings(file.clone()).await;
    let mut c = Client::connect(&s).await;
    let mut d = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "c"}))
        .await;
    assert_eq!(
        hello["settings"]["keymap"],
        json!([{"context": "editor", "bindings": {"alt-b": "cursor.word_left"}}])
    );
    assert_eq!(hello["settings"]["write"]["size"], 16);
    assert!(hello.get("notes").is_none());
    // written as an editor saves: another file renamed over it
    let tmp = config.path().join(".keymap.json.tmp");
    std::fs::write(&tmp, r#"[{"bindings": {"f5": "note.save", "f6": null}}]"#).unwrap();
    std::fs::rename(&tmp, &keys).unwrap();
    for p in [&mut c, &mut d] {
        let e = p
            .wait(|m| {
                m["t"] == "settings" && m["settings"]["keymap"][0]["bindings"]["f5"] == "note.save"
            })
            .await;
        assert_eq!(
            e["settings"]["keymap"],
            json!([{"bindings": {"f5": "note.save", "f6": null}}])
        );
        assert!(e.get("notes").is_none());
    }
    // bad JSON: a sentence that names the file, and the keys stay
    std::fs::write(&keys, "[{").unwrap();
    let e = c
        .wait(|m| m["t"] == "settings" && m.get("notes").is_some())
        .await;
    assert_eq!(e["settings"]["keymap"][0]["bindings"]["f5"], "note.save");
    let note = e["notes"][0].as_str().unwrap();
    assert!(note.starts_with(&keys.display().to_string()), "{note}");
    assert!(note.contains("not valid JSON"), "{note}");
    // a binding refused: named, the others used
    std::fs::write(&keys, r#"[{"bindings": {"f5": 3, "f7": "note.save"}}]"#).unwrap();
    let e = c
        .wait(|m| {
            m["t"] == "settings" && m["settings"]["keymap"][0]["bindings"]["f7"] == "note.save"
        })
        .await;
    assert!(e["settings"]["keymap"][0]["bindings"].get("f5").is_none());
    assert!(e["notes"][0].as_str().unwrap().contains("\"f5\""));
    // removed: no keys of the person's (the field is left out)
    std::fs::remove_file(&keys).unwrap();
    let e = c
        .wait(|m| m["t"] == "settings" && m["settings"].get("keymap").is_none())
        .await;
    assert!(e.get("notes").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn search_finds_an_open_document_by_its_text() {
    // (saved a minute after the last change: the file is not the text)
    let s = start_with(Duration::from_secs(60), None).await;
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "a.md"})).await;
    let push = c
        .request(json!({"t": "push", "path": "a.md", "version": 0,
            "updates": [{"client": "c1", "changes": insert(20, 9, "Typed kalman. ")}]}))
        .await;
    assert_eq!(push["accepted"], true);
    let on_disk = std::fs::read_to_string(s.file("a.md")).unwrap();
    assert!(!on_disk.contains("kalman"));
    // another page searches: the core's text, not the file
    let mut other = Client::connect(&s).await;
    let found = other
        .request(json!({"t": "search", "query": "KALMAN"}))
        .await;
    assert_eq!(found["t"], "ok");
    assert_eq!(found["more"], false);
    assert_eq!(
        found["hits"],
        json!([{"path": "a.md", "line": 3, "col": 6, "text": "Typed kalman. Some text.",
            "at": 6, "len": 6}])
    );
    // the file that is not UTF-8 is counted
    assert_eq!(found["skipped"], 1);
    // CRLF: lines as the editor counts them
    let found = other.request(json!({"t": "search", "query": "two"})).await;
    assert_eq!(found["hits"][0]["path"], "crlf.md");
    assert_eq!(found["hits"][0]["line"], 2);
    // a query too long is refused
    let long = "x".repeat(panda_core::search::QUERY_MAX + 1);
    let refused = other.request(json!({"t": "search", "query": long})).await;
    assert_eq!(refused["t"], "error");
    assert_eq!(refused["code"], "bad-request");
}

/// At most two searches scan at once, whichever pages ask
/// (stale requests wait rather than multiply the
/// memory). With both places held, a page's search waits; it is answered
/// once one is free.
#[tokio::test(flavor = "multi_thread")]
async fn searches_wait_for_a_place() {
    let s = start().await;
    assert_eq!(panda_server::docs::SEARCHES_AT_ONCE, 2);
    let gate = s.state.docs.clone();
    let (held_tx, held_rx) = std::sync::mpsc::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let _one = gate.searches().enter();
        let two = gate.searches().enter();
        held_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        drop(two);
        release_rx.recv().unwrap();
    });
    held_rx.recv().unwrap();
    let mut c = Client::connect(&s).await;
    c.send_text(r#"{"t":"search","id":77,"query":"text"}"#)
        .await;
    let early = tokio::time::timeout(Duration::from_millis(300), c.read()).await;
    assert!(early.is_err(), "answered with no place free: {early:?}");
    release_tx.send(()).unwrap();
    let found = c.wait(|m| m["id"] == 77).await;
    assert_eq!(found["t"], "ok");
    assert_eq!(found["hits"][0]["path"], "a.md");
    release_tx.send(()).unwrap();
    holder.join().unwrap();
}

/// `table`: an operation on a table of the text at the version the page
/// names; the edit comes back for the page to push as its own, and the
/// document is not changed by it. At another version, refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_tables_edit_is_of_the_version_asked() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let text = "+---+\n| a |\n+---+\n";
    let made = c
        .request(json!({"t": "create", "path": "t", "text": text}))
        .await;
    assert_eq!(made["path"], "t.md");
    let opened = c.request(json!({"t": "open", "path": "t.md"})).await;
    assert_eq!(opened["version"], 0);
    let typed = json!({"t": "table", "path": "t.md", "version": 0, "at": 9,
        "op": {"do": "replace", "from": 9, "to": 9, "text": "bc"}});
    let a = c.request(typed.clone()).await;
    assert_eq!(a["t"], "ok", "{a}");
    assert_eq!(a["cell"], json!([0, 0]));
    let edit = &a["edit"];
    let (from, to) = (
        edit["from"].as_u64().unwrap() as usize,
        edit["to"].as_u64().unwrap() as usize,
    );
    let insert = edit["insert"].as_str().unwrap();
    let after = format!("{}{insert}{}", &text[..from], &text[to..]);
    assert_eq!(after, "+-----+\n| abc |\n+-----+\n");
    assert_eq!(a["cursor"], json!([13, 13]));
    // the page pushes it as its own
    // (CodeMirror's form: the lines inserted, apart)
    let mut replace = vec![json!(to - from)];
    replace.extend(insert.split('\n').map(|l| json!(l)));
    let changes = json!([from, replace, text.len() - to]);
    let push = c
        .request(json!({"t": "push", "path": "t.md", "version": 0,
            "updates": [{"client": "c1", "changes": changes}]}))
        .await;
    assert_eq!(push["accepted"], true);
    // the same request, of version 0, is refused now
    let a = c.request(typed).await;
    assert_eq!(
        (a["t"].as_str(), a["code"].as_str()),
        (Some("error"), Some("bad-version"))
    );
    // refusals in words; the table as cells
    let a = c
        .request(json!({"t": "table", "path": "t.md", "version": 1, "at": 10, "op": {"do": "delete-row"}}))
        .await;
    assert_eq!(a["code"], "table");
    assert_eq!(a["message"], "The table’s last row cannot be deleted.");
    let a = c
        .request(
            json!({"t": "table", "path": "t.md", "version": 1, "at": 10, "op": {"do": "read"}}),
        )
        .await;
    assert_eq!(
        a["table"]["cells"],
        json!([{"row": 0, "col": 0, "rows": 1, "cols": 1, "text": "abc"}])
    );
    // the table editor's flags reach the core (DESIGN, "The table editor"):
    // a cell by row and column, the table read after the edit
    let a = c
        .request(
            json!({"t": "table", "path": "t.md", "version": 1, "at": 10, "cell": [0, 0],
            "keep-pipe": true, "read-after": true, "op": {"do": "set-text", "text": "x"}}),
        )
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    assert_eq!(a["table"]["cells"][0]["text"], "x");
    // not open: refused
    let mut other = Client::connect(&s).await;
    let a = other
        .request(
            json!({"t": "table", "path": "t.md", "version": 1, "at": 10, "op": {"do": "read"}}),
        )
        .await;
    assert_eq!(a["code"], "not-open");
}
