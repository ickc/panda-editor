//! Git in Panda (DESIGN, "Git in Panda", "Commit and discard"):
//! Commit… and a note's changes discarded, through the server. The gate
//! both ways: a server not allowed to write (no `--git`) writes nothing to
//! the repository whatever a page sends, every request a page can send
//! tried; one allowed commits and discards. As a program, `panda serve`
//! with `--git` and without. A commit takes the typing a page has not
//! saved yet; a discard reaches every page and leaves what it discarded
//! in the note's History, from where it is restored.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{Client, PATIENCE, Server, free_port, insert, spawn_server_with, start, start_git};
use git2::{IndexAddOption, Repository, Signature};
use serde_json::{Value, json};

fn sig() -> Signature<'static> {
    Signature::new(
        "Made Up",
        "made-up@example.invalid",
        &git2::Time::new(1_790_000_000, 0),
    )
    .unwrap()
}

/// A repository at `dir` with its own identity, unsigned, every file
/// committed.
fn repo_at(dir: &Path) -> Repository {
    let repo = Repository::init_opts(dir, git2::RepositoryInitOptions::new().initial_head("main"))
        .unwrap();
    let mut c = repo.config().unwrap();
    c.set_str("user.name", "Made Up").unwrap();
    c.set_str("user.email", "made-up@example.invalid").unwrap();
    c.set_bool("commit.gpgsign", false).unwrap();
    c.set_str("core.autocrlf", "false").unwrap();
    drop(c);
    commit_all(&repo, "first");
    repo
}

fn commit_all(repo: &Repository, message: &str) -> git2::Oid {
    let mut index = repo.index().unwrap();
    index.add_all(["*"], IndexAddOption::DEFAULT, None).unwrap();
    index.update_all(["*"], None).unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let parent = repo.head().ok().map(|h| h.peel_to_commit().unwrap());
    let parents: Vec<&git2::Commit> = parent.iter().collect();
    repo.commit(Some("HEAD"), &sig(), &sig(), message, &tree, &parents)
        .unwrap()
}

/// Every file under `dir` with its bytes (folders as empty).
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let p = e.path();
            let t = e.file_type().unwrap();
            if t.is_dir() {
                todo.push(p.clone());
                all.insert(p, Vec::new());
            } else if t.is_file() {
                all.insert(p.clone(), std::fs::read(&p).unwrap());
            }
        }
    }
    all
}

fn head_text(repo: &Repository, path: &str) -> Option<String> {
    let tree = repo.head().ok()?.peel_to_tree().ok()?;
    let e = tree.get_path(Path::new(path)).ok()?;
    Some(String::from_utf8(repo.find_blob(e.id()).unwrap().content().to_vec()).unwrap())
}

/// The next `git` event for which `want` holds.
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
    .expect("no such git event within 10 s")
}

/// A server's library made a repository, trusted, read.
async fn ready(s: &Server) -> (Repository, Client) {
    let repo = repo_at(s.library.path());
    let mut c = Client::connect(s).await;
    c.trust().await;
    git_event(&mut c, |e| e["state"] == "repository").await;
    (repo, c)
}

/// Every request a page can send, with the names a page would use, the
/// git ones among them; each answered (ok or refused).
fn every_request(head: &str) -> Vec<Value> {
    vec![
        json!({"t": "list"}),
        json!({"t": "open", "path": "a.md"}),
        json!({"t": "versions", "path": "a.md"}),
        json!({"t": "fetch", "path": "a.md", "n": 1}),
        json!({"t": "restore", "path": "a.md", "n": 1}),
        json!({"t": "render", "path": "a.md"}),
        json!({"t": "style", "path": "a.md"}),
        json!({"t": "create", "path": "made.md", "text": "made\n"}),
        json!({"t": "create-folder", "path": "folder"}),
        json!({"t": "rename", "from": "made.md", "to": "renamed.md"}),
        json!({"t": "remove", "path": "renamed.md"}),
        json!({"t": "removals"}),
        json!({"t": "renames"}),
        json!({"t": "search", "query": "text"}),
        json!({"t": "git-base", "path": "a.md"}),
        json!({"t": "git-log", "path": "a.md"}),
        json!({"t": "git-show", "path": "a.md", "commit": head}),
        json!({"t": "git-changes"}),
        json!({"t": "git-commit", "message": "m", "paths": ["a.md", "new.md", "sub/b.md"]}),
        json!({"t": "git-commit", "message": "m", "paths": []}),
        json!({"t": "git-discard", "path": "a.md"}),
        json!({"t": "git-discard", "path": "new.md"}),
        json!({"t": "git-discard", "path": "../a.md"}),
        json!({"t": "git-sync"}),
        json!({"t": "git-sync", "url": "file:///tmp", "branch": "x", "args": ["-oProxyCommand=x"]}),
        json!({"t": "git-sync-dismiss", "path": "a.md"}),
        json!({"t": "close", "path": "a.md"}),
    ]
}

