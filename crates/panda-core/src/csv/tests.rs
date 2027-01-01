//! CSV and TSV read and written (DESIGN, "CSV files in the table editor"):
//! examples, pandoc's readings of the fixtures, and a property test of
//! every operation on random tables of hostile values.

use super::*;

fn values(text: &str, d: Delimiter) -> Vec<Vec<String>> {
    read(text, d)
        .rows
        .into_iter()
        .map(|r| r.fields.into_iter().map(|f| f.value).collect())
        .collect()
}

fn ask(text: &str, d: Delimiter, cell: [usize; 2], op: Op) -> Result<Answer, Refused> {
    answer(
        text,
        d,
        &Request {
            at: 0,
            cell: Some(cell),
            op,
            keep_pipe: true,
            read_after: true,
            window: None,
        },
    )
}

/// The text after `op` on `cell`.
fn after(text: &str, d: Delimiter, cell: [usize; 2], op: Op) -> String {
    let a = ask(text, d, cell, op).unwrap();
    match a.edit {
        Some(e) => {
            let (from, to) = (byte_of(text, e.from).unwrap(), byte_of(text, e.to).unwrap());
            format!("{}{}{}", &text[..from], e.insert, &text[to..])
        }
        None => text.to_string(),
    }
}

fn set(text: &str, cell: [usize; 2], v: &str) -> String {
    after(text, Delimiter::Comma, cell, Op::SetText { text: v.into() })
}

#[test]
fn reading_rfc_4180() {
    let v = values(
        "a,b,c\n1,\"x, y\",\"say \"\"hi\"\"\"\n\"two\nlines\",,end\n",
        Delimiter::Comma,
    );
    assert_eq!(
        v,
        vec![
            vec!["a", "b", "c"],
            vec!["1", "x, y", "say \"hi\""],
            vec!["two\nlines", "", "end"],
        ]
    );
    // a blank line is a row of one empty cell; no line break at the end
    assert_eq!(
        values("a\n\nb", Delimiter::Comma),
        vec![vec!["a"], vec![""], vec!["b"]]
    );
    // text after a closing quote is the field's; an unclosed quote runs on
    assert_eq!(values("\"a\"b,c", Delimiter::Comma), vec![vec!["ab", "c"]]);
    assert_eq!(
        values("x,\"a\nb", Delimiter::Comma),
        vec![vec!["x", "a\nb"]]
    );
    // a quote not at a field's start is a character; a space before one too
    assert_eq!(
        values("a\"b, \"c\"", Delimiter::Comma),
        vec![vec!["a\"b", " \"c\""]]
    );
    assert!(read("", Delimiter::Comma).rows.is_empty());
    let s = read("a,b\n", Delimiter::Comma);
    assert!(s.trailing);
    assert_eq!(s.rows.len(), 1);
    // TSV: no quoting at all
    assert_eq!(
        values("a\t\"b\"\tc\n\"x\ty\"\n", Delimiter::Tab),
        vec![vec!["a", "\"b\"", "c"], vec!["\"x", "y\""]]
    );
}

#[test]
fn a_cell_set_changes_that_cell_only() {
    let t = "name,\"note\"\n\"Ann\",  spaced  \nBob,x\n";
    assert_eq!(
        set(t, [2, 1], "y"),
        "name,\"note\"\n\"Ann\",  spaced  \nBob,y\n"
    );
    // quotes only when needed
    assert_eq!(
        set(t, [2, 1], "a,b"),
        "name,\"note\"\n\"Ann\",  spaced  \nBob,\"a,b\"\n"
    );
    assert_eq!(
        set(t, [2, 1], "say \"x\""),
        "name,\"note\"\n\"Ann\",  spaced  \nBob,\"say \"\"x\"\"\"\n"
    );
    assert_eq!(
        set(t, [2, 1], "two\nlines"),
        "name,\"note\"\n\"Ann\",  spaced  \nBob,\"two\nlines\"\n"
    );
    assert_eq!(
        set(t, [2, 1], " lead"),
        "name,\"note\"\n\"Ann\",  spaced  \nBob,\" lead\"\n"
    );
    assert_eq!(
        set(t, [2, 1], "a\r\nb\rc"),
        "name,\"note\"\n\"Ann\",  spaced  \nBob,\"a\nb\nc\"\n"
    );
    // a quoted cell set to a value that needs none loses its quotes; set
    // to its own value it keeps them
    assert_eq!(
        set(t, [1, 0], "Anne"),
        "name,\"note\"\nAnne,  spaced  \nBob,x\n"
    );
    assert_eq!(set(t, [0, 1], "note"), t);
    // a cell beyond a short row's end: the row padded, only when set
    let short = "a,b,c\n1\n";
    assert_eq!(set(short, [1, 2], "z"), "a,b,c\n1,,z\n");
    assert_eq!(set(short, [1, 2], ""), short);
    // an empty file
    assert_eq!(set("", [0, 0], "x"), "x");
    // no final line break is kept so
    assert_eq!(set("a,b\n1,2", [1, 1], "3"), "a,b\n1,3");
}

