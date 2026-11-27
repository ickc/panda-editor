//! The table operations' tests: each takes a text with the cursor marked
//! `‸`, does an operation there, and compares the text after the edit
//! with the cursor marked; and pandadown, reading the result, is the judge
//! of "a table with these cells".

use super::*;
use crate::render::default_extensions;

const CURSOR: char = '‸';

/// The text without its cursor mark, and the mark's place.
fn marked(text: &str) -> (String, usize) {
    let at = text.find(CURSOR).expect("a cursor mark");
    (text.replacen(CURSOR, "", 1), at)
}

/// `op` done at the mark: the text after it, with the cursor marked.
fn run(text: &str, op: ByteOp) -> Result<String, String> {
    let (text, at) = marked(text);
    let done = apply(&text, default_extensions(), at, None, &op).map_err(|r| r.0)?;
    let (out, cursor) = match done.edit {
        Some((range, insert)) => {
            let out = format!("{}{}{}", &text[..range.start], insert, &text[range.end..]);
            (out, done.cursor.unwrap()[1])
        }
        None => (text.clone(), done.cursor.map_or(at, |c| c[1])),
    };
    let mut out = out;
    out.insert(cursor, CURSOR);
    Ok(out)
}

fn op(o: Op) -> ByteOp {
    ByteOp::Other(o)
}

/// Text typed at the mark (replacing nothing).
fn typed(text: &str, s: &str) -> String {
    let (_, at) = marked(text);
    run(text, ByteOp::Replace(at, at, s.into())).unwrap()
}

/// The cells of the text's first table, as pandadown reads them: (row,
/// col, rows, cols, text).
fn cells(text: &str) -> Vec<(usize, usize, usize, usize, String)> {
    let text = text.replace(CURSOR, "");
    let t = table::tables(&text, &Options::new(default_extensions()))
        .into_iter()
        .next()
        .expect("a table");
    t.cells
        .iter()
        .map(|c| (c.row, c.col, c.row_span, c.col_span, c.text.clone()))
        .collect()
}

fn texts(text: &str) -> Vec<String> {
    cells(text).into_iter().map(|c| c.4).collect()
}

const SMALL: &str = "\
+---+---+
| a‸ | b |
+---+---+
| c | d |
+---+---+
";

#[test]
fn typing_without_room_widens_the_column_on_every_line() {
    let out = typed(SMALL, "x");
    assert_eq!(
        out,
        "\
+----+---+
| ax‸ | b |
+----+---+
| c  | d |
+----+---+
"
    );
    assert_eq!(texts(&out), ["ax", "b", "c", "d"]);
}

#[test]
fn wide_characters_and_marks_by_their_width() {
    let out = typed(SMALL, "中");
    assert_eq!(texts(&out), ["a中", "b", "c", "d"]);
    assert!(out.starts_with("+-----+---+\n| a中‸ | b |\n"), "{out}");
    // a combining mark takes no column: nothing widens
    let out = typed("+---+\n| e‸ |\n+---+\n", "\u{301}");
    assert_eq!(out, "+---+\n| e\u{301}‸ |\n+---+\n");
}

#[test]
fn a_line_break_grows_the_row_on_every_column() {
    let out = typed(SMALL, "\n");
    assert_eq!(
        out,
        "\
+---+---+
| a | b |
| ‸  |   |
+---+---+
| c | d |
+---+---+
"
    );
    assert_eq!(texts(&out), ["a", "b", "c", "d"]);
    // text after the break goes on the new line
    let out = typed(&out.replace('‸', "").replace("| a |", "| a‸ |"), "\nz");
    assert_eq!(texts(&out), ["a\nz", "b", "c", "d"]);
}

#[test]
fn what_is_typed_goes_where_the_cursor_is() {
    // a space typed at a text's end, then a word: the space stays
    let out = typed(SMALL, " ");
    assert!(out.contains("| a ‸ | b |"), "{out}");
    let out = typed(&out, "x");
    assert_eq!(texts(&out)[0], "a x");
    // in the padding, past the text: the spaces to the cursor
    let out = typed("+-------+\n| a   ‸  |\n+-------+\n", "b");
    assert_eq!(texts(&out), ["a   b"]);
}

