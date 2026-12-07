//! The history database: every saved state kept byte for byte, restore,
//! the data folder never in the library, and a database that is corrupt,
//! missing or impossible, which never costs the documents.

mod common;

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::*;
use panda_server::{AppState, Config};
use serde_json::{Value, json};

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// A file of mixed line endings with a byte order mark: what is kept must
/// be the bytes, not the text.
const MIXED: &[u8] = "\u{feff}one\r\ntwo\nthree\r\n".as_bytes();

#[tokio::test(flavor = "multi_thread")]
async fn every_saved_state_is_kept_and_restored_exactly() {
    let s = start().await;
    std::fs::write(s.file("m.md"), MIXED).unwrap();
    let mut c = Client::connect(&s).await;
    let open = c.request(json!({"t": "open", "path": "m.md"})).await;
    let mut text = open["text"].as_str().unwrap().to_string();
    let mut states = vec![std::fs::read(s.file("m.md")).unwrap()];
    for i in 0..4u64 {
        let line = format!("line {i} é😀");
        let word = format!("{line}\n");
        // (a line break is a new line in CodeMirror's JSON)
        let changes = json!([utf16_len(&text), [0, line, ""]]);
        let a = c
            .request(json!({"t": "push", "path": "m.md", "version": i,
                "updates": [{"client": "c", "changes": changes}]}))
            .await;
        assert_eq!(a["accepted"], true, "{a}");
        text.push_str(&word);
        c.wait(|m| m["t"] == "saved" && m["version"] == i + 1).await;
        states.push(std::fs::read(s.file("m.md")).unwrap());
    }
    // the first edit wrote the mixed file with one ending
    assert_eq!(
        states[1],
        "\u{feff}one\r\ntwo\r\nthree\r\nline 0 é😀\r\n".as_bytes()
    );
    let v = c.request(json!({"t": "versions", "path": "m.md"})).await;
    let versions = v["versions"].as_array().unwrap().clone();
    let origins: Vec<&str> = versions
        .iter()
        .map(|v| v["origin"].as_str().unwrap())
        .collect();
    assert_eq!(origins, ["saved", "saved", "saved", "saved", "opened"]);
    // each, oldest first, is what the file held, byte for byte
    for (info, want) in versions.iter().rev().zip(&states) {
        let f = c
            .request(json!({"t": "fetch", "path": "m.md", "n": info["n"]}))
            .await;
        assert_eq!(f["text"].as_str().unwrap().as_bytes(), want.as_slice());
        assert_eq!(info["size"], want.len());
        assert!(info["time"].as_i64().unwrap() > 1_700_000_000_000);
    }
    // restore the file as it was opened
    let first = versions.last().unwrap()["n"].clone();
    let r = c
        .request(json!({"t": "restore", "path": "m.md", "n": first}))
        .await;
    assert_eq!(r["t"], "ok", "{r}");
    let u = c
        .wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "restore")
        .await;
    assert_eq!(u["version"], 4);
    c.wait(|m| m["t"] == "saved" && m["version"] == 5).await;
    assert_eq!(std::fs::read(s.file("m.md")).unwrap(), MIXED);
    let v = c.request(json!({"t": "versions", "path": "m.md"})).await;
    assert_eq!(v["versions"][0]["origin"], "restored");
    assert_eq!(v["versions"][0]["size"], MIXED.len());
    assert_eq!(v["versions"].as_array().unwrap().len(), 6);
    // and the restore is undone by restoring the version before it
    let last_saved = versions[0]["n"].clone();
    c.request(json!({"t": "restore", "path": "m.md", "n": last_saved}))
        .await;
    c.wait(|m| m["t"] == "saved" && m["version"] == 6).await;
    assert_eq!(std::fs::read(s.file("m.md")).unwrap(), states[4]);
    // what cannot be fetched or restored
    let e = c
        .request(json!({"t": "fetch", "path": "m.md", "n": 999_999}))
        .await;
    assert_eq!(e["code"], "not-found");
    let e = c
        .request(json!({"t": "restore", "path": "a.md", "n": first}))
        .await;
    assert_eq!(e["code"], "not-open");
    let e = c.request(json!({"t": "versions", "path": "../m.md"})).await;
    assert_eq!(e["code"], "outside-library");
    let v = c
        .request(json!({"t": "versions", "path": "sub/b.md"}))
        .await;
    assert_eq!(v["versions"], json!([]));
}