#[test]
fn rows_and_columns() {
    let c = Delimiter::Comma;
    let t = "h1,h2,h3\n\"a\",b,c\nd,e\n";
    assert_eq!(
        after(t, c, [1, 0], Op::InsertRow { below: true }),
        "h1,h2,h3\n\"a\",b,c\n,,\nd,e\n"
    );
    assert_eq!(
        after(t, c, [1, 0], Op::InsertRow { below: false }),
        "h1,h2,h3\n,,\n\"a\",b,c\nd,e\n"
    );
    assert_eq!(after(t, c, [1, 0], Op::DeleteRow), "h1,h2,h3\nd,e\n");
    assert_eq!(after(t, c, [2, 0], Op::DeleteRow), "h1,h2,h3\n\"a\",b,c\n");
    assert_eq!(
        after(t, c, [1, 0], Op::MoveRow { down: true }),
        "h1,h2,h3\nd,e\n\"a\",b,c\n"
    );
    assert_eq!(
        after(t, c, [1, 0], Op::MoveRow { down: false }),
        "\"a\",b,c\nh1,h2,h3\nd,e\n"
    );
    // a column inserted moves aside only the fields there are
    assert_eq!(
        after(t, c, [0, 2], Op::InsertColumn { right: false }),
        "h1,h2,,h3\n\"a\",b,,c\nd,e\n"
    );
    assert_eq!(
        after(t, c, [0, 2], Op::InsertColumn { right: true }),
        "h1,h2,h3,\n\"a\",b,c,\nd,e\n"
    );
    assert_eq!(after(t, c, [0, 0], Op::DeleteColumn), "h2,h3\nb,c\ne\n");
    assert_eq!(
        after(t, c, [0, 2], Op::DeleteColumn),
        "h1,h2\n\"a\",b\nd,e\n"
    );
    assert_eq!(
        after(t, c, [0, 0], Op::MoveColumn { right: true }),
        "h2,h1,h3\nb,\"a\",c\ne,d\n"
    );
    // into a short row's missing cell: padded
    assert_eq!(
        after(t, c, [0, 1], Op::MoveColumn { right: true }),
        "h1,h3,h2\n\"a\",c,b\nd,,e\n"
    );
    // a one-column file: a new empty last row keeps its line break
    assert_eq!(
        after("a", c, [0, 0], Op::InsertRow { below: true }),
        "a\n\n"
    );
    assert_eq!(values("a\n\n", c), vec![vec!["a"], vec![""]]);
    // refused, in words
    for (cell, op) in [
        ([0, 0], Op::MoveRow { down: false }),
        ([2, 1], Op::MoveRow { down: true }),
        ([0, 0], Op::MoveColumn { right: false }),
        ([0, 2], Op::MoveColumn { right: true }),
        ([0, 0], Op::Merge { rows: 1, cols: 2 }),
        ([0, 0], Op::Align { align: Align::Left }),
        ([0, 0], Op::Caption { text: "x".into() }),
        ([9, 0], Op::DeleteRow),
    ] {
        assert!(ask(t, c, cell, op).is_err());
    }
    assert!(ask("a\n", c, [0, 0], Op::DeleteRow).is_err());
    assert!(ask("a\nb\n", c, [0, 0], Op::DeleteColumn).is_err());
}

#[test]
fn tsv() {
    let d = Delimiter::Tab;
    let t = "a\tb\n\"q\"\t2\n";
    assert_eq!(
        after(
            t,
            d,
            [1, 1],
            Op::SetText {
                text: "x,\"y\"".into()
            }
        ),
        "a\tb\n\"q\"\tx,\"y\"\n"
    );
    let e = ask(
        t,
        d,
        [1, 1],
        Op::SetText {
            text: "a\tb".into(),
        },
    )
    .unwrap_err();
    assert!(e.0.contains("cannot hold a tab"), "{}", e.0);
    assert!(
        ask(
            t,
            d,
            [1, 1],
            Op::SetText {
                text: "a\nb".into()
            }
        )
        .is_err()
    );
    assert_eq!(
        after(t, d, [0, 0], Op::InsertColumn { right: true }),
        "a\t\tb\n\"q\"\t\t2\n"
    );
    assert_eq!(Delimiter::of("x/Data.TSV"), Delimiter::Tab);
    assert_eq!(Delimiter::of("x/data.csv"), Delimiter::Comma);
}

