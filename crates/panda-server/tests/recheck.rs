//! The check on return and the changes a window reports (DESIGN, "The iOS
//! application": iOS's kqueue is not used; the application checks the
//! library when it comes back on the screen, and its file presenter
//! reports what it hears). Here on a server that does not watch, so that
//! only the check or the report can have seen a change.

mod common;

use std::time::Duration;

use common::*;
use panda_server::docs::Rechecked;
use serde_json::{Value, json};

/// The check, off the runtime's threads as the application calls it.
async fn recheck(s: &Server) -> Rechecked {
    let state = s.state.clone();
    tokio::task::spawn_blocking(move || state.docs.recheck())
        .await
        .unwrap()
}

/// The text of `path` as the server has it now.
async fn text(c: &mut Client, path: &str) -> String {
    let o = c.request(json!({"t": "open", "path": path})).await;
    o["text"].as_str().unwrap().to_string()
}

/// Whether a `files` message comes within half a second.
async fn files_within(c: &mut Client) -> Option<Value> {
    tokio::time::timeout(Duration::from_millis(500), c.event("files"))
        .await
        .ok()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_open_note_changed_while_away_is_seen_on_return() {
    let s = start_full(Duration::from_millis(50), None, None, false).await;
    let mut c = Client::connect(&s).await;
    let o = c.request(json!({"t": "open", "path": "a.md"})).await;
    let v = o["version"].as_u64().unwrap();
    // typed, and saved: the file replaced by a rename (once a
    // fault: kqueue lost the note there)
    let p = c
        .request(json!({"t": "push", "path": "a.md", "version": v,
            "updates": [{"client": "c", "changes": insert(20, 0, "Typed. ")}]}))
        .await;
    assert_eq!(p["accepted"], true);
    c.saved_after(v).await;
    // another program adds a line; nothing watches
    let mut on_disk = std::fs::read_to_string(s.file("a.md")).unwrap();
    on_disk.push_str("From elsewhere.\n");
    std::fs::write(s.file("a.md"), &on_disk).unwrap();
    let r = recheck(&s).await;
    assert_eq!((r.open, r.changed), (1, 1), "{r:?}");
    // (no page asked for the list: nothing walked)
    assert_eq!(r.files, 0);
    let u = c
        .wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
        .await;
    assert_eq!(u["path"], "a.md");
    assert_eq!(
        text(&mut c, "a.md").await,
        "Typed. # Title\n\nSome text.\nFrom elsewhere.\n"
    );
    // again: nothing changed, nothing read
    let r = recheck(&s).await;
    assert_eq!((r.open, r.changed), (1, 0), "{r:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn typing_not_yet_saved_is_merged_with_a_change_made_while_away() {
    // a save far off: what was typed is in the journal only when the other
    // program writes
    let s = start_full(Duration::from_secs(30), None, None, false).await;
    let mut c = Client::connect(&s).await;
    let o = c.request(json!({"t": "open", "path": "a.md"})).await;
    let v = o["version"].as_u64().unwrap();
    let p = c
        .request(json!({"t": "push", "path": "a.md", "version": v,
            "updates": [{"client": "c", "changes": insert(20, 0, "Typed. ")}]}))
        .await;
    assert_eq!(p["accepted"], true);
    std::fs::write(s.file("a.md"), "# Title\n\nSome text.\nFrom elsewhere.\n").unwrap();
    let r = recheck(&s).await;
    assert_eq!(r.changed, 1, "{r:?}");
    let t = text(&mut c, "a.md").await;
    assert_eq!(t, "Typed. # Title\n\nSome text.\nFrom elsewhere.\n");
    // and the file gets it at the next save
    s.state.docs.flush_all();
    assert_eq!(std::fs::read_to_string(s.file("a.md")).unwrap(), t);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_is_current_on_return() {
    let s = start_full(Duration::from_millis(50), None, None, false).await;
    let mut c = Client::connect(&s).await;
    let l = c.request(json!({"t": "list"})).await;
    let listed = l["files"].as_array().unwrap().len();
    // made, removed, a folder made with a note in it, a folder removed
    std::fs::write(s.file("new.md"), "new\n").unwrap();
    std::fs::remove_file(s.file("crlf.md")).unwrap();
    std::fs::create_dir(s.file("more")).unwrap();
    std::fs::write(s.file("more/c.md"), "c\n").unwrap();
    std::fs::remove_dir_all(s.file("sub")).unwrap();
    // (hidden: not listed)
    std::fs::write(s.file(".hidden.md"), "h\n").unwrap();
    let r = recheck(&s).await;
    assert_eq!(r.files, listed + 2 - 2, "{r:?}");
    assert_eq!((r.came, r.went), (3, 3), "{r:?}");
    let f = c.event("files").await;
    let paths = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|e| {
                e.as_str()
                    .map_or_else(|| e["path"].as_str().unwrap().to_string(), str::to_string)
            })
            .collect()
    };
    assert_eq!(paths(&f["present"]), ["more/c.md", "new.md"]);
    assert_eq!(paths(&f["gone"]), ["crlf.md", "sub", "sub/b.md"]);
    assert_eq!(paths(&f["folders"]), ["more"]);
    // the list the page asks for again is what it now has
    let l = c.request(json!({"t": "list"})).await;
    assert_eq!(l["files"].as_array().unwrap().len(), r.files);
    // nothing new: nothing said
    let r = recheck(&s).await;
    assert_eq!((r.came, r.went), (0, 0), "{r:?}");
    assert!(files_within(&mut c).await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_pages_did_meanwhile_is_not_said_again() {
    let s = start_full(Duration::from_millis(50), None, None, false).await;
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "list"})).await;
    // a page makes a note and removes another: the pages are told then
    let made = c
        .request(json!({"t": "create", "path": "made.md", "text": ""}))
        .await;
    assert_eq!(made["path"], "made.md");
    c.event("files").await;
    c.request(json!({"t": "remove", "path": "latin1.md"})).await;
    // then another program removes the note made (never listed by a
    // `list`): it is said to be gone
    std::fs::remove_file(s.file("made.md")).unwrap();
    let r = recheck(&s).await;
    assert_eq!((r.came, r.went), (0, 1), "{r:?}");
    let f = c
        .wait(|m| m["t"] == "files" && m["gone"] == json!(["made.md"]))
        .await;
    assert_eq!(f["present"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reported_change_reaches_the_open_note_and_the_list() {
    let s = start_full(Duration::from_millis(50), None, None, false).await;
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "a.md"})).await;
    std::fs::write(s.file("a.md"), "changed by another program\n").unwrap();
    std::fs::write(s.file("b.md"), "made by another program\n").unwrap();
    // as the iOS application's file presenter hears of them, by the
    // library's real path (`Running::changed` sees to that; a Mac's
    // temporary folder is reached through a link)
    let real = |name| panda_core::paths::real(&s.file("")).unwrap().join(name);
    let (state, paths) = (s.state.clone(), vec![real("a.md"), real("b.md")]);
    tokio::task::spawn_blocking(move || state.report(paths))
        .await
        .unwrap();
    c.wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
        .await;
    assert_eq!(text(&mut c, "a.md").await, "changed by another program\n");
    let f = c.event("files").await;
    let present: Vec<&str> = f["present"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["path"].as_str().unwrap())
        .collect();
    assert_eq!(present, ["a.md", "b.md"]);
}
