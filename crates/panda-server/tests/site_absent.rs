//! A build without the Site view (no `site` feature: no libpandoc, the iOS
//! application's and a plain `cargo build`'s): `hello` says nothing of it,
//! `open` names no site, and its requests are refused in words; its
//! frame's routes are not there.

#![cfg(not(feature = "site-view"))]

mod common;

use common::*;
use serde_json::json;

#[tokio::test]
async fn a_build_without_the_site_view_says_so() {
    let s = start().await;
    std::fs::create_dir(s.file("blog")).unwrap();
    std::fs::write(s.file("blog/parasite.toml"), "").unwrap();
    std::fs::write(s.file("blog/n.md"), "# N\n").unwrap();
    let mut c = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "x"}))
        .await;
    assert!(hello.get("site").is_none(), "{hello}");
    let o = c.request(json!({"t": "open", "path": "blog/n.md"})).await;
    assert!(o.get("site").is_none(), "{o}");
    let a = c.request(json!({"t": "site", "path": "blog/n.md"})).await;
    assert_eq!(a["code"], "site", "{a}");
    assert_eq!(a["message"], "This build of Panda has no Site view.");
    let a = c.request(json!({"t": "site-link", "url": "n/"})).await;
    assert_eq!(a["code"], "site", "{a}");
    // (the interface's files: none there)
    let (status, answer) = http_get(s.addr, &format!("/site/{}/n/", "0".repeat(32)), &[]).await;
    assert_ne!(status, 200, "{answer}");
}
