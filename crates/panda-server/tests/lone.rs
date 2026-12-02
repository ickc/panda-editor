//! A file opened alone, with no folder around it (DESIGN, "A file opened
//! alone"): as macOS's sandbox leaves it, the file may be read and
//! written, its folder neither listed nor written in. Here the folder is
//! made so (mode 300: no listing; as root, which may list anything, the
//! tests still run, and still check that nothing was made there).

mod common;

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use panda_server::{AppState, Config, Lone, shell};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const TEXT: &str = "# Note\n\none\ntwo\n";

struct Alone {
    top: tempfile::TempDir,
    addr: SocketAddr,
    state: Arc<AppState>,
}

impl Alone {
    fn folder(&self) -> PathBuf {
        self.top.path().join("folder")
    }
    fn file(&self) -> PathBuf {
        self.folder().join("note.md")
    }
    fn temporary(&self) -> PathBuf {
        self.top.path().join("app/tmp")
    }
    fn copies(&self) -> PathBuf {
        self.top.path().join("app/Drafts")
    }
    fn data(&self) -> PathBuf {
        self.top.path().join("data")
    }

    /// The folder's names, read with its mode put back for a moment.
    fn names_in_folder(&self) -> Vec<String> {
        let dir = self.folder();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o300)).unwrap();
        names.sort();
        names
    }

    /// Nothing made beside the file: the folder holds what it held.
    fn nothing_beside(&self) {
        assert_eq!(self.names_in_folder(), ["note.md", "other.md"]);
    }
}

impl Drop for Alone {
    fn drop(&mut self) {
        // (so that the temporary folder can be removed)
        let _ = std::fs::set_permissions(self.folder(), std::fs::Permissions::from_mode(0o700));
    }
}

/// A server for `folder/note.md` alone, its folder of mode 300, beside
/// `folder/other.md`; Panda's own folders in `app/`, made by the server.
async fn start_alone(debounce: Duration, before: impl FnOnce(&Path)) -> Alone {
    let top = tempfile::tempdir().unwrap();
    let folder = top.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("note.md"), TEXT).unwrap();
    std::fs::write(folder.join("other.md"), "one, in another note\n").unwrap();
    before(top.path());
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o300)).unwrap();
    let state = AppState::new(Config {
        library: folder.join("note.md"),
        data: top.path().join("data"),
        ui: "/nonexistent".into(),
        allow_login: None,
        tailnet_name: None,
        secret: None,
        debounce,
        watch: true,
        settings: None,
        memory: true,
        shell_keys: Vec::new(),
        lone: Some(Lone {
            temporary: top.path().join("app/tmp"),
            copies: top.path().join("app/Drafts"),
        }),
        own: None,
        trusted: false,
        host: None,
        coordination: None,
        read_only: false,
    })
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(panda_server::serve(listener, state.clone()));
    Alone { top, addr, state }
}

async fn open(c: &mut Client) -> u64 {
    let opened = c.request(json!({"t": "open", "path": "note.md"})).await;
    assert_eq!(opened["text"], TEXT, "{opened}");
    opened["version"].as_u64().unwrap()
}

/// The open document's text, as a page reads it after changes.
async fn text_now(c: &mut Client) -> String {
    let version = c.request(json!({"t": "open", "path": "note.md"})).await;
    version["text"].as_str().unwrap().to_string()
}

/// Reads and drops what the server sends for a moment (events of what was
/// done before).
async fn drain(c: &mut Client) {
    c.pending.clear();
    while let Ok(Some(_)) = tokio::time::timeout(
        Duration::from_millis(300),
        futures_util::StreamExt::next(&mut c.ws),
    )
    .await
    {}
}

