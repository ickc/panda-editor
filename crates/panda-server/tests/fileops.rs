//! Notes and folders made, renamed, moved and removed by a page: every
//! request and its refusals; every page hears of it; an open document
//! stays open through a rename, in every page, with its typing, its
//! versions and its journal; a removal saves first and moves everything to
//! the trash, byte for byte, never unlinking; a removed note is restored;
//! the watcher does not take the core's own operations for changes from
//! outside, and a file changed on disk meanwhile refuses the operation.

mod common;

use std::time::Duration;

use common::*;
use serde_json::{Value, json};

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn files_event(m: &Value) -> bool {
    m["t"] == "files"
}

/// Whether a `files` event says `path` is there.
fn present(m: &Value, path: &str) -> bool {
    files_event(m)
        && m["present"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["path"] == path)
}

fn gone(m: &Value, path: &str) -> bool {
    files_event(m) && m["gone"].as_array().unwrap().iter().any(|g| g == path)
}

/// Waits until the page was told that `gone_` is not there and `present_`
/// is: in one message, or two when the system's watcher tells of the move
/// first.
async fn moved(c: &mut Client, gone_: &str, present_: &str) {
    let (mut went, mut came) = (false, false);
    while !(went && came) {
        let m = c.wait(|m| gone(m, gone_) || present(m, present_)).await;
        went |= gone(&m, gone_);
        came |= present(&m, present_);
    }
}