#[test]
fn a_pipe_and_pasted_lines_read_back_as_typed() {
    let out = typed(SMALL, "|b");
    assert_eq!(texts(&out), ["a|b", "b", "c", "d"]);
    let out = typed(SMALL, " one\ntwo | three\n");
    assert_eq!(texts(&out)[0], "a one\ntwo | three");
    // a tab is spaces in a table
    let out = typed(SMALL, "\tx");
    assert_eq!(texts(&out)[0], "a    x");
}

#[test]
fn backspace_and_delete_at_a_lines_edges() {
    let two = "+-----+\n| one |\n| ‸two |\n+-----+\n";
    let (t, at) = marked(two);
    // Backspace at the second line's start: the lines join
    let out = run(two, ByteOp::Replace(at - 1, at, String::new())).unwrap();
    assert_eq!(texts(&out), ["onetwo"]);
    assert!(out.contains("| one‸two |"), "{out}");
    // ... at the first line's start: nothing
    let first = "+-----+\n| ‸one |\n+-----+\n";
    let (_, a1) = marked(first);
    let out = run(first, ByteOp::Replace(a1 - 1, a1, String::new())).unwrap();
    assert_eq!(out, first);
    // Delete after the first line's text (in its padding): the lines join
    let end = t.find("one").unwrap() + 3;
    let mut s = t.clone();
    s.insert(end, CURSOR);
    let out = run(&s, ByteOp::Replace(end, end + 1, String::new())).unwrap();
    assert_eq!(texts(&out), ["onetwo"]);
    // the left side deleted (Backspace just after it): as at the start
    let side = t.find("| ‸".trim_end_matches('‸')).unwrap();
    let _ = side;
    let l2 = t.rfind("| two").unwrap();
    let mut s = t.clone();
    s.insert(l2 + 1, CURSOR);
    let out = run(&s, ByteOp::Replace(l2, l2 + 1, String::new())).unwrap();
    assert_eq!(texts(&out), ["onetwo"]);
    // Delete in the padding of a cell's only line: nothing at all, the
    // table (drawn wider than the writer would) left as it is
    let wide = "+-------+\n| a‸     |\n+-------+\n";
    let (_, w) = marked(wide);
    assert_eq!(
        run(wide, ByteOp::Replace(w, w + 1, String::new())).unwrap(),
        wide
    );
    // a change across cells is refused
    let (t, at) = marked(SMALL);
    let b = t.find('b').unwrap();
    let r = apply(
        &t,
        default_extensions(),
        at,
        None,
        &ByteOp::Replace(at, b, String::new()),
    );
    assert_eq!(
        r.unwrap_err().0,
        "A change across cells is not made in a table."
    );
}

#[test]
fn tab_goes_through_the_cells_and_makes_a_row_after_the_last() {
    let out = run(SMALL, op(Op::Next)).unwrap();
    assert!(out.contains("| b‸ |"), "{out}");
    let out = run(&out, op(Op::Next)).unwrap();
    assert!(out.contains("| c‸ |"), "{out}");
    let out = run(&run(&out, op(Op::Next)).unwrap(), op(Op::Next)).unwrap();
    // after d: a new row, the cursor in its first cell
    assert_eq!(cells(&out).len(), 6);
    assert!(
        out.contains("| d |\n+---+---+\n| ‸  |   |\n+---+---+"),
        "{out}"
    );
    // Shift-Tab back; in the first cell, nothing
    let out = run(SMALL, op(Op::Previous)).unwrap();
    assert_eq!(out, SMALL);
    let out = run(
        &SMALL.replace("a‸", "a").replace("| d", "| d‸"),
        op(Op::Previous),
    )
    .unwrap();
    assert!(out.contains("| c‸ |"), "{out}");
}

