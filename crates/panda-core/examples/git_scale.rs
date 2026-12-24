//! Git in Panda, measured (DESIGN, "Git in Panda", "Reading a repository"):
//! made-up repositories of 2,000 and 20,000 notes, 1,000 and 20,000
//! commits, a note with a long history, and 1 and 500 notes changed, built
//! by libgit2 itself; then what `panda_core::git` costs on them.
//!
//! `cargo run --release -p panda-core --example git_scale -- FOLDER [--keep]`
//!
//! FOLDER must not exist (it is made, and removed at the end unless
//! `--keep`). `--make NOTES COMMITS` only makes one repository in FOLDER
//! (for the end-to-end measurement and by hand) and keeps it. `--log`
//! measures a note's commits in repositories `--keep` left in FOLDER
//! (each `NOTES-COMMITS`): the first page and the whole, renames
//! followed and not, for the note with a long history and for one
//! changed once.
//!
//! The notes are 20 a folder, two levels of folders; each about 2 KB of
//! made-up words. The first commit adds them all; each later commit changes
//! one note, every other one `Long.md` (the note with a long history), the
//! others in turn. The disk's cache is warm (nothing here can empty it):
//! "cold" is a repository opened afresh in this process, as the server
//! does at its start and after a change of trust.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use git2::{IndexAddOption, IndexEntry, IndexTime, Oid, Repository, Signature};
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

fn entry(path: &str, id: Oid) -> IndexEntry {
    IndexEntry {
        ctime: IndexTime::new(0, 0),
        mtime: IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        mode: 0o100644,
        uid: 0,
        gid: 0,
        file_size: 0,
        id,
        flags: path.len().min(0xfff) as u16,
        flags_extended: 0,
        path: path.as_bytes().to_vec(),
    }
}

/// A repository of `notes` notes and `commits` commits at `dir`, its
/// working tree and index as a clean checkout leaves them.
fn make(dir: &Path, notes: usize, commits: usize) {
    let repo = Repository::init_opts(dir, git2::RepositoryInitOptions::new().initial_head("main"))
        .unwrap();
    let mut index = repo.index().unwrap();
    let mut round = vec![0usize; notes + 1];
    for i in 0..notes {
        let id = repo.blob(note(i, 0).as_bytes()).unwrap();
        index.add(&entry(&path_of(i), id)).unwrap();
    }
    let long = "Long.md";
    let id = repo.blob(note(notes, 0).as_bytes()).unwrap();
    index.add(&entry(long, id)).unwrap();
    let mut parent: Option<Oid> = None;
    let mut time = 1_700_000_000i64;
    for c in 0..commits {
        if c > 0 {
            let i = if c % 2 == 1 { notes } else { (c / 2) % notes };
            round[i] += 1;
            let id = repo.blob(note(i, round[i]).as_bytes()).unwrap();
            let p = if i == notes {
                long.to_string()
            } else {
                path_of(i)
            };
            index.add(&entry(&p, id)).unwrap();
        }
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        time += 600;
        let sig = Signature::new(
            "Made Up",
            "made-up@example.invalid",
            &git2::Time::new(time, 0),
        )
        .unwrap();
        let parents: Vec<git2::Commit> = parent
            .iter()
            .map(|p| repo.find_commit(*p).unwrap())
            .collect();
        let refs: Vec<&git2::Commit> = parents.iter().collect();
        parent = Some(
            repo.commit(
                Some("HEAD"),
                &sig,
                &sig,
                &format!("Commit {c}"),
                &tree,
                &refs,
            )
            .unwrap(),
        );
    }
    // the working tree: the last tree's notes, written plainly
    for (i, r) in round.iter().enumerate() {
        let p = if i == notes {
            dir.join(long)
        } else {
            dir.join(path_of(i))
        };
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, note(i, *r)).unwrap();
    }
    // (past git's racy second, so that the index's times are believed)
    std::thread::sleep(Duration::from_millis(1100));
    let mut index = repo.index().unwrap();
    index.clear().unwrap();
    index.add_all(["*"], IndexAddOption::DEFAULT, None).unwrap();
    index.write().unwrap();
}