/// Waits for a child to end, at most `limit`; its exit code and what it
/// wrote on stderr.
fn finish(mut child: std::process::Child, limit: Duration) -> (Option<i32>, String) {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            let mut err = String::new();
            use std::io::Read;
            child
                .stderr
                .take()
                .unwrap()
                .read_to_string(&mut err)
                .unwrap();
            return (status.code(), err);
        }
        if start.elapsed() > limit {
            child.kill().unwrap();
            panic!("the server did not stop: it should have refused");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn serve(library: &Path, data: &str, cwd: &Path) -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_panda"))
        .args(["serve", library.to_str().unwrap(), "--data", data])
        .args(["--port", "0", "--ui", "/nonexistent"])
        .args(["--settings", "/nonexistent/settings.json"])
        .current_dir(cwd)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn the_database_is_never_made_in_the_library() {
    let top = tempfile::tempdir().unwrap();
    let top = top.path().canonicalize().unwrap();
    let library = top.join("library");
    std::fs::create_dir(&library).unwrap();
    std::fs::write(library.join("a.md"), "a\n").unwrap();
    let mut cases = vec![
        (
            library.to_str().unwrap().to_string(),
            top.clone(),
            "is the library itself",
        ),
        (".".to_string(), library.clone(), "is the library itself"),
        (
            "history/here".to_string(),
            library.clone(),
            "is inside the library",
        ),
        (
            "../library/x".to_string(),
            library.clone(),
            "is inside the library",
        ),
        (
            top.to_str().unwrap().to_string(),
            top.clone(),
            "is inside the data folder",
        ),
    ];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&library, top.join("link")).unwrap();
        cases.push((
            "link/data".to_string(),
            top.clone(),
            "is inside the library",
        ));
        cases.push(("link".to_string(), top.clone(), "is the library itself"));
    }
    for (data, cwd, why) in cases {
        let (code, err) = finish(serve(&library, &data, &cwd), Duration::from_secs(10));
        assert_eq!(code, Some(1), "--data {data}: {err}");
        assert!(err.contains(why), "--data {data}: {err}");
    }
    // nothing was made in the library but its settings file, and Git's
    // ignore file for the trash beside it
    let made: Vec<_> = files_under(&library);
    assert_eq!(
        made,
        [
            Path::new(".panda/.gitignore"),
            Path::new(".panda/library.toml"),
            Path::new("a.md")
        ]
        .map(Path::to_path_buf)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_database_goes_in_the_data_folder_by_the_librarys_identifier() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "a.md"})).await;
    c.request(json!({"t": "push", "path": "a.md", "version": 0,
        "updates": [{"client": "c", "changes": insert(20, 0, "x")}]}))
        .await;
    c.saved_after(0).await;
    let settings = std::fs::read_to_string(s.file(".panda/library.toml")).unwrap();
    let id = settings
        .lines()
        .find_map(|l| l.strip_prefix("id = \""))
        .unwrap()
        .trim_end_matches('"');
    assert!(s.data.path().join(id).join("history.sqlite").is_file());
    for f in files_under(s.library.path()) {
        let name = f.to_string_lossy().to_string();
        assert!(!name.contains("sqlite") && !name.contains(".tmp"), "{name}");
    }
}

/// A library whose settings name the identifier `id`.
fn library_with_id(id: &str) -> tempfile::TempDir {
    let library = tempfile::tempdir().unwrap();
    std::fs::create_dir(library.path().join(".panda")).unwrap();
    std::fs::write(
        library.path().join(".panda/library.toml"),
        format!("id = \"{id}\"\n"),
    )
    .unwrap();
    std::fs::write(library.path().join("a.md"), "a\n").unwrap();
    library
}