#[test]
fn rows_inserted_deleted_moved() {
    let out = run(SMALL, op(Op::InsertRow { below: true })).unwrap();
    assert_eq!(texts(&out), ["a", "b", "", "", "c", "d"]);
    assert!(
        out.contains("+---+---+\n| ‸  |   |\n+---+---+\n| c"),
        "{out}"
    );
    let out = run(SMALL, op(Op::InsertRow { below: false })).unwrap();
    assert_eq!(texts(&out), ["", "", "a", "b", "c", "d"]);
    let out = run(SMALL, op(Op::DeleteRow)).unwrap();
    assert_eq!(texts(&out), ["c", "d"]);
    assert!(out.contains("| c‸ |"), "{out}");
    let out = run(SMALL, op(Op::MoveRow { down: true })).unwrap();
    assert_eq!(texts(&out), ["c", "d", "a", "b"]);
    assert!(out.contains("| a‸ |"), "{out}");
    assert_eq!(
        run(SMALL, op(Op::MoveRow { down: false })).unwrap_err(),
        "The row is the first already."
    );
}

#[test]
fn columns_inserted_deleted_moved_aligned() {
    let out = run(SMALL, op(Op::InsertColumn { right: true })).unwrap();
    assert_eq!(texts(&out), ["a", "", "b", "c", "", "d"]);
    assert!(out.starts_with("+---+--+---+\n| a | ‸ | b |"), "{out}");
    let out = run(SMALL, op(Op::InsertColumn { right: false })).unwrap();
    assert_eq!(texts(&out), ["", "a", "b", "", "c", "d"]);
    let out = run(SMALL, op(Op::DeleteColumn)).unwrap();
    assert_eq!(texts(&out), ["b", "d"]);
    let out = run(SMALL, op(Op::MoveColumn { right: true })).unwrap();
    assert_eq!(texts(&out), ["b", "a", "d", "c"]);
    assert!(out.contains("| b | a‸ |"), "{out}");
    let out = run(
        SMALL,
        op(Op::Align {
            align: Align::Center,
        }),
    )
    .unwrap();
    // (no head: the colons on the top border)
    assert!(out.starts_with("+:-:+---+\n| a‸ |"), "{out}");
    let t = table::tables(
        &out.replace(CURSOR, ""),
        &Options::new(default_extensions()),
    )
    .remove(0);
    assert_eq!(t.columns[0].align, Alignment::AlignCenter);
}

#[test]
fn the_cursor_stays_in_its_cell_and_place_through_a_realign() {
    let crooked = "+------+---+\n| ab‸cd | b |\n+------+---+\n";
    let out = run(crooked, op(Op::Realign)).unwrap();
    assert_eq!(out, crooked);
    let wide = "+-----------+\n| one ‸two   |\n| three     |\n+-----------+\n";
    let out = typed(wide, "x");
    assert!(out.contains("| one x‸two  |"), "{out}");
}

#[test]
fn a_pipe_table_becomes_a_grid_table() {
    let pipe = "| a | b |\n|---|--:|\n| 1‸ | 2 |\n";
    let out = run(pipe, op(Op::ToGrid)).unwrap();
    assert_eq!(texts(&out), ["a", "b", "1", "2"]);
    assert!(out.contains("| 1‸ |"), "{out}");
    assert!(
        out.starts_with("+---+---+\n| a | b |\n+===+==:+\n"),
        "{out}"
    );
    // the other operations refuse a pipe table
    assert!(
        run(pipe, op(Op::Realign))
            .unwrap_err()
            .contains("pipe table")
    );
    assert_eq!(
        run(&out, op(Op::ToGrid)).unwrap_err(),
        "This is a grid table already."
    );
}

