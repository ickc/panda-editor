//! The library switcher's channel over the WebSocket (DESIGN, "The library
//! switcher"): refused without an application around the server, only
//! after `hello`, only from the server's own page; the page given tokens,
//! never the application's keys; the application given only its own keys.

mod common;

use std::sync::{Arc, Mutex};

use common::{Client, start, start_hosted, try_connect};
use panda_core::protocol::LibraryKind;
use panda_server::host::{Host, HostLibrary};
use serde_json::{Value, json};

/// An application that lists three libraries by their paths, and records
/// what it is asked.
#[derive(Default)]
struct App {
    forgotten: Mutex<Vec<String>>,
    asked: Mutex<Vec<String>>,
}

impl Host for App {
    fn libraries(&self) -> Vec<HostLibrary> {
        let gone = self.forgotten.lock().unwrap().clone();
        [
            ("/Users/me/Notes", "Notes", LibraryKind::Folder, true, true),
            ("drafts", "Drafts", LibraryKind::Panda, false, false),
            ("/Users/me/Work", "Work", LibraryKind::Folder, false, true),
            ("/Volumes/gone", "Gone", LibraryKind::Folder, false, true),
        ]
        .into_iter()
        .filter(|(key, ..)| !gone.iter().any(|g| g == key))
        .map(|(key, name, kind, current, forgettable)| HostLibrary {
            key: key.into(),
            name: name.into(),
            // (the place is the application's words: what the Mac shows,
            // its home folder as `~`; none here for the others)
            place: key
                .strip_prefix("/Users/me")
                .map(|rest| format!("~{rest}"))
                .unwrap_or_default(),
            kind,
            current,
            open: current,
            forgettable,
        })
        .collect()
    }
    fn switch(&self, key: &str) -> Result<(), String> {
        self.asked.lock().unwrap().push(format!("switch {key}"));
        match key {
            "/Volumes/gone" => Err("Gone cannot be reached: its disk is not connected.".into()),
            _ => Ok(()),
        }
    }
    fn open_folder(&self, key: Option<&str>) -> Result<(), String> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("open-folder {}", key.unwrap_or("")));
        Ok(())
    }
    fn forget(&self, key: &str) -> Result<(), String> {
        self.asked.lock().unwrap().push(format!("forget {key}"));
        self.forgotten.lock().unwrap().push(key.into());
        Ok(())
    }
}

fn token(list: &Value, name: &str) -> String {
    list["libraries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == name)
        .unwrap_or_else(|| panic!("{name} in {list}"))["token"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn without_an_application_the_switcher_is_refused_and_not_offered() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "again"}))
        .await;
    assert!(hello.get("libraries").is_none(), "{hello}");
    for r in [
        json!({"t": "libraries"}),
        json!({"t": "switch", "library": "0123"}),
        json!({"t": "open-folder"}),
        json!({"t": "forget", "library": "0123"}),
    ] {
        let a = c.request(r.clone()).await;
        assert_eq!(a["t"], "error", "{r}: {a}");
        assert_eq!(a["code"], "no-libraries", "{r}: {a}");
    }
}

