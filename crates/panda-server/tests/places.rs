//! A file's place on the computer over the WebSocket (DESIGN, "A file's
//! place on the computer"): what each kind of host has the page offer; the
//! application told only a path that the library checked, never one of the
//! page's; its own words when it cannot.

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};

use common::{Client, Server, start, start_hosted};
use panda_core::protocol::FileManager;
use panda_server::host::{Host, HostLibrary};
use serde_json::{Value, json};

/// An application with the file manager `manager` (none: a phone's), which
/// records what it is asked, and fails when `fails`.
struct App {
    manager: Option<FileManager>,
    fails: bool,
    asked: Mutex<Vec<String>>,
}

impl App {
    fn new(manager: Option<FileManager>) -> Arc<App> {
        Arc::new(App {
            manager,
            fails: false,
            asked: Mutex::default(),
        })
    }
    fn said(&self, what: String) -> Result<(), String> {
        self.asked.lock().unwrap().push(what);
        if self.fails {
            Err("No file manager answered.".into())
        } else {
            Ok(())
        }
    }
    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().drain(..).collect()
    }
}

impl Host for App {
    fn libraries(&self) -> Vec<HostLibrary> {
        vec![]
    }
    fn switch(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn open_folder(&self, _: Option<&str>) -> Result<(), String> {
        Ok(())
    }
    fn forget(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn file_manager(&self) -> Option<FileManager> {
        self.manager
    }
    fn reveal(&self, path: &Path) -> Result<(), String> {
        self.said(format!("reveal {}", path.display()))
    }
    fn copy(&self, text: &str) -> Result<(), String> {
        self.said(format!("copy {text}"))
    }
}

/// A page of `s`, and what it is told of places.
async fn page(s: &Server) -> (Client, Value) {
    let mut c = Client::connect(s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "again"}))
        .await;
    let places = hello.get("places").cloned().unwrap_or_default();
    (c, places)
}

/// A folder and two notes, with names that a command line or an address
/// would take apart.
fn fill(s: &Server) -> std::path::PathBuf {
    let root = panda_core::paths::real(&s.file("")).unwrap();
    std::fs::create_dir_all(root.join("two words")).unwrap();
    std::fs::write(root.join("two words").join("a, #1 日.md"), "a\n").unwrap();
    std::fs::write(root.join("plain.md"), "p\n").unwrap();
    root
}

#[tokio::test]
async fn each_kind_of_host_has_the_page_offer_its_own() {
    // a browser: the path in the library, the page's own to copy
    let s = start().await;
    fill(&s);
    let (mut c, places) = page(&s).await;
    let sep = std::path::MAIN_SEPARATOR.to_string();
    assert_eq!(places, json!({"separator": sep}));
    for r in [
        json!({"t": "reveal", "path": "plain.md"}),
        json!({"t": "copy-path", "path": "plain.md"}),
        json!({"t": "copy-path", "path": "plain.md", "relative": true}),
    ] {
        let a = c.request(r.clone()).await;
        assert_eq!(a["code"], "no-libraries", "{r}: {a}");
    }
    // a phone's application: nothing
    let app = App::new(None);
    let s = start_hosted(app.clone()).await;
    fill(&s);
    let (mut c, places) = page(&s).await;
    assert_eq!(places, Value::Null);
    for r in [
        json!({"t": "reveal", "path": "plain.md"}),
        json!({"t": "copy-path", "path": "plain.md"}),
    ] {
        let a = c.request(r.clone()).await;
        assert_eq!(a["code"], "no-libraries", "{r}: {a}");
    }
    assert!(app.asked().is_empty());
    // each system's
    for (manager, name, sep) in [
        (FileManager::Finder, "finder", "/"),
        (FileManager::Explorer, "explorer", "\\"),
        (FileManager::Other, "other", "/"),
    ] {
        let app = App::new(Some(manager));
        let s = start_hosted(app.clone()).await;
        fill(&s);
        let (mut c, places) = page(&s).await;
        assert_eq!(places, json!({"file-manager": name, "separator": sep}));
        let a = c
            .request(json!({"t": "copy-path", "path": "two words/a, #1 日.md", "relative": true}))
            .await;
        assert_eq!(a["t"], "ok", "{a}");
        assert_eq!(app.asked(), [format!("copy two words{sep}a, #1 日.md")]);
    }
}

#[tokio::test]
async fn the_application_is_told_only_a_path_the_library_checked() {
    let app = App::new(Some(FileManager::HERE));
    let s = start_hosted(app.clone()).await;
    let root = fill(&s);
    let (mut c, places) = page(&s).await;
    // (the page is not told where the library is)
    assert!(!places.to_string().contains(root.to_str().unwrap()));
    let note = root.join("two words").join("a, #1 日.md");
    let folder = root.join("two words");
    for (rel, path) in [("two words/a, #1 日.md", &note), ("two words", &folder)] {
        let a = c.request(json!({"t": "reveal", "path": rel})).await;
        assert_eq!(a["t"], "ok", "{a}");
        let a = c.request(json!({"t": "copy-path", "path": rel})).await;
        assert_eq!(a, json!({"t": "ok", "id": a["id"]}), "no path in it");
        assert_eq!(
            app.asked(),
            [
                format!("reveal {}", path.display()),
                format!("copy {}", path.display())
            ]
        );
    }
    let outside = root.parent().unwrap().join("outside.md");
    std::fs::write(&outside, "o\n").unwrap();
    common::test_system::symlink(&outside, root.join("link.md"));
    let whole = note.to_str().unwrap();
    for (bad, code) in [
        ("../outside.md", "outside-library"),
        ("two words/../../outside.md", "outside-library"),
        ("..", "outside-library"),
        ("", "outside-library"),
        (whole, "outside-library"),
        ("link.md", "outside-library"),
        ("file:///etc", "outside-library"),
        (".panda", "outside-library"),
        ("gone.md", "not-found"),
        ("PLAIN.md", "not-found"),
    ] {
        for r in [
            json!({"t": "reveal", "path": bad}),
            json!({"t": "copy-path", "path": bad}),
            json!({"t": "copy-path", "path": bad, "relative": true}),
        ] {
            let a = c.request(r.clone()).await;
            assert_eq!(a["code"], code, "{r}: {a}");
        }
    }
    assert!(app.asked().is_empty(), "nothing refused reached it");
    let a = c.request(json!({"t": "reveal", "path": "gone.md"})).await;
    assert_eq!(a["message"], "gone.md is not there any more.");
}

#[tokio::test]
async fn an_application_that_cannot_says_so_in_its_words() {
    let app = Arc::new(App {
        manager: Some(FileManager::Other),
        fails: true,
        asked: Mutex::default(),
    });
    let s = start_hosted(app).await;
    fill(&s);
    let (mut c, _) = page(&s).await;
    for t in ["reveal", "copy-path"] {
        let a = c.request(json!({"t": t, "path": "plain.md"})).await;
        assert_eq!(a["message"], "No file manager answered.", "{a}");
    }
}