#[test]
fn a_new_table() {
    let out = run("‸", op(Op::New)).unwrap();
    assert_eq!(
        out,
        "+-----+-----+\n| ‸    |     |\n+=====+=====+\n|     |     |\n+-----+-----+"
    );
    let out = run("Words.‸\n\nMore.\n", op(Op::New)).unwrap();
    assert!(
        out.starts_with("Words.\n\n+-----+-----+\n| ‸    |"),
        "{out}"
    );
    assert!(out.ends_with("+-----+-----+\n\nMore.\n"), "{out}");
    assert_eq!(cells(&out).len(), 4);
    // in a list item: its indentation
    let out = run("- item‸\n", op(Op::New)).unwrap();
    assert!(
        out.starts_with("- item\n  \n  +-----+-----+\n  | ‸    |"),
        "{out}"
    );
    let t = table::tables(
        &out.replace(CURSOR, ""),
        &Options::new(default_extensions()),
    )
    .remove(0);
    assert_eq!(t.prefix, "  ");
    // in a quote
    let out = run("> said‸\n", op(Op::New)).unwrap();
    assert!(out.starts_with("> said\n> \n> +-----+"), "{out}");
    assert_eq!(cells(&out).len(), 4);
    // in a table: no
    assert_eq!(
        run(SMALL, op(Op::New)).unwrap_err(),
        "The cursor is in a table already."
    );
}

const IN_LIST: &str = "\
- an item

  +---+---+
  | a‸ | b |
  +---+---+

- another
";

#[test]
fn a_table_in_a_list_item() {
    let out = typed(IN_LIST, "x");
    assert_eq!(
        out,
        "- an item\n\n  +----+---+\n  | ax‸ | b |\n  +----+---+\n\n- another\n"
    );
    let out = run(IN_LIST, op(Op::InsertRow { below: true })).unwrap();
    assert!(out.contains("  | ‸  |   |\n  +---+---+\n"), "{out}");
    let quoted = "> +---+\n> | a‸ |\n> +---+\n";
    let out = typed(quoted, "bc");
    assert_eq!(out, "> +-----+\n> | abc‸ |\n> +-----+\n");
}

const MERGED: &str = "\
+---+---+---+
| a | b | c |
+===+===+===+
| wide‸  | d |
+---+---+---+
| e | f | g |
+---+---+---+
";

#[test]
fn merged_cells_are_kept() {
    // typing in a cell that spans two columns: its last column widens
    let out = typed(MERGED, "rr");
    assert_eq!(cells(&out)[3], (1, 0, 1, 2, "widerr".into()));
    assert!(out.contains("| widerr‸ | d |"), "{out}");
    // Tab across it: one stop
    let out = run(
        &MERGED.replace("wide‸", "wide").replace("| a", "| a‸"),
        op(Op::Next),
    )
    .unwrap();
    assert!(out.contains("| b‸ |"), "{out}");
    let out = run(MERGED, op(Op::Next)).unwrap();
    assert!(out.contains("| d‸ |"), "{out}");
    // a column the merged cell spans, widened from below
    let out = typed(
        &MERGED.replace("wide‸", "wide").replace("| e", "| e‸"),
        "eeee",
    );
    assert_eq!(texts(&out), ["a", "b", "c", "wide", "d", "eeeee", "f", "g"]);
    // moving a column out from under it: refused, in words
    let r = run(
        &MERGED.replace("wide‸", "wide").replace("| d", "| d‸"),
        op(Op::MoveColumn { right: false }),
    );
    assert!(
        r.unwrap_err()
            .starts_with("A merged cell spans this column")
    );
}

const ROW_SPAN: &str = "\
+---+---+
| a | b |
+   +---+
| ‸  | c |
+---+---+
| d | e |
+---+---+
";

#[test]
fn a_cell_spanning_rows() {
    assert_eq!(cells(ROW_SPAN)[0], (0, 0, 2, 1, "a".into()));
    let out = typed(ROW_SPAN, "x");
    assert_eq!(cells(&out)[0], (0, 0, 2, 1, "a\n\nx".into()));
    // moving a row it spans: refused
    let below = ROW_SPAN.replace("| ‸  | c", "|   | c‸");
    let r = run(&below, op(Op::MoveRow { down: true }));
    assert!(
        r.unwrap_err().starts_with("A merged cell spans this row"),
        "{below}"
    );
    // a row inserted inside it: it spans that row too
    let out = run(&below, op(Op::InsertRow { below: false })).unwrap();
    assert_eq!(cells(&out)[0], (0, 0, 3, 1, "a".into()));
}

