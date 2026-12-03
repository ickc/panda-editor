//! The memory and the time of the links' scan of a rename (`links:
//! "ask"`, `links::edits` on one note; `links::scan` on a library): the
//! measure of DESIGN's "Links kept through a rename", its paragraph on
//! memory. Made-up notes only.
//!
//! `cargo run --release -p panda-core --example links_memory -- CASE [WHAT | FOLDER]`
//!
//! One case a process (the allocator keeps what an earlier case freed).
//!
//! A line: the note, what was measured (WHAT, below), its size, the links
//! it has, the count (edits, spans or top-level blocks), the peak of the
//! resident memory above what was resident before (Linux only), that peak
//! per byte of the note, and the time. WHAT is `edits` (the scan of a
//! rename, the default), `spans` (`pandadown::source_spans` alone) or
//! `parse` (`parse_with`: the tree a preview reads). `library FOLDER`
//! (FOLDER must not exist; made, and removed at the end): a library of
//! 2,000 ordinary notes, the whole rename's scan.

use std::fmt::Write as _;
use std::time::Instant;

use panda_core::Library;
use panda_core::links::{self, Move, World};
use panda_core::render::default_extensions;

/// A line of `/proc/self/status` (`VmRSS`, `VmHWM`), in bytes.
fn status(key: &str) -> usize {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|v| v.trim().trim_end_matches(" kB").parse::<usize>().ok())
        .unwrap_or(0)
        * 1024
}

/// The peak of the resident memory while `f` runs, above what was
/// resident before, in bytes (Linux: the peak is reset by `clear_refs`);
/// its answer; the time in ms.
fn measure<T>(f: impl FnOnce() -> T) -> (usize, T, f64) {
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    let base = status("VmRSS");
    let t = Instant::now();
    let out = f();
    let ms = t.elapsed().as_secs_f64() * 1e3;
    (status("VmHWM").saturating_sub(base), out, ms)
}

/// A small deterministic generator (no dependency).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const WORDS: &[&str] = &[
    "the", "note", "of", "a", "garden", "which", "reads", "slowly", "and", "with", "care", "over",
    "many", "years", "letters", "written", "between", "friends", "about", "rivers", "light",
    "measure", "in", "their", "own", "time", "is", "kept",
];

fn sentence(r: &mut Rng, out: &mut String, link: Option<&str>) {
    let n = 8 + r.below(12);
    for i in 0..n {
        let w = WORDS[r.below(WORDS.len() as u64) as usize];
        if i == 0 {
            let mut c = w.chars();
            let f = c.next().unwrap().to_ascii_uppercase();
            out.push(f);
            out.push_str(c.as_str());
        } else {
            out.push(' ');
            if i == n / 2
                && let Some(to) = link
            {
                let _ = write!(out, "[{w} {}]({to})", WORDS[(i as usize) % WORDS.len()]);
                continue;
            }
            if r.below(15) == 0 {
                let _ = write!(out, "*{w}*");
                continue;
            }
            out.push_str(w);
        }
    }
    out.push_str(". ");
}

/// Prose: paragraphs of five sentences, a link every third sentence (one
/// in ten of them to the note that moves), a heading every ten paragraphs.
fn prose(size: usize, seed: u64, moved: &str) -> String {
    let mut r = Rng(seed);
    let mut out = String::with_capacity(size + 256);
    let mut k = 0;
    let mut para = 0;
    while out.len() < size {
        if para % 10 == 0 {
            let _ = writeln!(out, "## Part {para}\n");
        }
        for _ in 0..5 {
            k += 1;
            let to = if k % 3 != 0 {
                None
            } else if r.below(10) == 0 {
                Some(moved.to_string())
            } else {
                Some(format!("n{}.md", r.below(500)))
            };
            sentence(&mut r, &mut out, to.as_deref());
        }
        out.push_str("\n\n");
        para += 1;
    }
    out
}

/// A list, a link an item.
fn list(size: usize) -> String {
    let mut out = String::with_capacity(size + 64);
    let mut i = 0;
    while out.len() < size {
        let to = if i % 10 == 0 {
            "x.md".to_string()
        } else {
            format!("notes/n{}.md", i % 500)
        };
        let _ = writeln!(out, "- [Item {i}]({to}): a few words of it");
        i += 1;
    }
    out
}

