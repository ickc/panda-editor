//! The server as the macOS application runs it (`panda_server::shell`;
//! DESIGN, "The macOS application"): inside the process, under a secret
//! path, and stopped (the window closed, the application quit, another
//! folder opened) with what was typed on the disk.

mod common;

use std::collections::VecDeque;
use std::time::Duration;

use common::*;
use panda_server::shell;
use serde_json::json;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

#[test]
fn what_was_typed_is_on_disk_when_the_application_stops_the_server() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("a.md"), "one\n").unwrap();
    let running = shell::start(
        library.path(),
        data.path().to_path_buf(),
        "/nonexistent".into(),
        None,
        None,
    )
    .unwrap();
    let base = running.base().to_string();
    let client = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let c = client.block_on(async {
        // the page's WebSocket, at its address under the secret path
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
        let hello = c
            .request(json!({"t": "hello", "protocol": 0, "client": "test"}))
            .await;
        assert_eq!(hello["t"], "ok");
        // Cmd-S is the application's menu's: bound to nothing in the page
        let keymap = &hello["settings"]["keymap"];
        assert_eq!(
            keymap[0]["bindings"]["secondary-s"],
            serde_json::Value::Null,
            "{keymap}"
        );
        assert!(
            keymap[0]["bindings"]
                .as_object()
                .unwrap()
                .contains_key("secondary-s")
        );
        let opened = c.request(json!({"t": "open", "path": "a.md"})).await;
        let version = opened["version"].as_u64().unwrap();
        let pushed = c
            .request(json!({"t": "push", "path": "a.md", "version": version,
                "updates": [{"client": "c", "changes": insert(4, 3, " two")}]}))
            .await;
        assert_eq!(pushed["accepted"], true);
        c
    });
    // before the save's time has come, the client still connected
    running.stop();
    drop(c);
    assert_eq!(
        std::fs::read_to_string(library.path().join("a.md")).unwrap(),
        "one two\n"
    );
}

/// The iOS application's flush when it leaves the screen (DESIGN, "The
/// iOS application"): what was typed is on disk at once, before the save's
/// time has come, and the server goes on serving the same connection.
#[test]
fn a_flush_puts_what_was_typed_on_disk_and_the_server_goes_on() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("a.md"), "one\n").unwrap();
    let running = shell::start(
        library.path(),
        data.path().to_path_buf(),
        "/nonexistent".into(),
        None,
        None,
    )
    .unwrap();
    let base = running.base().to_string();
    let client = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let file = library.path().join("a.md");
    client.block_on(async {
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
        c.request(json!({"t": "hello", "protocol": 0, "client": "test"}))
            .await;
        let opened = c.request(json!({"t": "open", "path": "a.md"})).await;
        let version = opened["version"].as_u64().unwrap();
        let pushed = c
            .request(json!({"t": "push", "path": "a.md", "version": version,
                "updates": [{"client": "c", "changes": insert(4, 3, " two")}]}))
            .await;
        assert_eq!(pushed["accepted"], true);
        // before the save's time has come (300 ms)
        running.flush();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one two\n");
        // the same connection goes on, and so do the saves
        let pushed = c
            .request(json!({"t": "push", "path": "a.md", "version": version + 1,
                "updates": [{"client": "c", "changes": insert(8, 7, " three")}]}))
            .await;
        assert_eq!(pushed["accepted"], true, "{pushed}");
        running.flush();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one two three\n");
    });
    running.stop();
}

/// The iOS application's check on return and its file presenter's reports
/// (DESIGN, "The iOS application"; `tests/recheck.rs` tests them on a
/// server that does not watch): through the running server, a reported
/// path named by another name of the library.
#[test]
fn a_check_on_return_and_a_reported_change_through_the_running_server() {
    let top = tempfile::tempdir().unwrap();
    let library = top.path().join("library");
    std::fs::create_dir(&library).unwrap();
    test_system::symlink(&library, top.path().join("link"));
    let data = tempfile::tempdir().unwrap();
    std::fs::write(library.join("a.md"), "one\n").unwrap();
    let running = shell::start(
        &library,
        data.path().to_path_buf(),
        "/nonexistent".into(),
        None,
        None,
    )
    .unwrap();
    let base = running.base().to_string();
    let client = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    client.block_on(async {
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
        c.request(json!({"t": "hello", "protocol": 0, "client": "test"}))
            .await;
        c.request(json!({"t": "list"})).await;
        c.request(json!({"t": "open", "path": "a.md"})).await;
        std::fs::write(library.join("b.md"), "two\n").unwrap();
        let r = running.recheck().unwrap();
        assert_eq!((r.open, r.files), (1, 2), "{r:?}");
        // (whether the check or the system's watcher told first)
        c.wait(|m| m["t"] == "files" && m["present"].to_string().contains("b.md"))
            .await;
        std::fs::write(library.join("a.md"), "changed\n").unwrap();
        running.changed(&[top.path().join("link/a.md"), "/elsewhere/a.md".into()]);
        c.wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
            .await;
    });
    running.stop();
}