#[test]
fn the_model_and_places() {
    let t = "h1,h2\nä,b\nc\n";
    let a = answer(
        t,
        Delimiter::Comma,
        &Request {
            at: 7,
            cell: None,
            op: Op::Read,
            keep_pipe: false,
            read_after: false,
            window: None,
        },
    )
    .unwrap();
    let m = a.table.unwrap();
    assert_eq!(m.kind, "csv");
    assert_eq!((m.rows, m.columns.len()), (3, 2));
    assert_eq!(
        m.parts
            .iter()
            .map(|p| (p.kind.as_str(), p.rows))
            .collect::<Vec<_>>(),
        [("head", 1), ("body", 2)]
    );
    assert_eq!(
        m.cells.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
        ["h1", "h2", "ä", "b", "c", ""]
    );
    // UTF-16 place 7 is "ä" (6 units before it): its cell, its end
    assert_eq!(a.cell, Some([1, 0]));
    assert_eq!(a.cursor, Some([7, 7]));
    // the edit is one range, the least
    let e = ask(
        t,
        Delimiter::Comma,
        [2, 0],
        Op::SetText { text: "cc".into() },
    )
    .unwrap()
    .edit
    .unwrap();
    assert_eq!((e.from, e.to, e.insert.as_str()), (11, 11, "c"));
    // an empty file is one empty cell
    let m = ask("", Delimiter::Comma, [0, 0], Op::Read)
        .unwrap()
        .table
        .unwrap();
    assert_eq!((m.rows, m.columns.len(), m.cells.len()), (1, 1, 1));
}

#[test]
fn too_large_is_refused_in_words() {
    let tall = "a\n".repeat(MAX_ROWS + 1);
    let e = ask(&tall, Delimiter::Comma, [0, 0], Op::Read).unwrap_err();
    assert!(e.0.contains("too large for the table") && e.1, "{}", e.0);
    let fits = "a\n".repeat(MAX_ROWS);
    let m = ask(&fits, Delimiter::Comma, [0, 0], Op::Read)
        .unwrap()
        .table
        .unwrap();
    assert_eq!(m.rows, MAX_ROWS);
    let wide = ",".repeat(MAX_COLUMNS);
    let e = ask(&wide, Delimiter::Comma, [0, 0], Op::Read).unwrap_err();
    assert!(e.0.contains("too large for the table") && e.1, "{}", e.0);
    let fits = ",".repeat(MAX_COLUMNS - 1);
    let m = ask(&fits, Delimiter::Comma, [0, 0], Op::Read)
        .unwrap()
        .table
        .unwrap();
    assert_eq!(m.columns.len(), MAX_COLUMNS);
}

/// What an index holds: a few numbers a row and a column, never a cell.
fn index_bytes(ix: &Index) -> usize {
    4 * (ix.starts.capacity() + ix.units.capacity() + ix.lines.capacity() + ix.widths.capacity())
}

/// Every operation is bounded, and nothing is built in proportion to rows
/// by columns (DESIGN, "A windowed
/// grid"): a 39 KB file of 20,000 commas and 20,000 empty rows, which the
/// whole-table model once made 400 million cells of, is read as places
/// only, and every answer holds at most `MAX_ANSWER_CELLS` cells, in a
/// time that does not grow with its cells.
#[test]
fn every_operation_is_bounded() {
    let wide = format!("{}\n{}", ",".repeat(20_000), "\n".repeat(20_000));
    assert!(wide.len() < 40_100);
    let ix = index(&wide, Delimiter::Comma).unwrap();
    assert_eq!((ix.rows(), ix.columns()), (20_001, 20_001));
    assert!(index_bytes(&ix) < 1_000_000, "{}", index_bytes(&ix));
    let started = std::time::Instant::now();
    for cell in [[0, 0], [10_000, 10_000], [20_000, 20_000]] {
        for op in [
            Op::Read,
            Op::InsertRow { below: true },
            Op::DeleteRow,
            Op::MoveRow { down: false },
            Op::InsertColumn { right: true },
            Op::DeleteColumn,
            Op::MoveColumn { right: false },
            Op::SetText { text: "x".into() },
        ] {
            for window in [
                None,
                Some(WindowAsk {
                    row: Some(0),
                    line: None,
                    rows: 1_000_000,
                    columns: [0, 1_000_000],
                }),
            ] {
                let a = match answer(
                    &wide,
                    Delimiter::Comma,
                    &Request {
                        at: 0,
                        cell: Some(cell),
                        op: op.clone(),
                        keep_pipe: true,
                        read_after: true,
                        window,
                    },
                ) {
                    Ok(a) => a,
                    // (an edge: the first row up, the last column right)
                    Err(e) => {
                        assert!(!e.1, "{op:?}: {}", e.0);
                        continue;
                    }
                };
                let m = a.table.unwrap();
                assert!(
                    m.cells.len() <= MAX_ANSWER_CELLS,
                    "{op:?}: {}",
                    m.cells.len()
                );
                assert!(!m.cells.is_empty());
                // an operation's cell is in its window
                let w = m.window.unwrap();
                let [r, c] = a.cell.unwrap();
                if op != Op::Read {
                    assert!(
                        r == 0 || (w.rows[0] <= r && r < w.rows[1]),
                        "{op:?} {w:?} {r}"
                    );
                    assert!(w.columns[0] <= c && c < w.columns[1], "{op:?} {w:?} {c}");
                }
            }
        }
    }
    // (48 answers, each reading the text whole once or twice: a fraction
    // of a second, with no cell of the 400 million made)
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    // past the bound in rows or columns: refused before reading further
    let started = std::time::Instant::now();
    let tall = "\n".repeat(MAX_ROWS + 10);
    assert!(index(&tall, Delimiter::Comma).is_err());
    let flat = ",".repeat(MAX_COLUMNS * 10);
    assert!(index(&flat, Delimiter::Comma).is_err());
    assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
    // an edit that takes it past the bound is made, with no table (the
    // grid reads again, is refused, and goes to the text)
    let full = "a\n".repeat(MAX_ROWS);
    let a = ask(
        &full,
        Delimiter::Comma,
        [0, 0],
        Op::InsertRow { below: true },
    )
    .unwrap();
    assert!(a.edit.is_some() && a.table.is_none());
    assert!(
        ask(
            &full,
            Delimiter::Comma,
            [0, 0],
            Op::SetText { text: "b".into() }
        )
        .is_ok()
    );
}