/// The worst case: nothing but `[a](x.md) `.
fn worst(size: usize) -> String {
    let mut out = String::with_capacity(size + 16);
    while out.len() < size {
        out.push_str("[a](x.md) ");
    }
    out
}

/// The same in paragraphs: eight links a line, ten lines a paragraph.
fn worst_paragraphs(size: usize) -> String {
    let mut out = String::with_capacity(size + 16);
    let mut k = 0;
    while out.len() < size {
        out.push_str("[a](x.md)");
        k += 1;
        out.push_str(if k % 80 == 0 {
            "\n\n"
        } else if k % 8 == 0 {
            "\n"
        } else {
            " "
        });
    }
    out
}

fn mb(b: usize) -> f64 {
    b as f64 / 1e6
}

/// One measure of one note: `what` is `edits` (the scan of a rename),
/// `spans` (`pandadown::source_spans` alone) or `parse` (`parse_with`, the
/// tree a preview reads).
fn one(name: &str, text: &str, what: &str) {
    let ext = default_extensions();
    let opts = pandadown::Options::new(ext);
    let world = World::of(ext, Move::new("x.md", "y.md"), &["a.md", "x.md"]);
    let (peak, n, ms) = match what {
        "edits" => measure(|| links::edits(text, "a.md", &world).len()),
        "spans" => measure(|| pandadown::source_spans(text, &opts).len()),
        "parse" => measure(|| pandadown::parse_with(text, &opts).blocks.len()),
        _ => panic!("WHAT: edits, spans or parse"),
    };
    println!(
        "| {name} | {what} | {:.2} MB | {} links | {n} | {:.1} MB | {:.1}/B | {ms:.0} ms |",
        mb(text.len()),
        text.matches("](").count(),
        mb(peak),
        peak as f64 / text.len() as f64,
    );
}

fn library(folder: &std::path::Path) {
    std::fs::create_dir(folder).expect("FOLDER must not exist");
    std::fs::create_dir(folder.join("notes")).unwrap();
    std::fs::write(folder.join("x.md"), "# X\n").unwrap();
    let mut total = 0;
    for i in 0..2000u64 {
        let size = 1000 + (i as usize * 7919) % 6000;
        let t = prose(size, i + 1, "../x.md");
        total += t.len();
        std::fs::write(folder.join("notes").join(format!("n{i}.md")), t).unwrap();
    }
    let lib = Library::open(folder).unwrap();
    let world = World::new(&lib, default_extensions(), Move::new("x.md", "y.md")).unwrap();
    let (peak, found, ms) = measure(|| links::scan(&lib, &world, |_| None).unwrap());
    let links: usize = found.notes.iter().map(|n| n.links).sum();
    println!(
        "| library of 2,000 notes | {:.2} MB | {} notes, {links} links to change | {:.1} MB peak | {ms:.0} ms |",
        mb(total),
        found.notes.len(),
        mb(peak),
    );
    std::fs::remove_dir_all(folder).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let case = args.first().map_or("", String::as_str);
    let what = args.get(1).map_or("edits", String::as_str);
    match case {
        "span" => println!(
            "size_of::<pandadown::Span>() = {}",
            std::mem::size_of::<pandadown::Span>()
        ),
        "prose-100k" => one("prose, 100 KB", &prose(100_000, 7, "x.md"), what),
        "prose-1m" => one("prose, 1 MB", &prose(1_000_000, 7, "x.md"), what),
        "prose-10m" => one("prose, 10 MB", &prose(10_000_000, 7, "x.md"), what),
        "list-1m" => one("list, a link an item, 1 MB", &list(1_000_000), what),
        "worst-13m" => one("worst: nothing but links, 13 MB", &worst(13_000_000), what),
        "worst-para-13m" => one(
            "nothing but links, in paragraphs, 13 MB",
            &worst_paragraphs(13_000_000),
            what,
        ),
        "worst-1m" => one("worst: nothing but links, 1.3 MB", &worst(1_300_000), what),
        "library" => library(std::path::Path::new(args.get(1).expect("FOLDER"))),
        _ => eprintln!(
            "CASE: span, prose-100k, prose-1m, prose-10m, list-1m, worst-13m, worst-para-13m, worst-1m, library FOLDER"
        ),
    }
}
