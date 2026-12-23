//! Git in Panda (DESIGN, "Git in Panda", "Reading a repository"): what
//! the pages are told of a library in a repository, built here by libgit2
//! itself: nothing read while the library is restricted; the branch and
//! the marks once it is trusted; a save, and a commit made outside, seen
//! within a second or two; a repository whose root is above the library;
//! a reading that never ends; and `.git` the same, byte for byte, after
//! all of it.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::{Client, insert, spawn_server_with, start};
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

fn init(dir: &Path) -> Repository {
    Repository::init_opts(dir, git2::RepositoryInitOptions::new().initial_head("main")).unwrap()
}

/// Everything committed, as a terminal's `git add -A && git commit` would.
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

/// Every file under `dir` with its bytes.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                todo.push(p.clone());
                all.insert(p, Vec::new());
            } else if e.file_type().unwrap().is_file() {
                all.insert(p.clone(), std::fs::read(&p).unwrap());
            }
        }
    }
    all
}

/// The next `git` event for which `want` holds, within `secs`.
async fn git_event(c: &mut Client, secs: u64, want: impl Fn(&Value) -> bool) -> Value {
    tokio::time::timeout(Duration::from_secs(secs), async {
        loop {
            let e = c.event("git").await;
            if want(&e) {
                return e;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no such git event within {secs} s"))
}

#[tokio::test]
async fn restricted_then_trusted_then_saved_then_committed_outside() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let repo = init(s.library.path());
    let first = commit_all(&repo, "first");
    let git = s.library.path().join(".git");

    // restricted: there is a repository, and nothing of it is read
    let e = git_event(&mut c, 5, |e| e["state"] == "restricted").await;
    assert!(e.get("head").is_none() && e.get("marks").is_none(), "{e}");

    let before = snapshot(&git);
    c.trust().await;
    let e = git_event(&mut c, 5, |e| e["state"] == "repository").await;
    assert_eq!(e["head"]["branch"], "main", "{e}");
    assert_eq!(e["head"]["commit"], first.to_string()[..8], "{e}");
    assert_eq!(e["marks"], json!({"files": {}}), "{e}");
    assert!(e.get("above").is_none());

    // a page's save marks the note changed
    let r = c.request(json!({"t": "open", "path": "a.md"})).await;
    let version = r["version"].as_u64().unwrap();
    let a = c
        .request(json!({"t": "push", "path": "a.md", "version": version,
            "updates": [{"client": "test", "changes": insert(20, 0, "New. ")}]}))
        .await;
    assert_eq!(a["accepted"], true);
    let e = git_event(&mut c, 5, |e| e["marks"]["files"]["a.md"] == "M").await;
    assert_eq!(e["head"]["branch"], "main");
    // a new note, untracked
    std::fs::write(s.library.path().join("new.md"), "new\n").unwrap();
    git_event(&mut c, 5, |e| e["marks"]["files"]["new.md"] == "U").await;
    // nothing was written to .git (the index, a lock, anything)
    let after = snapshot(&git);
    assert_eq!(after, before, "nothing written to .git");

    // a commit made outside (a terminal) is seen within two seconds
    let started = std::time::Instant::now();
    let second = commit_all(&repo, "second");
    let e = git_event(&mut c, 5, |e| {
        e["head"]["commit"] == second.to_string()[..8]
    })
    .await;
    assert!(
        cfg!(all(target_os = "macos", target_arch = "x86_64"))
            || started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(e["marks"], json!({"files": {}}), "{e}");

    // a second page is told at its hello
    let mut c2 = Client::connect(&s).await;
    let e = c2.event("git").await;
    assert_eq!(e["state"], "repository", "{e}");

    // restricted again: not read, said
    let a = c.request(json!({"t": "trust", "trusted": false})).await;
    assert_eq!(a["t"], "ok");
    git_event(&mut c, 5, |e| e["state"] == "restricted").await;
}

/// A library that is a folder of a repository whose root is above it:
/// its own notes only, `.git` watched though it is outside the library.
#[tokio::test]
async fn a_repository_above_the_library() {
    let top = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let repo = init(top.path());
    std::fs::create_dir_all(top.path().join("notes")).unwrap();
    std::fs::write(top.path().join("notes/a.md"), "a\n").unwrap();
    std::fs::write(top.path().join("elsewhere.md"), "e\n").unwrap();
    commit_all(&repo, "first");
    std::fs::write(top.path().join("elsewhere.md"), "changed\n").unwrap();
    std::fs::write(top.path().join("notes/a.md"), "changed\n").unwrap();

    let (_server, addr) =
        spawn_server_with(&top.path().join("notes"), data.path(), 0, &["--trusted"]);
    let mut c = Client::connect_to(addr).await;
    let e = git_event(&mut c, 5, |e| e["state"] == "repository").await;
    assert_eq!(e["above"], true, "{e}");
    assert_eq!(e["marks"], json!({"files": {"a.md": "M"}}), "{e}");

    let second = commit_all(&repo, "second");
    let e = git_event(&mut c, 5, |e| {
        e["head"]["commit"] == second.to_string()[..8]
    })
    .await;
    assert_eq!(e["marks"], json!({"files": {}}), "{e}");
}

/// A reading that never ends (a `.gitignore` that is a link to a named
/// pipe: libgit2 waits on it for good) is said to the pages; the rest of
/// the server goes on.
/// (Not on Windows, whose folders hold no named pipe to wait on.)
#[cfg(unix)]
#[tokio::test]
async fn a_reading_that_never_ends_is_said() {
    use common::spawn_server_env;
    let top = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let lib = top.path().join("lib");
    let repo = init(&lib);
    std::fs::write(lib.join("a.md"), "a\n").unwrap();
    commit_all(&repo, "first");
    let pipe = top.path().join("pipe");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    common::test_system::symlink(&pipe, lib.join(".gitignore"));
    // (its budget a second here, twenty in use)
    let (_server, addr) = spawn_server_env(
        &lib,
        data.path(),
        0,
        &["--trusted"],
        &[("PANDA_GIT_BUDGET_MS", "1000")],
    );
    let mut c = Client::connect_to(addr).await;
    let e = git_event(&mut c, 15, |e| e["state"] == "slow").await;
    assert!(e["message"].as_str().unwrap().contains("named pipe"), "{e}");
    // the server answers all the same
    let r = c.request(json!({"t": "open", "path": "a.md"})).await;
    assert_eq!(r["t"], "ok", "{r}");
    // (the pipe opened and closed: the stuck reading ends)
    let _ = std::fs::OpenOptions::new().write(true).open(&pipe);
}

/// A note's text in the last commit, its commits and a commit's changes,
/// asked by a page: refused while the library is restricted, answered
/// once it is trusted; `.git` the same after.
#[tokio::test]
async fn a_notes_base_and_commits_asked() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let repo = init(s.library.path());
    let first = commit_all(&repo, "First words\n\nthe body");
    std::fs::write(s.library.path().join("a.md"), "changed\n").unwrap();
    let second = commit_all(&repo, "Second");
    let git = s.library.path().join(".git");
    let before = snapshot(&git);

    let r = c.request(json!({"t": "git-log", "path": "a.md"})).await;
    assert_eq!(r["t"], "error");
    assert_eq!(r["code"], "restricted", "{r}");
    c.trust().await;

    let r = c.request(json!({"t": "git-base", "path": "a.md"})).await;
    assert_eq!(r["t"], "ok", "{r}");
    assert_eq!(r["git-commit"], second.to_string()[..8]);
    assert_eq!(r["text"], "changed\n");
    std::fs::write(s.library.path().join("new.md"), "new\n").unwrap();
    let r = c.request(json!({"t": "git-base", "path": "new.md"})).await;
    assert_eq!(r["t"], "ok", "{r}");
    assert!(r.get("text").is_none(), "{r}");

    let r = c.request(json!({"t": "git-log", "path": "a.md"})).await;
    assert_eq!(r["t"], "ok", "{r}");
    let commits = r["commits"].as_array().unwrap();
    assert_eq!(commits.len(), 2, "{r}");
    assert_eq!(commits[0]["id"], second.to_string());
    assert_eq!(commits[0]["summary"], "Second");
    assert_eq!(commits[1]["summary"], "First words");
    assert_eq!(commits[1]["path"], "a.md");
    assert!(r.get("next").is_none());

    let r = c
        .request(json!({"t": "git-show", "path": "a.md", "commit": second.to_string()}))
        .await;
    assert_eq!(r["t"], "ok", "{r}");
    assert_eq!(r["git-shown"], true);
    assert_eq!(r["text"], "changed\n");
    assert!(r["before"].is_string(), "{r}");
    let r = c
        .request(json!({"t": "git-show", "path": "a.md", "commit": first.to_string()}))
        .await;
    assert!(r.get("before").is_none(), "{r}");

    // names that are not a note's are refused before git is asked
    for bad in ["../x.md", ".git/config", "/etc/passwd", "a//b.md", ""] {
        let r = c.request(json!({"t": "git-base", "path": bad})).await;
        assert_eq!(r["code"], "outside-library", "{bad}: {r}");
    }
    assert_eq!(snapshot(&git), before, "nothing written to .git");
}