/// An edit far from the start changes only its row's bytes (a cell set,
/// a row inserted, deleted, moved), in a file of 200,000 rows; the window
/// answered is where it was asked, and its cells are the file's.
#[test]
fn an_edit_far_down_changes_its_rows_only() {
    let mut text = String::from("id,name,note\n");
    for i in 1..200_000 {
        text.push_str(&format!("{i},n{i},\"a, \"\"b\"\"\"\n"));
    }
    let d = Delimiter::Comma;
    let ix = index(&text, d).unwrap();
    assert_eq!((ix.rows(), ix.columns()), (200_000, 3));
    let at = ix.range(150_000);
    let ask_at = |op: Op| {
        answer(
            &text,
            d,
            &Request {
                at: 0,
                cell: Some([150_000, 1]),
                op,
                keep_pipe: true,
                read_after: true,
                window: Some(WindowAsk {
                    row: Some(149_990),
                    line: None,
                    rows: 40,
                    columns: [0, 3],
                }),
            },
        )
        .unwrap()
    };
    // a cell set: the field's bytes only
    let a = ask_at(Op::SetText {
        text: "new, \"x\"".into(),
    });
    let e = a.edit.unwrap();
    let (from, to) = (e.from as usize, e.to as usize);
    assert!(at.start <= from && to <= at.end, "{from}..{to} in {at:?}");
    assert_eq!(e.insert, "\"new, \"\"x\"\"\"");
    let m = a.table.unwrap();
    assert_eq!(m.window.as_ref().unwrap().rows, [149_990, 150_030]);
    let cell = m
        .cells
        .iter()
        .find(|c| c.row == 150_000 && c.col == 1)
        .unwrap();
    assert_eq!(cell.text, "new, \"x\"");
    assert_eq!(m.cells.len(), 41 * 3);
    // a row inserted: an empty row of the table's width at its place
    let e = ask_at(Op::InsertRow { below: false }).edit.unwrap();
    assert_eq!((e.from as usize, e.to as usize), (at.start, at.start));
    assert_eq!(e.insert, ",,\n");
    // deleted: its text and one line break
    let e = ask_at(Op::DeleteRow).edit.unwrap();
    assert_eq!(e.to as usize - e.from as usize, at.len() + 1);
    assert!(e.insert.is_empty());
    // moved: the two rows' text only
    let e = ask_at(Op::MoveRow { down: true }).edit.unwrap();
    assert!(e.from as usize >= at.start && e.to as usize <= ix.range(150_001).end);
}

/// A window by the body's lines: a row of several lines counts them all.
#[test]
fn a_window_by_lines() {
    let text = "h\n1\n\"a\nb\nc\"\n4\n5\n";
    let ix = index(text, Delimiter::Comma).unwrap();
    // the body: 1 (line 0), a-b-c (lines 1 to 3), 4 (line 4), 5 (line 5)
    assert_eq!(ix.body_lines(5), 6);
    assert_eq!(
        (0..7).map(|l| ix.row_of_line(l)).collect::<Vec<_>>(),
        [1, 2, 2, 2, 3, 4, 5]
    );
    let a = answer(
        text,
        Delimiter::Comma,
        &Request {
            at: 0,
            cell: Some([0, 0]),
            op: Op::Read,
            keep_pipe: true,
            read_after: false,
            window: Some(WindowAsk {
                row: None,
                line: Some(4),
                rows: 2,
                columns: [0, 1],
            }),
        },
    )
    .unwrap();
    let w = a.table.unwrap().window.unwrap();
    assert_eq!((w.rows, w.before, w.lines), ([3, 5], 4, 6));
}

