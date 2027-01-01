//! Git in Panda (DESIGN, "Git in Panda", "Sync"):
//! Sync now through the server, against a local bare repository and a
//! stand-in `ssh` (a bash program that runs `git-upload-pack` or
//! `git-receive-pack` on it, or plays a failure). Both ways; the status
//! line's counts and states; the conflict rule's notice, kept until
//! dismissed; an open note receiving what came; the gate (no `--git`, an
//! application's server, a restricted library, a page's fields); as a
//! program, `ssh` found on the `PATH` it was started with.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use common::test_system::{self, posix};
use common::{Client, PATIENCE, Server, spawn_server_env, start_sync};
use panda_core::git::ssh::Ssh;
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
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A stand-in `ssh` in `dir/bin-NAME/ssh`: `body` after `last` is set to
/// the remote's command. Run once until the system runs it: another
/// test's thread that forks while this one writes holds the file open for
/// writing until its child runs its own program ("Text file busy").
fn stand_in(dir: &Path, name: &str, body: &str) -> PathBuf {
    let bin = dir.join(format!("bin-{name}"));
    std::fs::create_dir_all(&bin).unwrap();
    test_system::script(
        &bin.join("ssh"),
        &format!(
            "printf '%s\\n' \"$*\" >> '{}'\nfor a; do last=$a; done\n{body}\n",
            posix(&dir.join("ssh.log"))
        ),
    )
}

const WORKS: &str = "exec sh -c \"$last\"";