/// A crooked grid table (found by a search): the reader reads it, its
/// cells overlap, and the model does not read it.
const CROOKED: &str =
    "+---+---+---+\n| a | b | c 中\n+-------+---+\n| d |中e | f||\n+---+---+---+\n";

#[test]
fn a_table_the_model_does_not_read_is_left_alone() {
    let opts = Options::new(default_extensions());
    assert!(table::tables(CROOKED, &opts).is_empty());
    let r = apply(CROOKED, default_extensions(), 2, None, &op(Op::Realign));
    assert_eq!(
        r.unwrap_err().0,
        "There is no table here that can be read as cells."
    );
}

#[test]
fn read_gives_the_cells() {
    let (t, at) = marked(MERGED);
    let done = apply(&t, default_extensions(), at, None, &op(Op::Read)).unwrap();
    let m = done.table.unwrap();
    assert_eq!(done.cell, Some([1, 0]));
    assert_eq!((m.kind.as_str(), m.rows, m.columns.len()), ("grid", 3, 3));
    assert_eq!(
        m.cells[3],
        ModelCell {
            row: 1,
            col: 0,
            rows: 1,
            cols: 2,
            text: "wide".into()
        }
    );
    assert_eq!(
        m.parts.iter().map(|p| p.kind.as_str()).collect::<Vec<_>>(),
        ["head", "body"]
    );
    // by row and column, as the table editor asks
    let done = apply(
        &t,
        default_extensions(),
        0,
        Some([2, 1]),
        &op(Op::SetText { text: "new".into() }),
    )
    .unwrap();
    let (range, insert) = done.edit.unwrap();
    let after = format!("{}{insert}{}", &t[..range.start], &t[range.end..]);
    assert_eq!(texts(&after)[6], "new");
    let done = apply(
        &t,
        default_extensions(),
        0,
        Some([2, 0]),
        &op(Op::Merge { rows: 1, cols: 2 }),
    )
    .unwrap();
    let (range, insert) = done.edit.unwrap();
    let after = format!("{}{insert}{}", &t[..range.start], &t[range.end..]);
    assert_eq!(cells(&after)[5], (2, 0, 1, 2, "e\n\nf".into()));
}

#[test]
fn a_cells_source_is_kept_exactly() {
    // a decomposed é (the reader's text is NFC) in another cell: written
    // back as it was typed
    let t = "+-----+---+\n| e\u{301}t\u{e9} | b‸ |\n+-----+---+\n";
    let out = typed(t, "c");
    assert!(out.contains("| e\u{301}t\u{e9} | bc‸ |"), "{out}");
}

