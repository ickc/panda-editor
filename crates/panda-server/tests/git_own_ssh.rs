//! Git in Panda (DESIGN, "Git in Panda", "Panda's
//! own SSH"): Sync now through the server with Panda's own SSH (the
//! applications' way), against the tests' SSH server on the loopback; the
//! key's place (`git-key`), a new host's question (`git-host`,
//! `git-host-trust`), a host forgotten (`git-host-forget`); and none of it
//! where the server syncs through the system's `ssh`.

#![cfg(feature = "own-ssh")]

mod common;

#[path = "../../panda-core/src/git/test_sshd.rs"]
mod test_sshd;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::test_system::{self, posix};
use common::{Client, PATIENCE, Server, start_sync};
use panda_server::git::SyncBy;
use serde_json::{Value, json};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn ident(dir: &Path, name: &str) {
    for (k, v) in [
        ("user.name", name),
        ("user.email", "made-up@example.invalid"),
        ("commit.gpgsign", "false"),
    ] {
        git(dir, &["config", k, v]);
    }
}

/// The server's library a clone of a bare repository the tests' SSH
/// server serves; Panda's own SSH with its key in a file of `data`.
struct World {
    s: Server,
    sshd: test_sshd::Sshd,
    data: PathBuf,
    bare: PathBuf,
    _dir: tempfile::TempDir,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let root = panda_core::paths::real(dir.path()).unwrap();
    let data = root.join("panda-data");
    let by = SyncBy::own_in_file(&data);
    let SyncBy::Own(own) = &by else { panic!() };
    let public = own.key().public().unwrap();
    let s = start_sync(true, by.clone()).await;
    let sshd = test_sshd::Sshd::start(&root, vec![public], &root.join("ssh.log"));
    let bare = root.join("remote.git");
    git(
        &root,
        &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
    );
    // (git's maintenance, started in the background by a push, may pack
    // its objects while a clone copies them)
    git(&bare, &["config", "maintenance.auto", "false"]);
    let lib = s.library.path();
    git(lib, &["init", "-q", "-b", "main"]);
    ident(lib, "Server");
    git(lib, &["add", "-A"]);
    git(lib, &["commit", "-q", "-m", "first"]);
    git(lib, &["push", "-q", bare.to_str().unwrap(), "main"]);
    let url = format!("ssh://127.0.0.1:{}{}", sshd.port, posix(&bare));
    git(lib, &["remote", "add", "origin", &url]);
    git(lib, &["config", "branch.main.remote", "origin"]);
    git(lib, &["config", "branch.main.merge", "refs/heads/main"]);
    git(lib, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    World {
        s,
        sshd,
        data,
        bare,
        _dir: dir,
    }
}

async fn git_event(c: &mut Client, want: impl Fn(&Value) -> bool) -> Value {
    tokio::time::timeout(PATIENCE, async {
        loop {
            let e = c.event("git").await;
            if want(&e) {
                return e;
            }
        }
    })
    .await
    .expect("no such git event within 15 s")
}

#[tokio::test]
async fn the_key_s_place_a_new_host_s_question_and_a_sync() {
    let w = world().await;
    let mut c = Client::connect(&w.s).await;
    c.trust().await;
    let e = git_event(&mut c, |e| e["state"] == "repository").await;
    assert_eq!(e["sync"]["own"], true, "{e}");
    // the key's place: the public half, its place, the line for a
    // computer's authorized_keys, the hosts Panda knows (GitHub's built in)
    let a = c.request(json!({"t": "git-key"})).await;
    assert_eq!(a["t"], "ok", "{a}");
    let k = &a["git-key"];
    let public = k["public"].as_str().unwrap();
    assert!(
        public.starts_with("ssh-ed25519 AAAA") && public.ends_with(" Panda"),
        "{k}"
    );
    assert!(
        k["fingerprint"].as_str().unwrap().starts_with("SHA256:"),
        "{k}"
    );
    assert!(k["place"].as_str().unwrap().contains("panda-data"), "{k}");
    assert_eq!(
        k["authorized"],
        format!("restrict,command=\"git-shell -c \\\"$SSH_ORIGINAL_COMMAND\\\"\" {public}")
    );
    let hosts = k["hosts"].as_array().unwrap();
    assert!(
        hosts
            .iter()
            .any(|h| h["name"] == "github.com" && h["built_in"] == true),
        "{k}"
    );
    // the private half nowhere in what the page is told
    let seed = std::fs::read(w.data.join("ssh").join("ed25519")).unwrap();
    let hex: String = seed.iter().map(|b| format!("{b:02x}")).collect();
    assert!(!a.to_string().contains(&hex));
    // nothing pending before a sync
    let a = c.request(json!({"t": "git-host"})).await;
    assert_eq!(a["git-host"], json!({}), "{a}");
    // the first sync meets a new host: asked, not trusted
    let a = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "error", "{a}");
    let e = git_event(&mut c, |e| e["sync"]["new_host"].is_object()).await;
    assert_eq!(e["sync"]["failed"], "new-host", "{e}");
    let a = c.request(json!({"t": "git-host"})).await;
    let h = &a["git-host"]["host"];
    assert_eq!(h["host"], "127.0.0.1", "{a}");
    assert_eq!(h["port"], w.sshd.port, "{a}");
    let fp = test_sshd_fingerprint(&w.sshd);
    assert_eq!(h["fingerprint"], fp, "{a}");
    // trusted only for the host, port and key the sync met
    let port = w.sshd.port;
    for wrong in [
        json!({"t": "git-host-trust", "host": "127.0.0.1", "port": port, "fingerprint": "SHA256:not-it"}),
        json!({"t": "git-host-trust", "host": "localhost", "port": port, "fingerprint": fp}),
        json!({"t": "git-host-trust", "host": "127.0.0.1", "port": port + 1, "fingerprint": fp}),
    ] {
        let a = c.request(wrong.clone()).await;
        assert_eq!(a["t"], "error", "{wrong}: {a}");
    }
    let a = c
        .request(
            json!({"t": "git-host-trust", "host": "127.0.0.1", "port": port, "fingerprint": fp}),
        )
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    let a = c.request(json!({"t": "git-host"})).await;
    assert_eq!(a["git-host"], json!({}), "{a}");
    // then the sync goes through
    std::fs::write(w.s.file("a.md"), "# Title\n\nChanged here.\n").unwrap();
    let a = c
        .request(json!({"t": "git-commit", "message": "here", "paths": ["a.md"]}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    let a = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "ok", "{a}");
    assert_eq!(a["git-synced"]["sent"], 1, "{a}");
    assert_eq!(
        git(&w.bare, &["rev-parse", "main"]),
        git(w.s.library.path(), &["rev-parse", "HEAD"])
    );
    // the host listed; GitHub's not forgotten; this one forgotten
    let a = c.request(json!({"t": "git-key"})).await;
    let name = format!("[127.0.0.1]:{}", w.sshd.port);
    assert!(
        a["git-key"]["hosts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["name"] == name.as_str()),
        "{a}"
    );
    let a = c
        .request(json!({"t": "git-host-forget", "name": "github.com"}))
        .await;
    assert_eq!(a["t"], "error", "{a}");
    let a = c
        .request(json!({"t": "git-host-forget", "name": name}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    let a = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "error", "{a}");
    let a = c.request(json!({"t": "git-host"})).await;
    assert_eq!(a["git-host"]["host"]["fingerprint"], fp, "{a}");
}

fn test_sshd_fingerprint(s: &test_sshd::Sshd) -> String {
    panda_core::git::hosts::fingerprint(&s.host_key())
}

#[tokio::test]
async fn none_of_it_where_the_server_syncs_through_the_system_s_ssh() {
    let s = start_sync(true, SyncBy::System(None)).await;
    let mut c = Client::connect(&s).await;
    c.trust().await;
    for r in [
        json!({"t": "git-key"}),
        json!({"t": "git-host"}),
        json!({"t": "git-host-trust", "host": "github.com", "port": 22, "fingerprint": "SHA256:x"}),
        json!({"t": "git-host-forget", "name": "github.com"}),
    ] {
        let a = c.request(r.clone()).await;
        assert_eq!(a["t"], "error", "{r}: {a}");
        assert_eq!(a["message"], panda_server::git::NO_OWN_KEY, "{r}: {a}");
    }
}

fn known_hosts(w: &World) -> String {
    std::fs::read_to_string(w.data.join("ssh").join("known_hosts")).unwrap_or_default()
}

/// None of the four answered in
/// a library restricted again after it met a new host, with the words and
/// code `git-sync` gets there; nothing of the known hosts changed.
#[tokio::test]
async fn the_key_and_the_hosts_are_refused_in_a_library_restricted_again() {
    let w = world().await;
    let mut c = Client::connect(&w.s).await;
    c.trust().await;
    let _ = git_event(&mut c, |e| e["state"] == "repository").await;
    let a = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "error", "{a}");
    let _ = git_event(&mut c, |e| e["sync"]["new_host"].is_object()).await;
    // a host known, to see that its Forget is refused too
    let other = format!("[127.0.0.2]:{}", w.sshd.port);
    std::fs::write(
        w.data.join("ssh").join("known_hosts"),
        format!(
            "{other} {}\n",
            panda_core::git::hosts::host_key("x", 1, &w.sshd.host_key()).key
        ),
    )
    .unwrap();
    let before = known_hosts(&w);
    let a = c.request(json!({"t": "trust", "trusted": false})).await;
    assert_eq!(a["t"], "ok", "{a}");
    let sync = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(sync["code"], "restricted", "{sync}");
    let fp = test_sshd_fingerprint(&w.sshd);
    for r in [
        json!({"t": "git-key"}),
        json!({"t": "git-host"}),
        json!({"t": "git-host-trust", "host": "127.0.0.1", "port": w.sshd.port, "fingerprint": fp}),
        json!({"t": "git-host-forget", "name": other}),
    ] {
        let a = c.request(r.clone()).await;
        assert_eq!(a["t"], "error", "{r}: {a}");
        assert_eq!(a["code"], sync["code"], "{r}: {a}");
        assert_eq!(a["message"], sync["message"], "{r}: {a}");
    }
    assert_eq!(known_hosts(&w), before);
}

/// Window 1 asks about 127.0.0.1; the remote then names
/// the same server as `localhost` (the same key) and window 2's sync makes
/// it the host waiting; window 1's answer is refused, and nothing is kept
/// for a host the person was not asked about.
#[tokio::test]
async fn an_answer_counts_only_for_the_host_it_was_about() {
    let w = world().await;
    let mut c1 = Client::connect(&w.s).await;
    c1.trust().await;
    let _ = git_event(&mut c1, |e| e["state"] == "repository").await;
    let a = c1.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "error", "{a}");
    let _ = git_event(&mut c1, |e| e["sync"]["new_host"].is_object()).await;
    let a = c1.request(json!({"t": "git-host"})).await;
    let shown = a["git-host"]["host"].clone();
    assert_eq!(shown["host"], "127.0.0.1", "{a}");
    let url = format!("ssh://localhost:{}{}", w.sshd.port, posix(&w.bare));
    git(w.s.library.path(), &["config", "remote.origin.url", &url]);
    let mut c2 = Client::connect(&w.s).await;
    let a = c2.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "error", "{a}");
    let a = c2.request(json!({"t": "git-host"})).await;
    assert_eq!(a["git-host"]["host"]["host"], "localhost", "{a}");
    // window 1's Trust and Sync, for what it showed
    let a = c1
        .request(json!({"t": "git-host-trust", "host": shown["host"], "port": shown["port"], "fingerprint": shown["fingerprint"]}))
        .await;
    assert_eq!(a["t"], "error", "{a}");
    assert!(
        a["message"]
            .as_str()
            .unwrap()
            .contains("sync again to be asked"),
        "{a}"
    );
    assert_eq!(known_hosts(&w), "");
}
