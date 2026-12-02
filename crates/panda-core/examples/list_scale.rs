//! How long `Library::list` takes on made-up libraries of 2,000, 20,000
//! and 100,000 notes, of the shape the iOS probe makes (`panda-ios`'s
//! `first.rs`, `PANDA_LIST_SCALE`: 20 notes a folder, three levels of
//! folders): the measure of DESIGN's "The first opening of a library, shown as it happens", on this machine.
//!
//! `cargo run --release -p panda-core --example list_scale -- FOLDER [COUNTS]`
//!
//! FOLDER must not exist (it is made, and removed at the end); COUNTS are
//! separated by commas (2000,20000,100000 if not given). `--threads
//! 1,2,4,8` lists each library by each count of threads in turn
//! (`Library::list_in_parts`), with the time to the first part. With `--keep`
//! after them, the libraries are left in FOLDER/N and not listed (for
//! `strace` of a listing alone: `--list` then lists FOLDER/N once).

use std::path::{Path, PathBuf};
use std::time::Instant;

use panda_core::Library;

/// As `first.rs`'s `made_up`: `n` notes, 20 a folder, in a tree three
/// levels deep (`b + b² + b³` folders at least `n / 20`, filled breadth
/// first). How many folders.
fn made_up(dir: &Path, n: usize) -> usize {
    let need = n.div_ceil(20).max(1);
    let mut b = 1;
    while b + b * b + b * b * b < need {
        b += 1;
    }
    let mut folders = Vec::new();
    for i in 0..b {
        let one = dir.join(format!("Folder {i}"));
        folders.push(one.clone());
        for j in 0..b {
            let two = one.join(format!("Folder {i}.{j}"));
            folders.push(two.clone());
            for k in 0..b {
                folders.push(two.join(format!("Folder {i}.{j}.{k}")));
            }
        }
    }
    folders.sort_by_key(|p| p.components().count());
    folders.truncate(need);
    std::fs::create_dir_all(dir).unwrap();
    for (i, f) in folders.iter().enumerate() {
        std::fs::create_dir_all(f).unwrap();
        for j in 0..20 {
            let k = i * 20 + j;
            if k >= n {
                break;
            }
            std::fs::write(
                f.join(format!("note {k}.md")),
                format!(
                    "# Note {k}\n\nMade up by the bench, a note of about two hundred bytes, \
                     with a [link](note {}.md) and a few words more to fill it.\n",
                    (k + 1) % n
                ),
            )
            .unwrap();
        }
    }
    folders.len()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = PathBuf::from(args.first().expect("a folder that does not exist"));
    if args.get(1).map(String::as_str) == Some("--list") {
        let library = Library::open(&dir).expect("a folder");
        let l = library.list().expect("listed");
        println!("{} files, {} folders", l.files.len(), l.folders.len());
        return;
    }
    assert!(!dir.exists(), "{} is there already", dir.display());
    let counts: Vec<usize> = args
        .get(1)
        .filter(|a| !a.starts_with("--"))
        .map_or(vec![2_000, 20_000, 100_000], |a| {
            a.split(',').map(|s| s.trim().parse().unwrap()).collect()
        });
    let keep = args.iter().any(|a| a == "--keep");
    // `--threads 1,2,4,8`: each count of threads in turn (by default the
    // library's own, `library::LISTING_THREADS`)
    let threads: Vec<usize> = args
        .iter()
        .position(|a| a == "--threads")
        .and_then(|i| args.get(i + 1))
        .map_or(vec![panda_core::library::LISTING_THREADS], |a| {
            a.split(',').map(|s| s.trim().parse().unwrap()).collect()
        });
    for n in counts {
        let at = dir.join(n.to_string());
        let folders = made_up(&at, n);
        if keep {
            println!("{n} notes in {folders} folders: {}", at.display());
            continue;
        }
        let library = Library::open(&at).unwrap();
        for &t in &threads {
            let mut times = Vec::new();
            let mut firsts = Vec::new();
            for _ in 0..3 {
                let start = Instant::now();
                let mut first = None;
                let l = library
                    .list_in_parts(t, &mut |_| {
                        first.get_or_insert_with(|| start.elapsed().as_secs_f64() * 1000.0);
                    })
                    .unwrap();
                times.push(start.elapsed().as_secs_f64() * 1000.0);
                firsts.push(first.unwrap_or_default());
                assert_eq!(l.files.len(), n);
            }
            let ms = |v: &[f64], d: usize| {
                v.iter()
                    .map(|t| format!("{t:.d$}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            println!(
                "{n} notes in {folders} folders, {t} thread{}: {} ms ({:.2} µs a note); the first part at {} ms",
                if t == 1 { "" } else { "s" },
                ms(&times, 0),
                times.iter().copied().fold(f64::INFINITY, f64::min) * 1000.0 / n as f64,
                ms(&firsts, 2)
            );
        }
        std::fs::remove_dir_all(&at).unwrap();
    }
    if !keep {
        std::fs::remove_dir(&dir).unwrap();
    }
}
