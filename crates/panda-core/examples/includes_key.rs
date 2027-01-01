//! What a key costs in a note that includes files, and what noticing a
//! changed file costs (DESIGN, "Included files and CSV tables"):
//! `cargo run --release -p panda-core --example includes_key`.

use std::fs;
use std::time::{Duration, Instant};

use panda_core::includes::Includes;
use panda_core::library::Library;
use panda_core::render::{default_extensions, patch, render_note};

fn median(mut f: impl FnMut()) -> Duration {
    let mut times: Vec<Duration> = (0..41)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    times.sort();
    times[20]
}

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let para = "Some *text* of a note, with `code`, a [link](a.md) and $x^2$ in it.\n\n";
    let row = "2026-01-02,Somewhere,12.5,\"a, b\",7\n";
    fs::write(at("part.md"), format!("# A part\n\n{}", para.repeat(300))).unwrap();
    fs::write(at("small.csv"), row.repeat(50)).unwrap();
    fs::write(at("large.csv"), row.repeat(5_000)).unwrap();
    fs::write(at("full.csv"), row.repeat(27_500)).unwrap();
    fs::write(at("code.rs"), "fn a() {}\n".repeat(2_000)).unwrap();
    // one file in another, 20 deep
    for n in 0..20 {
        let text = format!("{para}::: {{include=\"deep{}.md\"}}\n:::\n", n + 1);
        fs::write(at(&format!("deep{n}.md")), text).unwrap();
    }
    fs::write(at("deep20.md"), para).unwrap();
    let library = Library::open(dir.path()).unwrap();
    let note = library.root().join("note.md");
    let csv = |name: &str| format!("``` {{.csv-table include=\"{name}\"}}\n```\n\n");
    let div = |name: &str| format!("::: {{include=\"{name}\"}}\n:::\n\n");
    for (name, includes) in [
        ("none", String::new()),
        ("a table of 50 rows", csv("small.csv")),
        ("10 tables of 50 rows", csv("small.csv").repeat(10)),
        ("a table of 5,000 rows", csv("large.csv")),
        ("a table of 27,500 rows (the limit)", csv("full.csv")),
        ("Markdown, 20 KB", div("part.md")),
        (
            "code, 2,000 lines",
            "```{include=\"code.rs\"}\n```\n\n".into(),
        ),
        ("20 files, one in another", div("deep0.md")),
    ] {
        let text = format!("# A note\n\n{}{includes}", para.repeat(150));
        let mut kept = Includes::new(&library, &note, default_extensions()).unwrap();
        let mut n = 0;
        let mut of = |kept: &mut Includes| {
            n += 1;
            let text = format!("{text}{n}\n");
            render_note(
                &text,
                default_extensions(),
                None,
                &[],
                Some((&library, kept)),
            )
        };
        let mut old = of(&mut kept);
        let size = old.html.len() / 1000;
        let key = median(|| {
            let new = of(&mut kept);
            std::hint::black_box(patch(&old, &new));
            old = new;
        });
        let again = median(|| {
            kept.refresh();
            of(&mut kept);
        });
        let other = [library.root().join("other.md")];
        let asked = median(|| {
            for _ in 0..1000 {
                std::hint::black_box(kept.reads(&other));
            }
        });
        println!(
            "{name}: {size} KB of HTML; a key {key:.1?}; its files read again {again:.1?}; whether a changed file is one of them {:.0?}",
            asked / 1000
        );
    }
}
