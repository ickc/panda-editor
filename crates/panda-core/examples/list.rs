//! How long `list` takes on a folder, and what it lists by kind (DESIGN,
//! "Kinds, and files of text": the measure behind the rule for long
//! trees). Prints counts and times only, never a name.
//!
//! `cargo run --release -p panda-core --example list -- FOLDER`

use std::collections::BTreeMap;
use std::time::Instant;

use panda_core::{Kind, Library};

fn main() {
    let dir = std::env::args().nth(1).expect("a folder");
    let library = Library::open(&dir).expect("a folder");
    let mut times = Vec::new();
    let mut listing = None;
    for _ in 0..5 {
        let t = Instant::now();
        listing = Some(library.list().expect("listed"));
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let l = listing.unwrap();
    times.sort_by(f64::total_cmp);
    let mut by_kind: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
    for f in &l.files {
        let e = by_kind.entry(f.kind.name()).or_default();
        e.0 += 1;
        e.1 += f.size;
    }
    let json = serde_json::to_string(&l.files).unwrap().len();
    println!(
        "list: median {:.1} ms (fastest {:.1}, slowest {:.1}) over 5",
        times[2], times[0], times[4]
    );
    for (kind, (n, bytes)) in &by_kind {
        println!("{kind}: {n} files, {:.1} MB", *bytes as f64 / 1e6);
    }
    println!(
        "folders: {}; the answer's files as JSON: {:.1} MB",
        l.folders.len(),
        json as f64 / 1e6
    );
    // where the text files are: by the name of each folder on their path,
    // the names among the built-in list only (names of the library's own
    // folders are not printed)
    let mut under: BTreeMap<&str, usize> = BTreeMap::new();
    for f in l.files.iter().filter(|f| f.kind == Kind::Text) {
        let parts: Vec<&str> = f.path.split('/').collect();
        if let Some(p) = parts[..parts.len() - 1]
            .iter()
            .find(|p| panda_core::kind::DEPENDENCY_FOLDERS.contains(p))
        {
            *under.entry(p).or_default() += 1;
        }
    }
    let total: usize = under.values().sum();
    println!("text files under a dependency folder: {total} ({under:?})");
    // their sizes, and a search that finds nothing (it reads every file)
    for kind in [Kind::Markdown, Kind::Text] {
        let mut sizes = [0usize; 4];
        for f in l.files.iter().filter(|f| f.kind == kind) {
            let i = match f.size {
                0..=99_999 => 0,
                100_000..=999_999 => 1,
                1_000_000..=16_777_216 => 2,
                _ => 3,
            };
            sizes[i] += 1;
        }
        println!(
            "{}: under 100 KB {}, to 1 MB {}, to 16 MB {}, larger {}",
            kind.name(),
            sizes[0],
            sizes[1],
            sizes[2],
            sizes[3]
        );
    }
    for _ in 0..2 {
        let t = Instant::now();
        let found = panda_core::search::search(&library, "zq9xv nowhere", false, |_| None).unwrap();
        println!(
            "a search that finds nothing: {:.0} ms ({} skipped)",
            t.elapsed().as_secs_f64() * 1000.0,
            found.skipped
        );
    }
}
