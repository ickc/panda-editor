//! A note's included files (DESIGN, "Included files and CSV tables"): its
//! preview is sent again when one of them changes, and when the page asks.

mod common;

use common::*;
use serde_json::{Value, json};

#[tokio::test]
async fn a_changed_file_and_a_refresh() {
    let s = start().await;
    std::fs::write(
        s.file("n.md"),
        "First.\n\n::: {include=\"a.md\"}\n:::\n\nLast.\n",
    )
    .unwrap();
    std::fs::write(s.file("a.md"), "```{include=\"b.txt\"}\n```\n").unwrap();
    std::fs::write(s.file("b.txt"), "one").unwrap();
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "n.md"})).await;
    let html = |m: &Value| m["html"].as_str().unwrap().to_string();
    // (one that changes nothing may come first: of the files written above,
    // or of a file emptied before it is written)
    let until = async |c: &mut Client, words: &str| loop {
        let m = c.event("rendered").await;
        if html(&m).contains(words) {
            break m;
        }
    };
    until(&mut c, "one").await;

    // the file inside the included one: that piece alone is sent
    std::fs::write(s.file("b.txt"), "two").unwrap();
    let patch = until(&mut c, "two").await;
    assert!(!html(&patch).contains("First"), "{patch}");
    // (the text is the same: its version too)
    assert_eq!(patch["base"], patch["version"]);

    // (written as most programs do: another file put in its place)
    std::fs::write(s.file("b.tmp"), "three").unwrap();
    std::fs::rename(s.file("b.tmp"), s.file("b.txt")).unwrap();
    until(&mut c, "three").await;

    // asked for: an answer, and the rendering as after a key
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    c.request(json!({"t": "render", "path": "n.md", "fresh": true}))
        .await;
    let again = c.event("rendered").await;
    assert_eq!(again["html"], "", "nothing changed: {again}");
}