#[test]
fn the_protocols_places_are_utf16() {
    // 𝑥 is two units, four bytes
    let text = "𝑥\n\n+---+\n| a |\n+---+\n";
    let at = units_of(text, text.find("a |").unwrap() + 1);
    let req = Request {
        at,
        cell: None,
        op: Op::Replace {
            from: at,
            to: at,
            text: "b".into(),
            cursor: None,
        },
    };
    let a = answer(text, default_extensions(), &req).unwrap();
    let e = a.edit.unwrap();
    assert_eq!(e.from, units_of(text, text.find("---").unwrap() + 3));
    // (the border above is a character longer, and b is typed)
    assert_eq!(a.cursor, Some([at + 2, at + 2]));
    let json = serde_json::to_string(&req).unwrap();
    assert_eq!(
        json,
        r#"{"at":13,"op":{"do":"replace","from":13,"to":13,"text":"b"}}"#
    );
    let r: Request =
        serde_json::from_str(r#"{"at":3,"op":{"do":"insert-row","below":true}}"#).unwrap();
    assert_eq!(r.op, Op::InsertRow { below: true });
    // a bracket that closes itself: the cursor between the two
    let roomy = "+-----+\n| a   |\n+-----+\n";
    let at = units_of(roomy, roomy.find("a ").unwrap() + 1);
    let req = Request {
        at,
        cell: None,
        op: Op::Replace {
            from: at,
            to: at,
            text: "()".into(),
            cursor: Some(1),
        },
    };
    let a = answer(roomy, default_extensions(), &req).unwrap();
    assert_eq!(a.cursor, Some([at + 1, at + 1]));
    // a place inside a character
    let bad = Request {
        at: 1,
        cell: None,
        op: Op::Realign,
    };
    assert!(answer(text, default_extensions(), &bad).is_err());
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(3000))]
    /// Whatever is typed in whichever cell of these tables, and whatever
    /// operation follows: the result reads back as a table whose cells
    /// are the ones expected, and the cursor is in the cell it should be.
    #[test]
    fn typing_and_operations_keep_the_table(
        which in 0usize..4,
        place in 0usize..400,
        text in "[a-z |中é\u{301}\n]{0,6}",
        then in 0usize..14,
    ) {
        let tables = [SMALL, MERGED, ROW_SPAN, IN_LIST];
        let t = tables[which].replace(CURSOR, "");
        let opts = Options::new(default_extensions());
        let model = table::tables(&t, &opts).remove(0);
        // any place of the table that is in a cell
        let mut at = model.table_range.start + place % model.table_range.len();
        while !t.is_char_boundary(at) {
            at -= 1;
        }
        let l = Layout::of(&t, &model).unwrap();
        let Some(p) = l.place(&model, at) else { return Ok(()) };
        let c = &model.cells[p.cell];
        let done = apply(&t, default_extensions(), at, None, &ByteOp::Replace(at, at, text.clone())).unwrap();
        // (nothing typed: nothing changes)
        let Some((range, insert)) = done.edit else {
            proptest::prop_assert!(text.is_empty());
            return Ok(());
        };
        let after = format!("{}{insert}{}", &t[..range.start], &t[range.end..]);
        let m2 = table::tables(&after, &opts).remove(0);
        // every other cell's text as it was; this one's with the text
        for (old, new) in model.cells.iter().zip(&m2.cells) {
            proptest::prop_assert_eq!((old.row, old.col, old.row_span, old.col_span), (new.row, new.col, new.row_span, new.col_span));
            if old.row != c.row || old.col != c.col {
                proptest::prop_assert_eq!(&old.text, &new.text);
            }
        }
        let cursor = done.cursor.unwrap()[1];
        let l2 = Layout::of(&after, &m2).unwrap();
        let p = l2.place(&m2, cursor).unwrap();
        proptest::prop_assert_eq!((m2.cells[p.cell].row, m2.cells[p.cell].col), (c.row, c.col));
        // then an operation at the cursor: refused, or a table again
        let ops = [
            Op::Next, Op::Previous, Op::Realign, Op::InsertRow { below: true }, Op::InsertRow { below: false },
            Op::DeleteRow, Op::MoveRow { down: true }, Op::MoveRow { down: false }, Op::InsertColumn { right: true },
            Op::InsertColumn { right: false }, Op::DeleteColumn, Op::MoveColumn { right: true },
            Op::MoveColumn { right: false }, Op::Align { align: Align::Right },
        ];
        if let Ok(done) = apply(&after, default_extensions(), cursor, None, &op(ops[then].clone())) {
            let next = match done.edit {
                Some((range, insert)) => format!("{}{insert}{}", &after[..range.start], &after[range.end..]),
                None => after.clone(),
            };
            let m3 = table::tables(&next, &opts);
            proptest::prop_assert_eq!(m3.len(), 1, "{}", next);
            let c3 = done.cursor.unwrap()[1];
            let l3 = Layout::of(&next, &m3[0]).unwrap();
            proptest::prop_assert!(l3.place(&m3[0], c3).is_some(), "the cursor at {} of {}", c3, next);
        }
    }
}
