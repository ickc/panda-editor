//! Git in Panda, measured (DESIGN, "Git in Panda", "Sync
//! "): what a sync costs as what it brings grows. A bare repository
//! is given one commit of FILES files (in 100 folders) of MB megabytes
//! (`2k`: kilobytes) each of bytes zlib cannot shrink (the largest pack
//! for its files); a library with no
//! commit then syncs with it through a stand-in `ssh` that runs
//! `git-upload-pack` on it (no network: the pack's own cost, libgit2
//! receiving, checking and indexing it, and Panda writing the files).
//! Prints the time, the process's peak resident memory (Linux's `VmHWM`,
//! which counts the pack's pages libgit2 maps from the file), and the
//! peak of its own (heap) memory, `RssAnon` sampled every 20 ms.
//!
//! `cargo run --release -p panda-core --example git_sync_scale -- FOLDER FILES MB [FILES MB...]`
//!
//! FOLDER must not exist; it is made, and left for the next size (remove
//! it after). Needs `git` and `bash`.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use panda_core::git::ssh::{Connect, Limits, Ssh};
use panda_core::git::{self, Fallback, Found};

fn git(dir: &Path, args: &[&str]) {
    let s = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .status()
        .unwrap();
    assert!(s.success(), "git {args:?}");
}

fn peak_mb() -> u64 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        })
        .map_or(0, |kb| kb / 1024)
}

fn status_mb(key: &str) -> u64 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with(key))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        })
        .map_or(0, |kb| kb / 1024)
}

fn main() {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ANON: AtomicU64 = AtomicU64::new(0);
    std::thread::spawn(|| {
        loop {
            ANON.fetch_max(status_mb("RssAnon:"), Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    });
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = Path::new(&args[0]);
    fs::create_dir(root).expect("FOLDER must not exist");
    let root = panda_core::paths::real(root).unwrap();
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    fs::write(
        bin.join("ssh"),
        "#!/bin/bash\nfor a; do last=$a; done\nexec sh -c \"$last\"\n",
    )
    .unwrap();
    git(&root, &["init", "-q"]);
    let _ = Command::new("chmod")
        .args(["755", bin.join("ssh").to_str().unwrap()])
        .status();
    let ssh = Connect::System(Ssh {
        program: bin.join("ssh"),
        env: vec![
            ("PATH".into(), std::env::var_os("PATH").unwrap()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
        ],
    });
    let limits = Limits {
        bytes: u64::MAX,
        ..git::sync::LIMITS
    };
    println!("| files × MB | pack | sync | check of what came | peak resident | peak heap |");
    println!("|---|---|---|---|---|---|");
    for (n, pair) in args[1..].chunks(2).enumerate() {
        // (MB in megabytes, or `2k` in kilobytes)
        let (files, mb): (usize, &str) = (pair[0].parse().unwrap(), pair[1].as_str());
        let bytes: usize = match mb.strip_suffix('k') {
            Some(k) => k.parse::<usize>().unwrap() << 10,
            None => mb.parse::<usize>().unwrap() << 20,
        };
        let bare = root.join(format!("remote{n}.git"));
        let seed = root.join(format!("seed{n}"));
        let lib = root.join(format!("library{n}"));
        git(
            &root,
            &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
        );
        git(&root, &["init", "-q", "-b", "main", seed.to_str().unwrap()]);
        for i in 0..files {
            let s = Command::new("head")
                .args(["-c", &format!("{bytes}"), "/dev/urandom"])
                .output()
                .unwrap();
            // (in 100 folders: a tree as a library's)
            let dir = seed.join(format!("d{}", i % 100));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(format!("f{i}.bin")), s.stdout).unwrap();
        }
        git(&seed, &["add", "-A"]);
        git(
            &seed,
            &[
                "-c",
                "user.name=s",
                "-c",
                "user.email=s@x",
                "commit",
                "-q",
                "-m",
                "x",
            ],
        );
        git(&seed, &["push", "-q", bare.to_str().unwrap(), "main"]);
        git(&root, &["init", "-q", "-b", "main", lib.to_str().unwrap()]);
        for (k, v) in [
            ("user.name", "l"),
            ("user.email", "l@x"),
            ("branch.main.remote", "origin"),
            ("branch.main.merge", "refs/heads/main"),
        ] {
            git(&lib, &["config", k, v]);
        }
        git(
            &lib,
            &[
                "remote",
                "add",
                "origin",
                &format!("ssh://test{}", bare.display()),
            ],
        );
        let Found::Repository(repo) = git::find(&lib) else {
            panic!("no repository");
        };
        let t = Instant::now();
        // (the check of what came: from the pack downloaded to the
        // remote-tracking branch moved)
        let (mut downloaded, mut fetched) = (None, None);
        // (the journal outside the library, as the server keeps it)
        let data = root.join(format!("data{n}"));
        std::fs::create_dir_all(&data).unwrap();
        let r = repo.sync_with(
            &ssh,
            &data.join("git-sync.json"),
            limits,
            &Fallback::default(),
            "m",
            "2026-12-07 10-00",
            None,
            None,
            &mut |s| {
                match s {
                    git::sync::SyncStep::Downloaded => downloaded = Some(Instant::now()),
                    git::sync::SyncStep::Fetched => fetched = Some(Instant::now()),
                    _ => {}
                }
                false
            },
        );
        let took = t.elapsed();
        let walk = match (downloaded, fetched) {
            (Some(d), Some(f)) => f - d,
            _ => Duration::ZERO,
        };
        let r = r.unwrap();
        let pack: u64 = fs::read_dir(lib.join(".git/objects/pack"))
            .unwrap()
            .filter_map(|e| e.ok()?.metadata().ok())
            .map(|m| m.len())
            .sum();
        println!(
            "| {files} × {mb} | {} MB | {:.1} s | {} ms | {} MB | {} MB |",
            pack >> 20,
            took.as_secs_f64(),
            walk.as_millis(),
            peak_mb(),
            ANON.load(Ordering::Relaxed)
        );
        assert_eq!(r.written.len(), files);
    }
}
