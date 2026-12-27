//! A library whose reads and writes go through the system's file
//! coordination (DESIGN, "Coordinated reads and saves"): the integrity
//! rules through the seam, proved with a recording coordinator (it records
//! each call in order, and can refuse, hand back another path, or let
//! another program write between Panda's read and its write).

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use panda_core::coordinated::recording::Recording;
use panda_server::Coordination;
use serde_json::json;

/// The test's server, its recording coordinator, and Panda's own folder
/// for temporaries.
struct Coordinated {
    s: Server,
    rec: Arc<Recording>,
    _tmp: tempfile::TempDir,
    temporary: PathBuf,
}

async fn start_in(tmp: tempfile::TempDir, watch: bool) -> Coordinated {
    let rec = Recording::new();
    let temporary = tmp.path().join("panda-saves");
    let s = start_coordinated(
        Coordination {
            coordinator: rec.clone(),
            temporary: temporary.clone(),
        },
        watch,
    )
    .await;
    Coordinated {
        s,
        rec,
        _tmp: tmp,
        temporary,
    }
}

async fn start(watch: bool) -> Coordinated {
    start_in(tempfile::tempdir().unwrap(), watch).await
}

impl Coordinated {
    fn root(&self) -> PathBuf {
        panda_core::paths::real(self.s.library.path()).unwrap()
    }

    /// The calls so far, paths relative to the library (`TMP` for Panda's
    /// own folder), and none kept.
    fn calls(&self) -> Vec<String> {
        let slashed = |c: &str| match cfg!(windows) {
            true => c.replace('\\', "/"),
            false => c.to_string(),
        };
        let root = slashed(&format!("{}/", self.root().display()));
        self.rec
            .take()
            .into_iter()
            .map(|c| slashed(&c).replace(&root, ""))
            .collect()
    }

    /// Every name in the library, hidden ones too, but `.panda`'s own.
    fn names(&self) -> Vec<String> {
        fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let e = e.unwrap();
                let name = format!("{prefix}{}", e.file_name().to_string_lossy());
                if name == ".panda" {
                    continue;
                }
                if e.file_type().unwrap().is_dir() {
                    walk(&e.path(), &format!("{name}/"), out);
                }
                out.push(name);
            }
        }
        let mut out = Vec::new();
        walk(&self.root(), "", &mut out);
        out.sort();
        out
    }

    fn nothing_temporary(&self) {
        let names = self.names();
        assert!(
            names.iter().all(|n| !n.contains(".panda-")),
            "a temporary in the library: {names:?}"
        );
        assert_eq!(
            std::fs::read_dir(&self.temporary).unwrap().count(),
            0,
            "Panda's own folder for saving is not empty"
        );
    }
}

const A: &str = "# Title\n\nSome text.\n";

async fn open(c: &mut Client, path: &str) -> u64 {
    let opened = c.request(json!({"t": "open", "path": path})).await;
    assert_eq!(opened["t"], "ok", "{opened}");
    opened["version"].as_u64().unwrap()
}

async fn push(c: &mut Client, path: &str, v: u64, len: usize, at: usize, text: &str) {
    let pushed = c
        .request(json!({"t": "push", "path": path, "version": v,
            "updates": [{"client": "c", "changes": insert(len, at, text)}]}))
        .await;
    assert_eq!(pushed["accepted"], true, "{pushed}");
}

