//! Integrity rule 6: a file changed on disk by something else is noticed.
//! Written, replaced by a rename, removed, renamed, by this test (another
//! "program"), while the file is open, with and without unsaved edits; and
//! the core's own saves are not taken for changes from outside.

mod common;

use std::time::Duration;

use common::*;
use serde_json::{Value, json};

/// The text a client's `updates` events lead to, from `text`.
fn apply(text: &str, event: &Value) -> String {
    let mut doc = panda_core::Document::load(text.as_bytes()).unwrap();
    let updates: Vec<panda_core::Update> =
        serde_json::from_value(event["updates"].clone()).unwrap();
    doc.push(0, updates).unwrap();
    doc.text()
}

fn from_disk(m: &Value) -> bool {
    m["t"] == "updates" && m["updates"][0]["client"] == "disk"
}

/// Replaces the file by writing another and renaming it over (as many
/// editors and sync services do).
fn replace(path: &std::path::Path, bytes: &[u8]) {
    let tmp = path.with_file_name("other-program.tmp");
    std::fs::write(&tmp, bytes).unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn with_no_unsaved_edits_the_document_follows_the_disk() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "a.md"})).await;
    let text = "# Title\n\nSome text.\n";
    // written in place
    std::fs::write(s.file("a.md"), "# Title\n\nOther text.\n").unwrap();
    let u = c.wait(from_disk).await;
    assert_eq!(u["version"], 0);
    // only the line that changed is replaced, and of it only what changed
    // (since 2026-12-01): the rest keeps its place
    assert_eq!(u["updates"][0]["changes"], json!([9, [4, "Other"], 7]));
    let text2 = apply(text, &u);
    assert_eq!(text2, "# Title\n\nOther text.\n");
    // the pages hear that this version is the file's
    c.wait(|m| m["t"] == "saved" && m["version"] == 1).await;
    let r = c.wait(|m| m["t"] == "rendered" && m["version"] == 1).await;
    assert!(r["html"].as_str().unwrap().contains("Other text."));
    // replaced by a rename, with other line endings: followed exactly
    replace(&s.file("a.md"), b"# Title\r\n\r\nThird.\r\n");
    let u = c.wait(from_disk).await;
    assert_eq!(apply(&text2, &u), "# Title\n\nThird.\n");
    // an edit now keeps the file's new line endings
    c.request(json!({"t": "push", "path": "a.md", "version": 2,
        "updates": [{"client": "c", "changes": insert(16, 16, "x")}]}))
        .await;
    c.wait(|m| m["t"] == "saved" && m["version"] == 3).await;
    assert_eq!(
        std::fs::read(s.file("a.md")).unwrap(),
        b"# Title\r\n\r\nThird.\r\nx"
    );
    // the history has the disk's versions
    let v = c.request(json!({"t": "versions", "path": "a.md"})).await;
    let origins: Vec<&str> = v["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["origin"].as_str().unwrap())
        .collect();
    assert_eq!(origins, ["saved", "disk", "disk", "opened"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cores_own_saves_are_not_changes_from_outside() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "sub/b.md"})).await;
    for v in 0..20u64 {
        // "b\n" and a "y" for each update before
        let len = 2 + v as usize;
        c.request(json!({"t": "push", "path": "sub/b.md", "version": v,
            "updates": [{"client": "c", "changes": insert(len, 0, "y")}]}))
            .await;
        // a pause now and then, so that saves happen between edits
        if v % 5 == 4 {
            c.wait(|m| m["t"] == "saved" && m["version"] == v + 1).await;
        }
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    // drain what came: nothing from the disk
    let pull = c
        .request(json!({"t": "pull", "path": "sub/b.md", "version": 0}))
        .await;
    let clients: Vec<&str> = pull["updates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["client"].as_str().unwrap())
        .collect();
    assert_eq!(clients.len(), 20);
    assert!(clients.iter().all(|c| *c == "c"), "{clients:?}");
    assert!(!c.pending.iter().any(from_disk));
}

/// Another program empties the file and takes its time to write its text (a
/// copy over a network), as a save here comes due: the save waits, since the
/// text would go into a file that the save has replaced (rule 6).
#[tokio::test(flavor = "multi_thread")]
async fn a_file_being_written_in_place_is_not_saved_over() {
    use std::io::Write;
    let s = start().await;
    std::fs::write(s.file("m.md"), "one\n").unwrap();
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "m.md"})).await;
    c.request(json!({"t": "push", "path": "m.md", "version": 0,
        "updates": [{"client": "c", "changes": [[3, "ours"], 1]}]}))
        .await;
    let mut other = std::fs::File::create(s.file("m.md")).unwrap();
    c.wait(|m| m["t"] == "conflict").await;
    // half of it, and the rest: each after many times a save's pause
    for part in ["the", "irs\n"] {
        tokio::time::sleep(Duration::from_millis(600)).await;
        other.write_all(part.as_bytes()).unwrap();
    }
    drop(other);
    // both are there in the end: ours in the file, theirs whole beside it
    let holds = |text: &str, copy: bool| {
        std::fs::read_dir(s.library.path()).unwrap().any(|e| {
            let e = e.unwrap();
            let name = e.file_name().into_string().unwrap();
            (if copy {
                name.contains("(conflict ")
            } else {
                name == "m.md"
            }) && std::fs::read(e.path()).is_ok_and(|b| b == text.as_bytes())
        })
    };
    let mut tries = 0;
    while !(holds("ours\n", false) && holds("theirs\n", true)) {
        tries += 1;
        assert!(tries < 200, "a text is lost");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn with_unsaved_edits_the_two_are_merged() {
    // a pause of a minute: the edit stays unsaved
    let s = start_with(Duration::from_secs(60), None).await;
    let mut c = Client::connect(&s).await;
    std::fs::write(s.file("m.md"), "one\ntwo\nthree\nfour\n").unwrap();
    c.request(json!({"t": "open", "path": "m.md"})).await;
    // ours: the first line
    c.request(json!({"t": "push", "path": "m.md", "version": 0,
        "updates": [{"client": "c", "changes": [[3, "ONE"], 16]}]}))
        .await;
    // theirs: the last
    std::fs::write(s.file("m.md"), "one\ntwo\nthree\nFOUR\n").unwrap();
    let u = c.wait(from_disk).await;
    assert_eq!(u["version"], 1);
    assert_eq!(
        apply("ONE\ntwo\nthree\nfour\n", &u),
        "ONE\ntwo\nthree\nFOUR\n"
    );
    // no conflict, nothing beside it
    let names: Vec<_> = std::fs::read_dir(s.library.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.contains("conflict"))
        .collect();
    assert!(names.is_empty(), "{names:?}");
    // the merge is unsaved; leaving saves it
    c.request(json!({"t": "close", "path": "m.md"})).await;
    let mut tries = 0;
    while std::fs::read_to_string(s.file("m.md")).unwrap() != "ONE\ntwo\nthree\nFOUR\n" {
        tries += 1;
        assert!(tries < 200, "not saved");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let mut c = Client::connect(&s).await;
    let v = c.request(json!({"t": "versions", "path": "m.md"})).await;
    let origins: Vec<&str> = v["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["origin"].as_str().unwrap())
        .collect();
    assert_eq!(origins, ["merged", "disk", "opened"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conflict_keeps_both_texts() {
    let s = start_with(Duration::from_secs(60), None).await;
    let mut c = Client::connect(&s).await;
    std::fs::write(s.file("m.md"), "one\ntwo\n").unwrap();
    c.request(json!({"t": "open", "path": "m.md"})).await;
    c.request(json!({"t": "push", "path": "m.md", "version": 0,
        "updates": [{"client": "c", "changes": [[3, "ours"], 5]}]}))
        .await;
    let theirs = b"theirs\r\ntwo\r\n";
    replace(&s.file("m.md"), theirs);
    let conflict = c.wait(|m| m["t"] == "conflict").await;
    assert_eq!(conflict["path"], "m.md");
    let copy = conflict["copy"].as_str().unwrap();
    assert!(
        copy.starts_with("m (conflict ") && copy.ends_with(").md"),
        "{copy}"
    );
    // the file's text, whole, in the second file
    assert_eq!(std::fs::read(s.file(copy)).unwrap(), theirs);
    // the document kept its own (and takes the file's line endings)
    let pull = c
        .request(json!({"t": "pull", "path": "m.md", "version": 0}))
        .await;
    let mut doc = panda_core::Document::load(b"one\ntwo\n").unwrap();
    let ups: Vec<panda_core::Update> = serde_json::from_value(pull["updates"].clone()).unwrap();
    doc.push(0, ups).unwrap();
    assert_eq!(doc.text(), "ours\ntwo\n");
    c.request(json!({"t": "close", "path": "m.md"})).await;
    let mut tries = 0;
    while std::fs::read(s.file("m.md")).unwrap() != b"ours\r\ntwo\r\n" {
        tries += 1;
        assert!(tries < 200, "not saved");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    // and the copy reached the list of every page
    let list = c.request(json!({"t": "list"})).await;
    assert!(
        list["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["path"] == copy)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn removed_stays_open_and_the_next_edit_writes_it_again() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "sub/b.md"})).await;
    std::fs::remove_file(s.file("sub/b.md")).unwrap();
    let r = c.wait(|m| m["t"] == "removed").await;
    assert_eq!(r["path"], "sub/b.md");
    let f = c.wait(|m| m["t"] == "files").await;
    assert_eq!(f["gone"], json!(["sub/b.md"]));
    // still open: an edit is accepted and writes the file again
    let a = c
        .request(json!({"t": "push", "path": "sub/b.md", "version": 0,
            "updates": [{"client": "c", "changes": insert(2, 2, "again")}]}))
        .await;
    assert_eq!(a["accepted"], true);
    c.wait(|m| m["t"] == "saved" && m["version"] == 1).await;
    assert_eq!(
        std::fs::read_to_string(s.file("sub/b.md")).unwrap(),
        "b\nagain"
    );
    // its whole folder removed: made again too
    std::fs::remove_dir_all(s.file("sub")).unwrap();
    c.wait(|m| m["t"] == "removed").await;
    c.request(json!({"t": "push", "path": "sub/b.md", "version": 1,
        "updates": [{"client": "c", "changes": insert(7, 7, "!")}]}))
        .await;
    c.wait(|m| m["t"] == "saved" && m["version"] == 2).await;
    assert_eq!(
        std::fs::read_to_string(s.file("sub/b.md")).unwrap(),
        "b\nagain!"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn files_made_removed_and_renamed_reach_every_page() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let mut other = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "a.md"})).await;
    std::fs::write(s.file("new.md"), "new\n").unwrap();
    let f = other
        .wait(|m| {
            m["t"] == "files"
                && m["present"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["path"] == "new.md")
        })
        .await;
    assert_eq!(f["present"][0]["size"], 4);
    // the open file renamed: removed for its page, and a new name for all
    std::fs::rename(s.file("a.md"), s.file("renamed.md")).unwrap();
    c.wait(|m| m["t"] == "removed" && m["path"] == "a.md").await;
    let f = other
        .wait(|m| m["t"] == "files" && m["gone"].as_array().unwrap().iter().any(|g| g == "a.md"))
        .await;
    assert_eq!(f["present"][0]["path"], "renamed.md");
    // a folder renamed: the old name is gone (with what was under it)
    std::fs::rename(s.file("sub"), s.file("moved")).unwrap();
    let f = other
        .wait(|m| m["t"] == "files" && m["gone"].as_array().unwrap().iter().any(|g| g == "sub"))
        .await;
    assert!(
        f["present"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["path"] == "moved/b.md"),
        "{f}"
    );
    // hidden files are not news
    std::fs::write(s.file(".hidden.md"), "h").unwrap();
    std::fs::write(s.file("visible.md"), "v").unwrap();
    let f = other
        .wait(|m| {
            m["t"] == "files"
                && m["present"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["path"] == "visible.md")
        })
        .await;
    assert!(!f.to_string().contains(".hidden.md"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_lost_its_versions_merges_its_text() {
    let s = start_with(Duration::from_secs(60), None).await;
    let mut c = Client::connect(&s).await;
    std::fs::write(s.file("m.md"), "one\ntwo\nthree\n").unwrap();
    c.request(json!({"t": "open", "path": "m.md"})).await;
    // the core's text moved on: the first line
    c.request(json!({"t": "push", "path": "m.md", "version": 0,
        "updates": [{"client": "x", "changes": [[3, "ONE"], 11]}]}))
        .await;
    // a page whose text grew from "one\ntwo\nthree\n" changed the last line
    let m = c
        .request(json!({"t": "merge", "path": "m.md",
            "base": "one\ntwo\nthree\n", "text": "one\ntwo\nTHREE\n"}))
        .await;
    assert_eq!(m["clean"], true);
    assert!(m["copy"].is_null());
    let u = c
        .wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "merge")
        .await;
    assert_eq!(apply("ONE\ntwo\nthree\n", &u), "ONE\ntwo\nTHREE\n");
    // the same line: the page's text is kept whole beside
    let m = c
        .request(json!({"t": "merge", "path": "m.md",
            "base": "one\ntwo\nthree\n", "text": "uno\ntwo\nthree\n"}))
        .await;
    assert_eq!(m["clean"], false);
    let copy = m["copy"].as_str().unwrap();
    assert_eq!(
        std::fs::read_to_string(s.file(copy)).unwrap(),
        "uno\ntwo\nthree\n"
    );
    let e = c
        .request(json!({"t": "merge", "path": "m.md", "base": "a\r\n", "text": "b"}))
        .await;
    assert_eq!(e["code"], "bad-request");
}

#[tokio::test(flavor = "multi_thread")]
async fn where_watching_does_not_work_opening_checks_the_file() {
    let s = start_full(Duration::from_millis(50), None, None, false).await;
    let mut a = Client::connect(&s).await;
    a.request(json!({"t": "open", "path": "a.md"})).await;
    std::fs::write(s.file("a.md"), "# Title\n\nChanged while nobody watched.\n").unwrap();
    // nothing notices until a page opens the file (or returns to it)
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut b = Client::connect(&s).await;
    let open = b.request(json!({"t": "open", "path": "a.md"})).await;
    assert_eq!(open["text"], "# Title\n\nChanged while nobody watched.\n");
    assert_eq!(open["version"], 1);
    let u = a.wait(from_disk).await;
    assert_eq!(u["version"], 0);
}

/// Rule 7 at every read and write: a
/// note's folder swapped for a symbolic link to a folder outside the library
/// after the note was opened. The next save writes nothing there and reads
/// nothing from there; the page is told, and keeps its text.
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_swapped_for_a_link_out_of_the_library_is_not_written_through() {
    let s = start().await;
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("b.md"), "secret\n").unwrap();
    let mut c = Client::connect(&s).await;
    let open = c.request(json!({"t": "open", "path": "sub/b.md"})).await;
    assert_eq!(open["text"], "b\n");
    // another program swaps `sub` for a link out
    std::fs::rename(s.file("sub"), s.file("sub-was")).unwrap();
    test_system::symlink(outside.path(), s.file("sub"));
    let pushed = c
        .request(json!({"t": "push", "path": "sub/b.md", "version": 0,
            "updates": [{"client": "c", "changes": insert(2, 0, "typed ")}]}))
        .await;
    assert_eq!(pushed["t"], "ok", "{pushed}");
    let e = c.wait(|m| m["t"] == "error" && m.get("id").is_none()).await;
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("no longer inside the library"),
        "{e}"
    );
    // nothing written outside, nothing read from there
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut names: Vec<_> = std::fs::read_dir(outside.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["b.md"]);
    assert_eq!(
        std::fs::read(outside.path().join("b.md")).unwrap(),
        b"secret\n"
    );
    assert!(
        c.pending.iter().all(|m| !m.to_string().contains("secret")),
        "{:?}",
        c.pending
    );
    assert_eq!(std::fs::read(s.file("sub-was/b.md")).unwrap(), b"b\n");
}