fn origins(v: &Value) -> Vec<(String, String)> {
    v["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["path"].as_str().unwrap().to_string(),
                v["origin"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn pair(path: &str, origin: &str) -> (String, String) {
    (path.to_string(), origin.to_string())
}

async fn refused(c: &mut Client, r: Value, code: &str, says: &str) {
    let a = c.request(r.clone()).await;
    assert_eq!(a["t"], "error", "{r}: {a}");
    assert_eq!(a["code"], code, "{r}: {a}");
    assert!(a["message"].as_str().unwrap().contains(says), "{r}: {a}");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_request_and_its_refusals_and_every_page_hears() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let mut other = Client::connect(&s).await;
    // a note, `.md` added, its folders made, its text
    let a = c
        .request(json!({"t": "create", "path": "ideas/2026/plan", "text": "# Plan\n"}))
        .await;
    assert_eq!(
        a,
        json!({"t": "ok", "id": a["id"], "path": "ideas/2026/plan.md"})
    );
    assert_eq!(
        std::fs::read(s.file("ideas/2026/plan.md")).unwrap(),
        b"# Plan\n"
    );
    let f = other.wait(|m| present(m, "ideas/2026/plan.md")).await;
    assert_eq!(f["folders"], json!(["ideas", "ideas/2026"]));
    // with no text: empty
    c.request(json!({"t": "create", "path": "empty.markdown"}))
        .await;
    assert_eq!(std::fs::read(s.file("empty.markdown")).unwrap(), b"");
    // a folder
    let a = c
        .request(json!({"t": "create-folder", "path": "ideas/later"}))
        .await;
    assert_eq!(a["path"], "ideas/later");
    let f = other
        .wait(|m| {
            files_event(m)
                && m["folders"]
                    .as_array()
                    .is_some_and(|f| f.iter().any(|f| f == "ideas/later"))
        })
        .await;
    // (never told as a file; the event may carry the files made just before)
    assert!(!present(&f, "ideas/later"), "{f}");
    // the list has the folders, the empty one too
    let l = c.request(json!({"t": "list"})).await;
    assert!(
        l["folders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f == "ideas/later")
    );
    // refusals, each with a reason
    for (r, code, says) in [
        (
            json!({"t": "create", "path": "a"}),
            "exists",
            "already there",
        ),
        (
            json!({"t": "create", "path": "A"}),
            "bad-name",
            "only by case",
        ),
        (
            json!({"t": "create", "path": "SUB/x"}),
            "bad-name",
            "only by case",
        ),
        (json!({"t": "create", "path": "con"}), "bad-name", "device"),
        (
            json!({"t": "create", "path": "what?"}),
            "bad-name",
            "Windows refuses",
        ),
        (
            json!({"t": "create", "path": ".hidden"}),
            "bad-name",
            "hides it",
        ),
        (
            json!({"t": "create", "path": "../out"}),
            "bad-name",
            "means a folder",
        ),
        (json!({"t": "create", "path": ""}), "bad-name", "empty"),
        (
            json!({"t": "create-folder", "path": "sub"}),
            "exists",
            "already there",
        ),
        (
            json!({"t": "create-folder", "path": "x/trailing."}),
            "bad-name",
            "full stop",
        ),
        (
            json!({"t": "rename", "from": "nothing.md", "to": "x.md"}),
            "not-found",
            "not there",
        ),
        (
            json!({"t": "rename", "from": "a.md", "to": "sub/b"}),
            "exists",
            "already there",
        ),
        (
            json!({"t": "rename", "from": "a.md", "to": "a b|c"}),
            "bad-name",
            "Windows refuses",
        ),
        (
            json!({"t": "rename", "from": "sub", "to": "sub/inner"}),
            "bad-request",
            "into itself",
        ),
        (
            json!({"t": "rename", "from": "a.md", "to": "a"}),
            "bad-request",
            "the old one",
        ),
        (
            json!({"t": "rename", "from": ".panda", "to": "p"}),
            "bad-name",
            "hides it",
        ),
        (
            json!({"t": "remove", "path": "nothing.md"}),
            "not-found",
            "not there",
        ),
        (
            json!({"t": "remove", "path": ".panda/library.toml"}),
            "bad-name",
            "hides it",
        ),
        (json!({"t": "remove", "path": ""}), "bad-name", "empty"),
    ] {
        refused(&mut c, r, code, says).await;
    }
    // a rename of a note keeps it a note
    let a = c
        .request(json!({"t": "rename", "from": "a.md", "to": "notes/first"}))
        .await;
    assert_eq!(a["path"], "notes/first.md");
    moved(&mut other, "a.md", "notes/first.md").await;
    assert_eq!(
        std::fs::read(s.file("notes/first.md")).unwrap(),
        b"# Title\n\nSome text.\n"
    );
    // a folder, with what is in it
    let a = c
        .request(json!({"t": "rename", "from": "ideas", "to": "archive/ideas"}))
        .await;
    assert_eq!(a["path"], "archive/ideas");
    moved(&mut other, "ideas", "archive/ideas/2026/plan.md").await;
    // a removal: to the trash
    let a = c.request(json!({"t": "remove", "path": "archive"})).await;
    let trash = a["trash"].as_str().unwrap();
    assert!(
        trash.starts_with(".panda/trash/") && trash.ends_with("/archive"),
        "{a}"
    );
    assert_eq!(
        std::fs::read(s.file(&format!("{trash}/ideas/2026/plan.md"))).unwrap(),
        b"# Plan\n"
    );
    other.wait(|m| gone(m, "archive")).await;
    // the removed notes, newest first, never-opened ones too
    let r = c.request(json!({"t": "removals"})).await;
    let paths: Vec<&str> = r["removals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["archive/ideas/2026/plan.md"]);
    assert_eq!(r["removals"][0]["size"], 7);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rename_keeps_the_document_open_in_every_page_with_its_typing() {
    // a pause of a minute: the typing stays unsaved until the rename
    let s = start_with(Duration::from_secs(60), None).await;
    let mut a = Client::connect(&s).await;
    let mut b = Client::connect(&s).await;
    a.request(json!({"t": "open", "path": "sub/b.md"})).await;
    b.request(json!({"t": "open", "path": "sub/b.md"})).await;
    let r = a
        .request(json!({"t": "push", "path": "sub/b.md", "version": 0,
            "updates": [{"client": "a", "changes": insert(2, 2, "typed")}]}))
        .await;
    assert_eq!(r["accepted"], true);
    assert_eq!(std::fs::read(s.file("sub/b.md")).unwrap(), b"b\n");
    // the other page renames its folder
    let r = b
        .request(json!({"t": "rename", "from": "sub", "to": "moved/sub2"}))
        .await;
    assert_eq!(r["path"], "moved/sub2", "{r}");
    // saved first, then moved: the typing is in the file at its new place
    assert_eq!(
        std::fs::read(s.file("moved/sub2/b.md")).unwrap(),
        b"b\ntyped"
    );
    assert!(!s.file("sub").exists());
    for c in [&mut a, &mut b] {
        let m = c.event("renamed").await;
        assert_eq!(
            m,
            json!({"t": "renamed", "path": "sub/b.md", "to": "moved/sub2/b.md", "kind": "markdown"})
        );
    }
    // the preview again, under the new name (its folder is another; one of
    // the text before the typing may still come first)
    let r = a
        .wait(|m| m["t"] == "rendered" && m["path"] == "moved/sub2/b.md" && m["version"] == 1)
        .await;
    // with where its blocks came from: "b\ntyped" is one paragraph, lines
    // 1 to 2, then the end (kept, in a patch of that earlier one)
    let blocks = &r["blocks"].as_array().unwrap()[1..];
    match r.get("keep") {
        None => assert_eq!(blocks, [1, 1, 1, 0, 0]),
        Some(keep) => assert_eq!((blocks, keep), (&[json!(1), json!(1)][..], &json!([0, 1]))),
    }
    // still open, at the same version, under the new name
    let r = a
        .request(json!({"t": "push", "path": "moved/sub2/b.md", "version": 1,
            "updates": [{"client": "a", "changes": insert(7, 7, "!")}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    let u = b.wait(|m| m["t"] == "updates" && m["version"] == 1).await;
    assert_eq!(u["path"], "moved/sub2/b.md");
    // the old name is not followed any more
    let r = a
        .request(json!({"t": "pull", "path": "sub/b.md", "version": 0}))
        .await;
    assert_eq!(r["code"], "not-open");
    let r = a
        .request(json!({"t": "pull", "path": "moved/sub2/b.md", "version": 0}))
        .await;
    assert_eq!(r["updates"].as_array().unwrap().len(), 2);
    // its history goes back through the old name
    let v = b
        .request(json!({"t": "versions", "path": "moved/sub2/b.md"}))
        .await;
    assert_eq!(
        origins(&v),
        [
            pair("moved/sub2/b.md", "renamed"),
            pair("sub/b.md", "saved"),
            pair("sub/b.md", "opened")
        ]
    );
    let first = v["versions"][2]["n"].clone();
    let f = b
        .request(json!({"t": "fetch", "path": "moved/sub2/b.md", "n": first}))
        .await;
    assert_eq!(f["text"], "b\n");
    // a page that opens it now opens the same document
    let mut c = Client::connect(&s).await;
    let o = c
        .request(json!({"t": "open", "path": "moved/sub2/b.md"}))
        .await;
    assert_eq!(
        (o["version"].clone(), o["text"].clone()),
        (json!(2), json!("b\ntyped!"))
    );
    // leaving saves it at its new place
    for p in [&mut a, &mut b, &mut c] {
        p.request(json!({"t": "close", "path": "moved/sub2/b.md"}))
            .await;
    }
    let file = s.file("moved/sub2/b.md");
    let mut tries = 0;
    while std::fs::read(&file).unwrap() != b"b\ntyped!" {
        tries += 1;
        assert!(tries < 200, "not saved");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(!s.file("sub").exists(), "nothing written at the old place");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rename_that_changes_only_the_case() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "a.md"})).await;
    let r = c
        .request(json!({"t": "rename", "from": "a.md", "to": "A.md"}))
        .await;
    assert_eq!(r["path"], "A.md", "{r}");
    c.event("renamed").await;
    let names: Vec<String> = std::fs::read_dir(s.library.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.to_lowercase() == "a.md")
        .collect();
    assert_eq!(names, ["A.md"]);
    let r = c
        .request(json!({"t": "push", "path": "A.md", "version": 0,
            "updates": [{"client": "c", "changes": insert(20, 20, "!")}]}))
        .await;
    assert_eq!(r["accepted"], true);
    c.wait(|m| m["t"] == "saved" && m["path"] == "A.md").await;
    assert_eq!(
        std::fs::read(s.file("A.md")).unwrap(),
        b"# Title\n\nSome text.\n!"
    );
}

/// A path in a request is the name on disk exactly, byte for byte: another
/// case or Unicode normalization of an existing name is not found, on
/// every system. (Linux's file systems tell the names apart by
/// themselves; macOS's and Windows' answer for either spelling, so it is
/// there that this test fails without the rule.)
#[tokio::test(flavor = "multi_thread")]
async fn a_path_is_the_name_on_disk_exactly() {
    let s = start().await;
    // é composed (NFC) in one name, ï decomposed (NFD) in the other
    std::fs::write(s.file("caf\u{e9}.md"), "nfc\n").unwrap();
    std::fs::write(s.file("nai\u{308}ve.md"), "nfd\n").unwrap();
    let mut c = Client::connect(&s).await;
    let l = c.request(json!({"t": "list"})).await;
    let listed: Vec<&str> = l["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert!(listed.contains(&"caf\u{e9}.md"), "{listed:?}");
    assert!(listed.contains(&"nai\u{308}ve.md"), "{listed:?}");
    // a history for a.md, under its own name only
    append(&mut c, "a.md").await;
    for path in ["a.md", "caf\u{e9}.md", "nai\u{308}ve.md", "sub/b.md"] {
        let o = c.request(json!({"t": "open", "path": path})).await;
        assert_eq!(o["t"], "ok", "{path}: {o}");
    }
    for path in [
        "A.md",
        "a.MD",
        "SUB/b.md",
        "sub/B.md",
        "cafe\u{301}.md",
        "CAF\u{c9}.md",
        "na\u{ef}ve.md",
    ] {
        for r in [
            json!({"t": "open", "path": path}),
            json!({"t": "rename", "from": path, "to": "elsewhere.md"}),
            json!({"t": "remove", "path": path}),
        ] {
            refused(&mut c, r, "not-found", "").await;
        }
        // not a.md's history
        let v = c.request(json!({"t": "versions", "path": path})).await;
        assert_eq!(v["versions"], json!([]), "{path}: {v}");
    }
    for r in [
        json!({"t": "rename", "from": "SUB", "to": "other"}),
        json!({"t": "remove", "path": "Sub"}),
    ] {
        refused(&mut c, r, "not-found", "").await;
    }
    // a new name in a folder by another case is a new folder's name,
    // which differs from sub's only by case
    for r in [
        json!({"t": "create", "path": "SUB/x"}),
        json!({"t": "create-folder", "path": "Sub/y"}),
        json!({"t": "rename", "from": "a.md", "to": "SUB/a.md"}),
    ] {
        refused(&mut c, r, "bad-name", "only by case").await;
    }
    for (path, status) in [
        ("/library/img.svg", 200),
        ("/library/IMG.svg", 404),
        ("/library/SUB/b.md", 404),
    ] {
        assert_eq!(http_get(s.addr, path, &[]).await.0, status, "{path}");
    }
    // nothing moved, nothing made
    assert!(s.file("a.md").is_file() && s.file("sub/b.md").is_file());
    let names: Vec<String> = files_under(s.library.path())
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|p| !p.starts_with('.'))
        .collect();
    assert!(
        !names
            .iter()
            .any(|n| n.contains("elsewhere") || n.to_lowercase().starts_with("sub/x")),
        "{names:?}"
    );
}

/// Types a line at the end of `path` and waits for its save.
async fn append(c: &mut Client, path: &str) {
    let o = c.request(json!({"t": "open", "path": path})).await;
    let at = utf16_len(o["text"].as_str().unwrap());
    let r = c
        .request(json!({"t": "push", "path": path, "version": o["version"],
            "updates": [{"client": "c", "changes": insert(at, at, "more")}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    c.wait(|m| m["t"] == "saved" && m["path"] == path).await;
}

/// Another program renames an open note to another case. Its document is
/// gone from its old name, as on Linux, though macOS still answers for it;
/// the note opens under its new name, and an edit of the old document
/// never writes over it.
#[tokio::test(flavor = "multi_thread")]
async fn a_rename_to_another_case_by_another_program() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let o = c.request(json!({"t": "open", "path": "a.md"})).await;
    let text = o["text"].as_str().unwrap().to_string();
    std::fs::rename(s.file("a.md"), s.file("A.md")).unwrap();
    c.wait(|m| m["t"] == "removed" && m["path"] == "a.md").await;
    c.wait(|m| present(m, "A.md")).await;
    let l = c.request(json!({"t": "list"})).await;
    assert!(!l.to_string().contains("\"a.md\""), "{l}");
    let o = c.request(json!({"t": "open", "path": "A.md"})).await;
    assert_eq!(o["text"], text, "{o}");
    // typing in the old document: on Linux it makes a.md again; where
    // a.md answers for A.md it is refused; never written over A.md
    let at = utf16_len(&text);
    let r = c
        .request(json!({"t": "push", "path": "a.md", "version": 0,
            "updates": [{"client": "c", "changes": insert(at, at, "old")}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    c.wait(|m| {
        (m["t"] == "saved" && m["path"] == "a.md")
            || (m["t"] == "error" && m["message"].as_str().unwrap().contains("not saved"))
    })
    .await;
    assert_eq!(std::fs::read_to_string(s.file("A.md")).unwrap(), text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_saves_first_and_moves_everything_to_the_trash() {
    let s = start_with(Duration::from_secs(60), None).await;
    // a folder with a note, files that are not notes, a hidden file, an
    // empty folder
    let dir = s.file("project");
    std::fs::create_dir_all(dir.join("img")).unwrap();
    std::fs::create_dir_all(dir.join("empty")).unwrap();
    std::fs::write(dir.join("plan.md"), "plan\n").unwrap();
    std::fs::write(dir.join("never-opened.md"), "\u{feff}never\r\n").unwrap();
    std::fs::write(dir.join("img/dot.png"), [0u8, 159, 146, 150, 255, 0]).unwrap();
    std::fs::write(dir.join(".hidden"), "h").unwrap();
    let mut a = Client::connect(&s).await;
    let mut b = Client::connect(&s).await;
    a.request(json!({"t": "open", "path": "project/plan.md"}))
        .await;
    b.request(json!({"t": "open", "path": "project/plan.md"}))
        .await;
    a.request(json!({"t": "push", "path": "project/plan.md", "version": 0,
        "updates": [{"client": "a", "changes": insert(5, 5, "unsaved")}]}))
        .await;
    let r = b.request(json!({"t": "remove", "path": "project"})).await;
    let trash = r["trash"].as_str().unwrap().to_string();
    // every page that had it open hears where it went
    for c in [&mut a, &mut b] {
        let m = c.event("trashed").await;
        assert_eq!(m["path"], "project/plan.md");
        assert_eq!(m["trash"], format!("{trash}/plan.md"));
    }
    assert!(!dir.exists());
    // every byte, the typing saved first
    let t = s.file(&trash);
    assert_eq!(std::fs::read(t.join("plan.md")).unwrap(), b"plan\nunsaved");
    assert_eq!(
        std::fs::read(t.join("never-opened.md")).unwrap(),
        "\u{feff}never\r\n".as_bytes()
    );
    assert_eq!(
        std::fs::read(t.join("img/dot.png")).unwrap(),
        [0u8, 159, 146, 150, 255, 0]
    );
    assert_eq!(std::fs::read(t.join(".hidden")).unwrap(), b"h");
    assert!(t.join("empty").is_dir());
    // the document is closed
    let r = a
        .request(json!({"t": "push", "path": "project/plan.md", "version": 1,
            "updates": [{"client": "a", "changes": insert(12, 12, "x")}]}))
        .await;
    assert_eq!(r["code"], "not-open");
    let r = a
        .request(json!({"t": "open", "path": "project/plan.md"}))
        .await;
    assert_eq!(r["code"], "not-found");
    // the history has both notes' last bytes, the never-opened one too
    let v = a
        .request(json!({"t": "versions", "path": "project/plan.md"}))
        .await;
    assert_eq!(
        origins(&v)[..2],
        [
            pair("project/plan.md", "removed"),
            pair("project/plan.md", "saved")
        ]
    );
    let removals = a.request(json!({"t": "removals"})).await;
    let removals = removals["removals"].as_array().unwrap().clone();
    assert_eq!(removals.len(), 2);
    let never = removals
        .iter()
        .find(|r| r["path"] == "project/never-opened.md")
        .unwrap();
    let f = a
        .request(json!({"t": "fetch", "path": "project/never-opened.md", "n": never["n"]}))
        .await;
    assert_eq!(f["text"], "\u{feff}never\r\n");
    // restored: the file is made again with those bytes, folders too
    let r = a
        .request(json!({"t": "restore", "path": "project/never-opened.md", "n": never["n"]}))
        .await;
    assert_eq!(r["t"], "ok", "{r}");
    assert_eq!(
        std::fs::read(s.file("project/never-opened.md")).unwrap(),
        "\u{feff}never\r\n".as_bytes()
    );
    b.wait(|m| present(m, "project/never-opened.md")).await;
    let v = a
        .request(json!({"t": "versions", "path": "project/never-opened.md"}))
        .await;
    assert_eq!(
        origins(&v),
        [
            pair("project/never-opened.md", "restored"),
            pair("project/never-opened.md", "removed")
        ]
    );
    let removals = a.request(json!({"t": "removals"})).await;
    assert_eq!(removals["removals"].as_array().unwrap().len(), 1);
    // a restore where the file is: refused (open it to restore)
    let r = a
        .request(json!({"t": "restore", "path": "project/never-opened.md", "n": never["n"]}))
        .await;
    assert_eq!(r["code"], "not-open");
    // a note made again at a removed note's path is a new note, whose
    // text is its own (no journal of the old one is replayed)
    a.request(json!({"t": "create", "path": "project/plan", "text": "new\n"}))
        .await;
    let o = a
        .request(json!({"t": "open", "path": "project/plan.md"}))
        .await;
    assert_eq!(o["text"], "new\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_watcher_does_not_take_the_cores_operations_for_changes_from_outside() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "a.md"})).await;
    c.request(json!({"t": "open", "path": "sub/b.md"})).await;
    c.request(json!({"t": "rename", "from": "a.md", "to": "x/y/a.md"}))
        .await;
    c.request(json!({"t": "rename", "from": "sub", "to": "other"}))
        .await;
    c.request(json!({"t": "rename", "from": "other/b.md", "to": "other/B.md"}))
        .await;
    c.request(json!({"t": "remove", "path": "crlf.md"})).await;
    // the watcher's events come and go
    tokio::time::sleep(Duration::from_millis(500)).await;
    c.request(json!({"t": "list"})).await;
    for m in &c.pending {
        assert!(m["t"] != "removed" && m["t"] != "conflict", "{m}");
        assert!(
            !(m["t"] == "updates" && m["updates"][0]["client"] == "disk"),
            "{m}"
        );
    }
    for path in ["x/y/a.md", "other/B.md"] {
        let v = c.request(json!({"t": "versions", "path": path})).await;
        assert!(!v.to_string().contains("\"disk\""), "{v}");
        // still open and following its file
        let o = c.request(json!({"t": "open", "path": path})).await;
        assert_eq!(o["t"], "ok");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_changed_on_disk_meanwhile_refuses_the_operation() {
    // not watched: the change is found only when the operation reads the
    // file
    let s = start_full(Duration::from_millis(50), None, None, false).await;
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "a.md"})).await;
    std::fs::write(s.file("a.md"), "changed by another program\n").unwrap();
    refused(
        &mut c,
        json!({"t": "rename", "from": "a.md", "to": "b.md"}),
        "changed",
        "changed on disk",
    )
    .await;
    // the page has the new text, the file is where it was
    let u = c
        .wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
        .await;
    assert_eq!(u["path"], "a.md");
    assert!(s.file("a.md").is_file() && !s.file("b.md").exists());
    std::fs::write(s.file("a.md"), "again\n").unwrap();
    refused(
        &mut c,
        json!({"t": "remove", "path": "a.md"}),
        "changed",
        "changed on disk",
    )
    .await;
    assert!(s.file("a.md").is_file());
    // now that the page has seen it, the operation goes through
    let r = c.request(json!({"t": "remove", "path": "a.md"})).await;
    assert_eq!(
        std::fs::read(s.file(r["trash"].as_str().unwrap())).unwrap(),
        b"again\n"
    );
    // an open document whose file another program removed holds its name
    c.request(json!({"t": "open", "path": "sub/b.md"})).await;
    std::fs::remove_file(s.file("sub/b.md")).unwrap();
    // (no watcher: opening again notices it)
    c.request(json!({"t": "open", "path": "sub/b.md"})).await;
    refused(
        &mut c,
        json!({"t": "create", "path": "sub/b"}),
        "exists",
        "open in a page",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_after_a_rename_replays_the_journal_at_the_new_name() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("a.md"), "ab\n").unwrap();
    let (mut child, addr) = spawn_server(library.path(), data.path(), 0);
    let mut c = Client::connect_to(addr).await;
    c.request(json!({"t": "open", "path": "a.md"})).await;
    c.request(json!({"t": "rename", "from": "a.md", "to": "n/a2.md"}))
        .await;
    // typed after the rename, acknowledged, not yet saved
    for v in 0..3u64 {
        let r = c
            .request(json!({"t": "push", "path": "n/a2.md", "version": v,
                "updates": [{"client": "c", "changes": insert(3 + v as usize, 0, "x")}]}))
            .await;
        assert_eq!(r["accepted"], true);
    }
    child.kill();
    let (mut child, addr) = spawn_server(library.path(), data.path(), 0);
    let mut c = Client::connect_to(addr).await;
    let o = c.request(json!({"t": "open", "path": "n/a2.md"})).await;
    assert_eq!(
        (o["version"].clone(), o["text"].clone()),
        (json!(3), json!("xxxab\n"))
    );
    let len = utf16_len("xxxab\n");
    let r = c
        .request(json!({"t": "push", "path": "n/a2.md", "version": 3,
            "updates": [{"client": "c", "changes": insert(len, len, "!")}]}))
        .await;
    assert_eq!(r["accepted"], true);
    child.kill();
}

/// `duplicate`'s answer, which is a path made.
async fn duplicated(c: &mut Client, path: &str) -> String {
    let a = c.request(json!({"t": "duplicate", "path": path})).await;
    assert_eq!(a["t"], "ok", "{path}: {a}");
    a["path"].as_str().unwrap().to_string()
}

/// Every file under `dir`, hidden ones too, but Panda's own folder.
fn names_under(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = files_under(dir)
        .iter()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .filter(|p| !p.starts_with(".panda"))
        .collect();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_duplicated_beside_itself_byte_for_byte() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let mut other = Client::connect(&s).await;
    let bytes = |rel: &str| std::fs::read(s.file(rel)).unwrap();

    assert_eq!(duplicated(&mut c, "a.md").await, "a copy.md");
    other.wait(|m| present(m, "a copy.md")).await;
    assert_eq!(duplicated(&mut c, "a.md").await, "a copy 2.md");
    // a copy's copy counts on
    assert_eq!(duplicated(&mut c, "a copy.md").await, "a copy 3.md");
    for copy in ["a copy.md", "a copy 2.md", "a copy 3.md"] {
        assert_eq!(bytes(copy), bytes("a.md"), "{copy}");
    }
    // as on the disk: line endings, a mark at the start, bytes that are no
    // UTF-8
    std::fs::write(s.file("sub/mixed.md"), "\u{feff}one\r\ntwo\nthree").unwrap();
    for (from, to) in [
        ("crlf.md", "crlf copy.md"),
        ("latin1.md", "latin1 copy.md"),
        ("sub/mixed.md", "sub/mixed copy.md"),
    ] {
        assert_eq!(duplicated(&mut c, from).await, to);
        assert_eq!(bytes(to), bytes(from), "{from}");
    }
    // other kinds: a table, a file that only its whole name says is text
    std::fs::write(s.file("t.csv"), "a,b\r\n").unwrap();
    std::fs::write(s.file("Makefile"), "all:\n").unwrap();
    assert_eq!(duplicated(&mut c, "t.csv").await, "t copy.csv");
    assert_eq!(duplicated(&mut c, "Makefile").await, "Makefile copy.txt");
    assert_eq!(
        duplicated(&mut c, "Makefile copy.txt").await,
        "Makefile copy 2.txt"
    );
    assert_eq!(bytes("Makefile copy.txt"), b"all:\n");
    let l = c.request(json!({"t": "list"})).await;
    assert!(l.to_string().contains("\"Makefile copy.txt\""), "{l}");

    // the copy opens, with a history of its own that begins with it
    let o = c.request(json!({"t": "open", "path": "a copy.md"})).await;
    assert_eq!(o["t"], "ok", "{o}");
    let v = c
        .request(json!({"t": "versions", "path": "a copy.md"}))
        .await;
    assert_eq!(origins(&v), [pair("a copy.md", "saved")], "{v}");

    // nothing else was left: no temporary
    assert!(
        !names_under(s.library.path())
            .iter()
            .any(|n| n.contains(".panda-"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_duplicate_saves_what_is_typed_first() {
    let s = start_with(Duration::from_secs(60), None).await;
    let mut c = Client::connect(&s).await;
    let o = c.request(json!({"t": "open", "path": "a.md"})).await;
    let at = utf16_len(o["text"].as_str().unwrap());
    let r = c
        .request(json!({"t": "push", "path": "a.md", "version": o["version"],
            "updates": [{"client": "c", "changes": insert(at, at, "typed")}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    assert_eq!(duplicated(&mut c, "a.md").await, "a copy.md");
    let text = std::fs::read_to_string(s.file("a copy.md")).unwrap();
    assert!(text.ends_with("typed"), "{text:?}");
    assert_eq!(std::fs::read_to_string(s.file("a.md")).unwrap(), text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_duplicate_is_never_over_anything_and_stays_in_the_library() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("o.md"), "outside\n").unwrap();
    std::fs::create_dir(s.file("folder.md")).unwrap();
    // names taken: in another case, by a folder, by a link to nowhere
    std::fs::write(s.file("A Copy.md"), "mine\n").unwrap();
    std::fs::create_dir(s.file("a copy 2.md")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path().join("gone.md"), s.file("a copy 3.md")).unwrap();
    #[cfg(not(unix))]
    std::fs::write(s.file("a copy 3.md"), "").unwrap();
    assert_eq!(duplicated(&mut c, "a.md").await, "a copy 4.md");
    assert_eq!(
        std::fs::read_to_string(s.file("A Copy.md")).unwrap(),
        "mine\n"
    );
    assert!(!outside.path().join("gone.md").exists());

    // two pages at once: two copies
    let mut other = Client::connect(&s).await;
    let (x, y) = tokio::join!(
        duplicated(&mut c, "sub/b.md"),
        duplicated(&mut other, "sub/b.md")
    );
    let mut both = [x, y];
    both.sort();
    assert_eq!(both, ["sub/b copy 2.md", "sub/b copy.md"]);

    for (path, code) in [
        ("folder.md", "not-found"),
        ("sub", "not-found"),
        ("nothing.md", "not-found"),
        ("../o.md", "outside-library"),
        (".panda/library.toml", "outside-library"),
    ] {
        let a = c.request(json!({"t": "duplicate", "path": path})).await;
        assert_eq!(a["t"], "error", "{path}: {a}");
        assert_eq!(a["code"], code, "{path}: {a}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        symlink(outside.path().join("o.md"), s.file("out.md")).unwrap();
        symlink(outside.path(), s.file("away")).unwrap();
        for path in ["out.md", "away/o.md"] {
            refused(
                &mut c,
                json!({"t": "duplicate", "path": path}),
                "outside-library",
                "",
            )
            .await;
        }
        assert_eq!(names_under(outside.path()), ["o.md"]);
        // a link to a file of the library: its text, as a file of its own
        symlink("crlf.md", s.file("link.md")).unwrap();
        assert_eq!(duplicated(&mut c, "link.md").await, "link copy.md");
        let meta = std::fs::symlink_metadata(s.file("link copy.md")).unwrap();
        assert!(meta.is_file());
        assert_eq!(
            std::fs::read(s.file("link copy.md")).unwrap(),
            b"one\r\ntwo\r\n"
        );
        // the file's own permissions
        std::fs::write(s.file("private.md"), "p\n").unwrap();
        std::fs::set_permissions(s.file("private.md"), std::fs::Permissions::from_mode(0o400))
            .unwrap();
        assert_eq!(duplicated(&mut c, "private.md").await, "private copy.md");
        let meta = std::fs::metadata(s.file("private copy.md")).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o400);
    }
}

/// A name as long as the system takes is cut to make room for " copy"; a
/// file over the cap of what is read is copied all the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_name_and_a_large_file_are_duplicated() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let long = format!("{}.md", "é".repeat(126));
    assert_eq!(long.len(), 255);
    std::fs::write(s.file(&long), "long\n").unwrap();
    for number in ["", " 2"] {
        let copy = duplicated(&mut c, &long).await;
        assert!(copy.len() <= 255, "{copy}");
        assert!(copy.ends_with(&format!("é copy{number}.md")), "{copy}");
        assert_eq!(std::fs::read_to_string(s.file(&copy)).unwrap(), "long\n");
    }

    let large = vec![b'x'; (panda_core::library::FILE_MAX + 7) as usize];
    std::fs::write(s.file("large.md"), &large).unwrap();
    assert_eq!(duplicated(&mut c, "large.md").await, "large copy.md");
    assert_eq!(std::fs::read(s.file("large copy.md")).unwrap(), large);
    let v = c
        .request(json!({"t": "versions", "path": "large copy.md"}))
        .await;
    assert_eq!(v["versions"], json!([]), "{v}");
}
