//! TaskPaper documents (DESIGN, "TaskPaper"): a `.taskpaper` file is a kind
//! of its own, kept exactly as a note is (bytes, line endings, the byte
//! order mark, the journal, merges), styled and rendered by pandadown's
//! `taskpaper`, and answers the outliner's two requests (`taskpaper`,
//! `taskpaper-query`) with edits and rows, without changing the document.

mod common;

use std::time::Duration;

use common::*;
use serde_json::{Value, json};

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The edits of an answer applied to `text` (UTF-16 places), as a page
/// applies them.
fn apply(text: &str, a: &Value) -> String {
    let mut u: Vec<u16> = text.encode_utf16().collect();
    for e in a["edits"].as_array().unwrap().iter().rev() {
        let (from, to) = (
            e["from"].as_u64().unwrap() as usize,
            e["to"].as_u64().unwrap() as usize,
        );
        u.splice(from..to, e["insert"].as_str().unwrap().encode_utf16());
    }
    String::from_utf16(&u).unwrap()
}

/// The same edits as one update of CodeMirror's (`changes`).
fn changes(text: &str, a: &Value) -> Value {
    let mut out = Vec::new();
    let mut at = 0;
    for e in a["edits"].as_array().unwrap() {
        let (from, to) = (
            e["from"].as_u64().unwrap() as usize,
            e["to"].as_u64().unwrap() as usize,
        );
        if from > at {
            out.push(json!(from - at));
        }
        let mut d = vec![json!(to - from)];
        d.extend(e["insert"].as_str().unwrap().split('\n').map(|l| json!(l)));
        out.push(Value::Array(d));
        at = to;
    }
    let len = utf16_len(text);
    if len > at {
        out.push(json!(len - at));
    }
    Value::Array(out)
}