#[test]
fn a_new_note_is_untitled_and_saved_as_elsewhere() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(
        library.path().join("untitled.md"),
        "taken in another case\n",
    )
    .unwrap();
    let running = shell::start(
        library.path(),
        data.path().to_path_buf(),
        "/nonexistent".into(),
        None,
        None,
    )
    .unwrap();
    // (`untitled.md` takes `Untitled.md` too: the rules for names)
    let first = running.new_note().unwrap();
    assert_eq!(first, "Untitled 2.md");
    let second = running.new_note().unwrap();
    assert_eq!(second, "Untitled 3.md");
    assert_eq!(std::fs::read(library.path().join(&first)).unwrap(), b"");
    // typed in, not yet saved when the server stops: kept, on disk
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
        c.request(json!({"t": "hello", "protocol": 0, "client": "test"}))
            .await;
        let opened = c.request(json!({"t": "open", "path": first})).await;
        let version = opened["version"].as_u64().unwrap();
        let pushed = c
            .request(json!({"t": "push", "path": first, "version": version,
                "updates": [{"client": "c", "changes": insert(0, 0, "a word")}]}))
            .await;
        assert_eq!(pushed["accepted"], true);
        c
    });
    drop(c);
    // Save As: the bytes once saved, then the draft removed (the trash)
    assert_eq!(running.saved_bytes(&first).unwrap(), b"a word");
    assert!(running.saved_bytes("../x.md").is_err());
    running.remove_note(&first).unwrap();
    assert!(!library.path().join(&first).exists());
    assert!(running.remove_note(&first).is_err());
    // (a library that is not Drafts lets nothing go: its empty note, never
    // opened, stays at the stop)
    running.stop();
    assert_eq!(std::fs::read(library.path().join(&second)).unwrap(), b"");
}

/// A WebSocket of the page's to the server at `base`, greeted.
async fn page(base: &str) -> Client {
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
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "test"}))
        .await;
    assert_eq!(hello["t"], "ok");
    c
}

/// The first launch of all, with nothing to open: Drafts, whose window shows
/// the settings file too, before anything has made that file's folder.
#[test]
fn drafts_open_at_the_first_launch() {
    let home = tempfile::tempdir().unwrap();
    let drafts = home.path().join("Drafts");
    std::fs::create_dir(&drafts).unwrap();
    let data = home.path().join("data");
    let running = shell::start_drafts(
        &drafts,
        data.clone(),
        "/nonexistent".into(),
        Some(data.join("settings.json")),
        Duration::from_secs(10),
        home.path().join("tmp"),
        None,
    )
    .unwrap();
    assert_eq!(running.new_note().unwrap(), "Untitled.md");
}