fn found(dir: &Path) -> git::Repo {
    match git::find(&panda_core::paths::real(dir).unwrap()) {
        Found::Repository(r) => r,
        _ => panic!("no repository"),
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// The median and the largest of `runs`, in ms.
fn summary(mut v: Vec<f64>) -> String {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    format!("{:.1} / {:.1}", v[v.len() / 2], v[v.len() - 1])
}

fn measure(dir: &Path, notes: usize) {
    const RUNS: usize = 9;
    let mut cold = Vec::new();
    let mut warm = Vec::new();
    for _ in 0..RUNS {
        let t = Instant::now();
        let r = found(dir);
        r.head().unwrap();
        r.marks().unwrap();
        cold.push(ms(t.elapsed()));
        let t = Instant::now();
        r.head().unwrap();
        let m = r.marks().unwrap();
        warm.push(ms(t.elapsed()));
        assert!(m.files.is_empty(), "{m:?}");
    }
    println!(
        "  what changed, nothing changed: cold {} ms, warm {} ms (median / largest of {RUNS})",
        summary(cold),
        summary(warm)
    );
    let r = found(dir);
    let mut saved = Vec::new();
    for k in 0..RUNS {
        let p = dir.join(path_of(k * 7 % notes));
        let mut text = fs::read_to_string(&p).unwrap();
        text.push_str("one more line\n");
        fs::write(&p, &text).unwrap();
        let t = Instant::now();
        let m = r.marks().unwrap();
        saved.push(ms(t.elapsed()));
        assert!(!m.files.is_empty());
    }
    println!("  after one save: {} ms", summary(saved));
    for changed in [1usize, 500] {
        for k in 0..changed {
            let p = dir.join(path_of(k * 3 % notes));
            fs::write(&p, format!("changed {k}\n")).unwrap();
        }
        let mut v = Vec::new();
        let mut n = 0;
        for _ in 0..RUNS {
            let t = Instant::now();
            n = r.marks().unwrap().files.len();
            v.push(ms(t.elapsed()));
        }
        println!("  {changed} changed ({n} marked): warm {} ms", summary(v));
    }
}

/// A note's commits: the first page (50) and the whole, renames followed
/// and not.
fn measure_log(dir: &Path, notes: usize) {
    const RUNS: usize = 5;
    let r = found(dir);
    for (name, path) in [
        (
            "Long.md (changed in every other commit)",
            "Long.md".to_string(),
        ),
        ("a note changed once", path_of(notes / 2)),
    ] {
        for follow in [false, true] {
            let mut first = Vec::new();
            let mut whole = Vec::new();
            let (mut n_first, mut n_whole) = (0, 0);
            for _ in 0..RUNS {
                let t = Instant::now();
                let l = r
                    .log(
                        &path,
                        None,
                        50,
                        follow,
                        std::time::Duration::from_secs(3600),
                    )
                    .unwrap();
                first.push(ms(t.elapsed()));
                n_first = l.commits.len();
                let t = Instant::now();
                let mut n = l.commits.len();
                let mut next = l.next;
                while let Some(c) = next {
                    let l = r
                        .log(
                            &path,
                            Some(&c),
                            50,
                            follow,
                            std::time::Duration::from_secs(3600),
                        )
                        .unwrap();
                    n += l.commits.len();
                    next = l.next;
                }
                whole.push(ms(t.elapsed()) + first[first.len() - 1]);
                n_whole = n;
            }
            println!(
                "  {name}, follow {follow}: first page ({n_first}) {} ms, the whole ({n_whole}, by pages of 50) {} ms (median / largest of {RUNS})",
                summary(first),
                summary(whole)
            );
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(folder) = args.first().map(PathBuf::from) else {
        eprintln!("usage: git_scale FOLDER [--keep] | FOLDER --make NOTES COMMITS | FOLDER --log");
        std::process::exit(2);
    };
    if args.get(1).map(String::as_str) == Some("--log") {
        for (notes, commits) in [(2_000, 1_000), (20_000, 1_000), (20_000, 20_000)] {
            let dir = folder.join(format!("{notes}-{commits}"));
            if dir.exists() {
                println!("{notes} notes, {commits} commits:");
                measure_log(&dir, notes);
            }
        }
        return;
    }
    assert!(!folder.exists(), "{} exists", folder.display());
    if args.get(1).map(String::as_str) == Some("--make") {
        let notes: usize = args[2].parse().unwrap();
        let commits: usize = args[3].parse().unwrap();
        let t = Instant::now();
        make(&folder, notes, commits);
        println!(
            "made {} in {:.1} s",
            folder.display(),
            t.elapsed().as_secs_f64()
        );
        return;
    }
    let keep = args.iter().any(|a| a == "--keep");
    fs::create_dir_all(&folder).unwrap();
    for (notes, commits) in [(2_000, 1_000), (20_000, 1_000), (20_000, 20_000)] {
        let dir = folder.join(format!("{notes}-{commits}"));
        let t = Instant::now();
        make(&dir, notes, commits);
        println!(
            "{notes} notes, {commits} commits (made in {:.1} s):",
            t.elapsed().as_secs_f64()
        );
        measure(&dir, notes);
    }
    if !keep {
        fs::remove_dir_all(&folder).unwrap();
    }
}
