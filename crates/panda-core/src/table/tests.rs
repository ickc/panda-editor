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

#[test]
fn a_new_table_goes_after_the_block_the_cursor_is_in() {
    // a paragraph of two lines, the cursor on its first: not split
    let out = run("A para‸graph\nof two lines.\n\nAfter.\n", op(Op::New)).unwrap();
    assert!(
        out.starts_with("A paragraph\nof two lines.\n\n+-----+-----+\n| ‸    |"),
        "{out}"
    );
    assert!(out.ends_with("+-----+-----+\n\nAfter.\n"), "{out}");
    // at the text's end, no line after
    let out = run("One‸\ntwo", op(Op::New)).unwrap();
    assert!(out.starts_with("One\ntwo\n\n+-----+"), "{out}");
    // a paragraph in a list item, its lazy line too, before the next item
    let out = run("- an ‸item\n  goes on\n- next\n", op(Op::New)).unwrap();
    assert!(
        out.starts_with("- an item\n  goes on\n  \n  +-----+-----+\n  | ‸    |"),
        "{out}"
    );
    assert!(out.ends_with("+-----+-----+\n  \n- next\n"), "{out}");
    let t = table::tables(
        &out.replace(CURSOR, ""),
        &Options::new(default_extensions()),
    )
    .remove(0);
    assert_eq!(t.prefix, "  ");
    // in a quote of two lines
    let out = run("> said‸\n> more\n", op(Op::New)).unwrap();
    assert!(out.starts_with("> said\n> more\n> \n> +-----+"), "{out}");
    assert_eq!(cells(&out).len(), 4);
    // a setext heading: after its underline
    let out = run("Ti‸tle\n=====\nText.\n", op(Op::New)).unwrap();
    assert!(out.starts_with("Title\n=====\n\n+-----+"), "{out}");
    // a paragraph before a fenced div's closing fence: inside the div
    let out = run("::: note\nIn ‸it.\n:::\n", op(Op::New)).unwrap();
    assert!(out.starts_with("::: note\nIn it.\n\n+-----+"), "{out}");
    assert!(out.ends_with("+-----+-----+\n\n:::\n"), "{out}");
    // in code: refused, in words, a blank line of it too
    let code = "```\nco‸de\n\nmore\n```\n";
    assert!(run(code, op(Op::New)).unwrap_err().contains("in code"));
    let code = "```\ncode\n‸\nmore\n```\n";
    assert!(run(code, op(Op::New)).unwrap_err().contains("in code"));
    // after a code block, on its closing fence's end: after it
    let out = run("```\ncode\n```‸\n", op(Op::New)).unwrap();
    assert!(out.starts_with("```\ncode\n```\n\n+-----+"), "{out}");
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
        keep_pipe: false,
        read_after: false,
        window: None,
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
        keep_pipe: false,
        read_after: false,
        window: None,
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
        keep_pipe: false,
        read_after: false,
        window: None,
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

// ------------------------------------------------------- the table editor

/// The table editor's request: `op` on the cell at (`row`, `col`), a pipe
/// table kept, the table read after; the text after the edit and what
/// was done.
fn ed(text: &str, cell: [usize; 2], o: Op) -> Result<(String, Done), String> {
    let flags = Flags {
        keep_pipe: true,
        read_after: true,
    };
    // (a place in the table: the cell is named)
    let at = text.find(['+', '|']).unwrap_or(0);
    let done =
        apply_with(text, default_extensions(), at, Some(cell), &op(o), flags).map_err(|r| r.0)?;
    let after = match &done.edit {
        Some((range, insert)) => format!("{}{insert}{}", &text[..range.start], &text[range.end..]),
        None => text.to_owned(),
    };
    // the table read after the edit is the one the text has
    if let Some(m) = &done.table {
        let at = m.from as usize;
        let again = apply(&after, default_extensions(), at, None, &op(Op::Read)).unwrap();
        assert_eq!(again.table.as_ref(), Some(m), "{after}");
    }
    Ok((after, done))
}

const PIPE: &str = "| a | b |\n|---|--:|\n| 1 | 2 |\n| 3 | 4 |\n";

#[test]
fn a_pipe_table_stays_one_where_it_fits() {
    let (out, done) = ed(PIPE, [1, 0], Op::SetText { text: "one".into() }).unwrap();
    assert_eq!(out, "| a   | b |\n|-----|--:|\n| one | 2 |\n| 3   | 4 |\n");
    assert_eq!(done.became_grid, None);
    assert_eq!(done.table.unwrap().kind, "pipe");
    // the cursor at the end of the cell's text
    assert_eq!(
        &out[..done.cursor.unwrap()[0]],
        "| a   | b |\n|-----|--:|\n| one"
    );
    let (out, _) = ed(&out, [2, 1], Op::InsertColumn { right: true }).unwrap();
    assert_eq!(texts(&out), ["a", "b", "", "one", "2", "", "3", "4", ""]);
    assert!(out.starts_with("| a   | b |   |\n"), "{out}");
    let (out, _) = ed(&out, [2, 0], Op::MoveRow { down: false }).unwrap();
    assert_eq!(texts(&out), ["a", "b", "", "3", "4", "", "one", "2", ""]);
    let (out, _) = ed(&out, [0, 2], Op::DeleteColumn).unwrap();
    let (out, done) = ed(
        &out,
        [0, 0],
        Op::Align {
            align: Align::Center,
        },
    )
    .unwrap();
    assert!(out.contains("|:---:|--:|"), "{out}");
    assert_eq!(done.became_grid, None);
    // the head row cannot move into the body by moving
    assert!(ed(&out, [1, 0], Op::MoveRow { down: false }).is_err());
}

#[test]
fn a_pipe_table_becomes_a_grid_table_where_it_must_and_says_why() {
    let (out, done) = ed(PIPE, [1, 0], Op::Merge { rows: 1, cols: 2 }).unwrap();
    assert_eq!(done.became_grid.as_deref(), Some("merged cells"));
    assert_eq!(cells(&out)[2], (1, 0, 1, 2, "1\n\n2".into()));
    assert_eq!(done.table.unwrap().kind, "grid");
    let (out, done) = ed(
        PIPE,
        [2, 1],
        Op::SetText {
            text: "x\ny".into(),
        },
    )
    .unwrap();
    assert_eq!(
        done.became_grid.as_deref(),
        Some("a cell of more than one line")
    );
    assert_eq!(texts(&out)[5], "x\ny");
    let (_, done) = ed(
        PIPE,
        [1, 0],
        Op::Part {
            part: PartName::Head,
        },
    )
    .unwrap();
    assert_eq!(done.became_grid.as_deref(), Some("2 head rows"));
    let (out, done) = ed(
        PIPE,
        [2, 0],
        Op::Part {
            part: PartName::Foot,
        },
    )
    .unwrap();
    assert_eq!(done.became_grid.as_deref(), Some("a foot"));
    assert_eq!(
        done.table
            .unwrap()
            .parts
            .iter()
            .map(|p| (p.kind.as_str(), p.rows))
            .collect::<Vec<_>>(),
        [("head", 1), ("body", 1), ("foot", 1)]
    );
    assert_eq!(done.cell, Some([2, 0]));
    assert!(out.starts_with('+'), "{out}");
    // a | in a cell's text would make two cells of a pipe table
    let (out, done) = ed(
        PIPE,
        [1, 0],
        Op::SetText {
            text: "a | b".into(),
        },
    )
    .unwrap();
    assert!(done.became_grid.is_some());
    assert_eq!(texts(&out)[2], "a | b");
    // escaped, it stays in a pipe table
    let (out, done) = ed(
        PIPE,
        [1, 0],
        Op::SetText {
            text: r"a \| b".into(),
        },
    )
    .unwrap();
    assert_eq!(done.became_grid, None);
    assert!(out.contains(r"| a \| b |"), "{out}");
}

#[test]
fn the_cells_that_would_read_otherwise_are_named() {
    let t = "| a | b |\n|---|---|\n| --- | ![x](y.png) |\n| 1 | 2 |\n";
    let (_, done) = ed(t, [2, 0], Op::Merge { rows: 1, cols: 2 }).unwrap();
    assert_eq!(done.became_grid.as_deref(), Some("merged cells"));
    assert_eq!(done.misfits, [[1, 0], [1, 1]]);
    // a plain edit of the same table: nothing converted, nothing named
    let (_, done) = ed(t, [2, 0], Op::SetText { text: "3".into() }).unwrap();
    assert_eq!((done.became_grid, done.misfits.len()), (None, 0));
}

#[test]
fn rows_go_into_the_head_body_and_foot() {
    let (out, done) = ed(
        SMALL.replace(CURSOR, "").as_str(),
        [0, 0],
        Op::Part {
            part: PartName::Head,
        },
    )
    .unwrap();
    let m = done.table.unwrap();
    assert_eq!(
        m.parts.iter().map(|p| p.kind.as_str()).collect::<Vec<_>>(),
        ["head", "body"]
    );
    assert!(out.contains("+===+===+"), "{out}");
    let (out, done) = ed(
        &out,
        [1, 1],
        Op::Part {
            part: PartName::Foot,
        },
    )
    .unwrap();
    assert_eq!(done.cell, Some([1, 1]));
    let m = done.table.unwrap();
    assert_eq!(
        m.parts
            .iter()
            .map(|p| (p.kind.as_str(), p.rows))
            .collect::<Vec<_>>(),
        [("head", 1), ("foot", 1)]
    );
    let (_, done) = ed(
        &out,
        [1, 0],
        Op::Part {
            part: PartName::Body,
        },
    )
    .unwrap();
    assert_eq!(
        done.table
            .unwrap()
            .parts
            .iter()
            .map(|p| (p.kind.as_str(), p.rows))
            .collect::<Vec<_>>(),
        [("head", 1), ("body", 1)]
    );
    assert_eq!(
        ed(
            &out,
            [1, 0],
            Op::Part {
                part: PartName::Foot
            }
        )
        .unwrap_err(),
        "The row is a foot row already."
    );
    // a cell spanning two rows: they go together or not at all
    let rs = ROW_SPAN.replace(CURSOR, "");
    assert!(
        ed(
            &rs,
            [1, 0],
            Op::Part {
                part: PartName::Foot
            }
        )
        .unwrap_err()
        .contains("merged cell")
    );
}

#[test]
fn a_caption_set_changed_and_taken_away() {
    let (out, done) = ed(
        PIPE,
        [0, 0],
        Op::Caption {
            text: "Sizes\nof things".into(),
        },
    )
    .unwrap();
    assert_eq!(out, format!("{PIPE}\nTable: Sizes of things\n"));
    let m = done.table.unwrap();
    assert_eq!(
        m.caption,
        Some(ModelCaption {
            text: "Sizes of things".into(),
            before: false
        })
    );
    assert_eq!(m.kind, "pipe");
    let (out, _) = ed(
        &out,
        [0, 0],
        Op::Caption {
            text: "Sizes".into(),
        },
    )
    .unwrap();
    assert_eq!(out, format!("{PIPE}\nTable: Sizes\n"));
    let (out, _) = ed(
        &out,
        [0, 0],
        Op::Caption {
            text: String::new(),
        },
    )
    .unwrap();
    assert_eq!(out, PIPE);
    // one before the table: kept there
    let before = format!("Table: Before\n\n{}", SMALL.replace(CURSOR, ""));
    let (out, done) = ed(
        &before,
        [0, 0],
        Op::Caption {
            text: "Above".into(),
        },
    )
    .unwrap();
    assert!(out.starts_with("Table: Above\n\n+---+"), "{out}");
    assert!(done.table.unwrap().caption.unwrap().before);
    // in a list item
    let list = IN_LIST.replace(CURSOR, "");
    let (out, _) = ed(
        &list,
        [0, 0],
        Op::Caption {
            text: "In a list".into(),
        },
    )
    .unwrap();
    assert!(
        out.contains("  +---+---+\n\n  Table: In a list\n\n- another"),
        "{out}"
    );
}

#[test]
fn read_with_a_cell_gives_the_end_of_its_text() {
    let t = "| a | b |\n|---|---|\n| one |  |\n";
    let done = apply(t, default_extensions(), 0, Some([1, 0]), &op(Op::Read)).unwrap();
    assert_eq!(&t[..done.cursor.unwrap()[0]], "| a | b |\n|---|---|\n| one");
    // an empty cell: after the space after its pipe
    let done = apply(t, default_extensions(), 0, Some([1, 1]), &op(Op::Read)).unwrap();
    assert_eq!(
        &t[..done.cursor.unwrap()[0]],
        "| a | b |\n|---|---|\n| one | "
    );
    // the cell of a place in a pipe table
    let at = t.find("one").unwrap() + 1;
    let done = apply(t, default_extensions(), at, None, &op(Op::Read)).unwrap();
    assert_eq!(done.cell, Some([1, 0]));
    let m = MERGED.replace(CURSOR, "");
    let done = apply(&m, default_extensions(), 0, Some([1, 1]), &op(Op::Read)).unwrap();
    assert_eq!(done.cell, Some([1, 0]));
    assert!(m[..done.cursor.unwrap()[0]].ends_with("| wide"));
}

#[test]
fn the_editors_request_in_json() {
    let r: Request = serde_json::from_str(
        r#"{"at":0,"cell":[1,2],"keep-pipe":true,"read-after":true,"op":{"do":"part","part":"foot"}}"#,
    )
    .unwrap();
    assert!(r.keep_pipe && r.read_after);
    assert_eq!(
        r.op,
        Op::Part {
            part: PartName::Foot
        }
    );
    let r: Request = serde_json::from_str(r#"{"at":0,"op":{"do":"caption","text":"x"}}"#).unwrap();
    assert!(!r.keep_pipe && !r.read_after);
    let a = answer(
        PIPE,
        default_extensions(),
        &Request {
            cell: Some([1, 0]),
            keep_pipe: true,
            ..r.clone()
        },
    )
    .unwrap();
    let json = serde_json::to_string(&a).unwrap();
    assert!(
        !json.contains("became-grid") && !json.contains("misfits"),
        "{json}"
    );
    let merge = Request {
        cell: Some([1, 0]),
        keep_pipe: true,
        read_after: false,
        window: None,
        at: 0,
        op: Op::Merge { rows: 1, cols: 2 },
    };
    let json = serde_json::to_string(&answer(PIPE, default_extensions(), &merge).unwrap()).unwrap();
    assert!(json.contains(r#""became-grid":"merged cells""#), "{json}");
}

#[test]
fn the_answer_gives_where_the_cells_lines_are() {
    // (UTF-16: 𝑥 is two units)
    let text = "𝑥\n\n+--------+---+\n| $a$ +  | b |\n| $c$    |   |\n+--------+---+\n";
    let ask = |t: &str, op: Op, read_after: bool| {
        let req = Request {
            at: units_of(t, t.find('+').unwrap()),
            cell: Some([0, 0]),
            keep_pipe: true,
            read_after,
            window: None,
            op,
        };
        answer(t, default_extensions(), &req).unwrap()
    };
    // a read: each line of the cell's text, in the text as it is
    let a = ask(text, Op::Read, false);
    let at = |s: &str| units_of(text, text.find(s).unwrap());
    assert_eq!(
        a.cell_lines,
        [[at("$a$"), at("$a$") + 5], [at("$c$"), at("$c$") + 3]]
    );
    // a cell's text set, the table read after: in the text after the edit
    let a = ask(
        text,
        Op::SetText {
            text: "$x^2$\nyy".into(),
        },
        true,
    );
    let e = a.edit.unwrap();
    let after = format!(
        "{}{}{}",
        &text[..byte_of(text, e.from).unwrap()],
        e.insert,
        &text[byte_of(text, e.to).unwrap()..]
    );
    let lines: Vec<&str> = a
        .cell_lines
        .iter()
        .map(|&[f, t]| &after[byte_of(&after, f).unwrap()..byte_of(&after, t).unwrap()])
        .collect();
    assert_eq!(lines, ["$x^2$", "yy"]);
    // the table not asked for: none
    let a = ask(text, Op::SetText { text: "q".into() }, false);
    assert!(a.cell_lines.is_empty());
    // a cell whose text is not its source's (a tab): none
    let tabbed = "+-------+---+\n| a\tb | c |\n+-------+---+\n";
    assert!(ask(tabbed, Op::Read, false).cell_lines.is_empty());
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(2000))]
    /// The table editor's operations on any cell of a pipe table, a grid
    /// table with merged cells and one in a list item, one after another:
    /// each refused, or a table again whose reading is the one the answer
    /// gives; a pipe table stays one unless the answer says it became a
    /// grid table.
    #[test]
    fn the_editors_operations_keep_the_table(
        which in 0usize..3,
        steps in proptest::collection::vec((0usize..4, 0usize..4, 0usize..17, "[a-z |\n]{0,4}"), 1..5),
    ) {
        let tables = [PIPE.to_owned(), MERGED.replace(CURSOR, ""), IN_LIST.replace(CURSOR, "")];
        let mut t = tables[which].clone();
        let opts = Options::new(default_extensions());
        for (r, c, o, s) in steps {
            let before = table::tables(&t, &opts).remove(0);
            let cell = [r % before.rows.len(), c % before.columns.len()];
            let ops = [
                Op::SetText { text: s.clone() }, Op::InsertRow { below: true }, Op::InsertRow { below: false },
                Op::DeleteRow, Op::MoveRow { down: true }, Op::MoveRow { down: false },
                Op::InsertColumn { right: true }, Op::InsertColumn { right: false }, Op::DeleteColumn,
                Op::MoveColumn { right: true }, Op::Align { align: Align::Left }, Op::Merge { rows: 1, cols: 2 },
                Op::Split, Op::Part { part: PartName::Head }, Op::Part { part: PartName::Foot },
                Op::Part { part: PartName::Body }, Op::Caption { text: s.clone() },
            ];
            let Ok((after, done)) = ed(&t, cell, ops[o].clone()) else { continue };
            let now = table::tables(&after, &opts);
            proptest::prop_assert_eq!(now.len(), 1, "{}", after);
            let kind = now[0].kind;
            if before.kind == TableKind::Pipe && kind == TableKind::Grid {
                proptest::prop_assert!(done.became_grid.is_some(), "{} -> {}", t, after);
            }
            if done.became_grid.is_some() {
                proptest::prop_assert_eq!(kind, TableKind::Grid);
            }
            t = after;
        }
    }
}

/// A table above the CSV's bound is refused before its model is built,
/// in words, by every command; typing in it is typing
/// (a 24 KB pipe table answered `read` with
/// 200,000 cells).
#[test]
fn a_table_above_the_bound_is_refused_in_words() {
    let n = 3_000;
    let wide = format!(
        "# t\n\n|{}\n|{}\n{}",
        "a|".repeat(n),
        "-|".repeat(n),
        "|x|\n".repeat(n)
    );
    assert!(wide.len() < 25_000);
    let at = wide.find("|a").unwrap() + 1;
    let ext = default_extensions();
    let flags = Flags {
        keep_pipe: true,
        read_after: true,
    };
    for o in [
        Op::Read,
        Op::Next,
        Op::InsertRow { below: true },
        Op::Realign,
        Op::ToGrid,
    ] {
        let Err(e) = apply_with(&wide, ext, at, None, &op(o.clone()), flags) else {
            panic!("{o:?} was done");
        };
        assert!(
            e.0.contains("too large for the table’s commands"),
            "{o:?}: {}",
            e.0
        );
    }
    // typed: the text as typed
    let d = apply_with(
        &wide,
        ext,
        at,
        None,
        &ByteOp::Replace(at, at, "b".into()),
        flags,
    )
    .unwrap();
    assert_eq!(d.edit, Some((at..at, "b".to_string())));
    // a grid table of 101 rows by 100 columns, too
    let sep = format!("+{}\n", "-+".repeat(100));
    let row = format!("|{}\n", "x|".repeat(100));
    let grid = format!("{sep}{}", format!("{row}{sep}").repeat(101));
    let Err(e) = apply_with(&grid, ext, 3, None, &op(Op::Read), flags) else {
        panic!("a grid table of 10,100 cells was read");
    };
    assert!(e.0.contains("101 rows, 10100 cells"), "{}", e.0);
    // up to the bound: read
    let fits = format!("{sep}{}", format!("{row}{sep}").repeat(100));
    assert!(apply_with(&fits, ext, 3, None, &op(Op::Read), flags).is_ok());
}

fn block(rows: &[&[&str]]) -> Op {
    Op::Paste {
        cells: rows
            .iter()
            .map(|r| r.iter().map(|v| v.to_string()).collect())
            .collect(),
    }
}

#[test]
fn a_block_pasted_grows_a_pipe_table() {
    let (out, done) = ed(PIPE, [2, 1], block(&[&["x", "y|z"], &["", "w"]])).unwrap();
    assert_eq!(done.became_grid, None, "{out}");
    assert_eq!(done.cell, Some([2, 1]));
    assert_eq!(
        texts(&out),
        ["a", "b", "", "1", "2", "", "3", "x", r"y\|z", "", "", "w"],
        "{out}"
    );
    assert!(out.contains(r"y\|z"), "{out}");
}

#[test]
fn a_pasted_line_break_makes_a_grid_table() {
    let (out, done) = ed(PIPE, [1, 0], block(&[&["one\r\ntwo"]])).unwrap();
    assert_eq!(
        done.became_grid.as_deref(),
        Some("a cell of more than one line")
    );
    assert_eq!(texts(&out)[2], "one\\\ntwo", "{out}");
}

#[test]
fn a_block_is_not_pasted_over_a_merged_cell() {
    let (grid, _) = ed(PIPE, [1, 0], Op::Merge { rows: 1, cols: 2 }).unwrap();
    let refused = ed(&grid, [0, 0], block(&[&["x"], &["y"]])).unwrap_err();
    assert!(refused.contains("merged cell"), "{refused}");
    // one value goes into a merged cell; a block beside it is put
    let (out, _) = ed(&grid, [1, 0], block(&[&["x"]])).unwrap();
    assert_eq!(cells(&out)[2], (1, 0, 1, 2, "x".into()), "{out}");
    let (out, _) = ed(&grid, [2, 0], block(&[&["p", "q"], &["r", "s"]])).unwrap();
    assert_eq!(cells(&out).len(), 7, "{out}");
}

#[test]
fn a_block_too_large_or_that_would_break_the_table_is_refused() {
    let many: Vec<Vec<String>> = vec![vec!["x".into()]; MAX_ROWS];
    let refused = ed(PIPE, [1, 0], Op::Paste { cells: many }).unwrap_err();
    assert!(refused.contains("too large"), "{refused}");
    assert!(ed(PIPE, [1, 0], Op::Paste { cells: Vec::new() }).is_err());
}
