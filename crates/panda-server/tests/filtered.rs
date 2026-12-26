//! What the page's filters read (DESIGN, "Filters in the preview"): a note
//! that asks to be numbered is sent with its filters' names and metadata,
//! a patch of it with the blocks it brings, and all of its blocks by
//! `GET /tree/`, of an open note alone.

mod common;

use common::*;
use serde_json::{Value, json};

#[tokio::test]
async fn a_numbered_note_is_sent_with_its_blocks() {
    let s = start().await;
    let text = "---\nxref: true\n---\n\n![A](a.png){#fig:a}\n\nSee @fig:a.\n";
    std::fs::write(s.file("n.md"), text).unwrap();
    std::fs::write(s.file("plain.md"), "Plain.\n").unwrap();
    let get = async |path: &str| http_get(s.addr, path, &[]).await;
    assert_eq!(get("/tree/n.md").await.0, 404, "not open");

    let mut c = Client::connect(&s).await;
    for path in ["n.md", "plain.md"] {
        c.request(json!({"t": "open", "path": path})).await;
    }
    let mut seen: Vec<Value> = Vec::new();
    while seen.len() < 2 {
        seen.push(c.event("rendered").await);
    }
    let of = |path: &str| seen.iter().find(|m| m["path"] == path).unwrap().clone();
    assert!(of("plain.md").get("filter").is_none());
    let whole = of("n.md");
    assert_eq!(whole["filter"]["run"], json!(["pandoc-xref"]));
    assert_eq!(
        whole["filter"]["meta"],
        r#"{"xref":{"t":"MetaBool","c":true}}"#
    );
    assert!(whole.get("trees").is_none());

    let (status, answer) = get("/tree/n.md").await;
    assert_eq!(status, 200, "{answer}");
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let head = head.to_ascii_lowercase();
    for header in [
        format!("x-panda-version: {}", whole["version"]),
        "cache-control: no-store".into(),
        "content-security-policy: sandbox".into(),
        "x-content-type-options: nosniff".into(),
    ] {
        assert!(head.contains(&header), "{header}: {head}");
    }
    let trees: Vec<Value> = (body.lines())
        .filter(|l| l.starts_with('['))
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(trees.len(), 2, "{body}");
    assert_eq!(trees[0][0]["t"], "Figure");

    // a key: the patch has the paragraph's blocks, and no metadata
    let at = text.find("See").unwrap() + 3;
    c.request(json!({
        "t": "push", "path": "n.md", "version": 0,
        "updates": [{"client": "a", "changes": insert(text.len(), at, "n")}],
    }))
    .await;
    let patch = c.event("rendered").await;
    // (the end is a piece too)
    assert_eq!(patch["keep"], json!([1, 1]));
    assert!(patch.get("filter").is_none());
    let tree = patch["trees"][0].as_str().unwrap();
    assert!(tree.contains(r#"{"t":"Str","c":"Seen"}"#), "{tree}");
    assert!(get("/tree/n.md").await.1.contains("Seen"));

    for (path, status) in [
        ("/tree/plain.md", 404),
        ("/tree/none.md", 404),
        ("/tree/../n.md", 403),
    ] {
        assert_eq!(get(path).await.0, status, "{path}");
    }
}