/// Drafts' rule (DESIGN, "Windows, tabs and drafts"; `shell::start_drafts`):
/// a draft a page let go of (its tab closed, its connection gone) and no
/// page followed again for the idle time goes to the trash when it is
/// empty once saved; a draft with any text, one a page follows, one
/// followed again in time, one no page ever opened, stay. At the stop,
/// every draft a page had open and left empty goes too. A library that is
/// not Drafts lets nothing go.
#[test]
fn drafts_left_empty_are_let_go_and_nothing_else() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let drafts = folder.path();
    std::fs::write(drafts.join("never opened.md"), "").unwrap();
    std::fs::create_dir(drafts.join("sub")).unwrap();
    std::fs::write(drafts.join("sub/left.md"), "").unwrap();
    let idle = Duration::from_millis(600);
    let running = shell::start_drafts(
        drafts,
        data.path().to_path_buf(),
        "/nonexistent".into(),
        None,
        idle,
        data.path().join("tmp"),
        None,
    )
    .unwrap();
    let base = running.base().to_string();
    let names: Vec<String> = (0..6).map(|_| running.new_note().unwrap()).collect();
    let [left, typed, followed, again, dropped, at_stop] = names.as_slice() else {
        unreachable!()
    };
    let gone = |name: &str| !drafts.join(name).exists();
    let client = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    client.block_on(async {
        let mut c = page(&base).await;
        let mut d = page(&base).await;
        for name in [left, followed, again, "sub/left.md"] {
            c.request(json!({"t": "open", "path": name})).await;
        }
        d.request(json!({"t": "open", "path": dropped})).await;
        // a word typed, then its tab closed before the save's time
        let opened = c.request(json!({"t": "open", "path": typed})).await;
        let version = opened["version"].as_u64().unwrap();
        let pushed = c
            .request(json!({"t": "push", "path": typed, "version": version,
                "updates": [{"client": "c", "changes": insert(0, 0, "a word")}]}))
            .await;
        assert_eq!(pushed["accepted"], true);
        for name in [left, typed, again, "sub/left.md"] {
            c.request(json!({"t": "close", "path": name})).await;
        }
        // followed again within the idle time (a page loaded again)
        tokio::time::sleep(idle / 3).await;
        c.request(json!({"t": "open", "path": again})).await;
        // a page's connection gone: its drafts are let go of too
        drop(d);
        // not before the idle time
        assert!(!gone(left));
        tokio::time::sleep(idle * 2 + Duration::from_secs(1)).await;
        assert!(gone(left), "{left}");
        assert!(gone("sub/left.md"));
        assert!(gone(dropped), "{dropped}");
        assert_eq!(
            std::fs::read_to_string(drafts.join(typed)).unwrap(),
            "a word"
        );
        assert!(!gone(followed));
        assert!(!gone(again));
        assert!(!gone("never opened.md"));
        // into the trash, as a removal goes
        let trashed = files_under(&drafts.join(".panda/trash"));
        for name in [left, dropped, "left.md"] {
            assert!(
                trashed.iter().any(|p| p.ends_with(name)),
                "{name}: {trashed:?}"
            );
        }
        // open when the server stops
        c.request(json!({"t": "open", "path": at_stop})).await;
        drop(c);
    });
    // at the stop: what pages had open and left empty goes too, the
    // followed ones included (no page follows any more); a draft no page
    // opened stays
    running.stop();
    assert!(gone(followed));
    assert!(gone(again));
    assert!(gone(at_stop));
    assert_eq!(
        std::fs::read_to_string(drafts.join(typed)).unwrap(),
        "a word"
    );
    assert!(!gone("never opened.md"));
}

