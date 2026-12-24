//! What `panda_core::git` costs on a real repository (DESIGN, "What a
//! hostile repository can do": the budgets are set from it): the status
//! (the first reading, then again), a note's commits page by page as the
//! server asks them (a page's time [`PAGE_TIME`]), and every commit's
//! changes of it shown.
//!
//! `cargo run --release -p panda-core --example git_measure -- REPOSITORY NOTE`
//!
//! Read only, as the server reads. Each line ends with the largest single
//! allocation libgit2 asked for in it (`panda_gitmem`'s cap is
//! [`git::ALLOC_MAX`]) and how many were refused.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use panda_core::git::{self, Found};

/// The server's (`panda_server::git::PAGE_TIME`).
const PAGE_TIME: Duration = Duration::from_secs(2);

fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}

/// The largest allocation libgit2 asked for since the last call, and the
/// refused, as words.
fn largest() -> String {
    let (n, refused) = panda_gitmem::largest();
    panda_gitmem::reset();
    format!(
        "; largest allocation {:.2} MB, {refused} refused",
        n as f64 / (1 << 20) as f64
    )
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let root = panda_core::paths::real(&PathBuf::from(&a[1])).unwrap();
    let note = &a[2];
    let open = || match git::find(&root) {
        Found::Repository(r) => r,
        _ => panic!("not a repository"),
    };
    let t = Instant::now();
    let r = open();
    let m = r.marks().unwrap();
    let first = t.elapsed();
    let mut again = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let _ = r.head().unwrap();
        let _ = r.marks().unwrap();
        again.push(t.elapsed());
    }
    again.sort();
    let json = serde_json::to_string(&m).unwrap().len();
    println!(
        "status: first {} (opened, head, marks); again median {} largest {}; {} marks, {} bytes{}",
        ms(first),
        ms(again[2]),
        ms(again[4]),
        m.files.len() + m.untracked.len() + m.ignored.len(),
        json,
        largest()
    );
    let mut from = None;
    let mut pages = Vec::new();
    let mut commits = Vec::new();
    let whole = Instant::now();
    loop {
        let t = Instant::now();
        let l = r.log(note, from.as_ref(), 50, true, PAGE_TIME).unwrap();
        pages.push((t.elapsed(), l.commits.len()));
        commits.extend(l.commits);
        match l.next {
            Some(n) => from = Some(n),
            None => break,
        }
    }
    let longest = pages.iter().map(|p| p.0).max().unwrap_or_default();
    println!(
        "log: {} commits in {} pages, {} in all; first page {} ({} commits), longest page {}{}",
        commits.len(),
        pages.len(),
        ms(whole.elapsed()),
        ms(pages[0].0),
        pages[0].1,
        ms(longest),
        largest()
    );
    let mut shows = Vec::new();
    for c in &commits {
        let t = Instant::now();
        let _ = r.show(&c.id, &c.path).unwrap();
        shows.push(t.elapsed());
    }
    shows.sort();
    if let Some(l) = shows.last() {
        println!(
            "show: {} commits, median {} largest {}{}",
            shows.len(),
            ms(shows[shows.len() / 2]),
            ms(*l),
            largest()
        );
    }
    let t = Instant::now();
    let base = r.committed(note).unwrap();
    println!(
        "base: {} bytes in {}{}",
        base.map_or(0, |b| b.len()),
        ms(t.elapsed()),
        largest()
    );
}
