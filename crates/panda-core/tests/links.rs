//! The links a rename would change, over a library on disk (`links.rs`):
//! what the list hides is not read, an open document is read by its text
//! in the core, a file that is not UTF-8 is counted, and the time of a
//! scan over 3,000 notes (run by hand).

use std::fs;

use panda_core::Library;
use panda_core::links::{Counted, Move, World, scan};
use panda_core::render::default_extensions;

fn counted(path: &str, links: usize) -> Counted {
    Counted {
        path: path.to_string(),
        links,
    }
}

#[test]
fn a_scan_counts_the_links_each_note_would_change() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    fs::create_dir_all(root.join("notes")).unwrap();
    fs::create_dir_all(root.join(".hidden")).unwrap();
    fs::write(root.join("notes/c.md"), "# C\n\n[a](../a.md)\n").unwrap();
    fs::write(
        root.join("a.md"),
        "[c](notes/c.md) and [again](notes/c.md#x)\n",
    )
    .unwrap();
    fs::write(root.join("b.md"), "\u{feff}[c](<notes/c.md>)\r\n").unwrap();
    fs::write(root.join("none.md"), "[c](notes/k.md)\n").unwrap();
    fs::write(root.join("bad.md"), b"\xff[c](notes/c.md)\n").unwrap();
    fs::write(root.join(".hidden/h.md"), "[c](../notes/c.md)\n").unwrap();
    let v = Library::open(root).unwrap();
    let w = World::new(&v, default_extensions(), Move::new("notes/c.md", "c.md")).unwrap();
    let f = scan(&v, &w, |_| None).unwrap();
    assert_eq!(
        f.notes,
        [
            counted("a.md", 2),
            counted("b.md", 1),
            counted("notes/c.md", 1)
        ]
    );
    assert_eq!(f.skipped, 1);
    // an open document by its text in the core
    let open = v.resolve("none.md").unwrap();
    let f = scan(&v, &w, |p| {
        (p == open).then(|| "[c](notes/c.md)\n".to_string())
    })
    .unwrap();
    assert!(f.notes.contains(&counted("none.md", 1)));
}

/// The time of one scan over 3,000 notes of about 3 KB, each with ten
/// links to other notes; printed, not checked. Run it in a release build:
///
///     cargo test --release -p panda-core --test links -- --ignored --nocapture
#[test]
#[ignore = "a measurement: run it by hand, in a release build"]
fn time_of_a_scan() {
    let topics = [
        "algebra",
        "biology",
        "chemistry",
        "drafts",
        "economics",
        "physics",
        "reading",
        "travel",
    ];
    let path = |i: usize| {
        let topic = topics[i % topics.len()];
        let year = 2010 + (i / topics.len()) % 15;
        format!("{topic}/{year}/note {i:04} {topic}.md")
    };
    let d = tempfile::tempdir().unwrap();
    let paragraph = "Some prose of a note, with *emphasis*, `code` and a formula \
                     $e^{i\\pi} + 1 = 0$, long enough to wrap in the editor at most widths. ";
    for i in 0..3000 {
        let p = path(i);
        let file = d.path().join(&p);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let mut body = format!("# Note {i}\n\n");
        // ten links a note, written as `[[` writes them, to notes chosen
        // by a step through the library (note 7 is linked from many)
        for k in 0..10 {
            let to = if k == 0 { 7 } else { (i * 31 + k * 977) % 3000 };
            let rel = relative(&p, &path(to));
            body.push_str(paragraph);
            body.push_str(&format!("See [note {to}](<{rel}>).\n\n"));
        }
        fs::write(file, body).unwrap();
    }
    let v = Library::open(d.path()).unwrap();
    let total: u64 = v.list().unwrap().files.iter().map(|f| f.size).sum();
    println!("3,000 notes, {:.1} MB", total as f64 / 1e6);
    for (what, mv) in [
        (
            "a note linked from every note",
            Move::new(path(7), "elsewhere/seven.md"),
        ),
        (
            "a note linked from a few",
            Move::new(path(1234), "elsewhere/x.md"),
        ),
        (
            "a folder of 125 notes",
            Move::new("physics/2012", "physics/twelve"),
        ),
    ] {
        let w = World::new(&v, default_extensions(), mv).unwrap();
        let _ = scan(&v, &w, |_| None).unwrap(); // (the disk's cache)
        let runs = 5;
        let t = std::time::Instant::now();
        let mut f = None;
        for _ in 0..runs {
            f = Some(scan(&v, &w, |_| None).unwrap());
        }
        let each = t.elapsed() / runs;
        let f = f.unwrap();
        let links: usize = f.notes.iter().map(|n| n.links).sum();
        println!(
            "{what}: {each:.1?} a scan ({} notes, {links} links)",
            f.notes.len()
        );
    }
}

fn relative(from: &str, to: &str) -> String {
    let a: Vec<&str> = from.split('/').collect();
    let a = &a[..a.len() - 1];
    let b: Vec<&str> = to.split('/').collect();
    let mut i = 0;
    while i < a.len() && i + 1 < b.len() && a[i] == b[i] {
        i += 1;
    }
    let mut out = vec![".."; a.len() - i];
    out.extend(&b[i..]);
    out.join("/")
}
