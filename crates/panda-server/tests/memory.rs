//! What the page remembers (DESIGN, "What the page remembers"): sent with
//! `hello`, written by `remember` into the data folder (the device's file
//! and the library's), never into the library; only the keys and values
//! allowed; kept across runs of the server; with `--no-memory`, nothing
//! sent and nothing written.

mod common;

use common::{Client, files_under, spawn_server, spawn_server_with, start};
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn remembered_in_the_data_folder_and_sent_with_hello() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "again"}))
        .await;
    assert_eq!(hello["memory"], json!({}));
    for (k, v) in [
        ("left", "hidden"),
        ("preview", "hidden"),
        ("panel", "closed"),
        ("markup", "shown"),
        ("follow", "off"),
        ("spelling", "off"),
        ("record", "on"),
        ("last", "a/b.md"),
        (
            "tabs",
            r#"{"paths":["a/b.md","c.md"],"current":"a/b.md","temporary":"c.md"}"#,
        ),
    ] {
        let a = c
            .request(json!({"t": "remember", "key": k, "value": v}))
            .await;
        assert_eq!(a["t"], "ok", "{k}: {a}");
    }
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "again"}))
        .await;
    assert_eq!(
        hello["memory"],
        json!({"left": "hidden", "preview": "hidden", "panel": "closed", "markup": "shown", "follow": "off", "spelling": "off", "record": "on", "last": "a/b.md",
            "tabs": r#"{"paths":["a/b.md","c.md"],"current":"a/b.md","temporary":"c.md"}"#})
    );
    // in the data folder, the last note in the library's own folder there;
    // nothing in the library
    let data = s.data.path();
    assert!(data.join("memory.json").is_file());
    let dir = s.state.data_dir.clone().unwrap();
    let own = std::fs::read_to_string(dir.join("memory.json")).unwrap();
    assert!(own.contains("a/b.md") && own.contains("c.md"), "{own}");
    let device = std::fs::read_to_string(data.join("memory.json")).unwrap();
    assert!(!device.contains("c.md"), "{device}");
    assert!(
        files_under(s.library.path())
            .iter()
            .all(|f| !f.to_string_lossy().contains("memory")),
        "{:?}",
        files_under(s.library.path())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_may_write_only_what_is_allowed() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    for (k, v) in [
        ("theme", "ink"),
        ("left", "sideways"),
        ("panel", "../x"),
        ("preview", "closed"),
        ("last", "a\u{0}b"),
        ("tabs", "a.md"),
        (
            "tabs",
            r#"{"paths":["a.md"],"current":"b.md","temporary":""}"#,
        ),
        (
            "tabs",
            r#"{"paths":["../a\u0000.md"],"current":"","temporary":""}"#,
        ),
    ] {
        let a = c
            .request(json!({"t": "remember", "key": k, "value": v}))
            .await;
        assert_eq!(a["t"], "error", "{k}: {a}");
        assert_eq!(a["code"], "bad-request");
    }
    let long = "x".repeat(5000);
    let a = c
        .request(json!({"t": "remember", "key": "last", "value": long}))
        .await;
    assert_eq!(a["code"], "bad-request");
    // a value that is not a string is not a request of protocol 0
    let a = c
        .request(json!({"t": "remember", "key": "left", "value": 1}))
        .await;
    assert_eq!(a["code"], "bad-request");
    assert!(!s.data.path().join("memory.json").exists());
    // the connection lives
    let a = c
        .request(json!({"t": "remember", "key": "left", "value": "hidden"}))
        .await;
    assert_eq!(a["t"], "ok");
}

#[test]
fn kept_across_runs_and_left_out_with_no_memory() {
    let library = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("a.md"), "a\n").unwrap();
    let data = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    {
        let (_server, addr) = spawn_server(library.path(), data.path(), 0);
        rt.block_on(async {
            let mut c = Client::connect_to(addr).await;
            let a = c
                .request(json!({"t": "remember", "key": "right", "value": "history"}))
                .await;
            assert_eq!(a["t"], "ok");
            let a = c
                .request(json!({"t": "remember", "key": "last", "value": "a.md"}))
                .await;
            assert_eq!(a["t"], "ok");
        });
    }
    // the next run (the macOS application's next launch) sends them; the
    // one right side of before as the preview and the right sidebar's
    // panel
    {
        let (_server, addr) = spawn_server(library.path(), data.path(), 0);
        rt.block_on(async {
            let mut c = Client::connect_to(addr).await;
            let hello = c
                .request(json!({"t": "hello", "protocol": 0, "client": "x"}))
                .await;
            assert_eq!(
                hello["memory"],
                json!({"preview": "shown", "panel": "history", "last": "a.md"})
            );
        });
    }
    // --no-memory: none sent, none written, a value still checked
    let before = std::fs::read(data.path().join("memory.json")).unwrap();
    {
        let (_server, addr) = spawn_server_with(library.path(), data.path(), 0, &["--no-memory"]);
        rt.block_on(async {
            let mut c = Client::connect_to(addr).await;
            let hello = c
                .request(json!({"t": "hello", "protocol": 0, "client": "x"}))
                .await;
            assert!(hello.get("memory").is_none(), "{hello}");
            let a = c
                .request(json!({"t": "remember", "key": "panel", "value": "closed"}))
                .await;
            assert_eq!(a["t"], "ok");
            let a = c
                .request(json!({"t": "remember", "key": "theme", "value": "ink"}))
                .await;
            assert_eq!(a["code"], "bad-request");
        });
    }
    assert_eq!(
        std::fs::read(data.path().join("memory.json")).unwrap(),
        before
    );
}