#[tokio::test]
async fn the_page_gets_tokens_and_the_application_its_own_keys() {
    let app = Arc::new(App::default());
    let s = start_hosted(app.clone()).await;
    let mut c = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "again"}))
        .await;
    assert_eq!(hello["libraries"], true, "{hello}");
    let list = c.request(json!({"t": "libraries"})).await;
    assert_eq!(list["t"], "ok", "{list}");
    let text = list.to_string();
    // no key of the application's: names and places only
    for key in ["/Users/me", "/Volumes", "\"drafts\""] {
        assert!(!text.contains(key), "{key} in {text}");
    }
    let rows = list["libraries"].as_array().unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| (
                r["name"].as_str().unwrap(),
                r["place"].as_str().unwrap_or(""),
                r["kind"].as_str().unwrap(),
                r.get("current").is_some(),
                r.get("forget").is_some()
            ))
            .collect::<Vec<_>>(),
        vec![
            ("Notes", "~/Notes", "folder", true, false),
            ("Drafts", "", "panda", false, false),
            ("Work", "~/Work", "folder", false, true),
            ("Gone", "", "folder", false, true),
        ]
    );
    // a switch by token; the current library asks nothing
    let ok = c
        .request(json!({"t": "switch", "library": token(&list, "Work")}))
        .await;
    assert_eq!(ok["t"], "ok", "{ok}");
    let ok = c
        .request(json!({"t": "switch", "library": token(&list, "Notes")}))
        .await;
    assert_eq!(ok["t"], "ok", "{ok}");
    // one the application cannot reach: its sentence
    let gone = c
        .request(json!({"t": "switch", "library": token(&list, "Gone")}))
        .await;
    assert_eq!(gone["code"], "unreachable", "{gone}");
    assert_eq!(
        gone["message"],
        "Gone cannot be reached: its disk is not connected."
    );
    // a path or a key in a token's place: nothing reaches the application
    for not in ["/Users/me/Work", "drafts", "Work", "", "../Work"] {
        for r in [
            json!({"t": "switch", "library": not}),
            json!({"t": "forget", "library": not}),
            json!({"t": "open-folder", "library": not}),
        ] {
            let a = c.request(r.clone()).await;
            assert_eq!(a["code"], "not-found", "{r}: {a}");
        }
    }
    // the picker, and the picker again at a library
    let a = c.request(json!({"t": "open-folder"})).await;
    assert_eq!(a["t"], "ok", "{a}");
    let a = c
        .request(json!({"t": "open-folder", "library": token(&list, "Gone")}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    // forgetting: never the current library nor Panda's own folder
    for name in ["Notes", "Drafts"] {
        let a = c
            .request(json!({"t": "forget", "library": token(&list, name)}))
            .await;
        assert_eq!(a["code"], "bad-request", "{name}: {a}");
    }
    let after = c
        .request(json!({"t": "forget", "library": token(&list, "Gone")}))
        .await;
    assert_eq!(after["t"], "ok", "{after}");
    assert_eq!(after["libraries"].as_array().unwrap().len(), 3);
    // the same tokens for the others; the forgotten one's names nothing
    assert_eq!(token(&after, "Work"), token(&list, "Work"));
    let a = c
        .request(json!({"t": "switch", "library": token(&list, "Gone")}))
        .await;
    assert_eq!(a["code"], "not-found", "{a}");
    assert_eq!(
        *app.asked.lock().unwrap(),
        vec![
            "switch /Users/me/Work",
            "switch /Volumes/gone",
            "open-folder ",
            "open-folder /Volumes/gone",
            "forget /Volumes/gone",
        ]
    );
}

#[tokio::test]
async fn only_the_servers_own_page_after_hello() {
    let app = Arc::new(App::default());
    let s = start_hosted(app.clone()).await;
    // another site's page: no connection at all
    assert!(
        try_connect(s.addr, Some("http://evil.example"))
            .await
            .is_err()
    );
    assert!(try_connect(s.addr, None).await.is_err());
    // the server's own page, before `hello`: refused
    let ws = try_connect(s.addr, Some(&format!("http://{}", s.addr)))
        .await
        .unwrap();
    let mut c = Client {
        ws,
        next: 1,
        pending: Default::default(),
    };
    for r in [
        json!({"t": "libraries"}),
        json!({"t": "open-folder"}),
        json!({"t": "switch", "library": "x"}),
    ] {
        let a = c.request(r.clone()).await;
        assert_eq!(a["code"], "protocol", "{r}: {a}");
    }
    assert!(app.asked.lock().unwrap().is_empty());
}

/// An application whose menus follow the page (DESIGN, "Menus that say
/// their state"): what it is told.
#[derive(Default)]
struct Menus {
    told: Mutex<Vec<String>>,
}

impl Host for Menus {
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
    fn wants_menus(&self) -> bool {
        true
    }
    fn menus(&self, state: panda_server::menubar::MenuState) {
        self.told.lock().unwrap().push(format!(
            "off {} | on {}",
            state.off.join(" "),
            state.on.join(" ")
        ));
    }
}

#[tokio::test]
async fn the_menus_state_reaches_an_application_with_menus_names_of_the_table_only() {
    // without an application, or one without menus: not offered, refused
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "again"}))
        .await;
    assert!(hello.get("menus").is_none(), "{hello}");
    let a = c.request(json!({"t": "menus", "off": [], "on": []})).await;
    assert_eq!(a["code"], "no-libraries", "{a}");
    let s = start_hosted(Arc::new(App::default())).await;
    let mut c = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "again"}))
        .await;
    assert!(hello.get("menus").is_none(), "{hello}");
    let a = c.request(json!({"t": "menus", "off": [], "on": []})).await;
    assert_eq!(a["code"], "no-libraries", "{a}");
    // with menus: offered, told what the page says
    let app = Arc::new(Menus::default());
    let s = start_hosted(app.clone()).await;
    let mut c = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "again"}))
        .await;
    assert_eq!(hello["menus"], true, "{hello}");
    let a = c
        .request(json!({"t": "menus", "off": ["view.whitespace", "format.strong"], "on": ["view.spelling"]}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    // anything else: refused, the application told nothing
    for bad in [
        json!({"t": "menus", "off": ["/Users/me/Notes"], "on": []}),
        json!({"t": "menus", "off": [], "on": ["format.strong"]}),
        json!({"t": "menus", "off": ["view.files", "view.files"], "on": []}),
    ] {
        let a = c.request(bad.clone()).await;
        assert_eq!(a["code"], "bad-request", "{bad}: {a}");
    }
    assert_eq!(
        *app.told.lock().unwrap(),
        vec!["off view.whitespace format.strong | on view.spelling"]
    );
}