/// Without `--git` (in process: `Config::git` false), no message a page
/// can send writes to `.git`, nor does a commit or a discard change a note;
/// the pages are not told they may write, and Commit… says why.
#[tokio::test]
async fn without_the_flag_nothing_is_written_to_the_repository() {
    let s = start().await;
    let (repo, mut c) = ready(&s).await;
    std::fs::write(s.file("a.md"), "# Title\n\nChanged outside.\n").unwrap();
    std::fs::write(s.file("new.md"), "new\n").unwrap();
    let e = git_event(&mut c, |e| e["marks"]["files"]["a.md"] == "M").await;
    assert!(e.get("writes").is_none(), "{e}");
    let head = repo.head().unwrap().target().unwrap().to_string();
    let git = s.library.path().join(".git");
    let before = snapshot(&git);
    for r in every_request(&head) {
        let a = c.request(r.clone()).await;
        let t = r["t"].as_str().unwrap();
        if t == "git-commit" || t == "git-discard" || t == "git-sync" {
            assert_eq!(a["t"], "error", "{r} {a}");
            assert_eq!(a["code"], "git");
            assert!(a["message"].as_str().unwrap().contains("--git"), "{a}");
        }
        if t == "git-changes" {
            let ch = &a["git-changes"];
            assert!(ch["refused"].as_str().unwrap().contains("--git"), "{a}");
            assert_eq!(ch["files"].as_array().unwrap().len(), 2, "{a}");
        }
    }
    // (the watcher's readings after all that: still nothing written)
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(snapshot(&git), before, "nothing written to .git");
    assert_eq!(
        std::fs::read_to_string(s.file("a.md")).unwrap(),
        "# Title\n\nChanged outside.\n"
    );
    assert!(s.file("new.md").exists());
    assert_eq!(repo.head().unwrap().target().unwrap().to_string(), head);
}

