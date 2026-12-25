//! Format Document (DESIGN, "Formatting"): `format` answers the edits that
//! format a followed document's text at a version (UTF-16 places), without
//! changing the document; `open` says when the file cannot be formatted.

mod common;

use common::*;
use serde_json::{Value, json};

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
    let len = text.encode_utf16().count();
    if len > at {
        out.push(json!(len - at));
    }
    Value::Array(out)
}

#[tokio::test]
async fn a_note_is_formatted_by_edits_the_page_pushes() {
    let s = start().await;
    let text = "😀 Title\n=====\n\nSome *text*  here, 😀.\n";
    std::fs::write(s.file("a.md"), text).unwrap();
    let mut c = Client::connect(&s).await;
    let o = c.request(json!({"t": "open", "path": "a.md"})).await;
    assert!(o.get("format-refused").is_none(), "{o}");
    let version = o["version"].as_u64().unwrap();
    let a = c
        .request(json!({"t": "format", "path": "a.md", "version": version}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    assert_eq!(a["version"], version);
    assert!(a.get("notice").is_none(), "{a}");
    assert_eq!(apply(text, &a), "# 😀 Title\n\nSome *text* here, 😀.\n");
    // nothing changed by the request
    assert_eq!(std::fs::read_to_string(s.file("a.md")).unwrap(), text);
    // at another version: refused
    let e = c
        .request(json!({"t": "format", "path": "a.md", "version": version + 1}))
        .await;
    assert_eq!(e["code"], "bad-version", "{e}");
    // pushed as typing, it is saved; formatted again, no edit
    let r = c
        .request(json!({"t": "push", "path": "a.md", "version": version,
            "updates": [{"client": "c", "changes": changes(text, &a)}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    c.saved_after(version).await;
    let a = c
        .request(json!({"t": "format", "path": "a.md", "version": version + 1}))
        .await;
    assert_eq!(a["edits"], json!([]), "{a}");
}

#[tokio::test]
async fn a_rejection_and_a_refusal_in_words() {
    let s = start().await;
    // an example list in a footnote's definition, inside another list:
    // pandadown's pfm writer cannot write it, so the HTML check rejects it
    std::fs::write(
        s.file("t.md"),
        "x\n\n- (@) a\n\n  [^1]: (@) n\n\n- (@) b\n\nT[^1].\n",
    )
    .unwrap();
    std::fs::write(s.file("c.py"), "x  = 1\n").unwrap();
    std::fs::create_dir(s.file("old")).unwrap();
    std::fs::write(s.file("old/n.md"), "a  b\n").unwrap();
    std::fs::write(
        s.file("old/.panblack.yaml"),
        "- paths: [.]\n  pandoc:\n    from: markdown\n",
    )
    .unwrap();
    let mut c = Client::connect(&s).await;
    let o = c.request(json!({"t": "open", "path": "t.md"})).await;
    let a = c
        .request(json!({"t": "format", "path": "t.md", "version": o["version"]}))
        .await;
    assert_eq!(a["code"], "format", "{a}");
    assert_eq!(
        a["message"],
        "Not formatted: this note would read differently after formatting (line 3)."
    );
    // pandoc's markdown: greyed at the opening, and said
    let o = c.request(json!({"t": "open", "path": "old/n.md"})).await;
    let why = o["format-refused"].as_str().unwrap().to_string();
    assert!(why.ends_with("Run panblack on it."), "{why}");
    let a = c
        .request(json!({"t": "format", "path": "old/n.md", "version": o["version"]}))
        .await;
    assert_eq!(a["code"], "format-refused", "{a}");
    assert_eq!(a["message"], why);
    // a file of code: no formatter
    let o = c.request(json!({"t": "open", "path": "c.py"})).await;
    assert!(
        o["format-refused"]
            .as_str()
            .unwrap()
            .contains("no formatter"),
        "{o}"
    );
}

#[tokio::test]
async fn an_outline_is_formatted_by_taskpapers_formatter() {
    let s = start().await;
    let text = "A:  \n  - x @a   @b\n";
    std::fs::write(s.file("t.taskpaper"), text).unwrap();
    let mut c = Client::connect(&s).await;
    let o = c.request(json!({"t": "open", "path": "t.taskpaper"})).await;
    assert!(o.get("format-refused").is_none(), "{o}");
    let a = c
        .request(json!({"t": "format", "path": "t.taskpaper", "version": o["version"]}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    assert_ne!(apply(text, &a), text);
}