/// pandoc's readings of the fixtures (`tests/csv/`, made and read by
/// `scripts/csv-fixtures`): the cells agree, as pandoc's reader
/// normalises a cell's spaces (its text is inlines), except where the
/// fixture says pandoc refuses the file or drops cells.
#[test]
fn pandoc_agrees() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/csv");
    let mut agreed = 0;
    let mut differ = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !(name.ends_with(".csv") || name.ends_with(".tsv")) {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n");
        let ours = values(&text, Delimiter::of(&name));
        let theirs = std::fs::read_to_string(path.with_extension(format!(
            "{}.pandoc",
            path.extension().unwrap().to_string_lossy()
        )))
        .unwrap();
        let theirs = theirs.trim_end_matches('\n');
        let expected = if let Some(why) = theirs.strip_prefix("refused: ") {
            differ.push(format!("{name}: pandoc refuses it ({why})"));
            continue;
        } else {
            theirs
        };
        let pandoc: Vec<Vec<String>> = serde_json::from_str(expected).unwrap();
        // pandoc's columns are its head row's: a longer row's cells
        // beyond them are dropped, a shorter row padded
        let width = ours.first().map_or(0, Vec::len);
        let ours_shaped: Vec<Vec<String>> = ours
            .iter()
            .map(|r| {
                (0..width)
                    .map(|c| normalise(r.get(c).map_or("", String::as_str)))
                    .collect()
            })
            .collect();
        let pandoc: Vec<Vec<String>> = pandoc
            .iter()
            .map(|r| r.iter().map(|v| normalise(v)).collect())
            .collect();
        if ours_shaped == pandoc {
            if ours.iter().any(|r| r.len() > width) {
                differ.push(format!(
                    "{name}: agrees, but pandoc drops the cells beyond its head row's"
                ));
            } else {
                agreed += 1;
            }
        } else {
            panic!("{name}: ours {ours_shaped:?}, pandoc's {pandoc:?}");
        }
    }
    eprintln!(
        "pandoc agrees on {agreed} fixtures; {} differ: {differ:#?}",
        differ.len()
    );
    assert!(agreed >= 20, "{agreed}");
}

/// A cell's text as pandoc's inlines give it: runs of spaces one, none at
/// the start, line breaks kept.
fn normalise(s: &str) -> String {
    let mut out = String::new();
    for (i, line) in s.split('\n').enumerate() {
        if i > 0 {
            out = out.trim_end_matches(' ').to_string();
            out.push('\n');
        }
        let words: Vec<&str> = line.split([' ', '\t']).filter(|w| !w.is_empty()).collect();
        out.push_str(&words.join(" "));
        if !words.is_empty() && line.ends_with([' ', '\t']) {
            out.push(' ');
        }
    }
    out.trim_start().to_string()
}

// ---- the property test

use proptest::prelude::*;

/// A hostile value: quotes, delimiters, line breaks, spaces at the ends,
/// Unicode; sometimes very long.
fn value() -> impl Strategy<Value = String> {
    prop_oneof![
        8 => "[a-z ,\"\t\n中é\u{301}🙂]{0,5}",
        1 => Just(String::new()),
        1 => (0usize..3).prop_map(|k| format!("{}\"x,y\n", "long ".repeat(400 + k))),
    ]
}

/// A file of rows of values written in one of the ways a field may be:
/// quoted when it must be, or quoted anyway, as other programs do.
fn file(d: Delimiter) -> impl Strategy<Value = (String, Vec<Vec<String>>)> {
    (
        proptest::collection::vec(
            (
                proptest::collection::vec((value(), any::<bool>()), 1..5),
                0usize..5,
            ),
            1..6,
        ),
        any::<bool>(),
    )
        .prop_map(move |(rows, trailing)| {
            let mut vals = Vec::new();
            let mut text = String::new();
            for (i, (cells, keep)) in rows.iter().enumerate() {
                // (rows of unequal length)
                let cells = &cells[..cells.len().min(keep + 1).max(1)];
                let mut row = Vec::new();
                for (j, (v, quote)) in cells.iter().enumerate() {
                    let v = match d {
                        Delimiter::Tab => v.replace(['\t', '\n'], " "),
                        Delimiter::Comma => v.clone(),
                    };
                    if j > 0 {
                        text.push(d.char());
                    }
                    let field = encode(&v, d).unwrap();
                    if *quote && d == Delimiter::Comma && !field.starts_with('"') {
                        text.push_str(&format!("\"{}\"", v.replace('"', "\"\"")));
                    } else {
                        text.push_str(&field);
                    }
                    row.push(v);
                }
                if i + 1 < rows.len() {
                    text.push('\n');
                }
                vals.push(row);
            }
            let last_empty = vals.last().is_some_and(|r| r.len() == 1 && r[0].is_empty());
            if trailing || last_empty {
                text.push('\n');
            }
            (text, vals)
        })
}