/// The person's settings file in the Drafts library (DESIGN, "The person's
/// settings file": Settings… opens it there; `Library::with_own`): listed
/// and opened by its name, typed into and saved in its own folder, through
/// Panda's folder for saving (nothing made beside it); never made,
/// renamed, moved or removed from the page; no other file of its folder
/// reached by any path. The keymap beside it, not there: neither listed
/// nor made.
#[test]
fn the_persons_settings_file_in_drafts_and_nothing_else_of_its_folder() {
    let folder = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let drafts = folder.path();
    let settings = config.path().join("settings.json");
    std::fs::write(&settings, "{}\n").unwrap();
    std::fs::write(config.path().join("recent.json"), "secret\n").unwrap();
    std::fs::write(drafts.join("Untitled.md"), "draft\n").unwrap();
    let temporary = data.path().join("tmp");
    let running = shell::start_drafts(
        drafts,
        data.path().to_path_buf(),
        "/nonexistent".into(),
        Some(settings.clone()),
        Duration::from_millis(300),
        temporary.clone(),
        None,
    )
    .unwrap();
    let base = running.base().to_string();
    let client = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    client.block_on(async {
        let mut c = page(&base).await;
        let list = c.request(json!({"t": "list"})).await;
        let names: Vec<&str> = list["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["path"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Untitled.md", "settings.json"], "{list}");
        let opened = c.request(json!({"t": "open", "path": "settings.json"})).await;
        assert_eq!(opened["text"], "{}\n", "{opened}");
        let version = opened["version"].as_u64().unwrap();
        let pushed = c
            .request(json!({"t": "push", "path": "settings.json", "version": version,
                "updates": [{"client": "c", "changes": insert(3, 1, "\"code\": {\"font\": \"Menlo\"}")}]}))
            .await;
        assert_eq!(pushed["accepted"], true, "{pushed}");
        // saved in its own folder (as an editor saves: a file renamed over
        // it), nothing else made there
        let want = "{\"code\": {\"font\": \"Menlo\"}}\n";
        for _ in 0..60 {
            if std::fs::read_to_string(&settings).unwrap() == want {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), want);
        let mut there: Vec<String> = std::fs::read_dir(config.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        there.sort();
        assert_eq!(there, ["recent.json", "settings.json"]);
        // the server follows it as the settings it is: the page hears them
        let m = tokio::time::timeout(Duration::from_secs(10), c.event("settings"))
            .await
            .expect("no settings event");
        assert_eq!(m["settings"]["code"]["font"], "Menlo", "{m}");
        // never made, renamed, moved or removed from the page
        for (asked, what) in [
            (json!({"t": "rename", "from": "settings.json", "to": "other.json"}), "rename"),
            (json!({"t": "rename", "from": "settings.json", "to": "sub/settings.json"}), "move"),
            (json!({"t": "rename", "from": "Untitled.md", "to": "settings.json"}), "rename over"),
            (json!({"t": "remove", "path": "settings.json"}), "remove"),
            (json!({"t": "create", "path": "settings.json", "text": "{}"}), "create"),
            (json!({"t": "create", "path": "keymap.json", "text": "[]"}), "create the keymap"),
            (json!({"t": "create-folder", "path": "keymap.json"}), "a folder"),
        ] {
            let answer = c.request(asked).await;
            assert_eq!(answer["t"], "error", "{what}: {answer}");
        }
        assert!(settings.exists());
        assert!(!config.path().join("keymap.json").exists());
        assert!(!drafts.join("keymap.json").exists() && !drafts.join("settings.json").exists());
        // no other file of its folder, by any path
        for path in [
            "recent.json",
            "../recent.json",
            "./settings.json",
            "Settings.json",
            "keymap.json",
            &format!("{}", config.path().join("recent.json").display()),
            &format!("../{}/recent.json", config.path().file_name().unwrap().to_string_lossy()),
        ] {
            let answer = c.request(json!({"t": "open", "path": path})).await;
            assert_eq!(answer["t"], "error", "{path}: {answer}");
        }
        // its versions are in Drafts' history
        let versions = c.request(json!({"t": "versions", "path": "settings.json"})).await;
        assert!(!versions["versions"].as_array().unwrap().is_empty(), "{versions}");
    });
    running.stop();
    // left empty: never let go as a draft
    assert!(settings.exists());
    let _ = temporary;
}