/// The stand-in's environment.
fn test_env() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let mut env = test_system::environment();
    env.push(("GIT_CONFIG_NOSYSTEM".into(), "1".into()));
    env.push(("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()));
    env
}

fn by(program: PathBuf) -> SyncBy {
    SyncBy::System(Some(Ssh {
        program,
        env: test_env(),
    }))
}

/// A remote holding the server's library's files (as committed by
/// another device), the library a clone of it, another clone beside it.
struct Remote {
    _dir: tempfile::TempDir,
    bare: PathBuf,
    other: PathBuf,
}

fn ident(dir: &Path, name: &str) {
    for (k, v) in [
        ("user.name", name),
        ("user.email", "made-up@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
    ] {
        git(dir, &["config", k, v]);
    }
}

/// The server's library made a repository whose branch has a remote of
/// its own as its upstream, in step with it.
fn linked(s: &Server) -> Remote {
    linked_at(s.library.path())
}

fn other_commits(r: &Remote, path: &str, text: &str) {
    std::fs::write(r.other.join(path), text).unwrap();
    git(&r.other, &["add", "-A"]);
    git(&r.other, &["commit", "-q", "-m", "from the other device"]);
    git(&r.other, &["push", "-q", "origin", "main"]);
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

/// A page, the library trusted, and the first `git` event of the
/// repository read.
async fn ready(s: &Server) -> (Client, Value) {
    let mut c = Client::connect(s).await;
    c.trust().await;
    let e = git_event(&mut c, |e| e["state"] == "repository").await;
    (c, e)
}

#[tokio::test]
async fn sync_now_both_ways_with_the_counts_and_the_states() {
    let dir = tempfile::tempdir().unwrap();
    let s = start_sync(true, by(stand_in(dir.path(), "ok", WORKS))).await;
    let r = linked(&s);
    let (mut c, e) = ready(&s).await;
    assert_eq!(e["sync"]["upstream"], "origin/main", "{e}");
    assert_eq!(e["sync"]["host"], "test", "{e}");
    assert!(
        e["sync"].get("ahead").is_none() && e["sync"].get("refused").is_none(),
        "{e}"
    );
    // a note open in the page; another device changes it and sends
    let o = c.request(json!({"t": "open", "path": "sub/b.md"})).await;
    let version = o["version"].as_u64().unwrap();
    other_commits(&r, "sub/b.md", "b from the other device\n");
    // a commit here: one to send
    std::fs::write(s.file("a.md"), "# Title\n\nChanged here.\n").unwrap();
    let a = c
        .request(json!({"t": "git-commit", "message": "here", "paths": ["a.md"]}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    let e = git_event(&mut c, |e| e["sync"]["ahead"] == 1).await;
    assert!(
        e["sync"].get("synced-at").is_none() && e["sync"].get("synced_at").is_none(),
        "{e}"
    );
    let a = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "ok", "{a}");
    let done = &a["git-synced"];
    assert_eq!(done["brought"], 1, "{a}");
    assert_eq!(done["sent"], 2, "{a}");
    assert_eq!(done["written"], json!(["sub/b.md"]));
    // the open note received it
    let saved = c.saved_after(version).await;
    let _ = saved;
    assert_eq!(
        std::fs::read_to_string(s.file("sub/b.md")).unwrap(),
        "b from the other device\n"
    );
    let e = git_event(&mut c, |e| e["sync"]["synced_at"].is_i64()).await;
    assert!(e["sync"].get("ahead").is_none(), "{e}");
    assert!(e["sync"].get("failed").is_none(), "{e}");
    // the other device has the commit made here
    git(&r.other, &["pull", "-q", "--no-rebase", "origin", "main"]);
    assert_eq!(
        std::fs::read_to_string(r.other.join("a.md")).unwrap(),
        "# Title\n\nChanged here.\n"
    );
}

#[tokio::test]
async fn a_conflict_s_notice_stays_until_dismissed_and_failures_have_their_state() {
    let dir = tempfile::tempdir().unwrap();
    let s = start_sync(true, by(stand_in(dir.path(), "ok", WORKS))).await;
    let r = linked(&s);
    let (mut c, _) = ready(&s).await;
    other_commits(&r, "a.md", "# Title\n\nTheirs.\n");
    std::fs::write(s.file("a.md"), "# Title\n\nMine.\n").unwrap();
    let a = c
        .request(json!({"t": "git-commit", "message": "mine", "paths": ["a.md"]}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    let a = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "ok", "{a}");
    let copy = a["git-synced"]["copies"][0]["copy"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(copy.starts_with("a (conflict, "), "{copy}");
    assert_eq!(
        std::fs::read_to_string(s.file("a.md")).unwrap(),
        "# Title\n\nTheirs.\n"
    );
    assert_eq!(
        std::fs::read_to_string(s.file(&copy)).unwrap(),
        "# Title\n\nMine.\n"
    );
    // the notice is in the view, for every page, until dismissed
    let e = git_event(&mut c, |e| e["sync"]["copies"].is_array()).await;
    assert_eq!(e["sync"]["copies"][0]["path"], "a.md", "{e}");
    let mut c2 = Client::connect(&s).await;
    let e = git_event(&mut c2, |e| e["sync"]["copies"].is_array()).await;
    assert_eq!(e["sync"]["copies"][0]["copy"], copy.as_str());
    let a = c
        .request(json!({"t": "git-sync-dismiss", "path": copy.clone()}))
        .await;
    assert_eq!(a["t"], "ok");
    git_event(&mut c, |e| {
        e["sync"].get("copies").is_none() && e["sync"]["upstream"].is_string()
    })
    .await;
    // no conflict marker anywhere
    for f in common::files_under(s.library.path()) {
        if f.components().any(|c| c.as_os_str() == ".git") {
            continue;
        }
        let t = std::fs::read_to_string(&f).unwrap_or_default();
        assert!(
            !t.contains("<<<<<<<") && !t.contains(">>>>>>>"),
            "{}",
            f.display()
        );
    }
}

#[tokio::test]
async fn offline_is_a_state_with_ssh_s_words_since_its_first_failure() {
    let dir = tempfile::tempdir().unwrap();
    let offline = stand_in(
        dir.path(),
        "offline",
        "echo 'ssh: Could not resolve hostname test: Name or service not known' >&2; exit 255",
    );
    let s = start_sync(true, by(offline)).await;
    linked(&s);
    let (mut c, _) = ready(&s).await;
    let a = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "error", "{a}");
    assert!(
        a["message"]
            .as_str()
            .unwrap()
            .contains("Could not resolve hostname"),
        "{a}"
    );
    let e = git_event(&mut c, |e| e["sync"]["failed"] == "offline").await;
    let since = e["sync"]["failed_since"].as_i64().unwrap();
    // again: the same state, since the first (a page that comes now is
    // told so at its hello)
    tokio::time::sleep(Duration::from_millis(400)).await;
    let a = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "error");
    tokio::time::sleep(Duration::from_millis(600)).await;
    let mut c2 = Client::connect(&s).await;
    let e = git_event(&mut c2, |e| e["sync"]["failed"] == "offline").await;
    assert_eq!(e["sync"]["failed_since"].as_i64().unwrap(), since);
    // (a host that answers nothing, ended after `sync::IDLE`, is the
    // core's test: `ssh_s_words_reach_the_person_…`, with short bounds)
}

/// J: the page stops a sync under way (here a host that answers
/// nothing): the sync's own answer says the person stopped it, at once,
/// and the git thread is free for the next request; the status line's
/// state says so.
#[tokio::test]
async fn the_page_stops_a_sync_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let s = start_sync(true, by(stand_in(dir.path(), "silent", "exec sleep 600"))).await;
    linked(&s);
    let (mut c, _) = ready(&s).await;
    c.send_text(&json!({"t": "git-sync", "id": 900}).to_string())
        .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let t = std::time::Instant::now();
    let a = c.request(json!({"t": "git-sync-stop"})).await;
    assert_eq!(a["t"], "ok", "{a}");
    let a = c.wait(|m| m["id"] == json!(900)).await;
    assert_eq!(a["t"], "error", "{a}");
    assert_eq!(a["message"], panda_core::git::sync::STOPPED, "{a}");
    assert!(
        cfg!(all(target_os = "macos", target_arch = "x86_64"))
            || t.elapsed() < Duration::from_secs(2),
        "{:?}",
        t.elapsed()
    );
    let a = c.request(json!({"t": "git-changes"})).await;
    assert_eq!(a["t"], "ok", "{a}");
    git_event(&mut c, |e| e["sync"]["failed"] == "stopped").await;
    // a stop with no sync under way stops nothing to come
    let a = c.request(json!({"t": "git-sync-stop"})).await;
    assert_eq!(a["t"], "ok", "{a}");
}

/// A server without a data folder (it could not be used) does not sync:
/// a sync's journal is kept there, never in the library. Said in the
/// status line's state and in the answer; nothing runs.
#[tokio::test]
async fn without_a_data_folder_a_sync_is_refused_in_words() {
    let dir = tempfile::tempdir().unwrap();
    let program = stand_in(dir.path(), "ok", WORKS);
    let s = common::start_sync_without_data(by(program)).await;
    assert!(s.state.data_dir.is_none());
    linked(&s);
    let mut c = Client::connect(&s).await;
    // (a reading made before `linked` was done says the branch has no
    // upstream yet; the one that follows says why nothing syncs)
    git_event(&mut c, |e| {
        e["sync"]["refused"] == panda_server::git::NO_JOURNAL
    })
    .await;
    let a = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "error", "{a}");
    assert_eq!(a["message"], panda_server::git::NO_JOURNAL, "{a}");
    assert!(!dir.path().join("ssh.log").exists());
    assert!(!s.file(".git/panda-sync.json").exists());
}

/// The gate: a server without `--git` (whatever else it was given), an
/// application's (no sync), a restricted library: Sync now runs nothing,
/// and a page's fields never reach a command line.
#[tokio::test]
async fn nothing_of_sync_runs_where_it_may_not() {
    let dir = tempfile::tempdir().unwrap();
    let program = stand_in(dir.path(), "ok", WORKS);
    let log = dir.path().join("ssh.log");
    // without --git, given a way to sync all the same
    let s = start_sync(false, by(program.clone())).await;
    linked(&s);
    let (mut c, e) = ready(&s).await;
    assert!(e.get("sync").is_none() && e.get("writes").is_none(), "{e}");
    let a = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "error");
    assert!(a["message"].as_str().unwrap().contains("--git"), "{a}");
    // (and its stop, and a notice's dismissal: behind the same gate)
    for r in [
        json!({"t": "git-sync-stop"}),
        json!({"t": "git-sync-dismiss", "path": "a.md"}),
    ] {
        let a = c.request(r).await;
        assert_eq!(a["t"], "error", "{a}");
        assert!(a["message"].as_str().unwrap().contains("--git"), "{a}");
    }
    // an application's: may commit, does not sync
    let s = common::start_git().await;
    linked(&s);
    let (mut c, e) = ready(&s).await;
    assert_eq!(e["writes"], true, "{e}");
    assert!(e.get("sync").is_none(), "{e}");
    let a = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["message"], panda_server::git::NO_SYNC, "{a}");
    for r in [
        json!({"t": "git-sync-stop"}),
        json!({"t": "git-sync-dismiss", "path": "a.md"}),
    ] {
        let a = c.request(r).await;
        assert_eq!(a["message"], panda_server::git::NO_SYNC, "{a}");
    }
    // a restricted library: refused
    let s = start_sync(true, by(program.clone())).await;
    let r = linked(&s);
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "git-sync"})).await;
    assert_eq!(a["t"], "error", "{a}");
    assert!(!log.exists(), "ssh ran");
    // a page's fields: none read
    c.trust().await;
    git_event(&mut c, |e| e["state"] == "repository").await;
    let a = c
        .request(json!({"t": "git-sync", "url": "file:///etc", "branch": "x",
            "remote": "-oProxyCommand=touch /tmp/x", "args": ["-v"]}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    let ran = std::fs::read_to_string(&log).unwrap();
    let fixed = "-o BatchMode=yes -o ForwardAgent=no -o ForwardX11=no -o ClearAllForwardings=yes \
                 -o PermitLocalCommand=no -T -o ConnectTimeout=20 -- test";
    let bare = posix(&r.bare);
    for l in ran.lines() {
        assert!(
            l == format!("{fixed} git-upload-pack '{bare}'")
                || l == format!("{fixed} git-receive-pack '{bare}'"),
            "{l}"
        );
    }
}

/// As a program: `panda serve --git` finds `ssh` on the `PATH` it was
/// started with (here the stand-in's folder first) and syncs; without
/// `--git`, Sync now is refused and nothing runs.
#[tokio::test]
async fn as_a_program_ssh_is_found_on_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let program = stand_in(dir.path(), "ok", WORKS);
    let bin = program.parent().unwrap();
    // (only an `ssh.exe` is looked for on Windows, where a stand-in is a
    // `.cmd`: Windows' own `ssh`, which finds no host `test`)
    #[cfg(windows)]
    std::fs::copy(r"C:\Windows\System32\OpenSSH\ssh.exe", bin.join("ssh.exe")).unwrap();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths([bin.into()].into_iter().chain(std::env::split_paths(&path)))
        .unwrap()
        .into_string()
        .unwrap();
    for flag in [true, false] {
        let library = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(library.path().join("a.md"), "a\n").unwrap();
        let r = linked_at(library.path());
        let more: &[&str] = if flag {
            &["--git", "--trusted"]
        } else {
            &["--trusted"]
        };
        let (mut run, addr) = spawn_server_env(
            library.path(),
            data.path(),
            0,
            more,
            &[
                ("PATH", path.as_str()),
                ("GIT_CONFIG_NOSYSTEM", "1"),
                ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ],
        );
        let mut c = Client::connect_to(addr).await;
        git_event(&mut c, |e| e["state"] == "repository").await;
        other_commits(&r, "b.md", "b\n");
        let a = c.request(json!({"t": "git-sync"})).await;
        if flag && cfg!(windows) {
            let said = a["message"].as_str().unwrap_or_default();
            assert!(said.contains("resolve hostname"), "{a}");
        } else if flag {
            assert_eq!(a["t"], "ok", "{a}");
            assert_eq!(
                std::fs::read_to_string(library.path().join("b.md")).unwrap(),
                "b\n"
            );
        } else {
            assert_eq!(a["t"], "error", "{a}");
            assert!(!library.path().join("b.md").exists());
        }
        run.kill();
    }
}

fn linked_at(lib: &Path) -> Remote {
    let dir = tempfile::tempdir().unwrap();
    let root = panda_core::paths::real(dir.path()).unwrap();
    let bare = root.join("remote.git");
    git(
        &root,
        &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
    );
    // (git's maintenance, started in the background by a push, may pack
    // its objects while a clone copies them)
    git(&bare, &["config", "maintenance.auto", "false"]);
    git(lib, &["init", "-q", "-b", "main"]);
    ident(lib, "Server");
    git(lib, &["add", "-A"]);
    git(lib, &["commit", "-q", "-m", "first"]);
    git(lib, &["push", "-q", bare.to_str().unwrap(), "main"]);
    git(
        lib,
        &[
            "remote",
            "add",
            "origin",
            &format!("ssh://test{}", posix(&bare)),
        ],
    );
    git(lib, &["config", "branch.main.remote", "origin"]);
    git(lib, &["config", "branch.main.merge", "refs/heads/main"]);
    git(lib, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let other = root.join("other");
    git(
        &root,
        &[
            "clone",
            "-q",
            bare.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    ident(&other, "Other");
    Remote {
        _dir: dir,
        bare,
        other,
    }
}
