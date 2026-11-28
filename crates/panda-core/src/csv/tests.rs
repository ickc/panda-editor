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
    let big = "a,b,c,d,e,f,g,h,i,j\n".repeat(MAX_CELLS / 10 + 1);
    let e = ask(&big, Delimiter::Comma, [0, 0], Op::Read).unwrap_err();
    assert!(e.0.contains("too large for the table"), "{}", e.0);
    let tall = "a\n".repeat(MAX_ROWS + 1);
    assert!(ask(&tall, Delimiter::Comma, [0, 0], Op::Read).is_err());
    let fits = "a\n".repeat(MAX_ROWS);
    assert!(ask(&fits, Delimiter::Comma, [0, 0], Op::Read).is_ok());
}

/// The bound holds for every operation, `read-after` too, and `model`
/// builds nothing above it: a short file that is a wide one (a row of
/// commas, then empty rows) is refused in words, before its cells are
/// made.
#[test]
fn every_operation_is_bounded() {
    let wide = format!("{}\n{}", ",".repeat(200), "\n".repeat(200));
    assert!(wide.len() < 1_000);
    for op in [
        Op::Read,
        Op::InsertRow { below: true },
        Op::DeleteRow,
        Op::InsertColumn { right: true },
        Op::MoveColumn { right: true },
        Op::SetText { text: "x".into() },
    ] {
        let e = ask(&wide, Delimiter::Comma, [0, 0], op.clone()).unwrap_err();
        assert!(e.0.contains("too large for the table"), "{op:?}: {}", e.0);
    }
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
    // the model itself refuses
    let s = read(&wide, Delimiter::Comma);
    assert!(model(&wide, &s).is_err());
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