/// Where each cell of the table after an operation came from (its row and
/// column before), and the cell the operation set; `None`, a new cell.
fn origin(op: &Op, cell: [usize; 2], [r, c]: [usize; 2]) -> Option<[usize; 2]> {
    let [r0, c0] = cell;
    match op {
        Op::SetText { .. } => ([r, c] != cell).then_some([r, c]),
        Op::InsertRow { below } => {
            let k = if *below { r0 + 1 } else { r0 };
            match r.cmp(&k) {
                std::cmp::Ordering::Less => Some([r, c]),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some([r - 1, c]),
            }
        }
        Op::DeleteRow => Some([if r >= r0 { r + 1 } else { r }, c]),
        Op::MoveRow { down } => {
            let other = if *down { r0 + 1 } else { r0 - 1 };
            Some([
                if r == r0 {
                    other
                } else if r == other {
                    r0
                } else {
                    r
                },
                c,
            ])
        }
        Op::InsertColumn { right } => {
            let k = if *right { c0 + 1 } else { c0 };
            match c.cmp(&k) {
                std::cmp::Ordering::Less => Some([r, c]),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some([r, c - 1]),
            }
        }
        Op::DeleteColumn => Some([r, if c >= c0 { c + 1 } else { c }]),
        Op::MoveColumn { right } => {
            let other = if *right { c0 + 1 } else { c0 - 1 };
            Some([
                r,
                if c == c0 {
                    other
                } else if c == other {
                    c0
                } else {
                    c
                },
            ])
        }
        _ => unreachable!(),
    }
}

fn an_op(o: usize, v: String) -> Op {
    match o {
        0..=2 => Op::SetText { text: v },
        3 => Op::InsertRow { below: true },
        4 => Op::InsertRow { below: false },
        5 => Op::DeleteRow,
        6 => Op::MoveRow { down: true },
        7 => Op::MoveRow { down: false },
        8 => Op::InsertColumn { right: true },
        9 => Op::InsertColumn { right: false },
        10 => Op::DeleteColumn,
        11 => Op::MoveColumn { right: true },
        _ => Op::MoveColumn { right: false },
    }
}