async fn serve_in_process(library: &Path, data: &Path) -> std::net::SocketAddr {
    let state = AppState::new(Config {
        library: library.to_path_buf(),
        data: data.to_path_buf(),
        ui: "/nonexistent".into(),
        allow_login: None,
        tailnet_name: None,
        secret: None,
        debounce: Duration::from_millis(20),
        watch: true,
        settings: None,
        memory: true,
        shell_keys: Vec::new(),
        lone: None,
        own: None,
        trusted: false,
        host: None,
        coordination: None,
        read_only: false,
        git: false,
        application: false,
        sync: None,
    })
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(panda_server::serve(listener, state));
    addr
}

/// Opens a.md, appends `word`, waits until it is saved; the hello's
/// answer.
async fn edit(addr: std::net::SocketAddr, word: &str) -> Value {
    let mut c = Client::connect_to(addr).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "h"}))
        .await;
    let open = c.request(json!({"t": "open", "path": "a.md"})).await;
    let text = open["text"].as_str().unwrap();
    let len = utf16_len(text);
    let a = c
        .request(
            json!({"t": "push", "path": "a.md", "version": open["version"],
            "updates": [{"client": "c", "changes": insert(len, len, word)}]}),
        )
        .await;
    assert_eq!(a["accepted"], true);
    c.saved_after(open["version"].as_u64().unwrap()).await;
    hello
}

