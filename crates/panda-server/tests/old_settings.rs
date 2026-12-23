//! A library made before 2026-11-30, when a library was called a vault:
//! its settings file is `.panda/vault.toml`, and its data folder holds
//! what the server wrote then (the history, with its root recorded, and
//! the library's remembered values), whose layout did not change. Opened,
//! the file is renamed to `.panda/library.toml`, unchanged, and the
//! history and the remembered values are found by its identifier as
//! before; a folder that cannot be written is read by the old name and
//! left as it is; when both names are there, the new one is read.

mod common;

use std::path::Path;

use common::{Client, spawn_server};
use panda_core::history::{History, Origin};
use panda_core::settings::{OLD_SETTINGS_FILE, SETTINGS_FILE};
use serde_json::{Value, json};

const OLD_TEXT: &str = "# Panda's settings for this vault.\n\nid = \"0123456789abcdef0123456789abcdef\"\nformat = \"pfm\"\n";
const ID: &str = "0123456789abcdef0123456789abcdef";

/// A folder as the code before the rename left it: `.panda/vault.toml`, a
/// note, and in `data` the history of that note (two versions, its root
/// recorded) and the folder's remembered last note.
fn old_folder(top: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let folder = top.join("notes");
    let data = top.join("data");
    std::fs::create_dir_all(folder.join(".panda")).unwrap();
    std::fs::create_dir(folder.join("sub")).unwrap();
    std::fs::write(folder.join(OLD_SETTINGS_FILE), OLD_TEXT).unwrap();
    std::fs::write(folder.join("a.md"), "second\n").unwrap();
    std::fs::write(folder.join("sub/b.md"), "b\n").unwrap();
    let dir = data.join(ID);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = History::open(&dir.join("history.sqlite")).unwrap();
    h.adopt_root(&panda_core::paths::real(&folder).unwrap())
        .unwrap();
    h.record("a.md", b"first\n", Origin::Opened).unwrap();
    h.record("a.md", b"second\n", Origin::Saved).unwrap();
    drop(h);
    std::fs::write(dir.join("memory.json"), "{\n  \"last\": \"sub/b.md\"\n}").unwrap();
    (folder, data)
}

/// The `hello` of a server on `folder`, and the versions of a.md it has.
async fn hello_and_versions(folder: &Path, data: &Path) -> (Value, Value) {
    let (mut server, addr) = spawn_server(folder, data, 0);
    let mut c = Client::connect_to(addr).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "old"}))
        .await;
    let versions = c.request(json!({"t": "versions", "path": "a.md"})).await;
    server.kill();
    (hello, versions)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_folder_is_renamed_and_keeps_its_history() {
    let top = tempfile::tempdir().unwrap();
    let (folder, data) = old_folder(top.path());
    let (hello, versions) = hello_and_versions(&folder, &data).await;
    assert_eq!(hello["library-id"], ID, "{hello}");
    assert!(hello.get("notes").is_none(), "{hello}");
    assert_eq!(hello["memory"]["last"], "sub/b.md", "{hello}");
    assert_eq!(
        versions["versions"].as_array().unwrap().len(),
        2,
        "{versions}"
    );
    // renamed, byte for byte; nothing else made beside it but what was
    assert!(!folder.join(OLD_SETTINGS_FILE).exists());
    assert_eq!(
        std::fs::read_to_string(folder.join(SETTINGS_FILE)).unwrap(),
        OLD_TEXT
    );
    let mut panda: Vec<_> = std::fs::read_dir(folder.join(".panda"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    panda.sort();
    assert_eq!(panda, ["library.toml"]);
    // the data folder: the same folder of the same identifier, no other
    let mut dirs: Vec<_> = std::fs::read_dir(&data)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.file_type().unwrap().is_dir())
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    dirs.sort();
    assert_eq!(dirs, [ID]);
    // and opened again, by its new name: the same
    let (again, versions) = hello_and_versions(&folder, &data).await;
    assert_eq!(again["library-id"], ID, "{again}");
    assert_eq!(
        versions["versions"].as_array().unwrap().len(),
        2,
        "{versions}"
    );
}

/// The export reads an old folder by its old name, and renames nothing.
#[test]
fn the_export_reads_an_old_folder_and_changes_nothing() {
    let top = tempfile::tempdir().unwrap();
    let (folder, data) = old_folder(top.path());
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_panda"))
        .arg("export-git")
        .arg(&folder)
        .arg("--data")
        .arg(&data)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stream = String::from_utf8_lossy(&out.stdout);
    assert!(stream.contains("first\n") && stream.contains("second\n"));
    assert!(folder.join(OLD_SETTINGS_FILE).is_file());
    assert!(!folder.join(SETTINGS_FILE).exists());
}

/// A folder that cannot be written: read by the old name, nothing changed,
/// nothing said.
#[tokio::test(flavor = "multi_thread")]
async fn an_old_folder_that_cannot_be_written_is_read_as_it_is() {
    use common::test_system::{Access, access};
    let top = tempfile::tempdir().unwrap();
    let (folder, data) = old_folder(top.path());
    let panda = folder.join(".panda");
    access(&panda, Access::ReadOnly);
    // (permissions do not stop the rename as root, nor on Windows as an
    // administrator in Git's bash, which gives what it starts the right to
    // restore files: nothing to test)
    let old = folder.join(OLD_SETTINGS_FILE);
    if std::fs::rename(&old, panda.join("probe")).is_ok() {
        access(&panda, Access::Mine);
        eprintln!("the rename was not stopped: nothing tested");
        return;
    }
    let (hello, versions) = hello_and_versions(&folder, &data).await;
    access(&panda, Access::Mine);
    assert_eq!(hello["library-id"], ID, "{hello}");
    assert!(hello.get("notes").is_none(), "{hello}");
    assert_eq!(hello["memory"]["last"], "sub/b.md", "{hello}");
    assert_eq!(
        versions["versions"].as_array().unwrap().len(),
        2,
        "{versions}"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join(OLD_SETTINGS_FILE)).unwrap(),
        OLD_TEXT
    );
    assert!(!folder.join(SETTINGS_FILE).exists());
}

/// Both names: the new one is read, the old one left alone.
#[tokio::test(flavor = "multi_thread")]
async fn with_both_names_the_new_one_is_read() {
    let top = tempfile::tempdir().unwrap();
    let (folder, data) = old_folder(top.path());
    std::fs::write(folder.join(SETTINGS_FILE), "id = \"the-new-one\"\n").unwrap();
    let (hello, versions) = hello_and_versions(&folder, &data).await;
    assert_eq!(hello["library-id"], "the-new-one", "{hello}");
    // (the new identifier's history, not the old one's)
    assert!(
        versions["versions"].as_array().unwrap().len() < 2,
        "{versions}"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join(OLD_SETTINGS_FILE)).unwrap(),
        OLD_TEXT
    );
    assert_eq!(
        std::fs::read_to_string(folder.join(SETTINGS_FILE)).unwrap(),
        "id = \"the-new-one\"\n"
    );
}
