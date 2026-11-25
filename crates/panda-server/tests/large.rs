//! Large files: none is read whole into
//! memory. `/vault/` streams a file; a note over the cap
//! (`vault::FILE_MAX`) is not opened, and the page is told in words; a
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

/// `/vault/` sends a file of 64 GB (sparse) as it reads it: its first
/// bytes come at once. Read whole first, it would take minutes, or the
/// memory.
#[tokio::test(flavor = "multi_thread")]
async fn a_huge_file_of_the_vault_is_streamed() {
    let s = start().await;
    sparse(&s.file("huge.bin"), 64 << 30);
    let mut stream = tokio::net::TcpStream::connect(s.addr).await.unwrap();
    let req = format!(
        "GET /vault/huge.bin HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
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