fn check(
    d: Delimiter,
    text: &str,
    vals: &[Vec<String>],
    r: usize,
    c: usize,
    o: usize,
    v: String,
) -> Result<(), TestCaseError> {
    let before = read(text, d);
    // (the file reads back as written)
    let read_vals: Vec<Vec<String>> = before
        .rows
        .iter()
        .map(|r| r.fields.iter().map(|f| f.value.clone()).collect())
        .collect();
    prop_assert_eq!(&read_vals, vals);
    let (nr, nc) = (before.rows.len().max(1), before.columns());
    let cell = [r % nr, c % nc];
    let op = an_op(o, v.clone());
    let Ok(a) = ask(text, d, cell, op.clone()) else {
        // refused: only where it must be
        let tsv_bad = d == Delimiter::Tab && v.contains(['\t', '\n', '\r']) && o <= 2;
        let edge = match o {
            5 => nr == 1,
            6 => cell[0] + 1 >= before.rows.len(),
            7 => cell[0] == 0,
            10 => nc == 1,
            11 => cell[1] + 1 >= nc,
            12 => cell[1] == 0,
            _ => false,
        };
        prop_assert!(tsv_bad || edge, "refused {:?} at {:?}", op, cell);
        return Ok(());
    };
    let out = after(text, d, cell, op.clone());
    let now = read(&out, d);
    let m = a.table.clone().unwrap();
    // the answer's table is the text's reading
    prop_assert_eq!(m.rows, now.rows.len().max(1));
    prop_assert_eq!(m.columns.len(), now.columns());
    // every cell is the one meant, and one not touched keeps its bytes
    let norm = v.replace("\r\n", "\n").replace('\r', "\n");
    for rr in 0..m.rows {
        for cc in 0..m.columns.len() {
            let got = now.value(rr, cc);
            match origin(&op, cell, [rr, cc]) {
                Some([r0, c0]) => {
                    prop_assert_eq!(
                        got,
                        before.value(r0, c0),
                        "cell {:?} from {:?}",
                        [rr, cc],
                        [r0, c0]
                    );
                    // its bytes, when it is a field in both
                    let old = before.rows.get(r0).and_then(|x| x.fields.get(c0));
                    let new = now.rows.get(rr).and_then(|x| x.fields.get(cc));
                    if let (Some(old), Some(new)) = (old, new) {
                        prop_assert_eq!(&out[new.raw.clone()], &text[old.raw.clone()]);
                    }
                }
                None if o <= 2 => prop_assert_eq!(got, norm.as_str()),
                None => prop_assert_eq!(got, ""),
            }
        }
    }
    // the shape: rows and columns as the operation makes them
    let (er, ec) = match o {
        3 | 4 => (nr + 1, nc),
        // (the widest row deleted: the columns are the widest left's)
        5 => (
            nr - 1,
            before
                .rows
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != cell[0])
                .map(|(_, x)| x.fields.len())
                .max()
                .unwrap_or(1),
        ),
        8 | 9 => (nr, nc + 1),
        10 => (nr, nc - 1),
        _ => (nr, nc),
    };
    prop_assert_eq!((m.rows, m.columns.len()), (er.max(1), ec));
    // a row the operation does not touch keeps its text (rows' operations
    // and a cell set touch one or two rows)
    if o <= 7 {
        let touched: Vec<usize> = match o {
            0..=2 => vec![cell[0]],
            3..=5 => vec![],
            _ => vec![cell[0], if o == 6 { cell[0] + 1 } else { cell[0] - 1 }],
        };
        for (i, row) in now.rows.iter().enumerate() {
            if touched.contains(&i) {
                continue;
            }
            let from = match o {
                3 => (i != cell[0] + 1).then(|| if i > cell[0] + 1 { i - 1 } else { i }),
                4 => (i != cell[0]).then(|| if i > cell[0] { i - 1 } else { i }),
                5 => Some(if i >= cell[0] { i + 1 } else { i }),
                _ => Some(i),
            };
            if let Some(f) = from {
                prop_assert_eq!(&out[row.range.clone()], &text[before.rows[f].range.clone()]);
            }
        }
    }
    // the edit is idempotent: the same value set again changes nothing
    if o <= 2 {
        let again = after(&out, d, a.cell.unwrap(), Op::SetText { text: v });
        prop_assert_eq!(again, out);
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]
    #[test]
    fn every_operation_on_a_csv((text, vals) in file(Delimiter::Comma), r in 0usize..8, c in 0usize..6, o in 0usize..13, v in value()) {
        check(Delimiter::Comma, &text, &vals, r, c, o, v)?;
    }

    #[test]
    fn every_operation_on_a_tsv((text, vals) in file(Delimiter::Tab), r in 0usize..8, c in 0usize..6, o in 0usize..13, v in value()) {
        check(Delimiter::Tab, &text, &vals, r, c, o, v)?;
    }
}

/// The windowed answer against the whole-table one it replaced
/// (`reference.rs`): the same edit, cell and cursor, and the window's
/// cells the whole table's, its lines the rows' (DESIGN, "A windowed
/// grid").
#[allow(clippy::too_many_arguments)]
fn as_before(
    d: Delimiter,
    text: &str,
    r: usize,
    c: usize,
    o: usize,
    v: String,
    at: usize,
    rows: usize,
    cols: usize,
) -> Result<(), TestCaseError> {
    let s = read(text, d);
    let (nr, nc) = (s.rows.len().max(1), s.columns());
    let cell = [r % nr, c % nc];
    let op = if o == 13 { Op::Read } else { an_op(o, v) };
    let req = Request {
        at: 0,
        cell: Some(cell),
        op: op.clone(),
        keep_pipe: true,
        read_after: true,
        window: Some(WindowAsk {
            row: Some(at % (nr + 1)),
            line: None,
            rows,
            columns: [at % nc, at % nc + cols],
        }),
    };
    let mine = answer(text, d, &req);
    let theirs = reference::answer(text, d, &req);
    let (a, b) = match (mine, theirs) {
        (Err(a), Err(b)) => {
            prop_assert_eq!(a.0, b.0);
            return Ok(());
        }
        (Ok(a), Ok(b)) => (a, b),
        (a, b) => {
            prop_assert!(false, "{:?}: {:?} but before {:?}", op, a, b);
            unreachable!()
        }
    };
    prop_assert_eq!(&a.edit, &b.edit, "{:?}", op);
    prop_assert_eq!(a.cell, b.cell);
    prop_assert_eq!(a.cursor, b.cursor);
    let (m, w) = (a.table.unwrap(), b.table.unwrap());
    prop_assert_eq!(
        (m.rows, m.columns.len(), &m.parts),
        (w.rows, w.columns.len(), &w.parts)
    );
    prop_assert_eq!((m.from, m.to), (w.from, w.to));
    let win = m.window.clone().unwrap();
    let want: Vec<&ModelCell> = w
        .cells
        .iter()
        .filter(|x| {
            (x.row == 0 || (win.rows[0] <= x.row && x.row < win.rows[1]))
                && win.columns[0] <= x.col
                && x.col < win.columns[1]
        })
        .collect();
    let got: Vec<&ModelCell> = m.cells.iter().collect();
    prop_assert_eq!(got, want);
    prop_assert!(win.rows[1] - win.rows[0] == rows.clamp(1, MAX_ANSWER_CELLS).min(m.rows - 1));
    // the lines: each row's, its cell of the most lines
    let lines = |row: usize| {
        w.cells
            .iter()
            .filter(|x| x.row == row)
            .map(|x| x.text.matches('\n').count() + 1)
            .max()
            .unwrap_or(1)
    };
    prop_assert_eq!(win.lines, (1..m.rows).map(lines).sum::<usize>());
    prop_assert_eq!(win.before, (1..win.rows[0]).map(lines).sum::<usize>());
    let heights: Vec<usize> = (win.rows[0]..win.rows[1]).map(lines).collect();
    prop_assert_eq!(&win.heights, &heights);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]
    #[test]
    fn a_csv_answered_as_before((text, _) in file(Delimiter::Comma), r in 0usize..8, c in 0usize..6, o in 0usize..14, v in value(), at in 0usize..9, rows in 0usize..5, cols in 0usize..4) {
        as_before(Delimiter::Comma, &text, r, c, o, v, at, rows, cols)?;
    }

    #[test]
    fn a_tsv_answered_as_before((text, _) in file(Delimiter::Tab), r in 0usize..8, c in 0usize..6, o in 0usize..14, v in value(), at in 0usize..9, rows in 0usize..5, cols in 0usize..4) {
        as_before(Delimiter::Tab, &text, r, c, o, v, at, rows, cols)?;
    }
}