/// Waits for the watcher to bring the change from outside to the page
/// (the update of `disk`, unasked), then checks it is `want` by the
/// history, not by an `open` (which checks the file itself, as where
/// watching does not work).
async fn until_text(c: &mut Client, want: &str) {
    c.wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
        .await;
    let versions = c.request(json!({"t": "versions", "path": "note.md"})).await;
    let newest = &versions["versions"][0];
    assert_eq!(newest["origin"], "disk", "{versions}");
    let fetched = c
        .request(json!({"t": "fetch", "path": "note.md", "n": newest["n"]}))
        .await;
    assert_eq!(fetched["text"], want);
}

/// Writes `bytes` over `file` as another program's atomic save does: a
/// temporary beside it renamed over it.
fn replace_from_outside(file: &Path, bytes: &str) {
    let tmp = file.with_file_name("outside.tmp");
    std::fs::write(&tmp, bytes).unwrap();
    std::fs::rename(&tmp, file).unwrap();
}

#[tokio::test]
async fn typing_is_saved_through_pandas_own_folder_and_nothing_is_made_beside() {
    let s = start_alone(Duration::from_millis(50), |_| {}).await;
    let mut c = Client::connect_to(s.addr).await;
    let list = c.request(json!({"t": "list"})).await;
    assert_eq!(list["files"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list["files"][0]["path"], "note.md");
    assert_eq!(list["folders"], json!([]));
    let v = open(&mut c).await;
    let pushed = c
        .request(json!({"t": "push", "path": "note.md", "version": v,
            "updates": [{"client": "c", "changes": insert(TEXT.len(), 0, "three ")}]}))
        .await;
    assert_eq!(pushed["accepted"], true, "{pushed}");
    c.saved_after(v).await;
    let typed = format!("three {TEXT}");
    assert_eq!(std::fs::read_to_string(s.file()).unwrap(), typed);
    // the temporary was made in Panda's folder (none could be made beside
    // the file), and is gone
    assert_eq!(std::fs::read_dir(s.temporary()).unwrap().count(), 0);
    s.nothing_beside();
    // the history and the journal are in the data folder, under the file's
    // identifier; what the page remembers too
    let versions = c.request(json!({"t": "versions", "path": "note.md"})).await;
    assert!(
        versions["versions"].as_array().unwrap().len() >= 2,
        "{versions}"
    );
    let remembered = c
        .request(json!({"t": "remember", "key": "last", "value": "note.md"}))
        .await;
    assert_eq!(remembered["t"], "ok", "{remembered}");
    let id = panda_core::settings::path_id(&s.file().canonicalize().unwrap());
    let own = s.data().join(&id);
    assert!(own.join("history.sqlite").is_file());
    assert!(own.join("lock").is_file());
    assert!(own.join("memory.json").is_file());
    // the other note is not this server's
    let (status, _) = http_get(s.addr, "/library/other.md", &[]).await;
    assert_eq!(status, 404);
    let (status, body) = http_get(s.addr, "/library/note.md", &[]).await;
    assert_eq!(status, 200);
    assert!(body.ends_with(&typed));
    // a search reads the one file
    let found = c.request(json!({"t": "search", "query": "one"})).await;
    let hits = found["hits"].as_array().unwrap();
    assert!(
        !hits.is_empty() && hits.iter().all(|h| h["path"] == "note.md"),
        "{found}"
    );
    // stopped: everything is on disk, and still nothing beside it
    s.state.docs.flush_all();
    s.nothing_beside();
}

#[tokio::test]
async fn a_change_by_another_program_is_followed_again_and_again() {
    let s = start_alone(Duration::from_millis(50), |_| {}).await;
    let mut c = Client::connect_to(s.addr).await;
    let v = open(&mut c).await;
    // a save of Panda's first (on Linux, the file watched is replaced)
    c.request(json!({"t": "push", "path": "note.md", "version": v,
        "updates": [{"client": "c", "changes": insert(TEXT.len(), 0, "x")}]}))
        .await;
    c.saved_after(v).await;
    // (the events of that save handled and gone)
    drain(&mut c).await;
    // written in place by another program
    std::fs::write(s.file(), "in place\n").unwrap();
    until_text(&mut c, "in place\n").await;
    drain(&mut c).await;
    // replaced whole by another program, twice
    replace_from_outside(&s.file(), "replaced\n");
    until_text(&mut c, "replaced\n").await;
    drain(&mut c).await;
    replace_from_outside(&s.file(), "replaced again\n");
    until_text(&mut c, "replaced again\n").await;
    assert_eq!(s.names_in_folder(), ["note.md", "other.md"]);
}

#[tokio::test]
async fn a_conflict_is_kept_in_pandas_folder_for_copies_and_the_page_is_told() {
    // (a long pause before saving: the typing is not saved yet when the
    // file changes)
    let s = start_alone(Duration::from_secs(30), |_| {}).await;
    let mut c = Client::connect_to(s.addr).await;
    let v = open(&mut c).await;
    // the line `one` changed here and on disk
    let at = TEXT.find("one").unwrap();
    c.request(json!({"t": "push", "path": "note.md", "version": v,
        "updates": [{"client": "c", "changes": insert(TEXT.len(), at, "mine ")}]}))
        .await;
    let theirs = TEXT.replace("one", "theirs");
    std::fs::write(s.file(), &theirs).unwrap();
    let e = c.event("conflict").await;
    assert_eq!(e["folder"], "Drafts", "{e}");
    let copy = e["copy"].as_str().unwrap();
    assert!(
        copy.starts_with("note (conflict ") && copy.ends_with(").md"),
        "{copy}"
    );
    assert_eq!(
        std::fs::read_to_string(s.copies().join(copy)).unwrap(),
        theirs
    );
    // nothing beside it; and the text is kept here, then saved
    s.nothing_beside();
    s.state.docs.flush_all();
    let saved = std::fs::read_to_string(s.file()).unwrap();
    assert!(saved.contains("mine one"), "{saved}");
    s.nothing_beside();
    // a page's text that cannot be merged goes there too
    let now = text_now(&mut c).await;
    let merged = c
        .request(json!({"t": "merge", "path": "note.md", "base": TEXT,
            "text": TEXT.replace("one", "a third")}))
        .await;
    assert_eq!(merged["clean"], false, "{merged} {now}");
    assert_eq!(merged["folder"], "Drafts");
    let second = merged["copy"].as_str().unwrap();
    assert!(s.copies().join(second).is_file());
    s.nothing_beside();
}

#[tokio::test]
async fn whatever_would_write_beside_the_file_is_refused() {
    let s = start_alone(Duration::from_millis(50), |_| {}).await;
    let mut c = Client::connect_to(s.addr).await;
    for r in [
        json!({"t": "create", "path": "new.md", "text": "x"}),
        json!({"t": "create-folder", "path": "sub"}),
        json!({"t": "rename", "from": "note.md", "to": "renamed.md"}),
        json!({"t": "rename", "from": "note.md", "to": "renamed.md", "links": "ask"}),
        json!({"t": "rename", "from": "note.md", "to": "renamed.md", "links": "change"}),
        json!({"t": "remove", "path": "note.md"}),
        json!({"t": "undo-rename", "n": 1}),
        // (not open: a removed note's restore)
        json!({"t": "restore", "path": "gone.md", "n": 1}),
    ] {
        let a = c.request(r.clone()).await;
        assert_eq!(a["t"], "error", "{r}: {a}");
        assert_eq!(a["code"], "alone", "{r}: {a}");
        let m = a["message"].as_str().unwrap();
        assert!(
            m.starts_with("note.md is open on its own, with no folder")
                && m.contains("Open its folder"),
            "{m}"
        );
    }
    // an image pasted
    let origin = format!("http://{}", s.addr);
    let (status, body) = http_post(
        s.addr,
        "/attach?note=note.md&name=a.png",
        &[("Origin", &origin)],
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR",
        false,
    )
    .await;
    assert_eq!(status, 403, "{body}");
    assert!(body.contains("\"alone\""), "{body}");
    // nothing written anywhere: not beside it, not in `.panda`, not in the
    // folder for copies
    s.nothing_beside();
    assert_eq!(std::fs::read_to_string(s.file()).unwrap(), TEXT);
    assert_eq!(std::fs::read_dir(s.copies()).unwrap().count(), 0);
    let removals = c.request(json!({"t": "removals"})).await;
    assert_eq!(removals["removals"], json!([]), "{removals}");
}

#[tokio::test]
async fn a_file_removed_by_another_program_is_written_again_at_the_next_edit() {
    let s = start_alone(Duration::from_millis(50), |_| {}).await;
    let mut c = Client::connect_to(s.addr).await;
    let v = open(&mut c).await;
    std::fs::remove_file(s.file()).unwrap();
    c.event("removed").await;
    let pushed = c
        .request(json!({"t": "push", "path": "note.md", "version": v,
            "updates": [{"client": "c", "changes": insert(TEXT.len(), 0, "back ")}]}))
        .await;
    assert_eq!(pushed["accepted"], true);
    c.saved_after(v).await;
    assert_eq!(
        std::fs::read_to_string(s.file()).unwrap(),
        format!("back {TEXT}")
    );
    s.nothing_beside();
    assert_eq!(std::fs::read_dir(s.temporary()).unwrap().count(), 0);
}

#[tokio::test]
async fn a_stale_temporary_is_removed_from_pandas_folder_only() {
    // a process that has ended
    let mut child = std::process::Command::new("true").spawn().unwrap();
    let gone = child.id();
    child.wait().unwrap();
    let name = format!(".note.md.panda-{gone}-0.tmp");
    let stale = name.clone();
    let s = start_alone(Duration::from_millis(50), move |top| {
        std::fs::create_dir_all(top.join("app/tmp")).unwrap();
        std::fs::write(top.join("app/tmp").join(&stale), "left").unwrap();
        // one beside the file is not Panda's to look for (its folder is
        // not listed)
        std::fs::write(top.join("folder").join(&stale), "left").unwrap();
    })
    .await;
    assert!(!s.temporary().join(&name).exists());
    assert_eq!(s.names_in_folder(), [name.as_str(), "note.md", "other.md"]);
}

#[test]
fn the_application_starts_a_file_alone_and_stops_it_with_the_typing_saved() {
    let top = tempfile::tempdir().unwrap();
    let folder = top.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("note.md");
    std::fs::write(&file, "one\n").unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o300)).unwrap();
    let running = shell::start_lone(
        &file,
        top.path().join("data"),
        "/nonexistent".into(),
        None,
        Lone {
            temporary: top.path().join("tmp"),
            copies: top.path().join("Drafts"),
        },
        None,
    )
    .unwrap();
    assert!(running.is_lone());
    assert_eq!(running.library(), file.canonicalize().unwrap());
    assert!(
        running.address().ends_with("/#note.md"),
        "{}",
        running.address()
    );
    let base = running.base().to_string();
    let client = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let c = client.block_on(async {
        let origin = base.trim_end_matches('/').rsplit_once('/').unwrap().0;
        let ws = format!("ws{}ws", base.strip_prefix("http").unwrap());
        let mut req = ws.as_str().into_client_request().unwrap();
        req.headers_mut().insert("Origin", origin.parse().unwrap());
        let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        let mut c = Client {
            ws,
            next: 1,
            pending: VecDeque::new(),
        };
        let hello: Value = c
            .request(json!({"t": "hello", "protocol": 0, "client": "test"}))
            .await;
        assert_eq!(hello["library"], "note.md");
        let opened = c.request(json!({"t": "open", "path": "note.md"})).await;
        let version = opened["version"].as_u64().unwrap();
        let pushed = c
            .request(json!({"t": "push", "path": "note.md", "version": version,
                "updates": [{"client": "c", "changes": insert(4, 3, " two")}]}))
            .await;
        assert_eq!(pushed["accepted"], true);
        c
    });
    running.stop();
    drop(c);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "one two\n");
    let names: Vec<_> = std::fs::read_dir(&folder).unwrap().collect();
    assert_eq!(names.len(), 1);
}
