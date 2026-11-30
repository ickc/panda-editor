//! Links kept through a rename (DESIGN, "Links kept through a rename"):
//! a page asks, sees which notes would change, then renames with or
//! without changing them; only the destinations' bytes change; an open
//! document's change is an update like any edit, rebased under a page's
//! typing; the rename is one entry of the history, undone with the notes'
//! text; the server computes every change itself.

mod common;

use std::fs;
use std::time::Duration;

use common::*;
use serde_json::{Value, json};

fn write(s: &Server, rel: &str, text: &str) {
    let f = s.file(rel);
    fs::create_dir_all(f.parent().unwrap()).unwrap();
    fs::write(f, text).unwrap();
}

fn read(s: &Server, rel: &str) -> String {
    fs::read_to_string(s.file(rel)).unwrap()
}

/// Waits until `rel` holds `want` (a save comes a moment after a change).
async fn holds(s: &Server, rel: &str, want: &str) {
    let mut tries = 0;
    while fs::read_to_string(s.file(rel)).ok().as_deref() != Some(want) {
        tries += 1;
        assert!(
            tries < 200,
            "{rel} holds {:?}, not {want:?}",
            fs::read_to_string(s.file(rel)).ok()
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

#[tokio::test(flavor = "multi_thread")]
async fn ask_then_change_then_undo() {
    let s = start().await;
    write(&s, "notes/c.md", "# C\n\nBack to [a](../a.md).\n");
    write(
        &s,
        "x.md",
        "See [c](notes/c.md#top) and [again](<notes/c.md>).\r\nEnd\r\n",
    );
    write(&s, "y.md", "[r]: notes/c.md \"T\"\n\nUse [it][r].\n");
    write(&s, "z.md", "Nothing [here](a.md).\n");
    let mut c = Client::connect(&s).await;
    // asked: nothing moves, the notes that would change are listed
    let a = c
        .request(json!({"t": "rename", "from": "notes/c.md", "to": "notes/k", "links": "ask"}))
        .await;
    assert_eq!(a["path"], "notes/k.md", "{a}");
    assert_eq!(
        a["links"],
        json!([{"path": "x.md", "links": 2}, {"path": "y.md", "links": 1}])
    );
    assert!(s.file("notes/c.md").exists());
    assert!(read(&s, "x.md").contains("notes/c.md"));
    // a moved note's own links count: into another folder
    let a = c
        .request(json!({"t": "rename", "from": "notes/c.md", "to": "deep/er/c", "links": "ask"}))
        .await;
    let listed: Vec<&str> = a["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["path"].as_str().unwrap())
        .collect();
    assert_eq!(listed, ["notes/c.md", "x.md", "y.md"]);
    // changed: only the destinations' bytes, the file's line endings
    // kept; the note moved out of its folder, its own link too
    let a = c
        .request(json!({"t": "rename", "from": "notes/c.md", "to": "k", "links": "change"}))
        .await;
    assert_eq!(a["path"], "k.md", "{a}");
    assert_eq!(a["changed"]["notes"], 3, "{a}");
    assert_eq!(a["changed"]["links"], 4, "{a}");
    let n = a["changed"]["n"].clone();
    assert!(n.is_i64());
    holds(
        &s,
        "x.md",
        "See [c](k.md#top) and [again](<k.md>).\r\nEnd\r\n",
    )
    .await;
    holds(&s, "y.md", "[r]: k.md \"T\"\n\nUse [it][r].\n").await;
    holds(&s, "k.md", "# C\n\nBack to [a](a.md).\n").await;
    assert_eq!(read(&s, "z.md"), "Nothing [here](a.md).\n");
    // the history: x's versions, as first opened and as saved
    let v = c.request(json!({"t": "versions", "path": "x.md"})).await;
    let origins: Vec<&str> = v["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["origin"].as_str().unwrap())
        .collect();
    assert_eq!(origins, ["saved", "opened"]);
    // one entry, listed
    let r = c.request(json!({"t": "renames"})).await;
    assert_eq!(r["renames"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(r["renames"][0]["from"], "notes/c.md");
    assert_eq!(r["renames"][0]["to"], "k.md");
    assert_eq!(r["renames"][0]["links"], 4);
    // y is edited meanwhile, away from its link
    let o = c.request(json!({"t": "open", "path": "y.md"})).await;
    let text = o["text"].as_str().unwrap();
    let r = c
        .request(json!({"t": "push", "path": "y.md", "version": o["version"],
            "updates": [{"client": "t", "changes": [utf16_len(text), [0, "More.", ""]]}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    // undone: the name and the notes' text back, the edit since kept
    let u = c.request(json!({"t": "undo-rename", "n": n})).await;
    assert_eq!(u["path"], "notes/c.md", "{u}");
    assert_eq!(u["changed"]["notes"], 3, "{u}");
    assert!(s.file("notes/c.md").exists() && !s.file("k.md").exists());
    holds(&s, "notes/c.md", "# C\n\nBack to [a](../a.md).\n").await;
    holds(
        &s,
        "x.md",
        "See [c](notes/c.md#top) and [again](<notes/c.md>).\r\nEnd\r\n",
    )
    .await;
    holds(&s, "y.md", "[r]: notes/c.md \"T\"\n\nUse [it][r].\nMore.\n").await;
    // once
    let r = c.request(json!({"t": "renames"})).await;
    assert_eq!(r["renames"], json!([]));
    let u = c.request(json!({"t": "undo-rename", "n": n})).await;
    assert_eq!(u["code"], "not-found", "{u}");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_link_renames_at_once_and_keep_leaves_them() {
    let s = start().await;
    write(&s, "x.md", "See [b](sub/b.md).\n");
    let mut c = Client::connect(&s).await;
    // nothing links to a.md: asked, it is renamed at once
    let a = c
        .request(json!({"t": "rename", "from": "a.md", "to": "a2", "links": "ask"}))
        .await;
    assert_eq!(a, json!({"t": "ok", "id": a["id"], "path": "a2.md"}));
    assert!(s.file("a2.md").exists());
    // keep: renamed, the link left as it was (as before links were kept)
    let a = c
        .request(json!({"t": "rename", "from": "sub/b.md", "to": "sub/b2", "links": "keep"}))
        .await;
    assert_eq!(a, json!({"t": "ok", "id": a["id"], "path": "sub/b2.md"}));
    assert_eq!(read(&s, "x.md"), "See [b](sub/b.md).\n");
    // refusals come before any scan or change
    let a = c
        .request(json!({"t": "rename", "from": "x.md", "to": "a2", "links": "change"}))
        .await;
    assert_eq!(a["code"], "exists", "{a}");
    let a = c
        .request(json!({"t": "rename", "from": "x.md", "to": "../out", "links": "change"}))
        .await;
    assert_eq!(a["t"], "error", "{a}");
    let a = c
        .request(json!({"t": "rename", "from": "x.md", "to": "y", "links": "rewrite"}))
        .await;
    assert_eq!(a["code"], "bad-request", "{a}");
    assert_eq!(read(&s, "x.md"), "See [b](sub/b.md).\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_moved_with_its_notes_links() {
    let s = start().await;
    write(
        &s,
        "proj/plan.md",
        "[n](notes/n.md) [a](../a.md) ![p](pic.png)\n",
    );
    write(&s, "proj/notes/n.md", "[plan](../plan.md)\n");
    write(&s, "proj/pic.png", "png");
    write(
        &s,
        "index.md",
        "[plan](proj/plan.md), [n](proj/notes/n.md#x)\n",
    );
    let mut c = Client::connect(&s).await;
    let a = c
        .request(
            json!({"t": "rename", "from": "proj", "to": "archive/2026/proj", "links": "change"}),
        )
        .await;
    assert_eq!(a["path"], "archive/2026/proj", "{a}");
    holds(
        &s,
        "index.md",
        "[plan](archive/2026/proj/plan.md), [n](archive/2026/proj/notes/n.md#x)\n",
    )
    .await;
    // between the notes moved: as they were; out of the folder: followed
    holds(
        &s,
        "archive/2026/proj/plan.md",
        "[n](notes/n.md) [a](../../../a.md) ![p](pic.png)\n",
    )
    .await;
    assert_eq!(
        read(&s, "archive/2026/proj/notes/n.md"),
        "[plan](../plan.md)\n"
    );
}

/// A page types in a note that links to the note another page renames:
/// the rename's change comes to it as an update from `links`, its own
/// push made before it saw that is refused and sent again on top (as
/// `@codemirror/collab` does), and nothing typed is lost.
#[tokio::test(flavor = "multi_thread")]
async fn a_note_being_typed_in_while_its_link_changes() {
    let s = start_with(Duration::from_secs(60), None).await;
    write(&s, "x.md", "Go [b](sub/b.md).\n");
    let mut typist = Client::connect(&s).await;
    let mut other = Client::connect(&s).await;
    let o = typist.request(json!({"t": "open", "path": "x.md"})).await;
    assert_eq!(o["version"], 0);
    // typed and confirmed: version 1, unsaved (a pause of a minute)
    let r = typist
        .request(json!({"t": "push", "path": "x.md", "version": 0,
            "updates": [{"client": "typist", "changes": insert(18, 18, "one ")}]}))
        .await;
    assert_eq!(r["accepted"], true);
    let a = other
        .request(json!({"t": "rename", "from": "sub/b.md", "to": "elsewhere/b", "links": "change"}))
        .await;
    assert_eq!(a["changed"]["links"], 1, "{a}");
    // typed before it heard of the change: refused, nothing applied
    let r = typist
        .request(json!({"t": "push", "path": "x.md", "version": 1,
            "updates": [{"client": "typist", "changes": insert(22, 22, "two")}]}))
        .await;
    assert_eq!(r["accepted"], false);
    let u = typist
        .wait(|m| m["t"] == "updates" && m["version"] == 1)
        .await;
    assert_eq!(u["updates"][0]["client"], "links");
    // rebased: the link grew by 6 units
    let r = typist
        .request(json!({"t": "push", "path": "x.md", "version": 2,
            "updates": [{"client": "typist", "changes": insert(28, 28, "two")}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    let p = typist
        .request(json!({"t": "pull", "path": "x.md", "version": 0}))
        .await;
    assert_eq!(p["updates"].as_array().unwrap().len(), 3);
    // the rename saved the note at once (with the typing before it)
    assert_eq!(read(&s, "x.md"), "Go [b](elsewhere/b.md).\none ");
    typist.request(json!({"t": "close", "path": "x.md"})).await;
    holds(&s, "x.md", "Go [b](elsewhere/b.md).\none two").await;
}

/// The server finds what to change from the two paths alone: a note
/// outside the library, reached by a link, is never read or written.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn nothing_outside_the_library_is_touched() {
    let s = start().await;
    let outside = tempfile::tempdir().unwrap();
    let theirs = outside.path().join("theirs.md");
    fs::write(&theirs, "[b](sub/b.md)\n").unwrap();
    std::os::unix::fs::symlink(&theirs, s.file("link.md")).unwrap();
    std::os::unix::fs::symlink(outside.path(), s.file("out")).unwrap();
    fs::write(outside.path().join("n.md"), "[b](../sub/b.md)\n").unwrap();
    let mut c = Client::connect(&s).await;
    let a = c
        .request(json!({"t": "rename", "from": "sub/b.md", "to": "b2", "links": "change"}))
        .await;
    assert_eq!(a["path"], "b2.md", "{a}");
    assert!(a.get("changed").is_none(), "{a}");
    assert_eq!(fs::read_to_string(&theirs).unwrap(), "[b](sub/b.md)\n");
    assert_eq!(
        fs::read_to_string(outside.path().join("n.md")).unwrap(),
        "[b](../sub/b.md)\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_undo_refused_when_the_name_is_taken() {
    let s = start().await;
    write(&s, "x.md", "[a](a.md)\n");
    let mut c = Client::connect(&s).await;
    let a = c
        .request(json!({"t": "rename", "from": "a.md", "to": "a2", "links": "change"}))
        .await;
    let n: Value = a["changed"]["n"].clone();
    holds(&s, "x.md", "[a](a2.md)\n").await;
    c.request(json!({"t": "create", "path": "a.md", "text": "new\n"}))
        .await;
    let u = c.request(json!({"t": "undo-rename", "n": n})).await;
    assert_eq!(u["code"], "exists", "{u}");
    // nothing changed, and it can still be undone later
    assert_eq!(read(&s, "x.md"), "[a](a2.md)\n");
    let r = c.request(json!({"t": "renames"})).await;
    assert_eq!(r["renames"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_undo_keeps_a_line_changed_since() {
    let s = start().await;
    write(&s, "x.md", "[a](a.md)\n\n[again](a.md)\n");
    let mut c = Client::connect(&s).await;
    let a = c
        .request(json!({"t": "rename", "from": "a.md", "to": "a2", "links": "change"}))
        .await;
    let n: Value = a["changed"]["n"].clone();
    holds(&s, "x.md", "[a](a2.md)\n\n[again](a2.md)\n").await;
    // the first link's line typed in since
    let o = c.request(json!({"t": "open", "path": "x.md"})).await;
    let r = c
        .request(json!({"t": "push", "path": "x.md", "version": o["version"],
            "updates": [{"client": "t", "changes": insert(27, 10, " here")}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    let u = c.request(json!({"t": "undo-rename", "n": n})).await;
    assert_eq!(u["changed"]["kept"], 1, "{u}");
    // that line as typed (its link to a name gone now), the other back
    holds(&s, "x.md", "[a](a2.md) here\n\n[again](a.md)\n").await;
}

/// The notes whose links a rename changes are not kept loaded when no
/// page has them open: changed, saved and let go of one at a time
/// (five notes of 13 MB took 4.3 GB,
/// 2.9 GB of it kept). A note a page has open stays, and follows; the
/// undo lets go of its notes too, and a note let go of opens again.
#[tokio::test(flavor = "multi_thread")]
async fn a_renames_notes_are_not_left_loaded() {
    let s = start().await;
    write(&s, "x.md", "# x\n");
    for i in 0..5 {
        write(&s, &format!("n{i}.md"), "[a](x.md) [b](x.md)\n");
    }
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "n0.md"})).await;
    assert_eq!(s.state.docs.loaded_count(), (1, 1));
    let a = c
        .request(json!({"t": "rename", "from": "x.md", "to": "d/x.md", "links": "change"}))
        .await;
    assert_eq!(a["changed"]["notes"], 5, "{a}");
    assert_eq!(a["changed"]["links"], 10, "{a}");
    // saved, and only the open one loaded
    for i in 0..5 {
        assert_eq!(read(&s, &format!("n{i}.md")), "[a](d/x.md) [b](d/x.md)\n");
    }
    let dropped = || async {
        for _ in 0..200 {
            if s.state.docs.loaded_count() == (1, 1) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    };
    // (their tasks end a moment later)
    assert!(dropped().await, "{:?}", s.state.docs.loaded_count());
    let u = c
        .wait(|m| m["t"] == "updates" && m["path"] == "n0.md")
        .await;
    assert_eq!(u["updates"][0]["client"], "links");
    // the undo: the same
    let r = c.request(json!({"t": "renames"})).await;
    let n = r["renames"][0]["n"].clone();
    let a = c.request(json!({"t": "undo-rename", "n": n})).await;
    assert_eq!(a["changed"]["notes"], 5, "{a}");
    for i in 0..5 {
        assert_eq!(read(&s, &format!("n{i}.md")), "[a](x.md) [b](x.md)\n");
    }
    assert!(dropped().await, "{:?}", s.state.docs.loaded_count());
    // a note let go of opens again, from its file
    let o = c.request(json!({"t": "open", "path": "n3.md"})).await;
    assert_eq!(o["text"], "[a](x.md) [b](x.md)\n", "{o}");
}