#[tokio::test]
async fn an_outline_is_kept_byte_for_byte_as_a_note_is() {
    let s = start_with(Duration::from_secs(60), None).await;
    // CRLF, a byte order mark, no final line break, tabs
    let bytes = "\u{feff}Home:\r\n\t- milk\r\n\t- bread\r\nWork:"
        .as_bytes()
        .to_vec();
    std::fs::write(s.file("todo.taskpaper"), &bytes).unwrap();
    let mut c = Client::connect(&s).await;
    let list = c.request(json!({"t": "list"})).await;
    let entry = list["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == "todo.taskpaper")
        .unwrap()
        .clone();
    assert_eq!(entry["kind"], "taskpaper");
    let a = c
        .request(json!({"t": "open", "path": "todo.taskpaper"}))
        .await;
    assert_eq!(a["kind"], "taskpaper");
    let text = a["text"].as_str().unwrap().to_string();
    assert_eq!(text, "Home:\n\t- milk\n\t- bread\nWork:");
    c.request(json!({"t": "close", "path": "todo.taskpaper"}))
        .await;
    assert_eq!(std::fs::read(s.file("todo.taskpaper")).unwrap(), bytes);
    let a = c
        .request(json!({"t": "open", "path": "todo.taskpaper"}))
        .await;
    let version = a["version"].as_u64().unwrap();
    // marked done, as the page does: the core's edit pushed as typing
    let line = utf16_len("Home:\n\t- ");
    let done = c
        .request(
            json!({"t": "taskpaper", "path": "todo.taskpaper", "version": version,
            "op": "done", "at": [line, line], "today": "2026-11-27"}),
        )
        .await;
    // the least edit: the tag added at the line's end
    let at = utf16_len("Home:\n\t- milk");
    assert_eq!(
        done["edits"],
        json!([{"from": at, "to": at, "insert": " @done(2026-11-27)"}])
    );
    // the request changed nothing
    assert_eq!(std::fs::read(s.file("todo.taskpaper")).unwrap(), bytes);
    let r = c
        .request(
            json!({"t": "push", "path": "todo.taskpaper", "version": version,
            "updates": [{"client": "c", "changes": changes(&text, &done)}]}),
        )
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    // another program changes the first line meanwhile: merged (rule 6)
    std::fs::write(
        s.file("todo.taskpaper"),
        "\u{feff}Home:\r\n\t- milk\r\n\t- bread\r\nWork: @office".as_bytes(),
    )
    .unwrap();
    let u = tokio::time::timeout(
        Duration::from_secs(5),
        c.wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk"),
    )
    .await;
    assert!(u.is_ok(), "{:?}", c.pending);
    c.request(json!({"t": "close", "path": "todo.taskpaper"}))
        .await;
    let want =
        "\u{feff}Home:\r\n\t- milk @done(2026-11-27)\r\n\t- bread\r\nWork: @office".as_bytes();
    for _ in 0..100 {
        if std::fs::read(s.file("todo.taskpaper")).unwrap() == want {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        String::from_utf8(std::fs::read(s.file("todo.taskpaper")).unwrap()).unwrap(),
        String::from_utf8(want.to_vec()).unwrap()
    );
}

#[tokio::test]
async fn an_outline_is_styled_and_rendered() {
    let s = start().await;
    std::fs::write(
        s.file("plan.taskpaper"),
        "Home: @weekend\n\t- buy milk @done(2026-11-01)\n\t- <b>bread</b>\n",
    )
    .unwrap();
    let ws = try_connect(s.addr, Some(&format!("http://{}", s.addr)))
        .await
        .unwrap();
    let mut c = Client {
        ws,
        next: 1,
        pending: Default::default(),
    };
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "k"}))
        .await;
    let styles: Vec<String> = hello["styles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap().to_string())
        .collect();
    let kinds = hello["kinds"].as_array().unwrap();
    assert!(
        kinds
            .iter()
            .any(|k| k["kind"] == "taskpaper" && k["extensions"] == json!(["taskpaper"])),
        "{hello}"
    );
    c.request(json!({"t": "open", "path": "plan.taskpaper"}))
        .await;
    let styled = c
        .wait(|m| m["t"] == "styled" && m["path"] == "plan.taskpaper")
        .await;
    // the first span: the project's line
    let tokens = styled["tokens"].as_array().unwrap();
    let first = tokens[1].as_u64().unwrap() as usize - 1;
    assert_eq!(styles[first], "tp-project");
    let rendered = c
        .wait(|m| m["t"] == "rendered" && m["path"] == "plan.taskpaper")
        .await;
    let html = rendered["html"].as_str().unwrap();
    assert!(html.contains("<section class=\"project\">"), "{html}");
    assert!(html.contains("&lt;b&gt;bread"), "{html}");
    // asked whole again: as a note's
    for t in ["style", "render"] {
        let a = c.request(json!({"t": t, "path": "plan.taskpaper"})).await;
        assert_eq!(a["t"], "ok", "{a}");
    }
    // a table is Markdown's
    let a = c
        .request(json!({"t": "table", "path": "plan.taskpaper", "version": 0, "at": 0, "op": {"do": "read"}}))
        .await;
    assert_eq!(a["code"], "not-markdown", "{a}");
}