#[tokio::test(flavor = "multi_thread")]
async fn a_corrupt_database_is_moved_aside_and_the_documents_work() {
    let library = library_with_id("corrupt");
    let data = tempfile::tempdir().unwrap();
    let dir = data.path().join("corrupt");
    std::fs::create_dir(&dir).unwrap();
    let garbage = b"this is not a database, not at all".repeat(200);
    std::fs::write(dir.join("history.sqlite"), &garbage).unwrap();
    let addr = serve_in_process(library.path(), data.path()).await;
    let hello = edit(addr, "b").await;
    assert!(
        hello["notes"][0]
            .as_str()
            .unwrap()
            .contains("could not be opened"),
        "{hello}"
    );
    assert_eq!(
        std::fs::read_to_string(library.path().join("a.md")).unwrap(),
        "a\nb"
    );
    // the old file is kept, renamed; a new database works
    let aside: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("history.sqlite.unreadable-"))
        .collect();
    assert_eq!(aside.len(), 1, "{aside:?}");
    assert_eq!(std::fs::read(dir.join(&aside[0])).unwrap(), garbage);
    let mut c = Client::connect_to(addr).await;
    let v = c.request(json!({"t": "versions", "path": "a.md"})).await;
    assert_eq!(v["versions"].as_array().unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unusable_data_folder_keeps_the_history_in_memory() {
    let library = library_with_id("nowhere");
    let data = tempfile::tempdir().unwrap();
    // a file where the data folder should be
    let not_a_folder = data.path().join("file");
    std::fs::write(&not_a_folder, "x").unwrap();
    let addr = serve_in_process(library.path(), &not_a_folder).await;
    let hello = edit(addr, "b").await;
    assert!(
        hello["notes"][0]
            .as_str()
            .unwrap()
            .contains("in memory only"),
        "{hello}"
    );
    assert_eq!(
        std::fs::read_to_string(library.path().join("a.md")).unwrap(),
        "a\nb"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_missing_database_starts_a_new_history_and_the_file_is_the_truth() {
    let library = library_with_id("missing");
    let data = tempfile::tempdir().unwrap();
    let (child, addr) = spawn_server(library.path(), data.path(), 0);
    let first = edit(addr, "b").await;
    stop(child);
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(data.path().join(format!("missing/history.sqlite{ext}")));
    }
    let (child, addr) = spawn_server(library.path(), data.path(), 0);
    let second = edit(addr, "c").await;
    stop(child);
    assert_ne!(first["instance"], second["instance"]);
    // (the same library all the same: its id is in its settings file)
    assert_eq!(first["library-id"], "missing");
    assert_eq!(second["library-id"], "missing");
    assert_eq!(
        std::fs::read_to_string(library.path().join("a.md")).unwrap(),
        "a\nbc"
    );
}

/// SIGTERM, and wait.
#[cfg(unix)]
fn stop(mut child: Running) {
    Command::new("kill")
        .args(["-TERM", &child.0.id().to_string()])
        .status()
        .unwrap();
    child.0.wait().unwrap();
}

#[cfg(unix)]
#[test]
fn a_second_server_on_the_same_library_and_data_folder_is_refused() {
    let library = library_with_id("twice");
    let data = tempfile::tempdir().unwrap();
    let (mut first, _) = spawn_server(library.path(), data.path(), 0);
    let (code, err) = finish(
        serve(
            library.path(),
            data.path().to_str().unwrap(),
            library.path(),
        ),
        Duration::from_secs(10),
    );
    first.kill();
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("another panda serves this library"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_librarys_format_is_read_from_its_settings() {
    let s = start_full(
        Duration::from_millis(50),
        None,
        Some("id = \"wiki\"\nformat = \"pfm+wikilinks_title_after_pipe\"\n"),
        true,
    )
    .await;
    std::fs::write(s.file("w.md"), "See [[Other Page]].\n").unwrap();
    let mut c = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "c"}))
        .await;
    assert!(hello.get("notes").is_none(), "{hello}");
    c.request(json!({"t": "open", "path": "w.md"})).await;
    let r = c.event("rendered").await;
    assert!(
        r["html"].as_str().unwrap().contains(r#"class="wikilink""#),
        "{r}"
    );
    assert!(s.data.path().join("wiki/history.sqlite").is_file());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_format_pandadown_refuses_is_reported_and_pfm_read() {
    let s = start_full(
        Duration::from_millis(50),
        None,
        Some("id = \"bad-format\"\nformat = \"pfm+no_such_thing\"\n"),
        true,
    )
    .await;
    std::fs::write(s.file("w.md"), "See [[Other Page]].\n").unwrap();
    let mut c = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "c"}))
        .await;
    let note = hello["notes"][0].as_str().unwrap();
    assert!(
        note.contains("no_such_thing") && note.contains("read as pfm"),
        "{note}"
    );
    c.request(json!({"t": "open", "path": "w.md"})).await;
    let r = c.event("rendered").await;
    assert!(!r["html"].as_str().unwrap().contains("wikilink"), "{r}");
}

/// The notes Panda removed, as `removals` lists them.
async fn removals(c: &mut Client) -> Vec<Value> {
    let r = c.request(json!({"t": "removals"})).await;
    r["removals"].as_array().unwrap().clone()
}

fn notes(hello: &Value) -> String {
    hello["notes"].to_string()
}