/// With it: the pages are told, Commit… lists the changes and who
/// commits, a commit takes the notes chosen (and the typing a page has not
/// saved yet), and the pages see the commit.
#[tokio::test]
async fn with_the_flag_a_commit_takes_the_notes_chosen() {
    let s = start_git().await;
    let (repo, mut c) = ready(&s).await;
    let first = repo.head().unwrap().target().unwrap();
    std::fs::write(s.file("new.md"), "new\n").unwrap();
    std::fs::write(s.file("other.md"), "other\n").unwrap();
    let e = git_event(&mut c, |e| e["marks"]["files"]["other.md"] == "U").await;
    assert_eq!(e["writes"], true, "{e}");
    // typing not saved yet (the save waits for a pause): the commit has it
    let r = c.request(json!({"t": "open", "path": "a.md"})).await;
    let version = r["version"].as_u64().unwrap();
    let a = c
        .request(json!({"t": "push", "path": "a.md", "version": version,
            "updates": [{"client": "test", "changes": insert(20, 0, "Typed. ")}]}))
        .await;
    assert_eq!(a["accepted"], true);
    let a = c.request(json!({"t": "git-changes"})).await;
    let ch = &a["git-changes"];
    assert_eq!(ch["branch"], "main", "{a}");
    assert_eq!(ch["author"], "Made Up <made-up@example.invalid>");
    assert!(ch.get("refused").is_none(), "{a}");
    let a = c
        .request(json!({"t": "git-commit", "message": "Two notes", "paths": ["a.md", "new.md"]}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    let done = &a["git-committed"];
    assert_eq!(done["count"], 2);
    assert_eq!(done["branch"], "main");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.id().to_string(), done["id"].as_str().unwrap());
    assert_eq!(head.parent_id(0).unwrap(), first);
    assert_eq!(
        head_text(&repo, "a.md").as_deref(),
        Some("Typed. # Title\n\nSome text.\n")
    );
    assert_eq!(head_text(&repo, "new.md").as_deref(), Some("new\n"));
    assert_eq!(head_text(&repo, "other.md"), None);
    // the pages see it: a.md and new.md no longer marked, other.md still
    let e = git_event(&mut c, |e| {
        e["head"]["commit"] == done["id"].as_str().unwrap()[..8]
    })
    .await;
    assert_eq!(e["marks"]["files"], json!({"other.md": "U"}), "{e}");
    // nothing chosen that changed: said, nothing made
    let a = c
        .request(json!({"t": "git-commit", "message": "m", "paths": ["a.md"]}))
        .await;
    assert_eq!(a["t"], "error");
    assert_eq!(a["message"], panda_core::git::NOTHING);
    // an empty message: said
    let a = c
        .request(json!({"t": "git-commit", "message": " ", "paths": ["other.md"]}))
        .await;
    assert_eq!(a["message"], panda_core::git::EMPTY_MESSAGE);
}

/// A discard puts back the last commit's text in every page that has the
/// note open, its typing first saved to the note's History, from where
/// it is restored; a new note goes to the trash (and is listed among the
/// removed), a removed one comes back.
#[tokio::test]
async fn a_discard_is_a_restore_the_history_keeps() {
    let s = start_git().await;
    let (_repo, mut c) = ready(&s).await;
    let mut other = Client::connect(&s).await;
    let r = c.request(json!({"t": "open", "path": "a.md"})).await;
    let version = r["version"].as_u64().unwrap();
    other.request(json!({"t": "open", "path": "a.md"})).await;
    let a = c
        .request(json!({"t": "push", "path": "a.md", "version": version,
            "updates": [{"client": "test", "changes": insert(20, 0, "Precious. ")}]}))
        .await;
    assert_eq!(a["accepted"], true);
    let a = c.request(json!({"t": "git-discard", "path": "a.md"})).await;
    assert_eq!(a["t"], "ok", "{a}");
    // every page receives the committed text
    let u = other
        .wait(|m| {
            m["t"] == "updates" && m["path"] == "a.md" && m["updates"][0]["client"] == "restore"
        })
        .await;
    assert!(u.is_object());
    tokio::time::timeout(PATIENCE, async {
        while std::fs::read_to_string(s.file("a.md")).unwrap() != "# Title\n\nSome text.\n" {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the file is the last commit's");
    // the History has what was discarded, and it is restored from there
    let v = c.request(json!({"t": "versions", "path": "a.md"})).await;
    let versions = v["versions"].as_array().unwrap();
    assert_eq!(versions[0]["origin"], "restored", "{v}");
    let mut kept = None;
    for ver in versions {
        let f = c
            .request(json!({"t": "fetch", "path": "a.md", "n": ver["n"]}))
            .await;
        if f["text"].as_str().unwrap().contains("Precious.") {
            kept = Some(ver["n"].clone());
            break;
        }
    }
    let n = kept.expect("the discarded text is in the History");
    let a = c
        .request(json!({"t": "restore", "path": "a.md", "n": n}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    tokio::time::timeout(PATIENCE, async {
        while !std::fs::read_to_string(s.file("a.md"))
            .unwrap()
            .contains("Precious.")
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("restored from the History");

    // a new note: to the trash, among the removed
    std::fs::write(s.file("new.md"), "new\n").unwrap();
    git_event(&mut c, |e| e["marks"]["files"]["new.md"] == "U").await;
    let a = c
        .request(json!({"t": "git-discard", "path": "new.md"}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    assert!(!s.file("new.md").exists());
    let r = c.request(json!({"t": "removals"})).await;
    assert!(
        r["removals"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["path"] == "new.md"),
        "{r}"
    );
    // a removed note: made again
    std::fs::remove_file(s.file("sub/b.md")).unwrap();
    let a = c
        .request(json!({"t": "git-discard", "path": "sub/b.md"}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    assert_eq!(std::fs::read_to_string(s.file("sub/b.md")).unwrap(), "b\n");
    // a file Panda does not open (latin1.md is not UTF-8) is git's
    std::fs::write(
        s.file("img.svg"),
        "<svg xmlns='http://www.w3.org/2000/svg'><g/></svg>",
    )
    .unwrap();
    let a = c
        .request(json!({"t": "git-discard", "path": "img.svg"}))
        .await;
    assert_eq!(a["t"], "error", "{a}");
}

/// A restricted library: nothing of git is read, so nothing is written,
/// whatever the flag.
#[tokio::test]
async fn a_restricted_library_is_never_written() {
    let s = start_git().await;
    let repo = repo_at(s.library.path());
    let mut c = Client::connect(&s).await;
    git_event(&mut c, |e| e["state"] == "restricted").await;
    std::fs::write(s.file("a.md"), "changed\n").unwrap();
    let before = snapshot(&s.library.path().join(".git"));
    let head = repo.head().unwrap().target().unwrap();
    for r in [
        json!({"t": "git-commit", "message": "m", "paths": ["a.md"]}),
        json!({"t": "git-discard", "path": "a.md"}),
    ] {
        let a = c.request(r).await;
        assert_eq!(a["code"], "restricted", "{a}");
    }
    // Panda's own SSH's key and hosts:
    // refused first for the library's trust, in the words
    // `git-sync`'s work says it in, before anything of the key or the
    // hosts is read or made
    #[cfg(feature = "own-ssh")]
    for r in [
        json!({"t": "git-key"}),
        json!({"t": "git-host"}),
        json!({"t": "git-host-trust", "host": "github.com", "port": 22, "fingerprint": "SHA256:x"}),
        json!({"t": "git-host-forget", "name": "github.com"}),
    ] {
        let a = c.request(r.clone()).await;
        assert_eq!(a["code"], "restricted", "{r}: {a}");
        assert_eq!(a["message"], panda_server::git::RESTRICTED, "{r}: {a}");
    }
    assert_eq!(snapshot(&s.library.path().join(".git")), before);
    assert_eq!(repo.head().unwrap().target().unwrap(), head);
    assert_eq!(
        std::fs::read_to_string(s.file("a.md")).unwrap(),
        "changed\n"
    );
}

/// `panda serve` as a program: without `--git` a commit is refused and
/// `.git` unchanged; with it, made; `--read-only` wins over `--git`.
#[tokio::test]
async fn the_flag_as_a_program() {
    for (flags, commits) in [
        (vec!["--trusted"], false),
        (vec!["--trusted", "--read-only", "--git"], false),
        (vec!["--trusted", "--git"], true),
    ] {
        let lib = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(lib.path().join("a.md"), "a\n").unwrap();
        let repo = repo_at(lib.path());
        std::fs::write(lib.path().join("a.md"), "a changed\n").unwrap();
        let before = snapshot(&lib.path().join(".git"));
        let (mut server, addr) = spawn_server_with(lib.path(), data.path(), free_port(), &flags);
        let mut c = Client::connect_to(addr).await;
        git_event(&mut c, |e| e["marks"]["files"]["a.md"] == "M").await;
        let a = c
            .request(json!({"t": "git-commit", "message": "m", "paths": ["a.md"]}))
            .await;
        if commits {
            assert_eq!(a["t"], "ok", "{flags:?} {a}");
            assert_eq!(head_text(&repo, "a.md").as_deref(), Some("a changed\n"));
        } else {
            assert_eq!(a["t"], "error", "{flags:?} {a}");
            assert!(a["message"].as_str().unwrap().contains("--git"), "{a}");
            assert_eq!(snapshot(&lib.path().join(".git")), before, "{flags:?}");
        }
        server.kill();
    }
}

// Repositories that once made a commit do wrong, through the server.

/// An honest
/// commit slower than a request's budget is given the time its bytes need,
/// once checked and sized: answered, and git still answers afterwards.
/// As a program whose budgets are cut to 300 ms (`PANDA_GIT_BUDGET_MS`),
/// so that 128 MB of incompressible bytes (about 2 s) are far past it.
#[tokio::test]
// (a test of time against the commit's allowance, which is for a release
// build: a debug build on GitHub's Intel Macs takes longer)
#[cfg_attr(
    all(target_os = "macos", target_arch = "x86_64"),
    ignore = "bounds a time: not on an Intel Mac"
)]
// (as slow on Windows, and at times on a busy Mac; CI runs these tests in
// a release build too)
#[cfg_attr(
    all(
        any(windows, all(target_os = "macos", not(target_arch = "x86_64"))),
        debug_assertions
    ),
    ignore = "bounds a time: in a release build only"
)]
async fn a_large_honest_commit_never_turns_git_off() {
    let lib = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(lib.path().join("a.md"), "a\n").unwrap();
    let repo = repo_at(lib.path());
    let first = repo.head().unwrap().target().unwrap();
    std::fs::create_dir(lib.path().join("photos")).unwrap();
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    for i in 0..16 {
        let mut b = vec![0u8; 8 << 20];
        for chunk in b.chunks_mut(8) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            chunk.copy_from_slice(&x.to_le_bytes()[..chunk.len()]);
        }
        std::fs::write(lib.path().join(format!("photos/p{i:02}.jpg")), &b).unwrap();
    }
    let (mut server, addr) = common::spawn_server_env(
        lib.path(),
        data.path(),
        free_port(),
        &["--trusted", "--git"],
        &[("PANDA_GIT_BUDGET_MS", "300")],
    );
    let mut c = Client::connect_to(addr).await;
    git_event(&mut c, |e| e["state"] == "repository").await;
    let a = c.request(json!({"t": "git-changes"})).await;
    let paths: Vec<Value> = a["git-changes"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].clone())
        .collect();
    assert_eq!(paths.len(), 16, "{a}");
    let started = std::time::Instant::now();
    let a = c
        .request(json!({"t": "git-commit", "message": "Photos", "paths": paths}))
        .await;
    let took = started.elapsed();
    assert_eq!(a["t"], "ok", "{a} after {took:?}");
    assert!(
        took > Duration::from_millis(300),
        "{took:?}: not past the budget, proves nothing"
    );
    assert_ne!(repo.head().unwrap().target().unwrap(), first);
    let a = c.request(json!({"t": "git-changes"})).await;
    assert_eq!(a["t"], "ok", "git still answers: {a}");
    server.kill();
}

/// A commit's
/// budget comes from what it takes once checked, never from the names a
/// page sends: bounded by the most a commit can take.
#[test]
fn a_commits_budget_is_bounded_whatever_a_page_sends() {
    use panda_server::git::commit_budget;
    let most = commit_budget(
        panda_core::git::CHANGES_MAX,
        panda_core::git::COMMIT_BYTES_MAX,
    );
    assert_eq!(commit_budget(usize::MAX, u64::MAX), most);
    assert_eq!(
        commit_budget(1_000_000, 0),
        commit_budget(panda_core::git::CHANGES_MAX, 0)
    );
}

/// A removed script Panda opens comes back executable, as in the last
/// commit; a removed file Panda does not open is git's. (Not on Windows,
/// where no file is executable by a mode; the rest of it is tested in the
/// core, `a_discard_brings_back_only_what_panda_opens`.)
#[cfg(unix)]
#[tokio::test]
async fn a_discard_brings_back_only_what_panda_opens_with_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    let s = start_git().await;
    std::fs::write(s.file("run.sh"), "#!/bin/sh\necho hi\n").unwrap();
    std::fs::set_permissions(s.file("run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(s.file("data.bin"), [1u8, 2, 3]).unwrap();
    let (repo, mut c) = ready(&s).await;
    std::fs::remove_file(s.file("run.sh")).unwrap();
    std::fs::remove_file(s.file("data.bin")).unwrap();
    git_event(&mut c, |e| e["marks"]["removed"] == 2).await;
    let a = c
        .request(json!({"t": "git-discard", "path": "run.sh"}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    let m = std::fs::metadata(s.file("run.sh"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(m & 0o111, 0o111, "{m:o}");
    let a = c
        .request(json!({"t": "git-discard", "path": "data.bin"}))
        .await;
    assert_eq!(a["t"], "error", "{a}");
    assert!(!s.file("data.bin").exists());
    // run.sh is as git has it: unchanged
    let st = repo.status_file(Path::new("run.sh")).unwrap();
    assert!(st.is_empty(), "{st:?}");
}

/// Where git names no one (the Mac application's sandbox: a global
/// name it cannot read),
/// the person's settings file's `git` name and address commit, and
/// Commit… says they are the settings'; a page's request cannot give
/// another, and nothing is written to the repository's configuration. One
/// of the two taken away: none, and the server build's words. As a
/// program whose HOME is empty (the person's own `~/.gitconfig` unread).
#[tokio::test]
async fn the_settings_name_commits_where_git_has_none() {
    let lib = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let settings = home.path().join("settings.json");
    std::fs::write(
        &settings,
        r#"{"git": {"name": "Ada Lovelace", "email": "ada@example.com"}}"#,
    )
    .unwrap();
    std::fs::write(lib.path().join("a.md"), "a\n").unwrap();
    let repo = Repository::init_opts(
        lib.path(),
        git2::RepositoryInitOptions::new().initial_head("main"),
    )
    .unwrap();
    repo.config()
        .unwrap()
        .set_bool("commit.gpgsign", false)
        .unwrap();
    commit_all(&repo, "first");
    std::fs::write(lib.path().join("a.md"), "a changed\n").unwrap();
    let h = home.path().to_str().unwrap();
    let (mut server, addr) = common::spawn_server_env(
        lib.path(),
        data.path(),
        free_port(),
        &[
            "--trusted",
            "--git",
            "--settings",
            settings.to_str().unwrap(),
        ],
        &[("HOME", h), ("XDG_CONFIG_HOME", h)],
    );
    let mut c = Client::connect_to(addr).await;
    git_event(&mut c, |e| e["state"] == "repository").await;
    let a = c.request(json!({"t": "git-changes"})).await;
    let changes = &a["git-changes"];
    assert_eq!(changes["author"], "Ada Lovelace <ada@example.com>", "{a}");
    assert_eq!(changes["from_settings"], true, "{a}");
    assert!(changes.get("refused").is_none(), "{a}");
    // a page's request naming someone else: not who commits
    let a = c
        .request(json!({"t": "git-commit", "message": "Mine", "paths": ["a.md"],
            "author": "Mallory <m@example.invalid>", "name": "Mallory",
            "email": "m@example.invalid", "git": {"name": "Mallory", "email": "m@example.invalid"}}))
        .await;
    // (the request's other fields are not the protocol's: left unread)
    assert_eq!(a["t"], "ok", "{a}");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.message().ok(), Some("Mine\n"));
    for s in [head.author(), head.committer()] {
        assert_eq!(
            (s.name().ok(), s.email().ok()),
            (Some("Ada Lovelace"), Some("ada@example.com"))
        );
    }
    let config = std::fs::read_to_string(lib.path().join(".git/config")).unwrap();
    assert!(
        !config.contains("Ada") && !config.contains("Mallory"),
        "{config}"
    );
    // the address taken away: none, and the words say both ways
    std::fs::write(&settings, r#"{"git": {"name": "Ada Lovelace"}}"#).unwrap();
    std::fs::write(lib.path().join("a.md"), "a changed again\n").unwrap();
    let mut refused = Value::Null;
    for _ in 0..100 {
        let a = c.request(json!({"t": "git-changes"})).await;
        refused = a["git-changes"]["refused"].clone();
        if refused.is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let words = refused.as_str().unwrap_or_default();
    assert!(
        words.contains("git config --global user.name") && words.contains("Panda’s settings"),
        "{refused}"
    );
    server.kill();
}