#[tokio::test]
async fn the_two_requests() {
    let s = start().await;
    let text = "Inbox:\n\t- call @phone\n\t- passport @due(2026-08-01)\n\nHome:\n\t- milk @done\n\t\tskimmed\n";
    std::fs::write(s.file("t.taskpaper"), text).unwrap();
    std::fs::write(s.file("n.md"), "# x\n").unwrap();
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "t.taskpaper"})).await;
    c.request(json!({"t": "open", "path": "n.md"})).await;
    let ask = |r: Value| {
        let mut r = r;
        r["t"] = json!("taskpaper");
        r["path"] = json!("t.taskpaper");
        r
    };
    // indent with the subtree
    let milk = utf16_len("Inbox:\n\t- call @phone\n\t- passport @due(2026-08-01)\n\nHome:\n\t- ");
    let a = c
        .request(ask(
            json!({"version": 0, "op": "indent", "at": [milk, milk]}),
        ))
        .await;
    assert_eq!(
        apply(text, &a),
        "Inbox:\n\t- call @phone\n\t- passport @due(2026-08-01)\n\nHome:\n\t\t- milk @done\n\t\t\tskimmed\n"
    );
    // moved down past its sibling: the selection with it
    let call = utf16_len("Inbox:\n\t- ");
    let a = c
        .request(ask(json!({"version": 0, "op": "down", "at": [call, call]})))
        .await;
    assert!(
        apply(text, &a).starts_with("Inbox:\n\t- passport @due(2026-08-01)\n\t- call @phone\n"),
        "{a}"
    );
    assert!(a["selection"].is_array(), "{a}");
    // the Markdown copy's text
    let a = c
        .request(ask(json!({"version": 0, "op": "markdown", "at": [0, 0]})))
        .await;
    let md = a["markdown"].as_str().unwrap();
    assert!(md.starts_with("# Inbox\n\n- [ ] call \\@phone\n"), "{md}");
    assert!(a["edits"].as_array().unwrap().is_empty(), "{a}");
    // at another version: refused
    let a = c
        .request(ask(json!({"version": 3, "op": "format", "at": [0, 0]})))
        .await;
    assert_eq!(a["code"], "bad-version", "{a}");
    // nothing to archive: said in words
    let a = c
        .request(ask(json!({"version": 0, "op": "sort-due", "at": [0, 0]})))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    let a = c
        .request(
            json!({"t": "taskpaper", "path": "n.md", "version": 0, "op": "archive", "at": [0, 0]}),
        )
        .await;
    assert_eq!(a["code"], "taskpaper", "{a}");
    // a query: the matches and their ancestors, by line
    let q = |query: &str| json!({"t": "taskpaper-query", "path": "t.taskpaper", "version": 0, "query": query, "now": "2026-11-27T09:30"});
    let a = c.request(q("@due <[d] today")).await;
    assert_eq!(
        (a["matches"].clone(), a["context"].clone()),
        (json!([3]), json!([1])),
        "{a}"
    );
    let a = c.request(q("@done")).await;
    assert_eq!(a["matches"], json!([6]), "{a}");
    // a bad query: its place and its words
    let a = c.request(q("//task and @done")).await;
    assert_eq!(a["code"], "query", "{a}");
    assert!(
        a["message"]
            .as_str()
            .unwrap()
            .starts_with("at character 8: expected"),
        "{a}"
    );
    // a bad version, a bad clock
    let mut r = q("@done");
    r["version"] = json!(9);
    assert_eq!(c.request(r).await["code"], "bad-version");
    let mut r = q("@done");
    r["now"] = json!("soon");
    assert_eq!(c.request(r).await["code"], "bad-request");
    // a note has no queries
    let mut r = q("@done");
    r["path"] = json!("n.md");
    assert_eq!(c.request(r).await["code"], "taskpaper");
}

#[tokio::test]
async fn a_hostile_query_meets_the_librarys_bound() {
    let s = start().await;
    let big: String = (0..20_000)
        .map(|i| format!("- item {i} @n({i})\n"))
        .collect();
    std::fs::write(s.file("big.taskpaper"), &big).unwrap();
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "big.taskpaper"}))
        .await;
    let started = std::time::Instant::now();
    let a = c
        .request(
            json!({"t": "taskpaper-query", "path": "big.taskpaper", "version": 0,
            "query": "//*/following::*[0:]", "now": "2026-11-27T09:30"}),
        )
        .await;
    assert_eq!(a["code"], "query", "{a}");
    assert!(a["message"].as_str().unwrap().contains("too"), "{a}");
    assert!(
        cfg!(all(target_os = "macos", target_arch = "x86_64"))
            || started.elapsed() < Duration::from_secs(10)
    );
    // and the server still answers
    let a = c
        .request(
            json!({"t": "taskpaper-query", "path": "big.taskpaper", "version": 0,
            "query": "@n >[n] 19990", "now": "2026-11-27T09:30"}),
        )
        .await;
    assert_eq!(a["matches"].as_array().map(Vec::len), Some(9), "{a}");
}
