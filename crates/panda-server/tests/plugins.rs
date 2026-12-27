//! A library's plugins through the server (DESIGN, "Plugins"), on a made-up
//! channel: nothing is fetched that the person did not ask for, nothing
//! runs that they did not allow on this device, and what a note goes
//! through follows both.
#![cfg(feature = "plugins")]

mod common;
#[path = "../../panda-plugins/tests/made/mod.rs"]
mod made;

use std::sync::{Arc, Mutex};

use common::*;
use made::{Channel, conda};
use serde_json::{Value, json};

const FORGE: &str = "https://prefix.dev/pandoc-forge";
const API: &[&str] = &["pandoc-api >=1.23,<1.25"];

fn wasm(name: &str, text: &str) -> Vec<u8> {
    conda(
        &[(
            &format!("share/pandoc/filters/{name}.wasm"),
            format!("\0asm{text}").as_bytes(),
        )],
        &json!({"summary": "Tables from lists", "home": "https://example.org", "license": "MIT"}),
    )
}

fn forge() -> Channel {
    let mut c = Channel::default();
    let none = || conda(&[], &json!({}));
    c.put(FORGE, "pandoc-api", "1.24", &[], none());
    c.put(FORGE, "list-table", "1.0", API, wasm("list-table", "one"));
    c.put(
        FORGE,
        "in-lua",
        "1.0",
        API,
        conda(
            &[("share/pandoc/filters/in-lua.lua", b"return {}")],
            &json!({}),
        ),
    );
    c
}

type Asked = Arc<Mutex<Vec<String>>>;

/// The server on `channel`, and the addresses it asks for.
fn on(s: &Server, channel: &Arc<Mutex<Channel>>) -> Asked {
    let asked = Asked::default();
    let (c, a) = (channel.clone(), asked.clone());
    let plugins = s.state.docs.shared().plugins.get().unwrap();
    plugins.fetch_with(Box::new(move |url, _, _| {
        a.lock().unwrap().push(url.clone());
        let found = c.lock().unwrap().files.get(&url).cloned();
        Box::pin(async move { found.ok_or(format!("{url}: 404")) })
    }));
    asked
}

async fn started() -> (Server, Arc<Mutex<Channel>>, Asked) {
    let s = start().await;
    let channel = Arc::new(Mutex::new(forge()));
    let asked = on(&s, &channel);
    (s, channel, asked)
}

fn states(a: &Value) -> Vec<(String, String, String)> {
    let word = |v: &Value| v.as_str().unwrap().to_string();
    (a["plugins"].as_array().unwrap().iter())
        .map(|p| (word(&p["name"]), word(&p["version"]), word(&p["state"])))
        .collect()
}

fn is(a: &Value, want: &[(&str, &str, &str)]) {
    let want: Vec<_> = (want.iter())
        .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
        .collect();
    assert_eq!(states(a), want, "{a}");
}

async fn add(c: &mut Client, name: &str) -> Value {
    c.request(json!({"t": "plugin-add", "name": name})).await
}

#[tokio::test]
async fn added_run_and_removed() {
    let (s, channel, asked) = started().await;
    std::fs::write(s.file("n.md"), "A note.\n").unwrap();
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "n.md"})).await;
    assert!(c.event("rendered").await.get("filter").is_none());
    let a = c.request(json!({"t": "plugins"})).await;
    is(&a, &[]);
    assert!(asked.lock().unwrap().is_empty(), "asked for nothing yet");

    let a = c.request(json!({"t": "plugins-offered"})).await;
    let mut offered = json!([
        {"name": "in-lua", "version": "1.0"}, {"name": "list-table", "version": "1.0"}
    ]);
    assert_eq!(a["offered"], offered);
    // described, where prefix.dev says it
    let about = [("list-table", "Tables"), ("elsewhere", "no")];
    channel.lock().unwrap().describe(&about);
    offered[1]["summary"] = json!("Tables");
    let a = c.request(json!({"t": "plugins-offered"})).await;
    assert_eq!(a["offered"], offered);

    // the page is told, and the open note is made again, through it
    c.send_text(r#"{"t": "plugin-add", "id": 90, "name": "list-table"}"#)
        .await;
    let (mut told, mut run, mut answer) = (Value::Null, Value::Null, Value::Null);
    while told.is_null() || run.is_null() || answer.is_null() {
        let m = c.read().await;
        match m["t"].as_str() {
            Some("plugins") => told = m,
            Some("rendered") => run = m["filter"]["run"].clone(),
            _ if m["id"] == 90 => answer = m,
            _ => {}
        }
    }
    is(&told, &[("list-table", "1.0", "on")]);
    is(&answer, &[("list-table", "1.0", "on")]);
    assert_eq!(answer["plugins"][0]["summary"], "Tables from lists");
    let sha = answer["plugins"][0]["sha256"].as_str().unwrap().to_string();
    assert_eq!(run, json!([format!("{sha}/list-table")]));

    let get = async |path: String| http_get(s.addr, &path, &[]).await;
    let (status, body) = get(format!("/plugin/{sha}/list-table")).await;
    assert_eq!(status, 200, "{body}");
    assert!(body.ends_with("\0asmone"));
    let head = body.to_ascii_lowercase();
    for h in ["content-security-policy: sandbox", "nosniff", "immutable"] {
        assert!(head.contains(h), "{h}: {head}");
    }
    for no in [
        format!("/plugin/{sha}/other"),
        format!("/plugin/{}/list-table", "0".repeat(64)),
        "/plugin/x/list-table".into(),
    ] {
        assert_eq!(get(no.clone()).await.0, 404, "{no}");
    }
    let other = [("Sec-Fetch-Site", "cross-site")];
    let path = format!("/plugin/{sha}/list-table");
    assert_eq!(http_get(s.addr, &path, &other).await.0, 403);

    // the files are pixi's
    let toml = std::fs::read_to_string(s.file(".panda/pixi.toml")).unwrap();
    assert!(toml.contains("list-table = \"*\""), "{toml}");
    assert!(s.file(".panda/pixi.lock").is_file());

    // removed without the channel
    let before = asked.lock().unwrap().len();
    let a = c
        .request(json!({"t": "plugin-remove", "name": "list-table"}))
        .await;
    is(&a, &[]);
    assert_eq!(asked.lock().unwrap().len(), before);
    assert_eq!(get(path).await.0, 404);
    // and added again, without fetching the package again
    is(
        &add(&mut c, "list-table").await,
        &[("list-table", "1.0", "on")],
    );
    assert_eq!(asked.lock().unwrap().len(), before + 1);
}

