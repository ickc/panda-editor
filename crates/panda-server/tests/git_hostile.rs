//! Hostile repositories against a server (DESIGN,
//! "Git in Panda", "What a hostile repository
//! can do"): a git request that never ends holds nothing else (a save is
//! answered meanwhile), is refused after its budget, and the library's git
//! is then not answering: said to the pages, every request refused at
//! once, no second thread stuck, and `panda serve` still ends on SIGTERM.
//! The budget is a second here (`PANDA_GIT_BUDGET_MS`), ten in use.

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{Client, insert, spawn_server_env};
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

fn commit_all(repo: &Repository, message: &str) -> git2::Oid {
    let mut index = repo.index().unwrap();
    index.add_all(["*"], IndexAddOption::DEFAULT, None).unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let parent = repo.head().ok().map(|h| h.peel_to_commit().unwrap());
    let parents: Vec<&git2::Commit> = parent.iter().collect();
    repo.commit(Some("HEAD"), &sig(), &sig(), message, &tree, &parents)
        .unwrap()
}

/// The loose object `id` replaced by a named pipe.
fn pipe_for(git: &Path, id: &str) {
    let loose = git.join("objects").join(&id[..2]).join(&id[2..]);
    std::fs::remove_file(&loose).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&loose)
            .status()
            .unwrap()
            .success()
    );
}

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

/// The server's threads waiting to open a named pipe (Linux's `wchan`).
#[cfg(target_os = "linux")]
fn on_a_pipe(pid: u32) -> usize {
    std::fs::read_dir(format!("/proc/{pid}/task"))
        .unwrap()
        .flatten()
        .filter(|t| {
            std::fs::read_to_string(t.path().join("wchan")).is_ok_and(|w| w == "wait_for_partner")
        })
        .count()
}

#[cfg(unix)]
#[tokio::test]
async fn git_that_never_answers_holds_nothing_else() {
    let top = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let lib = top.path().join("lib");
    std::fs::create_dir(&lib).unwrap();
    let repo = Repository::init_opts(
        &lib,
        git2::RepositoryInitOptions::new().initial_head("main"),
    )
    .unwrap();
    std::fs::write(lib.join("a.md"), "# A\n\nFirst.\n").unwrap();
    let first = commit_all(&repo, "First");
    let first_tree = repo.find_commit(first).unwrap().tree_id().to_string();
    std::fs::write(lib.join("a.md"), "# A\n\nSecond.\n").unwrap();
    commit_all(&repo, "Second");
    // the first commit's tree a named pipe (the status reads only the
    // last commit's)
    pipe_for(&lib.join(".git"), &first_tree);
    let (mut server, addr) = spawn_server_env(
        &lib,
        data.path(),
        0,
        &["--trusted"],
        &[("PANDA_GIT_BUDGET_MS", "1000")],
    );
    let mut c = Client::connect_to(addr).await;
    git_event(&mut c, 10, |e| e["state"] == "repository").await;

    // a commit whose tree is a pipe: the request waits on git's thread,
    // and a save is answered meanwhile
    let r = c.request(json!({"t": "open", "path": "a.md"})).await;
    let version = r["version"].as_u64().unwrap();
    let show_id = 1000;
    c.send_text(
        &json!({"t": "git-show", "id": show_id, "path": "a.md", "commit": first.to_string()})
            .to_string(),
    )
    .await;
    let t = Instant::now();
    let a = c
        .request(json!({"t": "push", "path": "a.md", "version": version,
            "updates": [{"client": "test", "changes": insert(13, 0, "New. ")}]}))
        .await;
    assert_eq!(a["accepted"], true, "{a}");
    assert!(
        cfg!(all(target_os = "macos", target_arch = "x86_64"))
            || t.elapsed() < Duration::from_millis(500),
        "{:?}",
        t.elapsed()
    );
    c.saved_after(version).await;
    assert!(
        std::fs::read_to_string(lib.join("a.md"))
            .unwrap()
            .starts_with("New. ")
    );
    // after its budget: refused, and git is not answering
    let r = tokio::time::timeout(
        Duration::from_secs(5),
        c.wait(|m| m["id"] == json!(show_id)),
    )
    .await
    .expect("answered");
    assert_eq!(r["code"], "git", "{r}");
    assert!(
        r["message"].as_str().unwrap().contains("not answering"),
        "{r}"
    );
    let e = git_event(&mut c, 5, |e| e["state"] == "slow").await;
    assert!(e["message"].as_str().unwrap().contains("quit Panda"), "{e}");

    // a page that comes again: told at once, its requests refused at once,
    // no second thread stuck
    let mut c2 = Client::connect_to(addr).await;
    let e = c2.event("git").await;
    assert_eq!(e["state"], "slow", "{e}");
    for _ in 0..3 {
        let t = Instant::now();
        let r = c2
            .request(json!({"t": "git-show", "path": "a.md", "commit": first.to_string()}))
            .await;
        assert!(
            r["message"].as_str().unwrap().contains("not answering"),
            "{r}"
        );
        assert!(
            cfg!(all(target_os = "macos", target_arch = "x86_64"))
                || t.elapsed() < Duration::from_millis(500)
        );
    }
    #[cfg(target_os = "linux")]
    assert_eq!(on_a_pipe(server.0.id()), 1);
    // the rest goes on
    let r = c2.request(json!({"t": "open", "path": "a.md"})).await;
    assert_eq!(r["t"], "ok", "{r}");

    // SIGTERM ends `panda serve` all the same
    let t = Instant::now();
    assert!(
        std::process::Command::new("kill")
            .arg(server.0.id().to_string())
            .status()
            .unwrap()
            .success()
    );
    loop {
        if server.0.try_wait().unwrap().is_some() {
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(10), "not ended");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
