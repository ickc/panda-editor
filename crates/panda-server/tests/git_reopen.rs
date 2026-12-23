//! A hostile `.gitignore` in the applications' way of running a
//! library (`shell::start`, `Running::stop`, as the Mac's and iOS's
//! switcher and windows do): a `.gitignore` that links to a named pipe makes libgit2
//! wait for good. Its thread is latched after its budget, and a library
//! left and opened again three times starts no second one: one thread
//! named `git` is stuck until the process ends, and it keeps nothing of the
//! library (DESIGN, "What a hostile repository can do"). Its own test
//! program: that thread is stuck until this one ends.
//!
//! Not on Windows, whose folders hold no named pipe to wait on; the budget
//! and the latch are the same code there.

#![cfg(unix)]

#[path = "../../panda-core/src/test_system.rs"]
mod test_system;

use std::path::Path;
use std::time::{Duration, Instant};

use git2::{IndexAddOption, Repository, Signature};

/// This process's threads named `git` (Linux's `/proc`).
#[cfg(target_os = "linux")]
fn git_threads() -> usize {
    std::fs::read_dir("/proc/self/task")
        .unwrap()
        .flatten()
        .filter(|t| std::fs::read_to_string(t.path().join("comm")).is_ok_and(|c| c.trim() == "git"))
        .count()
}

fn made(lib: &Path) {
    let repo = Repository::init_opts(lib, git2::RepositoryInitOptions::new().initial_head("main"))
        .unwrap();
    std::fs::write(lib.join("a.md"), "# A\n").unwrap();
    let mut index = repo.index().unwrap();
    index.add_all(["*"], IndexAddOption::DEFAULT, None).unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let sig = Signature::new("Made Up", "m@example.invalid", &git2::Time::new(0, 0)).unwrap();
    repo.commit(Some("HEAD"), &sig, &sig, "First", &tree, &[])
        .unwrap();
    // (after the commit: the file a clone of a hostile repository brings)
    let pipe = lib.with_extension("pipe");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    test_system::symlink(&pipe, lib.join(".gitignore"));
}

#[test]
fn a_stuck_git_thread_is_started_once() {
    let top = tempfile::tempdir().unwrap();
    let lib = top.path().join("lib");
    std::fs::create_dir(&lib).unwrap();
    made(&lib);
    let lib = panda_core::paths::real(&lib).unwrap();
    let data = top.path().join("data");
    panda_core::trust::set(&data, &lib, true).unwrap();
    panda_server::git::set_budget(Duration::from_secs(1));
    // (the visit is named where threads are counted, on Linux)
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    for n in 0..3 {
        let running = panda_server::shell::start(
            &lib,
            data.clone(),
            "/nonexistent".into(),
            Some("/nonexistent/settings.json".into()),
            None,
        )
        .unwrap();
        // the first time: the reading waits, and is latched after its
        // budget; the others: not answering from the start
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(100));
        }
        #[cfg(target_os = "linux")]
        assert_eq!(git_threads(), 1, "visit {n}");
        running.stop();
    }
    #[cfg(target_os = "linux")]
    assert_eq!(git_threads(), 1, "after the last stop");
}