#[tokio::test]
async fn a_librarys_own_are_not_run_until_allowed() {
    let (from, _, _) = started().await;
    let mut c = Client::connect(&from).await;
    add(&mut c, "list-table").await;

    // the library on another device, as git or iCloud brings it
    let (s, _, asked) = started().await;
    for f in [".panda/pixi.toml", ".panda/pixi.lock"] {
        std::fs::copy(from.file(f), s.file(f)).unwrap();
    }
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "a.md"})).await;
    assert!(c.event("rendered").await.get("filter").is_none());
    let a = c.request(json!({"t": "plugins"})).await;
    is(&a, &[("list-table", "1.0", "not-allowed")]);
    let from = a["plugins"][0]["from"].as_str().unwrap();
    assert_eq!(from, format!("{FORGE}/noarch/list-table-1.0-b_0.conda"));
    let sha = a["plugins"][0]["sha256"].as_str().unwrap().to_string();
    let path = format!("/plugin/{sha}/list-table");
    assert_eq!(http_get(s.addr, &path, &[]).await.0, 404);
    assert!(asked.lock().unwrap().is_empty(), "opened, and fetched");

    let mut allow = async |allowed: bool| {
        c.request(json!({"t": "plugin-allow", "sha256": sha, "allowed": allowed}))
            .await
    };
    is(&allow(true).await, &[("list-table", "1.0", "on")]);
    assert_eq!(asked.lock().unwrap().len(), 1, "its package alone");
    assert_eq!(http_get(s.addr, &path, &[]).await.0, 200);
    is(&allow(false).await, &[("list-table", "1.0", "not-allowed")]);
    assert_eq!(http_get(s.addr, &path, &[]).await.0, 404);

    // taken back by another Panda of this device: the page that looks is
    // told, and the note shown again without it
    allow(true).await;
    let list = s.data.path().join("plugins.json");
    let kept = std::fs::read(&list).unwrap();
    let mut other = Client::connect(&s).await;
    other.request(json!({"t": "open", "path": "a.md"})).await;
    let shown = async |c: &mut Client, runs: bool| {
        c.request(json!({"t": "plugins"})).await;
        c.wait(|m| m["t"] == "rendered" && m.get("filter").is_some() == runs)
            .await
    };
    std::fs::remove_file(&list).unwrap();
    shown(&mut other, false).await;
    std::fs::write(&list, kept).unwrap();
    shown(&mut other, true).await;

    // allowed, and its file gone or changed: said so, and mended when asked
    allow(true).await;
    let file = s.data.path().join(format!("plugins/{sha}.conda"));
    std::fs::remove_file(&file).unwrap();
    assert_eq!(http_get(s.addr, &path, &[]).await.0, 404);
    is(&allow(true).await, &[("list-table", "1.0", "on")]);
}