/// A made-up iCloud whose answer to "downloaded?" for `slow.md` waits
/// until the test lets it go (a re-scan of a large iCloud folder: 17 to
/// 22 s on the phone); a re-scan's thread (named `rescan`) that
/// waits there is said on `entered`. Reads, writes and moves are plain.
struct SlowCloud {
    gate: std::sync::Mutex<bool>,
    opened: std::sync::Condvar,
    entered: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

impl panda_core::coordinated::Coordinator for SlowCloud {
    fn read(
        &self,
        file: &std::path::Path,
        read: &mut dyn FnMut(&std::path::Path),
    ) -> std::io::Result<()> {
        read(file);
        Ok(())
    }
    fn write(
        &self,
        item: &std::path::Path,
        write: &mut dyn FnMut(&std::path::Path),
    ) -> std::io::Result<()> {
        write(item);
        Ok(())
    }
    fn moving(
        &self,
        from: &std::path::Path,
        to: &std::path::Path,
        f: &mut dyn FnMut(&std::path::Path, &std::path::Path) -> bool,
    ) -> std::io::Result<()> {
        f(from, to);
        Ok(())
    }
    fn remote_files(&self, files: &[std::path::PathBuf]) -> Vec<bool> {
        if files.iter().any(|f| f.ends_with("slow.md")) {
            if std::thread::current().name() == Some("rescan")
                && let Some(tx) = self.entered.lock().unwrap().as_ref()
            {
                let _ = tx.send(());
            }
            let mut open = self.gate.lock().unwrap();
            while !*open {
                open = self.opened.wait(open).unwrap();
            }
        }
        vec![false; files.len()]
    }
}

/// On the phone, leaving the screen waited 17 to 22 s for a re-scan
/// of a large iCloud folder to end (the list of libraries locked across
/// it). Here a re-scan waits inside the system's answer for as long as
/// the test likes; meanwhile everything leaving the screen does (the
/// flush of every library, with what was typed written), a switch's
/// lookup, a library added and one forgotten all go on at once.
#[test]
fn leaving_a_switch_and_a_forget_never_wait_on_a_rescan() {
    let top = tempfile::tempdir().unwrap();
    let (la, lb, lc) = (
        top.path().join("a"),
        top.path().join("b"),
        top.path().join("c"),
    );
    for d in [&la, &lb, &lc] {
        std::fs::create_dir(d).unwrap();
        std::fs::write(d.join("n.md"), "one\n").unwrap();
    }
    let data = tempfile::tempdir().unwrap();
    let cloud = std::sync::Arc::new(SlowCloud {
        gate: std::sync::Mutex::new(false),
        opened: std::sync::Condvar::new(),
        entered: std::sync::Mutex::new(None),
    });
    let start = |path: &std::path::Path, coordinated: bool| {
        shell::start_coordinated(
            path,
            data.path().to_path_buf(),
            "/nonexistent".into(),
            None,
            None,
            coordinated.then(|| panda_server::Coordination {
                coordinator: cloud.clone(),
                temporary: top.path().join("panda-saves"),
            }),
        )
        .unwrap()
    };
    let servers = std::sync::Arc::new(shell::Servers::<shell::Running>::default());
    servers.insert("a".into(), start(&la, true));
    servers.insert("b".into(), start(&lb, false));
    // (a library opened while the re-scan waits: its server started here,
    // outside the test's own runtime)
    let c_server = start(&lc, false);
    let base = servers.get("a").unwrap().base().to_string();
    let client = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    client.block_on(async {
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
        c.request(json!({"t": "hello", "protocol": 0, "client": "test"}))
            .await;
        c.request(json!({"t": "list"})).await;
        let opened = c.request(json!({"t": "open", "path": "n.md"})).await;
        let version = opened["version"].as_u64().unwrap();
        // a note that came while away: the re-scan asks about it, slowly
        std::fs::write(la.join("slow.md"), "slow\n").unwrap();
        let (tx, entered) = std::sync::mpsc::channel();
        *cloud.entered.lock().unwrap() = Some(tx);
        let rescan = {
            let servers = servers.clone();
            std::thread::Builder::new()
                .name("rescan".into())
                .spawn(move || servers.recheck("a"))
                .unwrap()
        };
        entered
            .recv_timeout(Duration::from_secs(10))
            .expect("the re-scan asked about the slow note");
        // typed, not yet saved (the save's time is 300 ms)
        let pushed = c
            .request(json!({"t": "push", "path": "n.md", "version": version,
                "updates": [{"client": "c", "changes": insert(4, 3, " two")}]}))
            .await;
        assert_eq!(pushed["accepted"], true);
        // leaving the screen, a switch, a library opened and one forgotten:
        // all done while the re-scan waits (each on a thread of its own, so
        // that a wait would show as a timeout, not as a hung test)
        let (done, finished) = std::sync::mpsc::channel();
        {
            let servers = servers.clone();
            std::thread::spawn(move || {
                let flushed = servers.flush();
                let switched = servers.get("b").map(|s| s.address());
                servers.insert("c".into(), c_server);
                let forgotten = servers.remove("b").unwrap();
                shell::Servers::stop(forgotten, |s| s.stop());
                let _ = done.send((flushed, switched.is_some(), servers.len()));
            });
        }
        let (flushed, switched, left) = finished
            .recv_timeout(Duration::from_secs(5))
            .expect("leaving, a switch and a forget must not wait on the re-scan");
        assert_eq!((flushed, switched, left), (2, true, 2));
        assert_eq!(
            std::fs::read_to_string(la.join("n.md")).unwrap(),
            "one two\n"
        );
        assert!(!rescan.is_finished(), "the re-scan was still waiting");
        // the re-scan let go: it ends, and found the note that came
        *cloud.gate.lock().unwrap() = true;
        cloud.opened.notify_all();
        let r = rescan.join().unwrap().expect("a served library");
        // (or the watcher, which waited too, told the pages of it first)
        assert!(r.files == 2 && r.came <= 1, "{r:?}");
        c.wait(|m| m["t"] == "files" && m["present"].to_string().contains("slow.md"))
            .await;
    });
    for s in servers.drain() {
        shell::Servers::stop(s, |s| s.stop());
    }
}

#[test]
fn one_look_at_a_time_and_one_more_after_it() {
    let looks = shell::Looks::default();
    assert!(looks.ask(), "none under way: look");
    assert!(!looks.ask(), "one under way: one more noted");
    assert!(!looks.ask(), "asked again: still one more");
    assert!(looks.ended(), "the one more, now");
    assert!(!looks.ended(), "nothing more");
    assert!(looks.ask(), "none under way again");
}

/// The GitHub build's first start (`shell::carry_over`; DESIGN, "The
/// macOS application", "What the sandboxed builds kept"): the sandboxed
/// build's data folder and Drafts copied (the container left as it was),
/// Drafts' history and trust following it to its new place, a symbolic
/// link left out, the record written; once only; a stop half way done
/// again; nothing to do without a container.
#[test]
fn the_sandboxed_builds_state_is_carried_over_once() {
    let tmp = tempfile::tempdir().unwrap();
    let container = tmp.path().join("Containers/dev.kolen.panda/Data");
    let old_data = container.join("Library/Application Support/panda");
    let old_drafts = container.join("Documents/Drafts");
    std::fs::create_dir_all(&old_drafts).unwrap();
    std::fs::write(old_drafts.join("Untitled.md"), "a draft\n").unwrap();
    let running = shell::start_drafts(
        &old_drafts,
        old_data.clone(),
        "/nonexistent".into(),
        None,
        Duration::from_secs(60),
        container.join("tmp"),
        None,
    )
    .unwrap();
    running.stop();
    let old_drafts = panda_core::paths::real(&old_drafts).unwrap();
    panda_core::trust::set(&old_data, &old_drafts, true).unwrap();
    shell::write_recent(&old_data, &[], Some(&shell::Last::Drafts)).unwrap();
    test_system::symlink(tmp.path(), old_data.join("elsewhere"));
    let id = panda_core::settings::peek(&old_drafts).id;
    assert!(old_data.join(&id).join("history.sqlite").is_file());

    let root = tmp
        .path()
        .join("Application Support/dev.kolen.panda.github");
    let (data, drafts) = (root.join("data"), root.join("Drafts"));
    let said = shell::carry_over(&container, &data, &drafts)
        .unwrap()
        .unwrap();
    assert!(
        said.contains("Drafts (") && said.contains("the data folder ("),
        "{said}"
    );
    assert_eq!(
        std::fs::read_to_string(drafts.join("Untitled.md")).unwrap(),
        "a draft\n"
    );
    assert!(
        old_drafts.join("Untitled.md").is_file(),
        "copied, not moved"
    );
    assert!(old_data.join("recent.json").is_file());
    assert_eq!(shell::last(&data), Some(shell::Last::Drafts));
    assert!(!data.join("elsewhere").exists(), "a link is not followed");
    assert!(data.join(shell::CARRIED_FILE).is_file());
    let drafts = panda_core::paths::real(&drafts).unwrap();
    assert_eq!(panda_core::trust::is_trusted(&data, &drafts), Ok(true));
    // its history its own, not a copy's
    let (folder, note) = panda_core::settings::history_folder(&data, &drafts, &id);
    assert_eq!((folder, note), (data.join(&id), None));
    // the old one still the old one's
    let (folder, _) = panda_core::settings::history_folder(&old_data, &old_drafts, &id);
    assert_eq!(folder, old_data.join(&id));
    // once
    assert!(shell::carry_over(&container, &data, &drafts).is_none());

    // a stop half way: done again from the start
    let again = tmp.path().join("again");
    std::fs::create_dir_all(again.join("data.carrying/junk")).unwrap();
    let said = shell::carry_over(&container, &again.join("data"), &again.join("Drafts"));
    assert!(said.unwrap().is_ok());
    assert!(!again.join("data.carrying").exists());
    assert!(!again.join("data/junk").exists());
    assert!(again.join("data/recent.json").is_file());

    // no container: nothing
    let none = tmp.path().join("none");
    assert!(shell::carry_over(&none, &none.join("data"), &none.join("Drafts")).is_none());
}
