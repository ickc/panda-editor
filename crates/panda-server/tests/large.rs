//! Large files: none is read whole into
//! memory. `/library/` streams a file; a note over the cap
//! (`library::FILE_MAX`) is not opened, and the page is told in words; a
//! file another program makes that large under an open document is
//! neither read nor replaced; a removal or a rename moves such a file
//! without copying it into the history. The files are sparse: they take
//! no room on the disk.

mod common;

use std::time::Duration;

use common::*;
use panda_core::search::FILE_MAX;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn sparse(path: &std::path::Path, len: u64) {
    std::fs::File::create(path).unwrap().set_len(len).unwrap();
}

/// `/library/` sends a file of 64 GB (sparse) as it reads it: its first
/// bytes come at once. Read whole first, it would take minutes, or the
/// memory.
#[tokio::test(flavor = "multi_thread")]
async fn a_huge_file_of_the_library_is_streamed() {
    let s = start().await;
    sparse(&s.file("huge.bin"), 64 << 30);
    let mut stream = tokio::net::TcpStream::connect(s.addr).await.unwrap();
    let req = format!(
        "GET /library/huge.bin HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        s.addr
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    let mut buf = vec![0; 1 << 16];
    tokio::time::timeout(Duration::from_secs(5), async {
        while got.len() < 1 << 20 {
            let n = stream.read(&mut buf).await.unwrap();
            assert!(n > 0, "the answer ended early");
            got.extend_from_slice(&buf[..n]);
        }
    })
    .await
    .expect("the first MB of the file did not come within 5 s");
    let head = String::from_utf8_lossy(&got[..200]);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    drop(stream);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_over_the_cap_is_not_opened_and_the_page_is_told() {
    let s = start().await;
    sparse(&s.file("big.md"), FILE_MAX + 1);
    let mut c = Client::connect(&s).await;
    let e = c.request(json!({"t": "open", "path": "big.md"})).await;
    assert_eq!(e["t"], "error");
    assert!(
        e["message"].as_str().unwrap().contains("larger than 16 MB"),
        "{e}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_grown_over_the_cap_on_disk_is_neither_read_nor_replaced() {
    let s = start_with(Duration::from_millis(50), None).await;
    let mut c = Client::connect(&s).await;
    let open = c.request(json!({"t": "open", "path": "a.md"})).await;
    let len = open["text"].as_str().unwrap().encode_utf16().count();
    // another program makes it huge
    sparse(&s.file("a.md"), FILE_MAX + 10);
    let pushed = c
        .request(json!({"t": "push", "path": "a.md", "version": 0,
            "updates": [{"client": "c", "changes": insert(len, 0, "x")}]}))
        .await;
    assert_eq!(pushed["t"], "ok", "{pushed}");
    let e = c.wait(|m| m["t"] == "error" && m.get("id").is_none()).await;
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("neither reads nor replaces it"),
        "{e}"
    );
    assert_eq!(
        std::fs::metadata(s.file("a.md")).unwrap().len(),
        FILE_MAX + 10
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_or_a_rename_does_not_copy_a_huge_file_into_the_history() {
    let s = start().await;
    std::fs::create_dir(s.file("dir")).unwrap();
    std::fs::write(s.file("dir/small.md"), "small\n").unwrap();
    sparse(&s.file("dir/big.md"), FILE_MAX + 1);
    let mut c = Client::connect(&s).await;
    let r = c
        .request(json!({"t": "rename", "from": "dir", "to": "moved"}))
        .await;
    assert_eq!(r["t"], "ok", "{r}");
    let r = c.request(json!({"t": "remove", "path": "moved"})).await;
    assert_eq!(r["t"], "ok", "{r}");
    // the huge one is in the trash, whole, but not in the history
    let trash = s.file(r["trash"].as_str().unwrap());
    assert_eq!(
        std::fs::metadata(trash.join("big.md")).unwrap().len(),
        FILE_MAX + 1
    );
    let removals = c.request(json!({"t": "removals"})).await;
    let paths: Vec<&str> = removals["removals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["moved/small.md"]);
}

/// Whether a `styled` or `rendered` event of `path` came within `ms`.
async fn styled_or_rendered(c: &mut Client, path: &str, ms: u64) -> Vec<String> {
    let mut got = Vec::new();
    let _ = tokio::time::timeout(Duration::from_millis(ms), async {
        loop {
            let m = c
                .wait(|m| (m["t"] == "styled" || m["t"] == "rendered") && m["path"] == path)
                .await;
            got.push(m["t"].as_str().unwrap().to_string());
        }
    })
    .await;
    got
}

/// What a page is sent of a document fits in what a connection may hold
/// (a dense 5 MB note's styling and
/// preview were 70 MB, over the 32 MB, so the page was dropped and opened
/// it again for ever). A document whose styling would pass 4 MB is opened
/// without styling or preview, its preview over 10 MB without a preview,
/// told why once (`unshown`); its text is edited and saved as ever. A text
/// over 20 MB as sent is not opened, in words.
#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_sent_is_not_sent() {
    let s = start().await;
    // 1 MB of list items with emphasis, code and a link: 6.5 MB of styling
    let dense = "- *a* **b** `c` [d](e) @f\n".repeat(40_000);
    std::fs::write(s.file("dense.md"), &dense).unwrap();
    // 8 MB of code: a little styling, a preview of 12 MB
    let code = format!("```\n{}```\n", "x = 1 < 2 and \"q\"\n".repeat(400_000));
    std::fs::write(s.file("code.md"), &code).unwrap();
    // 4 MB of control characters: 24 MB as sent
    std::fs::write(s.file("ctl.md"), "\u{1}".repeat(4 << 20)).unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "dense.md"})).await;
    let v = a["version"].as_u64().unwrap();
    let u = c.event("unshown").await;
    assert_eq!(
        (&u["styling"], &u["preview"]),
        (&json!(true), &json!(true)),
        "{u}"
    );
    let m = u["message"].as_str().unwrap();
    assert!(
        m.starts_with("dense.md is too large to colour or preview") && m.contains("4 MB"),
        "{m}"
    );
    assert!(styled_or_rendered(&mut c, "dense.md", 500).await.is_empty());
    // edited and saved as ever; told once
    let r = c
        .request(json!({"t": "push", "path": "dense.md", "version": v,
            "updates": [{"client": "t", "changes": [[0, "# D", ""], dense.len()]}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    c.request(json!({"t": "close", "path": "dense.md"})).await;
    for _ in 0..200 {
        if std::fs::read_to_string(s.file("dense.md"))
            .unwrap()
            .starts_with("# D\n")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        std::fs::read_to_string(s.file("dense.md"))
            .unwrap()
            .starts_with("# D\n")
    );
    assert!(!c.pending.iter().any(|m| m["t"] == "unshown"));
    // styled, but no preview
    c.request(json!({"t": "open", "path": "code.md"})).await;
    let u = c.event("unshown").await;
    assert_eq!(
        (&u["styling"], &u["preview"]),
        (&json!(false), &json!(true)),
        "{u}"
    );
    assert!(
        u["message"]
            .as_str()
            .unwrap()
            .contains("too large to preview")
    );
    assert_eq!(styled_or_rendered(&mut c, "code.md", 500).await, ["styled"]);
    // not opened, in words
    let a = c.request(json!({"t": "open", "path": "ctl.md"})).await;
    assert_eq!(a["t"], "error", "{a}");
    assert!(
        a["message"]
            .as_str()
            .unwrap()
            .contains("too large to send to a page"),
        "{a}"
    );
    // the connection held all along
    let a = c.request(json!({"t": "list"})).await;
    assert!(a["files"].is_array());
}