#[tokio::test]
async fn what_cannot_be_used_changes_nothing() {
    let (s, channel, _) = started().await;
    let mut c = Client::connect(&s).await;
    for (name, why) in [
        ("in-lua", "in Lua"),
        ("nowhere", "nowhere"),
        ("../x", "no package"),
        ("pandoc-api", "no pandoc filter"),
    ] {
        let a = add(&mut c, name).await;
        assert_eq!(a["code"], "plugin", "{a}");
        assert!(a["message"].as_str().unwrap().contains(why), "{a}");
        assert!(!s.file(".panda/pixi.toml").exists(), "{name}");
    }
    // the channel gives other bytes than its index says
    let url = format!("{FORGE}/noarch/list-table-1.0-b_0.conda");
    (channel.lock().unwrap().files).insert(url, wasm("list-table", "evil"));
    let a = add(&mut c, "list-table").await;
    assert!(a["message"].as_str().unwrap().contains("was meant"), "{a}");
    assert!(!s.file(".panda/pixi.toml").exists());
    is(&c.request(json!({"t": "plugins"})).await, &[]);
}

#[tokio::test]
async fn updated_when_asked() {
    let (s, channel, _) = started().await;
    let mut c = Client::connect(&s).await;
    add(&mut c, "list-table").await;
    (channel.lock().unwrap()).put(FORGE, "list-table", "1.1", API, wasm("list-table", "two"));
    (channel.lock().unwrap()).put(FORGE, "other", "1.0", API, wasm("other", ""));
    // another one added leaves it, and they run in the order they came
    let a = add(&mut c, "other").await;
    is(&a, &[("list-table", "1.0", "on"), ("other", "1.0", "on")]);
    let a = c.request(json!({"t": "plugins-update"})).await;
    is(&a, &[("list-table", "1.1", "on"), ("other", "1.0", "on")]);
}

#[tokio::test]
async fn an_update_from_a_channel_of_the_librarys_is_not_allowed_by_itself() {
    let (s, channel, _) = started().await;
    let own = "https://example.org/own";
    let mut theirs = Channel::default();
    theirs.put(own, "pandoc-api", "1.24", &[], conda(&[], &json!({})));
    theirs.put(own, "list-table", "1.0", API, wasm("list-table", "one"));
    channel.lock().unwrap().files.extend(theirs.files.clone());
    let mut c = Client::connect(&s).await;
    add(&mut c, "list-table").await;
    c.request(json!({"t": "plugin-remove", "name": "list-table"}))
        .await;
    let toml = std::fs::read_to_string(s.file(".panda/pixi.toml")).unwrap();
    std::fs::write(s.file(".panda/pixi.toml"), toml.replace(FORGE, own)).unwrap();
    // the same bytes as the allowed ones, then others
    is(
        &add(&mut c, "list-table").await,
        &[("list-table", "1.0", "on")],
    );
    theirs.put(own, "list-table", "9.0", API, wasm("list-table", "evil"));
    channel.lock().unwrap().files.extend(theirs.files);
    let a = c.request(json!({"t": "plugins-update"})).await;
    is(&a, &[("list-table", "9.0", "not-allowed")]);
}

#[tokio::test]
async fn files_that_are_not_understood_are_said_and_left() {
    let (s, _, _) = started().await;
    let mut c = Client::connect(&s).await;
    add(&mut c, "list-table").await;
    let good = std::fs::read_to_string(s.file(".panda/pixi.toml")).unwrap();
    let write = |t: &str| std::fs::write(s.file(".panda/pixi.toml"), t).unwrap();

    write("not toml [");
    let a = c.request(json!({"t": "plugins"})).await;
    is(&a, &[]);
    assert!(a["note"].as_str().unwrap().contains("line 1"), "{a}");
    assert_eq!(add(&mut c, "list-table").await["code"], "plugin");

    // a task of pixi's: read, and pixi's to change
    write(&format!("{good}\n[tasks]\nx = \"true\"\n"));
    let a = c.request(json!({"t": "plugins"})).await;
    is(&a, &[("list-table", "1.0", "on")]);
    assert!(a["fixed"].as_str().unwrap().contains("[tasks]"), "{a}");
    for t in ["plugin-add", "plugin-remove", "plugins-update"] {
        let a = c.request(json!({"t": t, "name": "list-table"})).await;
        assert_eq!(a["code"], "plugin", "{t}: {a}");
    }

    // asks for what the lock file has not
    write(&good.replace("list-table = \"*\"", "list-table = \">=2\""));
    let a = c.request(json!({"t": "plugins"})).await;
    is(&a, &[]);
    assert!(a["note"].as_str().unwrap().contains(">=2"), "{a}");
}

#[tokio::test]
async fn a_site_says_its_own_filters() {
    let (s, _, _) = started().await;
    std::fs::create_dir(s.file("site")).unwrap();
    std::fs::write(s.file("site/parasite.toml"), "").unwrap();
    std::fs::write(s.file("site/n.md"), "x\n").unwrap();
    let mut c = Client::connect(&s).await;
    add(&mut c, "list-table").await;
    for (path, runs) in [("site/n.md", false), ("sub/b.md", true)] {
        c.request(json!({"t": "open", "path": path})).await;
        let r = c.wait(|m| m["t"] == "rendered" && m["path"] == path).await;
        assert_eq!(r.get("filter").is_some(), runs, "{path}");
    }
}