/// The error a page hears for a document, unasked.
async fn error_about(c: &mut Client) -> String {
    let e = c.wait(|m| m["t"] == "error" && m.get("id").is_none()).await;
    e["message"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn the_settings_file_is_made_through_the_coordinator() {
    let t = start(false).await;
    let calls = t.calls();
    // `.panda`, its settings file and its `.gitignore`: each a coordinated
    // write, nothing else, nothing nested
    assert_eq!(
        calls,
        [
            ".panda/library.toml read",
            ".panda/vault.toml read",
            ".panda write",
            ".panda/library.toml write",
            ".panda/.gitignore write",
        ]
        .map(|c| {
            let (p, what) = c.rsplit_once(' ').unwrap();
            format!("{what} {p}")
        }),
    );
    assert!(t.root().join(".panda/library.toml").is_file());
    assert!(t.root().join(".panda/.gitignore").is_file());
    t.nothing_temporary();
}

#[tokio::test]
async fn opening_and_saving_are_coordinated_and_the_temporary_is_never_in_the_library() {
    let t = start(false).await;
    let mut c = Client::connect(&t.s).await;
    t.calls();
    // the list and search: never coordinated (they read names, and many
    // files)
    let list = c.request(json!({"t": "list"})).await;
    assert_eq!(list["t"], "ok", "{list}");
    let found = c.request(json!({"t": "search", "query": "text"})).await;
    assert!(!found["hits"].as_array().unwrap().is_empty(), "{found}");
    assert_eq!(t.calls(), Vec::<String>::new());
    // opening: coordinated reads (the note read, then checked against its
    // journal)
    let v = open(&mut c, "a.md").await;
    assert_eq!(t.calls(), ["read a.md", "read a.md"]);
    // a save: the read before it, then the write, inside which the file is
    // read again and replaced through Panda's own folder
    push(&mut c, "a.md", v, A.len(), 0, "typed ").await;
    c.saved_after(v).await;
    assert_eq!(t.calls(), ["read a.md", "write a.md"]);
    assert_eq!(
        std::fs::read_to_string(t.s.file("a.md")).unwrap(),
        format!("typed {A}")
    );
    t.nothing_temporary();
}

/// A library's plugins: their files read in coordinated reads when there
/// are any (the test above: a library without them has no such call), and a
/// read refused, as of a file that is not fetched yet, is tried again.
#[cfg(feature = "plugins")]
#[tokio::test]
async fn the_plugins_files_are_read_through_the_coordinator_and_again_when_refused() {
    let t = start(false).await;
    let manifest = "[workspace]\nname = \"a\"\nchannels = [\"https://prefix.dev/pandoc-forge\"]\nplatforms = [\"wasi-wasm32\"]\n\n[dependencies]\na = \"*\"\n";
    std::fs::write(t.root().join(".panda/pixi.toml"), manifest).unwrap();
    let mut c = Client::connect(&t.s).await;
    t.calls();
    *t.rec.refuse.lock().unwrap() = true;
    let now = c.request(json!({"t": "plugins"})).await;
    let note = now["note"].as_str().unwrap();
    assert!(note.contains("pixi.toml: the coordinator refused"), "{now}");
    *t.rec.refuse.lock().unwrap() = false;
    let now = c.request(json!({"t": "plugins"})).await;
    let note = now["note"].as_str().unwrap();
    assert!(note.contains("not chosen yet"), "{now}");
    assert_eq!(
        t.calls(),
        [
            "read .panda/pixi.toml refused",
            "read .panda/pixi.toml",
            "read .panda/pixi.lock",
        ]
    );
    // understood: not read again
    c.request(json!({"t": "plugins"})).await;
    assert_eq!(t.calls(), Vec::<String>::new());
}

/// The temporary folder on another disk than the library: the rename
/// across disks is refused, so the save is, which proves the temporary is
/// made there and not beside the note; the file is as it was, the text
/// kept, the page told. (Not on Windows, where no library is coordinated,
/// and a second disk is not there to be tried.)
#[cfg(unix)]
#[tokio::test]
async fn a_save_whose_rename_fails_leaves_the_file_as_it_was() {
    use std::os::unix::fs::MetadataExt;
    let Ok(shm) = tempfile::tempdir_in("/dev/shm") else {
        eprintln!("no /dev/shm: not tested");
        return;
    };
    let t = start_in(shm, false).await;
    if std::fs::metadata(t.root()).unwrap().dev() == std::fs::metadata(&t.temporary).unwrap().dev()
    {
        eprintln!("one disk: not tested");
        return;
    }
    let mut c = Client::connect(&t.s).await;
    let v = open(&mut c, "a.md").await;
    push(&mut c, "a.md", v, A.len(), 0, "typed ").await;
    let e = error_about(&mut c).await;
    assert!(
        e.contains("was not saved") && e.contains("another disk"),
        "{e}"
    );
    assert_eq!(std::fs::read_to_string(t.s.file("a.md")).unwrap(), A);
    t.nothing_temporary();
    // the typing is the document's still (and its journal's: rule 3)
    let again = c.request(json!({"t": "open", "path": "a.md"})).await;
    assert_eq!(again["text"], format!("typed {A}"));
}

#[tokio::test]
async fn a_change_written_between_the_read_and_the_write_is_merged_not_overwritten() {
    // (not watched: the change is found only by the read inside the write)
    let t = start(false).await;
    let mut c = Client::connect(&t.s).await;
    let v = open(&mut c, "a.md").await;
    t.calls();
    // another program's coordinated write, served just before Panda's: it
    // changes the last line
    let theirs = A.replace("Some text.", "Their text.");
    let written = theirs.clone();
    *t.rec.before_write.lock().unwrap() = Some(Box::new(move |file: &Path| {
        std::fs::write(file, &written).unwrap();
    }));
    // typed on the first line
    push(&mut c, "a.md", v, A.len(), 2, "My ").await;
    c.saved_after(v).await;
    // the file holds both: the write that met the change wrote nothing,
    // the change was read and merged, then written in a second write
    assert_eq!(
        std::fs::read_to_string(t.s.file("a.md")).unwrap(),
        "# My Title\n\nTheir text.\n"
    );
    let calls = t.calls();
    assert_eq!(
        calls[..4],
        ["read a.md", "write a.md", "read a.md", "write a.md"],
        "{calls:?}"
    );
    assert!(calls.iter().all(|c| !c.starts_with("nested")), "{calls:?}");
    // the history has their version, from the disk
    let versions = c.request(json!({"t": "versions", "path": "a.md"})).await;
    let origins: Vec<&str> = versions["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["origin"].as_str().unwrap())
        .collect();
    assert!(origins.contains(&"disk"), "{versions}");
    t.nothing_temporary();
}

#[tokio::test]
async fn a_conflict_found_at_save_time_is_kept_beside_and_nothing_is_nested() {
    let t = start(false).await;
    let mut c = Client::connect(&t.s).await;
    let v = open(&mut c, "a.md").await;
    t.calls();
    // the same line changed by both
    let theirs = A.replace("Some text.", "Their text.");
    let written = theirs.clone();
    *t.rec.before_write.lock().unwrap() = Some(Box::new(move |file: &Path| {
        std::fs::write(file, &written).unwrap();
    }));
    let at = A.find("Some").unwrap();
    push(&mut c, "a.md", v, A.len(), at, "Mine. ").await;
    let e = c.event("conflict").await;
    let copy = e["copy"].as_str().unwrap().to_string();
    assert_eq!(std::fs::read_to_string(t.s.file(&copy)).unwrap(), theirs);
    c.saved_after(v).await;
    let calls = t.calls();
    assert!(calls.iter().all(|c| !c.starts_with("nested")), "{calls:?}");
    assert!(
        calls.iter().any(|c| c == &format!("write {copy}")),
        "the copy not coordinated: {calls:?}"
    );
    // the document's line kept in the note
    let text = std::fs::read_to_string(t.s.file("a.md")).unwrap();
    assert!(text.contains("Mine. Some text."), "{text}");
    t.nothing_temporary();
}

#[tokio::test]
async fn a_refusal_of_the_system_leaves_the_file_and_the_save_is_tried_again() {
    let t = start(false).await;
    let mut c = Client::connect(&t.s).await;
    let v = open(&mut c, "a.md").await;
    *t.rec.refuse.lock().unwrap() = true;
    push(&mut c, "a.md", v, A.len(), 0, "typed ").await;
    let e = error_about(&mut c).await;
    assert!(e.contains("was not saved"), "{e}");
    assert_eq!(std::fs::read_to_string(t.s.file("a.md")).unwrap(), A);
    // allowed again: the saver tries again by itself (2 s)
    *t.rec.refuse.lock().unwrap() = false;
    c.saved_after(v).await;
    assert_eq!(
        std::fs::read_to_string(t.s.file("a.md")).unwrap(),
        format!("typed {A}")
    );
    t.nothing_temporary();
}

#[tokio::test]
async fn another_path_handed_back_is_never_written() {
    let t = start(false).await;
    let mut c = Client::connect(&t.s).await;
    let v = open(&mut c, "a.md").await;
    let other = t.s.file("sub/b.md");
    // the save's coordinated write hands back b.md: another program is
    // moving a.md there at that moment
    *t.rec.elsewhere.lock().unwrap() = Some(other.clone());
    push(&mut c, "a.md", v, A.len(), 0, "typed ").await;
    let e = error_about(&mut c).await;
    assert!(e.contains("being moved"), "{e}");
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "b\n");
    assert_eq!(std::fs::read_to_string(t.s.file("a.md")).unwrap(), A);
    // then saved where it is
    c.saved_after(v).await;
    assert_eq!(
        std::fs::read_to_string(t.s.file("a.md")).unwrap(),
        format!("typed {A}")
    );
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "b\n");
}

#[tokio::test]
async fn making_renaming_moving_and_removing_are_coordinated() {
    // (a long pause: the typing is not saved when the rename comes)
    let t = start(false).await;
    let mut c = Client::connect(&t.s).await;
    t.calls();
    let made = c
        .request(json!({"t": "create", "path": "new/idea", "text": "# Idea\n"}))
        .await;
    assert_eq!(made["path"], "new/idea.md", "{made}");
    assert_eq!(t.calls(), ["write new", "write new/idea.md"]);
    // a copy: the file read, the copy written
    let copy = c
        .request(json!({"t": "duplicate", "path": "new/idea.md"}))
        .await;
    assert_eq!(copy["path"], "new/idea copy.md", "{copy}");
    let calls = t.calls();
    for want in ["read new/idea.md", "write new/idea copy.md"] {
        assert!(calls.iter().any(|c| c == want), "{calls:?}");
    }
    assert!(calls.iter().all(|c| !c.starts_with("nested")), "{calls:?}");
    assert_eq!(
        std::fs::read_to_string(t.s.file("new/idea copy.md")).unwrap(),
        "# Idea\n"
    );
    let folder = c
        .request(json!({"t": "create-folder", "path": "box"}))
        .await;
    assert_eq!(folder["t"], "ok", "{folder}");
    assert_eq!(t.calls(), ["write box"]);
    // an open note with typing not saved yet, renamed: saved first (the
    // read, the write), then moved
    let v = open(&mut c, "new/idea.md").await;
    t.calls();
    push(&mut c, "new/idea.md", v, "# Idea\n".len(), 2, "Big ").await;
    let renamed = c
        .request(json!({"t": "rename", "from": "new/idea.md", "to": "box/idea.md"}))
        .await;
    assert_eq!(renamed["t"], "ok", "{renamed}");
    let calls = t.calls();
    let moved = calls
        .iter()
        .position(|c| c == "move new/idea.md -> box/idea.md")
        .unwrap_or_else(|| panic!("{calls:?}"));
    assert_eq!(calls[moved + 1], "moved true", "{calls:?}");
    // (nothing after, but the note may be read already where it is now)
    assert!(
        calls[moved + 2..].iter().all(|c| c.starts_with("read ")),
        "{calls:?}"
    );
    assert_eq!(
        std::fs::read_to_string(t.s.file("box/idea.md")).unwrap(),
        "# Big Idea\n"
    );
    // removed: a move into the trash
    let removed = c.request(json!({"t": "remove", "path": "box"})).await;
    assert_eq!(removed["t"], "ok", "{removed}");
    let calls = t.calls();
    let moved = calls
        .iter()
        .find(|c| c.starts_with("move box -> .panda/trash/"))
        .unwrap_or_else(|| panic!("{calls:?}"));
    assert!(moved.ends_with("/box"), "{moved}");
    assert!(calls.iter().all(|c| !c.starts_with("nested")), "{calls:?}");
    assert!(!t.s.file("box").exists());
    t.nothing_temporary();
}

#[tokio::test]
async fn a_note_not_on_the_device_is_marked_and_not_searched_unless_asked() {
    let t = start(false).await;
    let away = t.root().join("sub/b.md");
    t.rec.remote.lock().unwrap().insert(away.clone());
    let mut c = Client::connect(&t.s).await;
    t.calls();
    let list = c.request(json!({"t": "list"})).await;
    let files = list["files"].as_array().unwrap();
    for f in files {
        // (the field only where it is true)
        assert_eq!(f.get("remote").is_some(), f["path"] == "sub/b.md", "{f}");
    }
    let b = files.iter().find(|f| f["path"] == "sub/b.md").unwrap();
    assert_eq!(b["remote"], true);
    // a search leaves it, and says so
    let found = c.request(json!({"t": "search", "query": "b"})).await;
    assert_eq!(found["remote"], 1, "{found}");
    assert!(
        found["hits"]
            .as_array()
            .unwrap()
            .iter()
            .all(|h| h["path"] != "sub/b.md"),
        "{found}"
    );
    assert!(t.rec.fetched.lock().unwrap().is_empty());
    // asked to: fetched first, all at once, then read
    let found = c
        .request(json!({"t": "search", "query": "b", "fetch": true}))
        .await;
    assert!(found.get("remote").is_none(), "{found}");
    assert!(
        found["hits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["path"] == "sub/b.md"),
        "{found}"
    );
    assert_eq!(*t.rec.fetched.lock().unwrap(), [away]);
    // the search read nothing through the coordinator
    assert!(t.calls().iter().all(|c| !c.starts_with("read")));
}

#[tokio::test]
async fn temporaries_left_by_a_stopped_save_are_looked_for_in_pandas_folder_only() {
    let t = start(false).await;
    // a process that has ended
    let mut child = std::process::Command::new("true").spawn().unwrap();
    let gone = child.id();
    child.wait().unwrap();
    let stale = t.temporary.join(format!(".a.md.panda-{gone}-0.tmp"));
    std::fs::write(&stale, "half").unwrap();
    let in_library = t.root().join(format!(".b.md.panda-{gone}-0.tmp"));
    std::fs::write(&in_library, "someone's").unwrap();
    // a second server on the library (another data folder: no lock
    // between them), as at the next start
    let data = tempfile::tempdir().unwrap();
    let second = panda_server::AppState::new(panda_server::Config {
        library: t.root(),
        data: data.path().to_path_buf(),
        ui: data.path().join("ui"),
        allow_login: None,
        tailnet_name: None,
        secret: None,
        debounce: Duration::from_millis(50),
        watch: false,
        settings: None,
        memory: false,
        shell_keys: Vec::new(),
        lone: None,
        own: None,
        trusted: false,
        host: None,
        coordination: Some(Coordination {
            coordinator: t.rec.clone(),
            temporary: t.temporary.clone(),
        }),
        read_only: false,
        git: false,
        application: false,
        sync: None,
    })
    .unwrap();
    // Panda's own folder cleaned; nothing in the library removed or renamed
    assert!(!stale.exists());
    assert_eq!(std::fs::read_to_string(&in_library).unwrap(), "someone's");
    drop(second);
}

/// A re-scan (the check on return, "the folder changed") asks the system
/// only about the files that came or changed since the last listing,
/// and tells the pages of a note whose mark changed: one let go by
/// the system while nothing watched is marked, one fetched is unmarked.
/// (Not on Windows, where a file has no time of its change alone, and no
/// library is coordinated.)
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_rescan_asks_only_about_what_changed_and_tells_the_marks_that_changed() {
    let t = start(false).await;
    let mut c = Client::connect(&t.s).await;
    let list = c.request(json!({"t": "list"})).await;
    let n = list["files"].as_array().unwrap().len();
    assert!(n >= 2, "{list}");
    let asked = || std::mem::take(&mut *t.rec.asked.lock().unwrap()).len();
    assert_eq!(asked(), n);
    let recheck = || {
        let state = t.s.state.clone();
        tokio::task::spawn_blocking(move || state.docs.recheck())
    };
    // nothing changed: the walk asks nothing
    let r = recheck().await.unwrap();
    assert_eq!(
        (r.files, r.came, r.went, r.marked, asked()),
        (n, 0, 0, 0, 0)
    );
    // let go by the system: only its change time moves
    let away = t.root().join("a.md");
    t.rec.remote.lock().unwrap().insert(away.clone());
    let touch = |p: &Path| {
        let m = std::fs::metadata(p).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::set_permissions(p, m.permissions()).unwrap();
    };
    touch(&away);
    let r = recheck().await.unwrap();
    assert_eq!((r.came, r.marked, asked()), (0, 1, 1), "{r:?}");
    let f = c.event("files").await;
    assert_eq!(f["present"][0]["path"], "a.md", "{f}");
    assert_eq!(f["present"][0]["remote"], true, "{f}");
    // fetched again
    t.rec.remote.lock().unwrap().clear();
    touch(&away);
    let r = recheck().await.unwrap();
    assert_eq!((r.marked, asked()), (1, 1), "{r:?}");
    let f = c.event("files").await;
    assert_eq!(f["present"][0]["path"], "a.md", "{f}");
    assert!(f["present"][0].get("remote").is_none(), "{f}");
}

/// The listing told as it comes (DESIGN, "The first opening of a library,
/// shown as it happens"): a folder whose part is held (its files' question
/// "downloaded?" not answered, as iOS's fetching of a folder holds it)
/// makes `list` answer within a moment with what is listed so far,
/// `arriving`; a page that asks meanwhile gets the same, and an `open`
/// does not wait for the listing; when the folder comes, both are sent it
/// and that the list is whole; a page that asks after gets the whole.
#[tokio::test]
async fn a_slow_listing_is_told_as_it_comes() {
    let t = start(false).await;
    // (the made-up library's notes taken away: the root has no file Panda
    // lists, so the first question is the folder `slow`'s)
    for e in std::fs::read_dir(t.root()).unwrap() {
        let e = e.unwrap();
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if e.file_type().unwrap().is_dir() {
            std::fs::remove_dir_all(e.path()).unwrap();
        } else {
            std::fs::remove_file(e.path()).unwrap();
        }
    }
    std::fs::create_dir(t.root().join("empty")).unwrap();
    std::fs::create_dir(t.root().join("slow")).unwrap();
    std::fs::write(t.root().join("slow/a.md"), A).unwrap();
    let (release, held) = std::sync::mpsc::channel::<()>();
    *t.rec.before_remote.lock().unwrap() = Some(Box::new(move || {
        let _ = held.recv();
    }));
    let mut c1 = Client::connect(&t.s).await;
    let asked = std::time::Instant::now();
    let a1 = c1.request(json!({"t": "list"})).await;
    assert!(
        cfg!(all(target_os = "macos", target_arch = "x86_64"))
            || asked.elapsed() < Duration::from_secs(2),
        "{:?}",
        asked.elapsed()
    );
    assert_eq!(a1["arriving"], true, "{a1}");
    assert_eq!(a1["folders"], json!(["empty"]), "{a1}");
    assert_eq!(a1["files"], json!([]), "{a1}");
    let mut c2 = Client::connect(&t.s).await;
    let a2 = c2.request(json!({"t": "list"})).await;
    assert_eq!(a2["arriving"], true, "{a2}");
    assert_eq!(a2["folders"], json!(["empty"]), "{a2}");
    // the connection's other requests go on
    open(&mut c1, "slow/a.md").await;
    release.send(()).unwrap();
    for c in [&mut c1, &mut c2] {
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        loop {
            let m = c.event("listing").await;
            files.extend(
                m["files"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|f| f["path"].clone()),
            );
            folders.extend(m["folders"].as_array().cloned().unwrap_or_default());
            if m["whole"] == true {
                break;
            }
        }
        assert_eq!(files, [json!("slow/a.md")]);
        assert_eq!(folders, [json!("slow")]);
    }
    // after: the whole at once
    let mut c3 = Client::connect(&t.s).await;
    let a3 = c3.request(json!({"t": "list"})).await;
    assert!(a3.get("arriving").is_none(), "{a3}");
    assert_eq!(a3["files"][0]["path"], "slow/a.md", "{a3}");
    assert_eq!(a3["folders"], json!(["empty", "slow"]), "{a3}");
}
