//! Git in Panda, measured (DESIGN, "Git in Panda", "Commit
//! and discard"): what Commit… costs. In a repository just made with N notes of
//! about 2 KB (20 a folder, two levels), the first commit of all of them;
//! then, with all committed, 1, 10, 100 and 1,000 notes changed and
//! committed, and the listing Commit… shows; with libgit2 flushing what it
//! writes (Panda's way) and without.
//!
//! `cargo run --release -p panda-core --example git_commit_scale -- FOLDER [NOTES...]`
//!
//! FOLDER must not exist; it is made and removed at the end. NOTES:
//! 2000 and 20000 by default.
//!
//! `… -- FOLDER --bytes FILES MB [FILES MB...]`: the time of one commit
//! of FILES files of MB megabytes each of bytes zlib cannot shrink (the
//! slowest to store), libgit2 flushing.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use panda_core::git::{self, Found};

fn note(i: usize, round: usize) -> String {
    let mut s = format!("# Note {i}\n\nround {round}\n\n");
    let mut w = i.wrapping_mul(2_654_435_761) ^ round;
    while s.len() < 2_000 {
        w = w.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        s.push_str(["alpha ", "beta ", "gamma ", "delta ", "the ", "a ", "of "][(w >> 33) % 7]);
        if (w >> 40).is_multiple_of(13) {
            s.push('\n');
        }
    }
    s.push('\n');
    s
}

fn path_of(i: usize) -> String {
    format!("Folder {}/Part {}/Note {i}.md", i / 400, (i / 20) % 20)
}

fn repo(dir: &Path) -> git::Repo {
    match git::find(&panda_core::paths::real(dir).unwrap()) {
        Found::Repository(r) => r,
        _ => panic!("no repository"),
    }
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn run(dir: &Path, notes: usize, fsync: bool) {
    let r =
        git2::Repository::init_opts(dir, git2::RepositoryInitOptions::new().initial_head("main"))
            .unwrap();
    let mut c = r.config().unwrap();
    c.set_str("user.name", "Made Up").unwrap();
    c.set_str("user.email", "made-up@example.invalid").unwrap();
    c.set_bool("commit.gpgsign", false).unwrap();
    for i in 0..notes {
        let p = dir.join(path_of(i));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, note(i, 0)).unwrap();
    }
    let repo = repo(dir);
    panda_gitmem::fsync(fsync);
    let t = Instant::now();
    let listed = repo.changes().unwrap();
    let listing = ms(t);
    let all: Vec<String> = listed.files.iter().map(|f| f.path.clone()).collect();
    let t = Instant::now();
    repo.commit(&all, "All").unwrap();
    println!(
        "  {notes} notes, fsync {fsync}: listing {listing:.0} ms, first commit of all {:.0} ms",
        ms(t)
    );
    for (round, n) in [1usize, 10, 100, 1000].into_iter().enumerate() {
        if n > notes {
            continue;
        }
        let mut times = Vec::new();
        for k in 0..3 {
            let chosen: Vec<String> = (0..n).map(|i| path_of((i * 7 + k) % notes)).collect();
            for p in &chosen {
                fs::write(dir.join(p), note(0, round * 10 + k + 1)).unwrap();
            }
            let t = Instant::now();
            let listed = repo.changes().unwrap();
            let listing = ms(t);
            let t = Instant::now();
            let paths: Vec<String> = listed.files.iter().map(|f| f.path.clone()).collect();
            repo.commit(&paths, "Some").unwrap();
            times.push((listing, ms(t)));
        }
        times.sort_by(|a, b| a.1.total_cmp(&b.1));
        let (l, c) = times[1];
        println!(
            "    {n} changed: listing {l:.1} ms, commit {c:.1} ms (median of 3; largest {:.1})",
            times[2].1
        );
    }
}

/// One commit of `files` files of `mb` MB of incompressible bytes.
fn run_bytes(dir: &Path, files: usize, mb: usize) {
    let r =
        git2::Repository::init_opts(dir, git2::RepositoryInitOptions::new().initial_head("main"))
            .unwrap();
    let mut c = r.config().unwrap();
    c.set_str("user.name", "Made Up").unwrap();
    c.set_str("user.email", "made-up@example.invalid").unwrap();
    c.set_bool("commit.gpgsign", false).unwrap();
    let mut w: u64 = 0x9e37_79b9_7f4a_7c15;
    for i in 0..files {
        let mut b = vec![0u8; mb << 20];
        for chunk in b.chunks_mut(8) {
            w ^= w << 13;
            w ^= w >> 7;
            w ^= w << 17;
            chunk.copy_from_slice(&w.to_le_bytes()[..chunk.len()]);
        }
        fs::write(dir.join(format!("file{i}.bin")), &b).unwrap();
    }
    let repo = repo(dir);
    panda_gitmem::fsync(true);
    let all: Vec<String> = repo
        .changes()
        .unwrap()
        .files
        .iter()
        .map(|f| f.path.clone())
        .collect();
    let t = Instant::now();
    repo.commit(&all, "All").unwrap();
    let took = ms(t);
    println!(
        "  {files} files of {mb} MB ({} MB): commit {took:.0} ms, {:.1} ms a MB",
        files * mb,
        took / (files * mb) as f64
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.get(1).map(String::as_str) == Some("--bytes") {
        let folder = PathBuf::from(&args[0]);
        assert!(!folder.exists(), "{} exists", folder.display());
        fs::create_dir_all(&folder).unwrap();
        for pair in args[2..].chunks(2) {
            let (n, mb): (usize, usize) = (pair[0].parse().unwrap(), pair[1].parse().unwrap());
            let dir = folder.join(format!("{n}x{mb}"));
            run_bytes(&dir, n, mb);
            fs::remove_dir_all(&dir).unwrap();
        }
        fs::remove_dir_all(&folder).unwrap();
        return;
    }
    let Some(folder) = args.first().map(PathBuf::from) else {
        eprintln!("usage: git_commit_scale FOLDER [NOTES...]");
        std::process::exit(2);
    };
    assert!(!folder.exists(), "{} exists", folder.display());
    let mut sizes: Vec<usize> = args[1..].iter().map(|a| a.parse().unwrap()).collect();
    if sizes.is_empty() {
        sizes = vec![2_000, 20_000];
    }
    fs::create_dir_all(&folder).unwrap();
    for notes in sizes {
        for fsync in [true, false] {
            let dir = folder.join(format!("{notes}-{fsync}"));
            run(&dir, notes, fsync);
            fs::remove_dir_all(&dir).unwrap();
        }
    }
    fs::remove_dir_all(&folder).unwrap();
}