/// Rows deleted at once (a selection of several rows) are what deleting
/// the first of them as many times makes: the text, and the cell after.
fn rows_deleted(
    d: Delimiter,
    text: &str,
    r: usize,
    c: usize,
    n: usize,
) -> Result<(), TestCaseError> {
    let s = read(text, d);
    let real = s.rows.len();
    let (nr, nc) = (real.max(1), s.columns());
    let cell = [r % nr, c % nc];
    let at_once = ask(text, d, cell, Op::DeleteRows { rows: n });
    if cell[0] + n > real || n >= real {
        prop_assert!(at_once.is_err());
        return Ok(());
    }
    let a = at_once.unwrap();
    let mut one = text.to_string();
    let mut last = None;
    // (one at a time from the row's first cell: a column only the rows
    // deleted had is gone after them)
    let first = [cell[0], 0];
    for _ in 0..n {
        let b = ask(&one, d, first, Op::DeleteRow).unwrap();
        one = after(&one, d, first, Op::DeleteRow);
        last = b.cell.map(|[r, _]| r);
    }
    prop_assert_eq!(after(text, d, cell, Op::DeleteRows { rows: n }), one);
    prop_assert_eq!(a.cell.map(|[r, _]| r), last);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]
    #[test]
    fn rows_deleted_at_once((text, _) in file(Delimiter::Comma), r in 0usize..8, c in 0usize..6, n in 1usize..6) {
        rows_deleted(Delimiter::Comma, &text, r, c, n)?;
    }
}

#[test]
fn a_block_pasted() {
    let block = |rows: &[&[&str]]| Op::Paste {
        cells: rows
            .iter()
            .map(|r| r.iter().map(|v| v.to_string()).collect())
            .collect(),
    };
    let text = "a,b\n\"1\",2\n3,4\n";
    // in place: a value that is the field's own keeps its quoting
    assert_eq!(
        after(text, Delimiter::Comma, [1, 0], block(&[&["1", "x,y"]])),
        "a,b\n\"1\",\"x,y\"\n3,4\n"
    );
    // past the last row and column: the full rows grow
    assert_eq!(
        after(
            text,
            Delimiter::Comma,
            [2, 1],
            block(&[&["p", "q"], &["r", "two\nlines"]])
        ),
        "a,b,\n\"1\",2,\n3,p,q\n,r,\"two\nlines\"\n"
    );
    // a short row stays short where nothing is put
    assert_eq!(
        after(
            "a,b,c\n1\n",
            Delimiter::Comma,
            [1, 0],
            block(&[&["2", "", ""]])
        ),
        "a,b,c\n2\n"
    );
    assert_eq!(
        after("", Delimiter::Comma, [0, 0], block(&[&["a", "b"]])),
        "a,b"
    );
    // a TSV field holds no tab or line break
    assert!(ask("a\tb\n", Delimiter::Tab, [0, 0], block(&[&["x\ny"]])).is_err());
}
