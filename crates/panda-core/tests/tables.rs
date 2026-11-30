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
            window: None,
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
            window: None,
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
            window: None,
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
            window: None,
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

/// A CSV file of `rows` rows by `cols` columns, about `cols * 9` bytes a
/// row (numbers and words, a quoted cell with a comma in every tenth row).
fn csv_file(rows: usize, cols: usize) -> String {
    let mut s = String::new();
    for r in 0..rows {
        for c in 0..cols {
            if c > 0 {
                s.push(',');
            }
            if r == 0 {
                s.push_str(&format!("col{c}"));
            } else if c == 1 && r % 10 == 0 {
                s.push_str(&format!("\"w{r}, x\""));
            } else {
                s.push_str(&format!("{}", r * 31 + c * 7));
            }
        }
        s.push('\n');
    }
    s
}

/// The core's side of a CSV file's windowed grid (DESIGN, "A windowed
/// grid"): reading the index, a window read, a cell set and the window
/// read after, a row inserted at the start, a column inserted; at the
/// library's cap (16 MB) and below.
#[test]
#[ignore = "a measurement: run it by hand, in a release build"]
fn time_of_csv_files() {
    use panda_core::csv::{self, Delimiter};
    use panda_core::table::WindowAsk;
    for (rows, cols) in [
        (10_000, 10),
        (100_000, 10),
        (1_000_000, 2),
        (200_000, 10),
        (150_000, 12),
    ] {
        let text = csv_file(rows, cols);
        let d = Delimiter::Comma;
        let ix = median(|| {
            csv::index(&text, d).unwrap();
        });
        let ask = |op: Op, cell: [usize; 2]| Request {
            at: 0,
            cell: Some(cell),
            op,
            keep_pipe: true,
            read_after: true,
            window: Some(WindowAsk {
                row: Some(cell[0].saturating_sub(40)),
                line: None,
                rows: 100,
                columns: [0, 50],
            }),
        };
        let read = median(|| {
            csv::answer(&text, d, &ask(Op::Read, [rows / 2, 0])).unwrap();
        });
        let mid = ask(Op::SetText { text: "x".into() }, [rows / 2, 1]);
        let set = median(|| {
            csv::answer(&text, d, &mid).unwrap();
        });
        let first = ask(Op::InsertRow { below: false }, [1, 0]);
        let row = median(|| {
            csv::answer(&text, d, &first).unwrap();
        });
        let col = ask(Op::InsertColumn { right: false }, [rows - 1, 0]);
        let t = Instant::now();
        let a = csv::answer(&text, d, &col).unwrap();
        let column = t.elapsed();
        println!(
            "{rows} rows by {cols} ({} KB): the index {ix:?}, a window read {read:?}, a cell set {set:?}, a row at the start {row:?}, a column {column:?} (its edit {} KB)",
            text.len() / 1024,
            a.edit.map_or(0, |e| e.insert.len() / 1024)
        );
    }
}