/// A folder shipped with another
/// library's identifier must not see that library's history. Library A has a
/// removed note; B, with A's identifier and the same data folder, does
/// not list it and cannot restore it, and is told it is taken for a copy.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_with_another_librarys_identifier_has_a_history_of_its_own() {
    let a = library_with_id("shared-id");
    std::fs::write(a.path().join("private.md"), "a secret\n").unwrap();
    let data = tempfile::tempdir().unwrap();
    let (server, addr) = spawn_server(a.path(), data.path(), 0);
    let hello = edit(addr, "A").await;
    assert!(!notes(&hello).contains("copy"), "{hello}");
    let mut c = Client::connect_to(addr).await;
    let r = c
        .request(json!({"t": "remove", "path": "private.md"}))
        .await;
    assert_eq!(r["t"], "ok", "{r}");
    let gone = removals(&mut c).await;
    assert_eq!(gone.len(), 1);
    let n = gone[0]["n"].clone();
    stop(server);
    // B: the same identifier, the same data folder
    let b = library_with_id("shared-id");
    let (server, addr) = spawn_server(b.path(), data.path(), 0);
    let hello = edit(addr, "B").await;
    assert!(
        notes(&hello).contains("taken for a copy"),
        "{}",
        notes(&hello)
    );
    let mut c = Client::connect_to(addr).await;
    assert!(removals(&mut c).await.is_empty());
    let r = c
        .request(json!({"t": "restore", "path": "private.md", "n": n}))
        .await;
    assert_eq!(r["t"], "error", "{r}");
    assert!(!b.path().join("private.md").exists());
    let v = c.request(json!({"t": "versions", "path": "a.md"})).await;
    assert_eq!(v["versions"].as_array().unwrap().len(), 2, "{v}");
    stop(server);
    // told once: at the next start it is its own library's history
    let (server, addr) = spawn_server(b.path(), data.path(), 0);
    let hello = edit(addr, "B again").await;
    assert!(!notes(&hello).contains("copy"), "{hello}");
    stop(server);
    // and A still has its own
    let (server, addr) = spawn_server(a.path(), data.path(), 0);
    let mut c = Client::connect_to(addr).await;
    assert_eq!(removals(&mut c).await.len(), 1);
    stop(server);
}

/// A library moved to another folder keeps its history: the old root is
/// not there any more.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_moved_library_keeps_its_history() {
    let top = tempfile::tempdir().unwrap();
    let a = library_with_id("moving");
    let first = top.path().join("first");
    std::fs::rename(a.path(), &first).unwrap();
    let data = tempfile::tempdir().unwrap();
    let (server, addr) = spawn_server(&first, data.path(), 0);
    edit(addr, "one").await;
    stop(server);
    let moved = top.path().join("moved");
    std::fs::rename(&first, &moved).unwrap();
    let (server, addr) = spawn_server(&moved, data.path(), 0);
    let hello = edit(addr, "two").await;
    assert!(!notes(&hello).contains("copy"), "{hello}");
    let mut c = Client::connect_to(addr).await;
    let v = c.request(json!({"t": "versions", "path": "a.md"})).await;
    // opened, saved "one", saved "two": one history
    assert_eq!(v["versions"].as_array().unwrap().len(), 3, "{v}");
    stop(server);
    // the new root is recorded: the old place, made again as another
    // library with the identifier, is now the copy
    std::fs::create_dir_all(first.join(".panda")).unwrap();
    std::fs::write(first.join(".panda/library.toml"), "id = \"moving\"\n").unwrap();
    std::fs::write(first.join("a.md"), "a\n").unwrap();
    let (server, addr) = spawn_server(&first, data.path(), 0);
    let hello = edit(addr, "three").await;
    assert!(notes(&hello).contains("taken for a copy"), "{hello}");
    stop(server);
}

/// A database from before roots were recorded adopts the first root
/// that opens it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_database_with_no_root_is_adopted() {
    let a = library_with_id("old-one");
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir(data.path().join("old-one")).unwrap();
    {
        let mut h =
            panda_core::history::History::open(&data.path().join("old-one").join("history.sqlite"))
                .unwrap();
        h.record("a.md", b"a\n", panda_core::history::Origin::Opened)
            .unwrap();
        h.record("a.md", b"older\n", panda_core::history::Origin::Saved)
            .unwrap();
        assert_eq!(h.root().unwrap(), None);
    }
    let (server, addr) = spawn_server(a.path(), data.path(), 0);
    let hello = edit(addr, "x").await;
    assert!(!notes(&hello).contains("copy"), "{hello}");
    let mut c = Client::connect_to(addr).await;
    let v = c.request(json!({"t": "versions", "path": "a.md"})).await;
    assert!(v["versions"].as_array().unwrap().len() >= 3, "{v}");
    stop(server);
    let h = panda_core::history::History::open_read_only(
        &data.path().join("old-one").join("history.sqlite"),
    )
    .unwrap();
    assert_eq!(h.root().unwrap(), Some(a.path().canonicalize().unwrap()));
}
