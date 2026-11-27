//! Measurements of the tables in the text (DESIGN, "Tables in the text"):
//! the styling of a note with a few grid tables and of one large table,
//! and the core's answer to a key typed in a cell, and the table editor's
//! reading and a cell's text set. Run by hand, in a
//! release build:
//!
//!     cargo test --release -p panda-core --test tables -- --ignored --nocapture

use std::time::{Duration, Instant};

use panda_core::render::default_extensions;
use panda_core::style;
use panda_core::table::{self, Op, Request};

/// A grid table of `rows` body rows by `cols` columns, with a head.
fn grid(rows: usize, cols: usize) -> String {
    let w = 10;
    let border = |c: char| format!("+{}\n", vec![c.to_string().repeat(w); cols].join("+") + "+");
    let row = |r: usize| {
        let cells: Vec<String> = (0..cols)
            .map(|c| format!(" {:<width$}", format!("r{r} c{c}"), width = w - 1))
            .collect();
        format!("|{}|\n", cells.join("|"))
    };
    let mut s = border('-');
    s.push_str(&row(0));
    s.push_str(&border('='));
    for r in 1..=rows {
        s.push_str(&row(r));
        s.push_str(&border('-'));
    }
    s
}

/// A note of ordinary size: prose, a list, code, three small grid tables
/// and a pipe table.
fn note() -> String {
    let mut s = String::new();
    for i in 0..6 {
        s.push_str(&format!(
            "## Section {i}\n\nSome prose with *emphasis*, `code` and a [link](u{i}.md). "
        ));
        s.push_str(&"More words in a sentence that goes on for a while. ".repeat(6));
        s.push_str("\n\n- an item\n- another, **strong**\n\n");
        if i % 2 == 0 {
            s.push_str(&grid(4, 3));
            s.push('\n');
        } else {
            s.push_str("```rust\nfn main() {}\n```\n\n");
        }
    }
    s.push_str("| a | b |\n|---|---|\n| 1 | 2 |\n");
    s
}

fn median(mut f: impl FnMut()) -> Duration {
    let mut times: Vec<Duration> = (0..21)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    times.sort();
    times[times.len() / 2]
}

#[test]
#[ignore = "a measurement: run it by hand, in a release build"]
fn time_of_tables() {
    let ext = default_extensions();
    let opts = pandadown::Options::new(ext);
    for (name, text) in [
        ("a note with three grid tables", note()),
        ("one table of 200 rows by 8 columns", grid(200, 8)),
    ] {
        let spans = median(|| {
            pandadown::source_spans(&text, &opts);
        });
        let models = median(|| {
            pandadown::table::tables(&text, &opts);
        });
        let tokens = median(|| {
            style::tokens(&text, ext);
        });
        // a key typed in a cell of the middle of the last table, with no
        // room (the core widens the column), and Tab
        let at = text.rfind("r2 c1").unwrap() + 5;
        let at16 = table::units_of(&text, at);
        let typed = Request {
            at: at16,
            cell: None,
            keep_pipe: false,
            read_after: false,
            op: Op::Replace {
                from: at16,
                to: at16,
                text: "x".repeat(10),
                cursor: None,
            },
        };
        let replace = median(|| {
            table::answer(&text, ext, &typed).unwrap();
        });
        let tab = Request {
            at: at16,
            cell: None,
            keep_pipe: false,
            read_after: false,
            op: Op::Next,
        };
        let next = median(|| {
            table::answer(&text, ext, &tab).unwrap();
        });
        // the table editor's: the table read as cells, and a cell's text
        // set with the table read after (DESIGN, "The table editor")
        let read = Request {
            at: at16,
            cell: None,
            keep_pipe: true,
            read_after: false,
            op: Op::Read,
        };
        let opened = median(|| {
            table::answer(&text, ext, &read).unwrap();
        });
        let set = Request {
            at: at16,
            cell: Some([2, 1]),
            keep_pipe: true,
            read_after: true,
            op: Op::SetText {
                text: "a longer text in the cell".into(),
            },
        };
        let edited = median(|| {
            table::answer(&text, ext, &set).unwrap();
        });
        println!(
            "{name} ({} KB): source_spans {spans:?}, the table model {models:?}, the styling's tokens {tokens:?}; \
             a widening {replace:?}, Tab {next:?}; the table editor's read {opened:?}, a cell set and read after {edited:?}",
            text.len() / 1024
        );
    }
}
